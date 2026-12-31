//! Gaussian Splatting en la superficie: foto → splats → render →
//! escena del montaje (clase `splats` del journal).
//!
//! El núcleo ya existía (`douno_nucleos::foto3d`: silueta,
//! profundidad estimada, `splats_desde_foto`, `renderizar_splats`
//! con covarianza 2D proyectada y composición alfa de atrás hacia
//! adelante) pero ninguna superficie lo alcanzaba: no entraba al
//! montaje ni se veía en revisión/entrega. Esto lo cablea:
//!
//! - La pieza journalada guarda la foto reducida (RGB acotado) y
//!   los parámetros del control (detalle, órbita, inclinación,
//!   distancia): mismo payload ⇒ mismos splats ⇒ mismo render.
//! - Al componer, los splats se renderizan cuadro a cuadro en el
//!   render de secuencia (`CapaSplats` en `Style`, etapa final del
//!   Engine) con la cámara interpolada entre el encuadre inicial
//!   aprobado y el final opcional: no se hornea una textura a un
//!   ángulo. El orden por profundidad es el del núcleo (atrás→
//!   adelante). `escena_de_pieza` queda como fotograma fijo para
//!   revisión, no es el camino de entrega.
//! - Sin IA ni red: la profundidad es estimada y se declara como
//!   tal en los motivos; el dorso no se inventa.

use super::*;
use douno_linear_render::scene3d::*;
use douno_nucleos::foto3d::{
    Camara, Foto, ImagenRender, ParametrosFoto3d, estimar_profundidad, estimar_silueta,
    renderizar_splats, splats_desde_foto,
};

/// Lado máximo de la foto que guarda la pieza (la rejilla de
/// splats muestrea dentro; más resolución no añade splats).
pub const MAX_LADO_FOTO: u32 = 160;
/// Splats máximos por pieza: presupuesto de render acotado.
pub const MAX_SPLATS: usize = 8192;
/// Lado del render de splats que se hornea como textura.
pub const LADO_RENDER: u32 = 256;

/// Payload de la clase `splats`: foto reducida + control orbital.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PiezaSplats {
    pub start: u64,
    pub end: u64,
    pub ancho: u32,
    pub alto: u32,
    /// RGB de la foto en hexadecimal (3 bytes por píxel).
    pub rgb_hex: String,
    /// Paso de la rejilla de splats en píxeles de la foto (1..=16).
    #[serde(default = "paso_defecto")]
    pub paso: u32,
    /// Órbita horizontal de la cámara en grados (-60..=60).
    #[serde(default)]
    pub orbita_grados: i32,
    /// Inclinación vertical de la cámara en grados (-45..=45).
    #[serde(default)]
    pub inclinacion_grados: i32,
    /// Distancia de la cámara en milésimas de escena (1200..=4000).
    #[serde(default = "distancia_defecto")]
    pub distancia_milli: u32,
    /// Opacidad global de la pieza en milésimas (0..=1000).
    #[serde(default = "opacidad_defecto")]
    pub opacidad_milli: u32,
    /// Órbita final en grados (-60..=60): la cámara interpola con
    /// suavizado del encuadre inicial al final durante la pieza.
    /// Ausente = cámara fija en el ángulo aprobado.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orbita_final_grados: Option<i32>,
    /// Inclinación final en grados (-45..=45).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inclinacion_final_grados: Option<i32>,
    /// Distancia final en milésimas de escena (1200..=4000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distancia_final_milli: Option<u32>,
}

fn paso_defecto() -> u32 {
    2
}
fn distancia_defecto() -> u32 {
    2200
}
fn opacidad_defecto() -> u32 {
    1000
}

impl PiezaSplats {
    /// Pieza desde una foto ya reducida por el control.
    pub fn desde_foto(foto: &Foto, start: u64, end: u64) -> Self {
        let mut rgb_hex = String::with_capacity(foto.pixeles.len() * 6);
        for [r, g, b] in &foto.pixeles {
            rgb_hex.push_str(&format!("{r:02x}{g:02x}{b:02x}"));
        }
        Self {
            start,
            end,
            ancho: foto.ancho,
            alto: foto.alto,
            rgb_hex,
            paso: paso_defecto(),
            orbita_grados: 0,
            inclinacion_grados: 0,
            distancia_milli: distancia_defecto(),
            opacidad_milli: opacidad_defecto(),
            orbita_final_grados: None,
            inclinacion_final_grados: None,
            distancia_final_milli: None,
        }
    }

