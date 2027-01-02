//! Superficie del editor para el paquete 5: morphing completo y
//! formas sin perder tiempo.
//!
//! - `morphing`: clase journalada atada al clip saliente (como
//!   `transition`, cuyo puente escribe en la misma transacción):
//!   mallas deformables por zona, máscara/feather, recorte,
//!   correspondencia de puntos, τ con easing propio y tracking.
//!   Preview (puente del compositor) y entrega nativa componen el
//!   mismo warp; quitar el registro retira el puente y deshacer
//!   restaura el documento exacto.
//! - `forma_rapida`: clase journalada de secuencia que genera su
//!   escena 3D al componer (biblioteca procedural, silueta, foto
//!   determinista sin IA, malla importada OBJ/glTF/.blend o
//!   plantilla compartible firmada). Misma preparación preview/
//!   entrega que `scene3d`, con inventario conserva/transforma/
//!   abstiene en los motivos aprobados.
//!
//! Backend oculto: la superficie habla de zonas, puntos, formas y
//! plantillas; ningún motivo expone motores ni digests salvo la
//! huella corta de la plantilla compartida, que es del usuario.

use super::{Result, commands, err, primitivas};
use douno_linear_render::dissolve::{Kind, Spec};
use douno_linear_render::formas::{FormaSpec, PlantillaForma};
use douno_linear_render::morphing::Morph;
use douno_linear_render::scene3d::{
    ClaveObjeto, Escena, Interpolacion, Luz, LuzTipo, Material, Objeto, Transform,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Payload de la clase `morphing`: el corte y su malla completa.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PiezaMorphing {
    pub a: String,
    pub b: String,
    pub spec: Spec,
    pub morph: Box<Morph>,
}

pub fn validar_morphing(p: &PiezaMorphing) -> Result<()> {
    if p.a.is_empty() || p.b.is_empty() || p.a == p.b {
        return Err(err("Morphing: elige dos clips contiguos distintos"));
    }
    if p.spec.kind != Kind::Morphing || !p.spec.valid() {
        return Err(err(
            "Morphing: la transición del corte debe ser Morphing con duración válida",
        ));
    }
    p.morph.validar()
}

pub fn motivos_morphing(payload: &Value) -> Vec<String> {
    serde_json::from_value::<PiezaMorphing>(payload.clone()).map_or(vec![], |p| {
        let mut m = vec![format!(
            "morphing entre {} y {} en {} cuadros: la forma del saliente se deforma hasta la del entrante",
            p.a, p.b, p.spec.duration
        )];
        m.extend(p.morph.motivos());
        m.truncate(32);
        m
    })
}

/// Operación journalada de morphing. El registro se ata al clip
/// saliente y su fuente (como `transition`): `item` y
/// `source_sha256` los pone el llamador que conoce el documento;
/// aquí se construye con la identidad del corte y primitivas
/// valida la atadura al aprobar.
pub fn op_morphing(
    id: &str,
    p: &PiezaMorphing,
    source_sha256: Option<String>,
) -> Result<commands::Edit> {
    validar_morphing(p)?;
    let payload = serde_json::to_value(p)?;
    let motivos = motivos_morphing(&payload);
    Ok(commands::Edit::SetPrimitive {
        registro: primitivas::Registro::nuevo(
            id.into(),
            "morphing".into(),
            Some(p.a.clone()),
            source_sha256,
            payload,
            motivos,
        )?,
    })
}

/// Payload de la clase `forma_rapida`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PiezaForma {
    pub start: u64,
    pub end: u64,
    pub forma: FormaSpec,
    /// Color base lineal en milésimas.
    pub rgb_milli: [u16; 3],
    #[serde(default)]
    pub metalness_milli: u16,
    #[serde(default = "rugosidad_defecto")]
    pub roughness_milli: u16,
    /// Posición en milésimas de unidad de mundo.
    #[serde(default)]
    pub pos_milli: [i32; 3],
    /// Rotación inicial en milésimas de grado.
    #[serde(default)]
    pub rot_milli: [i32; 3],
    #[serde(default = "escala_defecto")]
    pub escala_milli: i32,
    /// Giro total en Y durante la pieza, en grados (0 = quieta).
    #[serde(default)]
    pub giro_y_grados: i32,
    /// Digest de la plantilla compartible de la que viene, si vino
    /// de una: procedencia visible, no backend.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plantilla_digest: Option<String>,
}

fn rugosidad_defecto() -> u16 {
    450
}
fn escala_defecto() -> i32 {
    1000
}

impl PiezaForma {
    pub fn desde_plantilla(start: u64, end: u64, plantilla: &PlantillaForma) -> Result<Self> {
        plantilla.verificar()?;
        Ok(Self {
            start,
            end,
            forma: plantilla.forma.clone(),
            rgb_milli: plantilla.rgb_milli,
            metalness_milli: 0,
            roughness_milli: rugosidad_defecto(),
            pos_milli: [0; 3],
            rot_milli: [0; 3],
            escala_milli: escala_defecto(),
            giro_y_grados: 0,
            plantilla_digest: Some(plantilla.digest.clone()),
        })
    }

