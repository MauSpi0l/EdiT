//! Look/estilo propio como archivo abierto compartible (`.editlook`).
//!
//! Corriente Geodésica: un look es un archivo, no una tienda ni una cuenta.
//! Se guarda, se copia, se manda y se versiona como cualquier texto.
//!
//! Formato v1: JSON canónico (orden de campos fijo, enteros ppm, pretty de
//! 2 espacios, newline final), así `from_json(to_json(x)) == x` y reescribir
//! un archivo canónico no cambia ni un byte. Todo parámetro de color es
//! entero (ppm/milli-EV), luego la serialización es idéntica entre
//! plataformas. Campos desconocidos se rechazan (no se pierde nada en
//! silencio) y una versión futura se rechaza con error explícito.
//!
//! Un look es independiente del clip y del tiempo: se rechazan máscaras
//! espaciales, regiones, claves de intensidad y orígenes de calibración/auto,
//! que pertenecen al proyecto, no al estilo. La LUT opcional viaja como texto
//! `.cube` embebido, validado al leer y al escribir.

use crate::color_program::{GradeNode, Program, VisualGrade};
use crate::creative_color::Style;
use douno_core::Result;
use serde::{Deserialize, Serialize};

pub const LOOK_FORMAT: &str = "edit-look";
pub const LOOK_VERSION: u32 = 1;
pub const LOOK_EXTENSION: &str = "editlook";
/// Tope de lectura: una LUT 65³ en texto ronda 8 MB; 16 MB deja margen sin
/// aceptar archivos absurdos.
const MAX_LOOK_BYTES: usize = 16 * 1024 * 1024;
const MAX_LUT_SIZE: usize = 65;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LookFile {
    pub format: String,
    pub version: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub grade: VisualGrade,
    /// LUT creativa `.cube` opcional, texto íntegro.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lut_cube: Option<String>,
}

impl LookFile {
    pub fn new(name: impl Into<String>, grade: VisualGrade) -> Self {
        Self {
            format: LOOK_FORMAT.into(),
            version: LOOK_VERSION,
            name: name.into(),
            author: String::new(),
            description: String::new(),
            grade,
            lut_cube: None,
        }
    }

    /// Look desde uno de los estilos propios, listo para ajustar y compartir.
    pub fn from_style(style: Style, name: impl Into<String>) -> Self {
        Self::new(name, style.grade())
    }

    pub fn validate(&self) -> Result<()> {
        if self.format != LOOK_FORMAT {
            return Err(format!("No es un archivo de look EdiT (format={:?})", self.format).into());
        }
        if self.version != LOOK_VERSION {
            return Err(if self.version > LOOK_VERSION {
                format!("Look versión {}: esta EdiT entiende hasta la {LOOK_VERSION}; actualiza EdiT", self.version)
            } else {
                format!("Look versión {} no válida", self.version)
            }
            .into());
        }
        if self.name.trim().is_empty() || self.name.chars().count() > 80 || self.name.chars().any(char::is_control) {
            return Err("Nombre de look no válido (1–80 caracteres, sin controles)".into());
        }
        for (what, v) in [("autor", &self.author), ("descripción", &self.description)] {
            if v.chars().count() > 280 || v.chars().any(char::is_control) {
                return Err(format!("{what} del look no válido (máx. 280 caracteres, sin controles)").into());
            }
        }
        let g = &self.grade;
        if g.spatial.is_some() || g.region.is_some() || g.invert_region {
            return Err("Un look compartible no lleva máscaras ni regiones del clip".into());
        }
        if !g.strength_keys.is_empty() {
            return Err("Un look compartible no lleva claves de intensidad en el tiempo".into());
        }
        if g.calibration_origin || g.auto_origin {
            return Err("Un look compartible no lleva origen de calibración/auto".into());
        }
        g.compile(1)?;
        if let Some(text) = &self.lut_cube {
            let lut = douno_color::craft_full::lut::Lut::parse_cube(text)
                .map_err(|e| format!("LUT del look no válida: {e}"))?;
            match &lut.cube {
                Some(c) if c.size <= MAX_LUT_SIZE => {}
                Some(c) => return Err(format!("LUT del look demasiado grande: {}³ (máx. {MAX_LUT_SIZE}³)", c.size).into()),
                None => return Err("La LUT del look necesita tabla 3D".into()),
            }
        }
        Ok(())
    }