    pub fn foto(&self) -> Result<Foto> {
        let bytes = decodificar_hex(&self.rgb_hex)?;
        if bytes.len() != (self.ancho * self.alto * 3) as usize {
            return Err(err("splats: la foto guardada no cuadra con su tamaño"));
        }
        let pixeles = bytes.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect();
        Foto::nueva(self.ancho, self.alto, pixeles).map_err(|e| err(e.motivo))
    }

    /// Cámara orbital del control: ojo sobre la esfera de radio
    /// `distancia` mirando al origen, focal acorde al render.
    pub fn camara(&self, ancho: u32, alto: u32) -> Camara {
        let distancia = self.distancia_milli as f32 / 1000.0;
        let orbita = (self.orbita_grados as f32).to_radians();
        let inclinacion = (self.inclinacion_grados as f32).to_radians();
        Camara {
            ojo: [
                distancia * inclinacion.cos() * orbita.sin(),
                distancia * inclinacion.sin(),
                distancia * inclinacion.cos() * orbita.cos(),
            ],
            mira: [0.0, 0.0, 0.0],
            arriba: [0.0, 1.0, 0.0],
            focal_px: alto as f32 * 1.2,
            ancho,
            alto,
        }
    }

    /// Splats de la pieza (silueta + profundidad estimada).
    pub fn splats(&self) -> Result<Vec<douno_nucleos::foto3d::Splat>> {
        let foto = self.foto()?;
        let params = ParametrosFoto3d {
            paso: self.paso,
            ..Default::default()
        };
        let silueta = estimar_silueta(&foto, &params).map_err(|e| err(e.motivo))?;
        let profundidad = estimar_profundidad(&foto, &silueta, &params);
        let splats = splats_desde_foto(&foto, &profundidad, &params).map_err(|e| err(e.motivo))?;
        if splats.len() > MAX_SPLATS {
            return Err(err(format!(
                "splats: {} splats superan el presupuesto de {MAX_SPLATS}; sube el paso de la rejilla",
                splats.len()
            )));
        }
        Ok(splats)
    }

    /// Cámara del cuadro local (0 = primer cuadro de la pieza):
    /// interpolación con suavizado inicial→final, acotada a los
    /// extremos (nunca extrapola fuera del encuadre aprobado).
    pub fn camara_en(&self, cuadro_local: u64, ancho: u32, alto: u32) -> Camara {
        let capa = self.capa_camara();
        let (orbita_g, inclinacion_g, distancia) = capa.camara_en(self.start + cuadro_local);
        let orbita = orbita_g.to_radians();
        let inclinacion = inclinacion_g.to_radians();
        Camara {
            ojo: [
                distancia * inclinacion.cos() * orbita.sin(),
                distancia * inclinacion.sin(),
                distancia * inclinacion.cos() * orbita.cos(),
            ],
            mira: [0.0, 0.0, 0.0],
            arriba: [0.0, 1.0, 0.0],
            focal_px: alto as f32 * 1.2,
            ancho,
            alto,
        }
    }

    fn capa_camara(&self) -> douno_linear_render::capas_secuencia::CapaSplats {
        douno_linear_render::capas_secuencia::CapaSplats {
            start: self.start,
            end: self.end,
            opacidad: self.opacidad_milli as f32 / 1000.0,
            splats: vec![],
            orbita_grados: [
                self.orbita_grados as f32,
                self.orbita_final_grados.unwrap_or(self.orbita_grados) as f32,
            ],
            inclinacion_grados: [
                self.inclinacion_grados as f32,
                self.inclinacion_final_grados
                    .unwrap_or(self.inclinacion_grados) as f32,
            ],
            distancia: [
                self.distancia_milli as f32 / 1000.0,
                self.distancia_final_milli.unwrap_or(self.distancia_milli) as f32 / 1000.0,
            ],
        }
    }

    /// Capa ejecutable por cuadro para el render de secuencia y la
    /// entrega nativa: splats resueltos una vez, cámara interpolada
    /// en cada cuadro por el Engine.
    pub fn capa(&self) -> Result<douno_linear_render::capas_secuencia::CapaSplats> {
        validar_pieza(self)?;
        let mut capa = self.capa_camara();
        capa.splats = self
            .splats()?
            .iter()
            .map(douno_linear_render::capas_secuencia::SplatDatos::from)
            .collect();
        capa.validate()?;
        Ok(capa)
    }