    /// Escena 3D que esta pieza aporta al componer. Genera la
    /// geometría determinista y valida la escena entera: lo que se
    /// aprueba es lo que se renderiza.
    pub fn escena(&self) -> Result<Escena> {
        self.validar()?;
        let (geometria, _inventario) = self.forma.generar()?;
        let dur = self.end - self.start;
        let pos = self.pos_milli.map(|v| v as f64 / 1000.);
        let rot = self.rot_milli.map(|v| v as f64 / 1000.);
        let escala = self.escala_milli as f64 / 1000.;
        let claves = if self.giro_y_grados != 0 && dur > 1 {
            vec![
                ClaveObjeto {
                    frame: 0,
                    pos,
                    rot_deg: rot,
                    scale: [escala; 3],
                    bezier: [0., 0., 1., 1.],
                    modo: Interpolacion::Lineal,
                },
                ClaveObjeto {
                    frame: dur - 1,
                    pos,
                    rot_deg: [rot[0], rot[1] + self.giro_y_grados as f64, rot[2]],
                    scale: [escala; 3],
                    bezier: [0., 0., 1., 1.],
                    modo: Interpolacion::Lineal,
                },
            ]
        } else {
            vec![]
        };
        let escena = Escena {
            start: self.start,
            end: self.end,
            luces: vec![
                Luz {
                    id: "ambiente".into(),
                    tipo: LuzTipo::Ambiente {
                        color: [1.; 3],
                        intensidad: 0.55,
                    },
                    claves_intensidad: vec![],
                    claves: vec![],
                },
                Luz {
                    id: "principal".into(),
                    tipo: LuzTipo::Direccional {
                        dir: [-0.45, -0.7, -0.55],
                        color: [1.; 3],
                        intensidad: 1.6,
                        sombra: false,
                    },
                    claves_intensidad: vec![],
                    claves: vec![],
                },
            ],
            objetos: vec![Objeto {
                id: "forma".into(),
                nombre: self.forma.etiqueta(),
                padre: None,
                geometria: Some(geometria),
                material: Material {
                    base: self.rgb_milli.map(|v| v as f32 / 1000.),
                    metalness: self.metalness_milli as f32 / 1000.,
                    roughness: self.roughness_milli as f32 / 1000.,
                    doble_cara: true,
                    ..Default::default()
                },
                transform: Transform {
                    pos,
                    rot_deg: rot,
                    scale: [escala; 3],
                },
                claves,
                visible: true,
                proyecta_sombra: false,
                recibe_sombra: false,
            }],
            ..Default::default()
        };
        escena.validar()?;
        Ok(escena)
    }

    pub fn validar(&self) -> Result<()> {
        if self.start >= self.end || self.end - self.start > 3600 {
            return Err(err(
                "Forma rápida: pieza fuera de cotas (máx. 3600 cuadros)",
            ));
        }
        if self.rgb_milli.iter().any(|v| *v > 1000)
            || self.metalness_milli > 1000
            || self.roughness_milli > 1000
            || self.pos_milli.iter().any(|v| !(-20000..=20000).contains(v))
            || self
                .rot_milli
                .iter()
                .any(|v| !(-3_600_000..=3_600_000).contains(v))
            || !(10..=20000).contains(&self.escala_milli)
            || !(-3600..=3600).contains(&self.giro_y_grados)
        {
            return Err(err("Forma rápida: material/transformada fuera de cotas"));
        }
        if let Some(d) = &self.plantilla_digest
            && !(d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err(err("Forma rápida: digest de plantilla inválido"));
        }
        // Genera una vez al aprobar: una forma imposible se
        // abstiene ahora, no a mitad de la entrega.
        self.forma.generar()?;
        Ok(())
    }
}

pub fn validar_forma(payload: &Value) -> Result<()> {
    let p: PiezaForma = serde_json::from_value(payload.clone())?;
    p.validar()
}

pub fn motivos_forma(payload: &Value) -> Vec<String> {
    serde_json::from_value::<PiezaForma>(payload.clone()).map_or(vec![], |p| {
        let Ok((geometria, inventario)) = p.forma.generar() else {
            return vec![];
        };
        let mut m = vec![format!(
            "forma rápida «{}» cuadros {}..{}: {} triángulos generados en el editor{}",
            p.forma.etiqueta(),
            p.start,
            p.end,
            geometria.triangulos(),
            if p.giro_y_grados != 0 {
                format!(", gira {}° en la pieza", p.giro_y_grados)
            } else {
                String::new()
            }
        )];
        for c in &inventario.conserva {
            m.push(format!("conserva: {c}"));
        }
        for t in &inventario.transforma {
            m.push(format!("transforma: {t}"));
        }
        for a in &inventario.abstiene {
            m.push(format!("se abstiene: {a}"));
        }
        if let Some(d) = &p.plantilla_digest {
            m.push(format!(
                "desde plantilla compartible firmada {}…: lo instanciado es lo compartido",
                &d[..12.min(d.len())]
            ));
        }
        m.truncate(32);
        m
    })
}

pub fn op_forma(id: &str, p: &PiezaForma) -> Result<commands::Edit> {
    super::panel::op_registro(id, "forma_rapida", serde_json::to_value(p)?)
}

/// Escenas que las piezas `forma_rapida` aportan, para la misma
/// preparación preview/entrega que `scene3d`.
pub fn escenas_forma_de_registros(
    registros: &[primitivas::Registro],
    frames: u64,
) -> Result<Vec<Escena>> {
    let mut escenas = Vec::new();
    for r in registros
        .iter()
        .filter(|r| r.clase == "forma_rapida" && r.enabled)
    {
        let p: PiezaForma = serde_json::from_value(r.payload.clone())?;
        if p.end > frames {
            return Err(err(format!(
                "Forma rápida {} fuera de la secuencia ({} > {} cuadros)",
                r.id, p.end, frames
            )));
        }
        escenas.push(p.escena()?);
    }
    Ok(escenas)
}