    /// JSON canónico estable. Valida antes de escribir: nunca se comparte
    /// un look que esta misma EdiT rechazaría al leerlo.
    pub fn to_json(&self) -> Result<String> {
        self.validate()?;
        let mut s = serde_json::to_string_pretty(self)?;
        s.push('\n');
        Ok(s)
    }

    pub fn from_json(text: &str) -> Result<Self> {
        if text.len() > MAX_LOOK_BYTES {
            return Err("Archivo de look demasiado grande".into());
        }
        let look: LookFile = serde_json::from_str(text)?;
        look.validate()?;
        Ok(look)
    }

    /// Aplica el look sobre un programa SDR: añade su nodo al final (reversible:
    /// quitar el nodo restaura el programa) y coloca su LUT si el programa no
    /// tiene ya una. Si ambos tienen LUT se rechaza en vez de pisar en silencio.
    pub fn append_to(&self, base: &Program, frames: u64) -> Result<Program> {
        self.validate()?;
        let Program::Sdr { nodes, output, lut_cube } = base else {
            return Err("Un look SDR no se aplica a un programa HDR".into());
        };
        if lut_cube.is_some() && self.lut_cube.is_some() {
            return Err("El programa ya tiene LUT; quítala antes de aplicar un look con LUT".into());
        }
        if nodes.len() >= 32 {
            return Err("Presupuesto de nodos de color alcanzado".into());
        }
        base.compile(frames)?;
        let mut nodes = nodes.clone();
        nodes.push(GradeNode::Visual { input: *output, grade: Box::new(self.grade.clone()) });
        let program = Program::Sdr {
            output: nodes.len(),
            nodes,
            lut_cube: lut_cube.clone().or_else(|| self.lut_cube.clone()),
        };
        // La LUT inline del programa tiene su propio presupuesto (9³); si la del
        // look lo supera, compile lo dice y no se aplica a medias.
        program.compile(frames)?;
        Ok(program)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> LookFile {
        let mut look = LookFile::from_style(Style::Cinema, "Geodésica noche");
        look.author = "Mau".into();
        look.description = "Cine cálido, negros levantados".into();
        look.grade.exposure_milli_ev = 250;
        look
    }

    #[test]
    fn look_roundtrip_is_exact_and_stable() {
        let look = sample();
        let json = look.to_json().unwrap();
        assert!(json.ends_with('\n'));
        assert!(json.contains("\"format\": \"edit-look\""));
        let back = LookFile::from_json(&json).unwrap();
        assert_eq!(back, look);
        assert_eq!(back.to_json().unwrap(), json);
    }

    #[test]
    fn look_with_lut_roundtrips_and_applies() {
        let mut look = sample();
        look.lut_cube = Some(douno_color::advanced::Lut3d {
            size: 2,
            min: [0.0; 3],
            max: [1.0; 3],
            data: (0..8).map(|i| [(i & 1) as f32, ((i >> 1) & 1) as f32, ((i >> 2) & 1) as f32]).collect(),
        }.to_cube());
        let back = LookFile::from_json(&look.to_json().unwrap()).unwrap();
        assert_eq!(back, look);
        let base = Program::Sdr { nodes: vec![], output: 0, lut_cube: None };
        let applied = look.append_to(&base, 24).unwrap();
        let Program::Sdr { nodes, output, lut_cube } = &applied else { panic!("SDR") };
        assert_eq!((nodes.len(), *output), (1, 1));
        assert!(lut_cube.is_some());
        // Segunda aplicación con LUT sobre programa con LUT: rechazo explícito.
        assert!(look.append_to(&applied, 24).is_err());
    }

    #[test]
    fn look_rejects_future_unknown_and_clip_bound() {
        let json = sample().to_json().unwrap();
        let future = json.replace("\"version\": 1", "\"version\": 2");
        assert!(LookFile::from_json(&future).is_err());
        let unknown = json.replace("\"name\":", "\"tienda\": \"x\", \"name\":");
        assert!(LookFile::from_json(&unknown).is_err());
        let mut bound = sample();
        bound.grade.strength_keys = vec![crate::color_program::KeyValue { frame: 0, value: 500_000 }];
        assert!(bound.to_json().is_err());
        let mut bad_lut = sample();
        bad_lut.lut_cube = Some("LUT_3D_SIZE 2\n0 0 0\n".into());
        assert!(bad_lut.to_json().is_err());
        let mut unnamed = sample();
        unnamed.name = "  ".into();
        assert!(unnamed.to_json().is_err());
    }
}