    /// Render real de los splats con la cámara del cuadro local.
    pub fn renderizar_en(&self, cuadro_local: u64, ancho: u32, alto: u32) -> Result<ImagenRender> {
        if !(16..=1024).contains(&ancho) || !(16..=1024).contains(&alto) {
            return Err(err("splats: render fuera de cotas (16..=1024 por lado)"));
        }
        let splats = self.splats()?;
        renderizar_splats(
            &splats,
            &self.camara_en(cuadro_local, ancho, alto),
            [0.0, 0.0, 0.0],
        )
        .map_err(|e| err(e.motivo))
    }

    /// Render real de los splats al ángulo aprobado inicial.
    pub fn renderizar(&self, ancho: u32, alto: u32) -> Result<ImagenRender> {
        if !(16..=1024).contains(&ancho) || !(16..=1024).contains(&alto) {
            return Err(err("splats: render fuera de cotas (16..=1024 por lado)"));
        }
        let splats = self.splats()?;
        renderizar_splats(&splats, &self.camara(ancho, alto), [0.0, 0.0, 0.0])
            .map_err(|e| err(e.motivo))
    }
}

fn decodificar_hex(texto: &str) -> Result<Vec<u8>> {
    if texto.len() % 2 != 0 || texto.len() > (MAX_LADO_FOTO * MAX_LADO_FOTO * 6) as usize {
        return Err(err("splats: foto guardada fuera de cotas"));
    }
    let valor = |b: u8| -> Result<u8> {
        match b {
            b'0'..=b'9' => Ok(b - b'0'),
            b'a'..=b'f' => Ok(b - b'a' + 10),
            _ => Err(err("splats: foto guardada no es hexadecimal")),
        }
    };
    texto
        .as_bytes()
        .chunks_exact(2)
        .map(|c| Ok(valor(c[0])? * 16 + valor(c[1])?))
        .collect()
}

pub fn validar_pieza(p: &PiezaSplats) -> Result<()> {
    if p.start >= p.end || p.end - p.start > 3600 {
        return Err(err(format!(
            "splats: cuadros {}..{} fuera de cotas (1..=3600)",
            p.start, p.end
        )));
    }
    if !(2..=MAX_LADO_FOTO).contains(&p.ancho) || !(2..=MAX_LADO_FOTO).contains(&p.alto) {
        return Err(err(format!(
            "splats: foto de {}×{} fuera de cotas (2..={MAX_LADO_FOTO} por lado)",
            p.ancho, p.alto
        )));
    }
    if !(1..=16).contains(&p.paso)
        || !(-60..=60).contains(&p.orbita_grados)
        || !(-45..=45).contains(&p.inclinacion_grados)
        || !(1200..=4000).contains(&p.distancia_milli)
        || p.opacidad_milli > 1000
        || p.orbita_final_grados
            .is_some_and(|v| !(-60..=60).contains(&v))
        || p.inclinacion_final_grados
            .is_some_and(|v| !(-45..=45).contains(&v))
        || p.distancia_final_milli
            .is_some_and(|v| !(1200..=4000).contains(&v))
    {
        return Err(err(
            "splats: paso, órbita, inclinación, distancia u opacidad fuera de cotas",
        ));
    }
    // La foto decodifica y produce splats dentro de presupuesto:
    // se abstiene al aprobar, no a mitad de la entrega.
    p.splats().map(|_| ())
}

pub fn validar_payload(payload: &Value) -> Result<()> {
    let p: PiezaSplats = serde_json::from_value(payload.clone())?;
    validar_pieza(&p)
}

pub fn motivos_de(p: &PiezaSplats) -> Vec<String> {
    let n = p.splats().map(|s| s.len()).unwrap_or(0);
    let movimiento = match (
        p.orbita_final_grados,
        p.inclinacion_final_grados,
        p.distancia_final_milli,
    ) {
        (None, None, None) => format!(
            "cámara fija en órbita {}° e inclinación {}°",
            p.orbita_grados, p.inclinacion_grados
        ),
        _ => format!(
            "cámara interpolada órbita {}°→{}°, inclinación {}°→{}°, distancia {}→{}",
            p.orbita_grados,
            p.orbita_final_grados.unwrap_or(p.orbita_grados),
            p.inclinacion_grados,
            p.inclinacion_final_grados.unwrap_or(p.inclinacion_grados),
            p.distancia_milli,
            p.distancia_final_milli.unwrap_or(p.distancia_milli)
        ),
    };
    vec![format!(
        "Gaussian Splatting desde foto {}×{}: {n} splats con profundidad estimada (sin IA), \
         {movimiento}, cuadros {}..{}; render por cuadro ordenado por profundidad, \
         sin hornear a un ángulo, y el dorso no se inventa",
        p.ancho, p.alto, p.start, p.end
    )]
}

/// Capas ejecutables por cuadro de los registros activos, en
/// orden de pila. Rango fuera de la secuencia abstiene nombrando.
pub fn capas_de_registros(
    registros: &[primitivas::Registro],
    frames: u64,
) -> Result<Vec<douno_linear_render::capas_secuencia::CapaSplats>> {
    let mut capas = Vec::new();
    for r in registros
        .iter()
        .filter(|r| r.enabled && r.clase == "splats")
    {
        let pieza: PiezaSplats = serde_json::from_value(r.payload.clone())?;
        if pieza.end > frames {
            return Err(err(format!(
                "Splats {} fuera de la secuencia ({} > {} cuadros)",
                r.id, pieza.end, frames
            )));
        }
        capas.push(pieza.capa()?);
    }
    if capas.len() > 8 {
        return Err(err("Presupuesto de capas de splats simultáneas: 8"));
    }
    Ok(capas)
}

/// Operación del journal para la pieza (panel-op splats).
pub fn op_splats(id: &str, p: &PiezaSplats) -> Result<commands::Edit> {
    crate::panel::op_registro(id, "splats", serde_json::to_value(p)?)
}

/// Fotograma fijo de la pieza como escena 3D (revisión): la entrega
/// y el preview de secuencia renderizan por cuadro con `capa()`.
pub fn escena_de_pieza(p: &PiezaSplats) -> Result<Escena> {
    validar_pieza(p)?;
    let aspecto = p.ancho as f64 / p.alto as f64;
    let alto_render = LADO_RENDER;
    let ancho_render = ((LADO_RENDER as f64 * aspecto).round() as u32).clamp(16, 512);
    let imagen = p.renderizar(ancho_render, alto_render)?;
    let opacidad = p.opacidad_milli as f32 / 1000.0;
    // Alfa de cobertura medida por el núcleo (un splat negro puro
    // también cubre: ya no se infiere del negro).
    let rgba: Vec<u8> = imagen
        .a_rgba8()
        .into_iter()
        .flat_map(|[r, g, b, a]| [r, g, b, (a as f32 * opacidad).round() as u8])
        .collect();
    let mut tex = TexturaImagen::desde_rgba("Splats", ancho_render, alto_render, &rgba)?;
    tex.envoltura_s = EnvolturaTextura::Borde;
    tex.envoltura_t = EnvolturaTextura::Borde;
    let (hw, hh) = (aspecto / 2.0, 0.5);
    let objeto = Objeto {
        id: "splats".into(),
        nombre: "Gaussian Splatting".into(),
        padre: None,
        geometria: Some(Geometria::Malla {
            posiciones: vec![
                [-hw, -hh, 0.0],
                [hw, -hh, 0.0],
                [hw, hh, 0.0],
                [-hw, hh, 0.0],
            ],
            normales: vec![[0.0, 0.0, 1.0]; 4],
            uv: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            indices: vec![[0, 1, 2], [0, 2, 3]],
        }),
        material: Material {
            base: [1.0; 3],
            textura: Some(tex),
            doble_cara: true,
            ..Default::default()
        },
        transform: Default::default(),
        claves: vec![],
        visible: true,
        proyecta_sombra: false,
        recibe_sombra: false,
    };
    let luz = Luz {
        id: "ambiente".into(),
        tipo: LuzTipo::Ambiente {
            color: [1.0; 3],
            intensidad: 1.0,
        },
        claves: vec![],
        claves_intensidad: vec![],
    };
    let escena = Escena {
        start: p.start,
        end: p.end,
        objetos: vec![objeto],
        luces: vec![luz],
        ..Default::default()
    };
    escena.validar()?;
    Ok(escena)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn foto() -> Foto {
        Foto::desde_fn(64, 48, |x, y| {
            if (10..54).contains(&x) && (8..40).contains(&y) {
                [220, 90, 40]
            } else {
                [10, 10, 30]
            }
        })
    }

    #[test]
    fn splats_renderizan_y_la_orbita_cambia_el_render() {
        let mut p = PiezaSplats::desde_foto(&foto(), 0, 60);
        validar_pieza(&p).unwrap();
        let frente = p.renderizar(128, 96).unwrap();
        assert!(frente.pixeles.iter().any(|px| px[0] > 0.3), "sin splats");
        p.orbita_grados = 40;
        let orbita = p.renderizar(128, 96).unwrap();
        assert_ne!(frente.pixeles, orbita.pixeles, "la órbita no mueve nada");
        // Determinista: mismo payload, mismo render.
        assert_eq!(p.renderizar(128, 96).unwrap().pixeles, orbita.pixeles);
    }

    #[test]
    fn escena_entra_por_el_camino_3d_y_op_journalada() {
        let p = PiezaSplats::desde_foto(&foto(), 10, 70);
        let escena = escena_de_pieza(&p).unwrap();
        assert_eq!((escena.start, escena.end), (10, 70));
        let (pixeles, _, _) = escena.render(10, 64, 64, &|| false).unwrap();
        assert!(pixeles.iter().any(|px| px.a > 0. && px.rgb[0] > 0.));
        let op = op_splats("splats:1", &p).unwrap();
        let commands::Edit::SetPrimitive { registro } = op else {
            panic!("op de splats")
        };
        assert_eq!(registro.clase, "splats");
        assert!(registro.motivos[0].contains("Gaussian Splatting"));
        // Fuera de cotas se abstiene nombrándolo.
        let mut mala = p.clone();
        mala.orbita_grados = 90;
        assert!(validar_pieza(&mala).is_err());
    }
    #[test]
    fn splats_e2e_journal_escena_y_deshacer() {
        let dir = std::env::temp_dir().join(format!(
            "edit-splats-e2e-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let journal = dir.join("journal");
        commands::create(&journal, "test").unwrap();
        let vista = commands::view(&journal).unwrap();
        let p = PiezaSplats::desde_foto(&foto(), 0, 60);
        let solicitud = commands::Request {
            expected_revision: vista.status.revision,
            request_id: "splats-e2e".into(),
            change: commands::Action::Edit {
                ops: vec![op_splats("splats:1", &p).unwrap()],
            },
        };
        commands::preview(&journal, &solicitud).unwrap();
        commands::commit(&journal, solicitud).unwrap();
        let vista = commands::view(&journal).unwrap();
        let registros = primitivas::read(&vista.document).unwrap();
        assert_eq!(registros.len(), 1);
        // Ya no se hornea en escenas: capa por cuadro para el Engine.
        assert!(
            panel3d::escenas_de_registros(&registros, 90)
                .unwrap()
                .is_empty()
        );
        let capas = capas_de_registros(&registros, 90).unwrap();
        assert_eq!(capas.len(), 1);
        let mut lienzo = vec![
            douno_linear_render::compositor::Pixel {
                rgb: [0.0; 3],
                a: 1.0
            };
            64 * 64
        ];
        capas[0].aplicar(0, &mut lienzo, 64, 64).unwrap();
        assert!(lienzo.iter().any(|px| px.rgb[0] > 0.));
        // Deshacer retira la pieza del journal.
        let deshacer = commands::Request {
            expected_revision: vista.status.revision,
            request_id: "splats-e2e-undo".into(),
            change: commands::Action::Undo,
        };
        commands::commit(&journal, deshacer).unwrap();
        let vista = commands::view(&journal).unwrap();
        assert!(primitivas::read(&vista.document).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn camara_interpola_entre_encuadres_aprobados() {
        let mut p = PiezaSplats::desde_foto(&foto(), 0, 61);
        p.orbita_grados = -40;
        p.orbita_final_grados = Some(40);
        p.inclinacion_final_grados = Some(20);
        p.distancia_final_milli = Some(1600);
        validar_pieza(&p).unwrap();
        let inicio = p.renderizar_en(0, 128, 96).unwrap();
        let mitad = p.renderizar_en(30, 128, 96).unwrap();
        let fin = p.renderizar_en(60, 128, 96).unwrap();
        assert_ne!(inicio.pixeles, mitad.pixeles);
        assert_ne!(mitad.pixeles, fin.pixeles);
        // Extremos = encuadres aprobados exactos.
        let mut solo_inicio = p.clone();
        solo_inicio.orbita_final_grados = None;
        solo_inicio.inclinacion_final_grados = None;
        solo_inicio.distancia_final_milli = None;
        assert_eq!(
            inicio.pixeles,
            solo_inicio.renderizar(128, 96).unwrap().pixeles
        );
        // Alfa medida: hay cobertura parcial, no solo 0/1 inferido.
        assert!(mitad.alfa.iter().any(|a| *a > 0.0 && *a < 1.0));
        // Fuera de cotas el encuadre final abstiene.
        let mut mala = p.clone();
        mala.orbita_final_grados = Some(90);
        assert!(validar_pieza(&mala).is_err());
        // Motivos declaran la interpolación.
        assert!(motivos_de(&p)[0].contains("interpolada"));
    }
}
