//! Grafo creativo conectado y Web-3D conectado (paquete 2-3).
//!
//! Auditoría de partida (e2502dd): el grafo creativo de
//! `douno-nucleos` (6 familias, 16 dominios) evaluaba en memoria pero
//! no persistía en el proyecto, no muestreaba sobre el reloj racional
//! y ningún parámetro real lo consumía; `studio-runtime` ni siquiera
//! dependía de `douno-nucleos` ni de `douno-estabilidad`. El motor web
//! DOM/SVG→IR (`douno-estabilidad::web_ir`), la foto→malla
//! (`douno-nucleos::foto3d`) y las partículas/PBR
//! (`douno-nucleos::particulas_pbr`) tampoco tenían llamador fuera de
//! su crate. Lo que ya estaba conectado y no se duplica: composición
//! HTML declarativa (`composicion_html`), geometría procedural y
//! foto→forma (`forma_rapida`), morphing entre planos (`morphing`) y
//! escena 3D PBR (`scene3d`), todos journalados.
//!
//! Este módulo cierra las brechas reales:
//! - Clase del journal `grafo_creativo`: payload tipado con el grafo
//!   persistido (digest SHA-256 canónico de nucleos), pistas de señal
//!   en claves sobre tasas racionales y enlaces tipados a parámetros
//!   reales (unidad y rango del nodo deben casar con el destino; si
//!   no, abstención nombrada al aprobar, nunca conversión en
//!   silencio). Validación en cada transacción y replay, motivos
//!   visibles, undo/redo exactos por el registro de primitivas.
//! - Conexión a composición: los enlaces visuales (escala
//!   tipográfica, máscara x/y/opacidad) modulan una capa destino
//!   declarada y se hornean cuadro a cuadro en claves `Scalar` por
//!   `panel::capas_de_registros`, el mismo camino preview/entrega de
//!   sólidos y expresiones. Enlace visual sin capa destino se
//!   rechaza: nada aprobado queda sin efecto en silencio.
//! - Conexión a parámetros reales sonoros/3D: emisión del sistema de
//!   partículas SoA, luz puntual/spot de la escena 3D, Foley y
//!   atmósfera de gen-audio (nivel dB, brillo Hz, aspereza; densidad
//!   de viento), pan/distancia espacial, pose labial/facial con
//!   contorno de boca medible y tempo/intensidad de la composición
//!   musical. Cada aplicación es función determinista del valor del
//!   grafo en el instante racional pedido.
//! - Web-3D: SVG/HTML de la IR web evaluado en fotograma racional →
//!   capas motion reales (polígono, elipse, línea, ruta aplanada) con
//!   abstenciones nombradas (texto sin glifo en esta ruta, forma sin
//!   relleno ni trazo); foto→malla extruida → objeto de escena con
//!   material PBR (color medio lineal, rugosidad/metalicidad) que
//!   renderiza por el motor 3D propio; morphing entre dos mallas de
//!   foto de igual topología con extremos exactos; forma procedural
//!   de la biblioteca → objeto PBR por la misma puerta.
//!
//! Frontera declarada: los enlaces sonoros/3D/faciales se aplican al
//! generar su pieza (Foley, atmósfera, escena, pose) con las
//! funciones de este módulo; no se hornean solos en la entrega nativa
//! porque cada pieza generada entra por su propia clase journalada
//! con su digest. La pose facial es geometría de contorno labial
//! medible, no un rig de personaje con skinning: eso sigue sin
//! existir y no se finge.

use super::{Result, err};
use douno_core::time::RationalTime;
use douno_linear_render::scene3d::{Escena, Geometria, Luz, LuzTipo, Material, Objeto, Transform};
use douno_motion_graphics as motion;
use douno_nucleos::foto3d::{Foto, MallaExtruida, ParametrosFoto3d};
use douno_nucleos::grafo_creativo::{GrafoCreativo, GrafoPersistido, PistaSenal};
use douno_nucleos::particulas_pbr::{Azar, Particulas};
use serde::{Deserialize, Serialize};

/// Duración máxima de una pieza de grafo (claves horneadas acotadas).
pub const MAX_FRAMES_PIEZA: u64 = 4096;

fn fallo<T>(mensaje: impl Into<String>) -> Result<T> {
    Err(err(mensaje))
}

// ---------------------------------------------------------- destinos reales

/// Parámetro real que un nodo del grafo puede dirigir. Cada destino
/// declara unidad y rango admisibles: el enlace es tipado y un nodo
/// con otra unidad o rango más ancho se rechaza nombrándolo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DestinoReal {
    ParticulasEmision,
    TipografiaEscala,
    MascaraOpacidad,
    MascaraX,
    MascaraY,
    LuzIntensidad,
    LuzX,
    LuzY,
    FoleyNivelDb,
    FoleyBrilloHz,
    FoleyAspereza,
    AtmosferaDensidad,
    AtmosferaBrillo,
    AtmosferaAspereza,
    PanEspacial,
    DistanciaEspacialM,
    LabialApertura,
    LabialRedondez,
    LabialCierre,
    TempoMusicalBpm,
    IntensidadMusical,
    PerspectivaPlanaX,
    PerspectivaPlanaY,
}

impl DestinoReal {
    pub const TODOS: [Self; 23] = [
        Self::ParticulasEmision,
        Self::TipografiaEscala,
        Self::MascaraOpacidad,
        Self::MascaraX,
        Self::MascaraY,
        Self::LuzIntensidad,
        Self::LuzX,
        Self::LuzY,
        Self::FoleyNivelDb,
        Self::FoleyBrilloHz,
        Self::FoleyAspereza,
        Self::AtmosferaDensidad,
        Self::AtmosferaBrillo,
        Self::AtmosferaAspereza,
        Self::PanEspacial,
        Self::DistanciaEspacialM,
        Self::LabialApertura,
        Self::LabialRedondez,
        Self::LabialCierre,
        Self::TempoMusicalBpm,
        Self::IntensidadMusical,
        Self::PerspectivaPlanaX,
        Self::PerspectivaPlanaY,
    ];

    /// (unidad, mínimo, máximo) que el nodo enlazado debe respetar.
    pub fn tipo(self) -> (&'static str, f64, f64) {
        match self {
            Self::ParticulasEmision => ("partículas/s", 0.0, 5_000.0),
            Self::TipografiaEscala => ("×", 0.1, 4.0),
            Self::MascaraOpacidad => ("0..1", 0.0, 1.0),
            Self::MascaraX | Self::MascaraY => ("-1..1", -1.0, 1.0),
            Self::LuzIntensidad => ("×", 0.0, 4.0),
            Self::LuzX | Self::LuzY => ("-1..1", -1.0, 1.0),
            Self::FoleyNivelDb => ("dB", -60.0, 0.0),
            Self::FoleyBrilloHz => ("Hz", 100.0, 16_000.0),
            Self::FoleyAspereza => ("0..1", 0.0, 1.0),
            Self::AtmosferaDensidad | Self::AtmosferaBrillo | Self::AtmosferaAspereza => {
                ("0..1", 0.0, 1.0)
            }
            Self::PanEspacial => ("-1..1", -1.0, 1.0),
            Self::DistanciaEspacialM => ("m", 0.1, 100.0),
            Self::LabialApertura | Self::LabialRedondez | Self::LabialCierre => ("0..1", 0.0, 1.0),
            Self::TempoMusicalBpm => ("BPM", 30.0, 240.0),
            Self::IntensidadMusical => ("0..1", 0.0, 1.0),
            Self::PerspectivaPlanaX | Self::PerspectivaPlanaY => ("-1..1", -1.0, 1.0),
        }
    }

    pub fn etiqueta(self) -> &'static str {
        match self {
            Self::ParticulasEmision => "emisión de partículas",
            Self::TipografiaEscala => "escala tipográfica",
            Self::MascaraOpacidad => "opacidad de la máscara",
            Self::MascaraX => "máscara X",
            Self::MascaraY => "máscara Y",
            Self::LuzIntensidad => "intensidad de luz",
            Self::LuzX => "luz X",
            Self::LuzY => "luz Y",
            Self::FoleyNivelDb => "nivel Foley",
            Self::FoleyBrilloHz => "brillo Foley",
            Self::FoleyAspereza => "aspereza Foley",
            Self::AtmosferaDensidad => "densidad de la atmósfera",
            Self::AtmosferaBrillo => "brillo de la atmósfera",
            Self::AtmosferaAspereza => "aspereza de la atmósfera",
            Self::PanEspacial => "pan espacial",
            Self::DistanciaEspacialM => "distancia espacial",
            Self::LabialApertura => "apertura labial",
            Self::LabialRedondez => "redondez labial",
            Self::LabialCierre => "cierre bilabial",
            Self::TempoMusicalBpm => "tempo musical",
            Self::IntensidadMusical => "intensidad musical",
            Self::PerspectivaPlanaX => "perspectiva plana horizontal",
            Self::PerspectivaPlanaY => "perspectiva plana vertical",
        }
    }

    /// Los enlaces visuales componen en preview/entrega sobre la capa
    /// destino; el resto se aplica al generar su pieza sonora/3D.
    pub fn es_visual(self) -> bool {
        matches!(
            self,
            Self::TipografiaEscala | Self::MascaraOpacidad | Self::MascaraX | Self::MascaraY
        )
    }
}

/// Un enlace tipado nodo → parámetro real.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnlaceReal {
    pub nodo: String,
    pub destino: DestinoReal,
}

/// Capa motion destino que los enlaces visuales modulan. La base es
/// la capa tal como se vería sin grafo; el grafo mueve escala,
/// posición y opacidad cuadro a cuadro.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CapaDestino {
    pub shape: motion::Shape,
    pub paint: motion::Paint,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub opacity: f32,
}

/// Payload de la clase `grafo_creativo` del journal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PiezaGrafo {
    pub inicio: u64,
    pub fin: u64,
    pub tasa_num: u32,
    pub tasa_den: u32,
    pub grafo: GrafoPersistido,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pistas: Vec<PistaSenal>,
    pub enlaces: Vec<EnlaceReal>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capa: Option<CapaDestino>,
}

impl PiezaGrafo {
    fn grafo_validado(&self) -> Result<GrafoCreativo> {
        Ok(self
            .grafo
            .validar_evaluable()
            .map_err(|e| err(e.to_string()))?)
    }

    /// Valores reales en un instante racional de la secuencia.
    pub fn parametros_en(&self, instante: RationalTime) -> Result<ParametrosReales> {
        let grafo = self.grafo_validado()?;
        let evaluacion = grafo
            .evaluar_en(&self.pistas, instante)
            .map_err(|e| err(e.to_string()))?;
        let mut p = ParametrosReales {
            saturados: evaluacion.saturados.clone(),
            ..Default::default()
        };
        for enlace in &self.enlaces {
            let valor = evaluacion
                .valor(&enlace.nodo)
                .ok_or_else(|| err(format!("nodo enlazado desconocido: {}", enlace.nodo)))?;
            p.asignar(enlace.destino, valor);
        }
        Ok(p)
    }

    /// Parámetros en el fotograma `frame` de la secuencia (tasa de
    /// la pieza): tick absoluto, sin deriva.
    pub fn parametros_en_frame(&self, frame: u64) -> Result<ParametrosReales> {
        self.parametros_en(RationalTime {
            ticks: i64::try_from(frame).map_err(|_| err("fotograma fuera de cotas"))?,
            rate_num: self.tasa_num,
            rate_den: self.tasa_den,
        })
    }
}

/// Validación completa de la pieza: grafo evaluable, pistas y
/// enlaces tipados, capa destino coherente y serie horneada dentro
/// de cotas de la escena motion. Se ejecuta al aprobar y en cada
/// replay del journal.
pub fn validar_pieza(p: &PiezaGrafo) -> Result<()> {
    if p.inicio >= p.fin || p.fin - p.inicio > MAX_FRAMES_PIEZA {
        return fallo(format!(
            "pieza de grafo fuera de cotas: frames {}..{} (máximo {MAX_FRAMES_PIEZA})",
            p.inicio, p.fin
        ));
    }
    if p.tasa_num == 0 || p.tasa_den == 0 {
        return fallo("pieza de grafo sin tasa racional válida");
    }
    if p.enlaces.is_empty() || p.enlaces.len() > DestinoReal::TODOS.len() {
        return fallo("la pieza de grafo exige enlaces a parámetros reales");
    }
    let grafo = p.grafo_validado()?;
    let mut destinos: Vec<DestinoReal> = Vec::new();
    for enlace in &p.enlaces {
        if destinos.contains(&enlace.destino) {
            return fallo(format!(
                "destino real duplicado: {}",
                enlace.destino.etiqueta()
            ));
        }
        destinos.push(enlace.destino);
        let nodo = grafo.nodo(&enlace.nodo).ok_or_else(|| {
            err(format!(
                "enlace a nodo desconocido «{}» → {}",
                enlace.nodo,
                enlace.destino.etiqueta()
            ))
        })?;
        let (unidad, minimo, maximo) = enlace.destino.tipo();
        if nodo.unidad != unidad || nodo.minimo < minimo || nodo.maximo > maximo {
            return fallo(format!(
                "enlace no tipado: «{}» es {} en [{}, {}] y {} exige {} en [{}, {}]",
                nodo.id,
                nodo.unidad,
                nodo.minimo,
                nodo.maximo,
                enlace.destino.etiqueta(),
                unidad,
                minimo,
                maximo
            ));
        }
    }
    let visuales = p.enlaces.iter().filter(|e| e.destino.es_visual()).count();
    match (&p.capa, visuales) {
        (None, n) if n > 0 => {
            return fallo("enlace visual sin capa destino: no quedaría sin efecto en silencio");
        }
        (Some(_), 0) => {
            return fallo("capa destino sin enlace visual que la module");
        }
        _ => {}
    }
    // La serie completa se evalúa al aprobar: pistas inválidas o
    // valores horneados fuera de la escena motion se nombran aquí,
    // no a mitad de la entrega.
    let serie = grafo
        .evaluar_serie(
            &p.pistas,
            i64::try_from(p.inicio).map_err(|_| err("inicio fuera de cotas"))?,
            usize::try_from(p.fin - p.inicio).map_err(|_| err("duración fuera de cotas"))?,
            p.tasa_num,
            p.tasa_den,
        )
        .map_err(|e| err(e.to_string()))?;
    if p.capa.is_some() {
        let capa = capa_horneada(p, "validacion", &serie)?;
        motion::Scene {
            layers: vec![capa],
            ..Default::default()
        }
        .validate()
        .map_err(|e| err(e.to_string()))?;
    }
    Ok(())
}

pub fn validar_payload(payload: &serde_json::Value) -> Result<()> {
    let p: PiezaGrafo = serde_json::from_value(payload.clone())?;
    validar_pieza(&p)
}

/// Motivos visibles de la pieza: qué acopla, sobre qué frames y con
/// qué digest de grafo; y dónde compone cada enlace.
pub fn motivos_de(p: &PiezaGrafo) -> Vec<String> {
    let visuales: Vec<&str> = p
        .enlaces
        .iter()
        .filter(|e| e.destino.es_visual())
        .map(|e| e.destino.etiqueta())
        .collect();
    let generacion: Vec<&str> = p
        .enlaces
        .iter()
        .filter(|e| !e.destino.es_visual())
        .map(|e| e.destino.etiqueta())
        .collect();
    let mut motivos = vec![format!(
        "grafo creativo de {} nodos y {} acoplamientos, frames {}..{} a {}/{} fps, huella {}…",
        p.grafo.nodos.len(),
        p.grafo.aristas.len(),
        p.inicio,
        p.fin,
        p.tasa_num,
        p.tasa_den,
        &p.grafo.digest_sha256()[..12]
    )];
    if !visuales.is_empty() {
        motivos.push(format!(
            "compone en revisión y entrega sobre su capa: {}",
            visuales.join(", ")
        ));
    }
    if !generacion.is_empty() {
        motivos.push(format!(
            "se aplica al generar su pieza sonora/3D: {}",
            generacion.join(", ")
        ));
    }
    motivos
}

/// Operación del journal para la pieza (panel-op grafo_creativo).
pub fn op_grafo(id: &str, p: &PiezaGrafo) -> Result<super::commands::Edit> {
    super::panel::op_registro(id, "grafo_creativo", serde_json::to_value(p)?)
}

/// Capa motion con los enlaces visuales horneados en claves por
/// fotograma desde la serie evaluada en reloj racional.
fn capa_horneada(
    p: &PiezaGrafo,
    id: &str,
    serie: &[douno_nucleos::grafo_creativo::Evaluacion],
) -> Result<motion::Layer> {
    let base = p.capa.as_ref().ok_or_else(|| err("sin capa destino"))?;
    let claves = |destino: DestinoReal, f: &dyn Fn(f64) -> f32| -> Option<motion::Scalar> {
        let enlace = p.enlaces.iter().find(|e| e.destino == destino)?;
        Some(motion::Scalar::Animated(
            serie
                .iter()
                .enumerate()
                .map(|(i, ev)| motion::Key {
                    frame: i as u64,
                    value: f(ev.valor(&enlace.nodo).unwrap_or(0.0)),
                    bezier: [0., 0., 1., 1.],
                })
                .collect(),
        ))
    };
    let escala = claves(DestinoReal::TipografiaEscala, &|v| v as f32);
    let (width, height) = match &escala {
        Some(motion::Scalar::Animated(ks)) => (
            motion::Scalar::Animated(
                ks.iter()
                    .map(|k| motion::Key {
                        value: base.width * k.value,
                        ..*k
                    })
                    .collect(),
            ),
            motion::Scalar::Animated(
                ks.iter()
                    .map(|k| motion::Key {
                        value: base.height * k.value,
                        ..*k
                    })
                    .collect(),
            ),
        ),
        _ => (
            motion::Scalar::Constant(base.width),
            motion::Scalar::Constant(base.height),
        ),
    };
    Ok(motion::Layer {
        id: id.to_string(),
        start: p.inicio,
        end: p.fin,
        shape: base.shape.clone(),
        paint: base.paint.clone(),
        // Máscara -1..1 → ±0.5 unidades de alto sobre la posición
        // base de la capa (declarado: el cuadro motion mide en
        // unidades de alto, -0.5..0.5 vertical).
        x: claves(DestinoReal::MascaraX, &|v| base.x + (v * 0.5) as f32)
            .unwrap_or(motion::Scalar::Constant(base.x)),
        y: claves(DestinoReal::MascaraY, &|v| base.y + (v * 0.5) as f32)
            .unwrap_or(motion::Scalar::Constant(base.y)),
        width,
        height,
        rotation: motion::Scalar::Constant(0.),
        opacity: claves(DestinoReal::MascaraOpacidad, &|v| v as f32)
            .unwrap_or(motion::Scalar::Constant(base.opacity)),
        blend: motion::Blend::Normal,
    })
}

/// Capas que las piezas `grafo_creativo` aportan a la composición:
/// mismo camino preview/entrega que sólidos y expresiones
/// (`panel::capas_de_registros` delega aquí).
pub fn capas_de_pieza(
    p: &PiezaGrafo,
    id_registro: &str,
    frames: u64,
) -> Result<Vec<motion::Layer>> {
    validar_pieza(p)?;
    if p.fin > frames {
        return fallo(format!(
            "pieza de grafo fuera de la secuencia ({} > {frames} frames)",
            p.fin
        ));
    }
    if p.capa.is_none() {
        return Ok(Vec::new());
    }
    let grafo = p.grafo_validado()?;
    let serie = grafo
        .evaluar_serie(
            &p.pistas,
            i64::try_from(p.inicio).map_err(|_| err("inicio fuera de cotas"))?,
            usize::try_from(p.fin - p.inicio).map_err(|_| err("duración fuera de cotas"))?,
            p.tasa_num,
            p.tasa_den,
        )
        .map_err(|e| err(e.to_string()))?;
    Ok(vec![capa_horneada(
        p,
        &format!("panel:{id_registro}"),
        &serie,
    )?])
}

// ------------------------------------------------------- parámetros reales

/// Valores de los parámetros reales enlazados en un instante.
/// `None` = ese destino no está enlazado en la pieza.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParametrosReales {
    pub particulas_emision: Option<f64>,
    pub tipografia_escala: Option<f64>,
    pub mascara_opacidad: Option<f64>,
    pub mascara_x: Option<f64>,
    pub mascara_y: Option<f64>,
    pub luz_intensidad: Option<f64>,
    pub luz_x: Option<f64>,
    pub luz_y: Option<f64>,
    pub foley_nivel_db: Option<f64>,
    pub foley_brillo_hz: Option<f64>,
    pub foley_aspereza: Option<f64>,
    pub atmosfera_densidad: Option<f64>,
    pub atmosfera_brillo: Option<f64>,
    pub atmosfera_aspereza: Option<f64>,
    pub pan_espacial: Option<f64>,
    pub distancia_espacial_m: Option<f64>,
    pub labial_apertura: Option<f64>,
    pub labial_redondez: Option<f64>,
    pub labial_cierre: Option<f64>,
    pub tempo_musical_bpm: Option<f64>,
    pub intensidad_musical: Option<f64>,
    pub perspectiva_plana_x: Option<f64>,
    pub perspectiva_plana_y: Option<f64>,
    /// Nodos saturados en este instante, nombrados (nunca ocultos).
    pub saturados: Vec<String>,
}

impl ParametrosReales {
    fn asignar(&mut self, destino: DestinoReal, valor: f64) {
        match destino {
            DestinoReal::ParticulasEmision => self.particulas_emision = Some(valor),
            DestinoReal::TipografiaEscala => self.tipografia_escala = Some(valor),
            DestinoReal::MascaraOpacidad => self.mascara_opacidad = Some(valor),
            DestinoReal::MascaraX => self.mascara_x = Some(valor),
            DestinoReal::MascaraY => self.mascara_y = Some(valor),
            DestinoReal::LuzIntensidad => self.luz_intensidad = Some(valor),
            DestinoReal::LuzX => self.luz_x = Some(valor),
            DestinoReal::LuzY => self.luz_y = Some(valor),
            DestinoReal::FoleyNivelDb => self.foley_nivel_db = Some(valor),
            DestinoReal::FoleyBrilloHz => self.foley_brillo_hz = Some(valor),
            DestinoReal::FoleyAspereza => self.foley_aspereza = Some(valor),
            DestinoReal::AtmosferaDensidad => self.atmosfera_densidad = Some(valor),
            DestinoReal::AtmosferaBrillo => self.atmosfera_brillo = Some(valor),
            DestinoReal::AtmosferaAspereza => self.atmosfera_aspereza = Some(valor),
            DestinoReal::PanEspacial => self.pan_espacial = Some(valor),
            DestinoReal::DistanciaEspacialM => self.distancia_espacial_m = Some(valor),
            DestinoReal::LabialApertura => self.labial_apertura = Some(valor),
            DestinoReal::LabialRedondez => self.labial_redondez = Some(valor),
            DestinoReal::LabialCierre => self.labial_cierre = Some(valor),
            DestinoReal::TempoMusicalBpm => self.tempo_musical_bpm = Some(valor),
            DestinoReal::IntensidadMusical => self.intensidad_musical = Some(valor),
            DestinoReal::PerspectivaPlanaX => self.perspectiva_plana_x = Some(valor),
            DestinoReal::PerspectivaPlanaY => self.perspectiva_plana_y = Some(valor),
        }
    }

    /// Sonido → partículas: emite en el sistema SoA real a la tasa
    /// del grafo durante `dt_s`. Devuelve cuántas nacieron.
    pub fn emitir_particulas(&self, sistema: &mut Particulas, dt_s: f32) -> Result<usize> {
        let tasa = self
            .particulas_emision
            .ok_or_else(|| err("sin enlace de emisión de partículas"))?;
        Ok(sistema.emitir(
            dt_s,
            tasa as f32,
            [0., 0., 0.],
            [0., 0.6, 0.],
            0.35,
            (0.6, 1.8),
        ))
    }

    /// Tracking → luz de la escena 3D: intensidad y posición
    /// (x/y del grafo en -1..1 → ±2 unidades de escena, z=2 fijo
    /// declarado). Luz sin posición con enlace x/y se abstiene.
    pub fn aplicar_a_luz(&self, luz: &mut Luz) -> Result<()> {
        let (pos, intensidad) = match &mut luz.tipo {
            LuzTipo::Ambiente { intensidad, .. } => (None, intensidad),
            LuzTipo::Direccional { intensidad, .. } => (None, intensidad),
            LuzTipo::Puntual {
                pos, intensidad, ..
            } => (Some(pos), intensidad),
            LuzTipo::Spot {
                pos, intensidad, ..
            } => (Some(pos), intensidad),
        };
        if let Some(v) = self.luz_intensidad {
            *intensidad = v as f32;
        }
        if self.luz_x.is_some() || self.luz_y.is_some() {
            let pos = pos.ok_or_else(|| {
                err("enlace luz X/Y sobre una luz sin posición: usa puntual o spot")
            })?;
            if let Some(x) = self.luz_x {
                pos[0] = x * 2.0;
            }
            if let Some(y) = self.luz_y {
                pos[1] = y * 2.0;
            }
            pos[2] = 2.0;
        }
        Ok(())
    }

    /// Física → Foley: impacto procedural de gen-audio con nivel
    /// (dB), brillo (paso bajo a la frecuencia del grafo) y aspereza
    /// (ruido determinista mezclado) medibles en la onda resultante.
    pub fn foley_impacto(&self, masa: f32, semilla: u64) -> Vec<f32> {
        let nivel_db = self.foley_nivel_db.unwrap_or(-12.0);
        let brillo_hz = self.foley_brillo_hz.unwrap_or(4_000.0);
        let aspereza = self.foley_aspereza.unwrap_or(0.0) as f32;
        let base = douno_gen_audio::foley::impacto(masa, semilla);
        procesar_textura(base, nivel_db, brillo_hz, aspereza, semilla)
    }

    /// Color → atmósfera: viento procedural de gen-audio cuya fuerza
    /// es la densidad del grafo, con brillo y aspereza de la textura
    /// acústica. La densidad manda también el nivel declarado.
    pub fn atmosfera(&self, duracion_s: f32, semilla: u64) -> Vec<f32> {
        let densidad = self.atmosfera_densidad.unwrap_or(0.3) as f32;
        let brillo = self.atmosfera_brillo.unwrap_or(0.5);
        let aspereza = self.atmosfera_aspereza.unwrap_or(0.0) as f32;
        let base = douno_gen_audio::foley::viento(duracion_s, densidad, semilla);
        // Brillo 0..1 → corte 300 Hz..12 kHz logarítmico declarado.
        let corte = 300.0 * (40.0f64).powf(brillo);
        let nivel_db = -24.0 + 18.0 * densidad as f64;
        procesar_textura(base, nivel_db, corte, aspereza, semilla ^ 0xA7)
    }

    /// Tracking → espacialización: pan de potencia constante y
    /// atenuación por distancia (referencia 1 m, declarada).
    pub fn espacializar(&self, mono: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let pan = self.pan_espacial.unwrap_or(0.0).clamp(-1.0, 1.0);
        let distancia = self.distancia_espacial_m.unwrap_or(1.0).max(0.1);
        let atenuacion = (1.0 / distancia).min(1.0) as f32;
        let angulo = (pan + 1.0) * std::f64::consts::FRAC_PI_4;
        let (gl, gr) = (
            angulo.cos() as f32 * atenuacion,
            angulo.sin() as f32 * atenuacion,
        );
        (
            mono.iter().map(|s| s * gl).collect(),
            mono.iter().map(|s| s * gr).collect(),
        )
    }

    /// Fonemas → pose facial labial con contorno de boca medible.
    pub fn pose_facial(&self) -> PoseFacial {
        PoseFacial {
            apertura: self.labial_apertura.unwrap_or(0.0) as f32,
            redondez: self.labial_redondez.unwrap_or(0.0) as f32,
            cierre: self.labial_cierre.unwrap_or(0.0) as f32,
        }
    }

    /// Montaje → música: tempo e intensidad sobre los parámetros
    /// reales de la composición musical de gen-audio.
    pub fn aplicar_a_musica(
        &self,
        parametros: &mut douno_gen_audio::musical::ParametrosMusica,
        escena: &mut douno_gen_audio::musical::Escena,
    ) {
        if let Some(bpm) = self.tempo_musical_bpm {
            parametros.bpm = bpm as f32;
        }
        if let Some(intensidad) = self.intensidad_musical {
            escena.intensidad = intensidad as f32;
        }
    }
}

/// Nivel + paso bajo de un polo al corte declarado + aspereza como
/// ruido blanco determinista mezclado antes del filtro (la aspereza
/// también se tiñe por el brillo). Sin normalizar: el nivel del
/// grafo se mide tal cual en la salida.
fn procesar_textura(
    base: Vec<f32>,
    nivel_db: f64,
    corte_hz: f64,
    aspereza: f32,
    semilla: u64,
) -> Vec<f32> {
    let sr = douno_gen_audio::SR as f64;
    let coef = (std::f64::consts::TAU * corte_hz.clamp(20.0, 20_000.0) / sr).min(1.0) as f32;
    let ganancia = 10f64.powf(nivel_db / 20.0) as f32;
    let mut azar = Azar::nuevo(semilla);
    let mut lp = 0.0f32;
    base.into_iter()
        .map(|s| {
            let ruido = (azar.unidad() * 2.0 - 1.0) * aspereza.clamp(0.0, 1.0) * 0.6;
            lp += coef * (s + ruido - lp);
            lp * ganancia
        })
        .collect()
}

/// Pose labial/facial: apertura, redondez y cierre bilabial en
/// 0..1, con el contorno de la boca como 8 puntos deterministas
/// (unidades de cara: ancho 1). El área del contorno es la medida:
/// bilabial ≈ 0, vocal abierta máxima, redondeada estrecha y alta.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PoseFacial {
    pub apertura: f32,
    pub redondez: f32,
    pub cierre: f32,
}

impl PoseFacial {
    pub fn contorno_boca(&self) -> [[f32; 2]; 8] {
        let apertura = self.apertura.clamp(0.0, 1.0) * (1.0 - self.cierre.clamp(0.0, 1.0));
        let semiancho = 0.5 - 0.32 * self.redondez.clamp(0.0, 1.0);
        let semialto = 0.02 + 0.30 * apertura;
        // Elipse de 8 puntos en orden, empezando en la comisura derecha.
        std::array::from_fn(|i| {
            let a = i as f32 * std::f32::consts::TAU / 8.0;
            [semiancho * a.cos(), semialto * a.sin()]
        })
    }

    /// Área del contorno (shoelace): la medida facial comparable.
    pub fn area_boca(&self) -> f32 {
        let p = self.contorno_boca();
        let mut suma = 0.0f32;
        for i in 0..8 {
            let (a, b) = (p[i], p[(i + 1) % 8]);
            suma += a[0] * b[1] - b[0] * a[1];
        }
        suma.abs() * 0.5
    }
}

// ---------------------------------------------------------------- Web-3D

/// SVG/HTML declarativo → capas motion reales, evaluado en el
/// fotograma racional pedido por el motor web DOM/SVG→IR propio
/// (sin navegador). Devuelve las capas y las abstenciones nombradas
/// (del parseo y de la conversión): nada se pierde en silencio.
pub fn web_a_capas(
    fuente: &str,
    fotograma: u64,
    tasa_num: u32,
    tasa_den: u32,
    inicio: u64,
    fin: u64,
) -> Result<(Vec<motion::Layer>, Vec<String>)> {
    if inicio >= fin || tasa_num == 0 || tasa_den == 0 {
        return fallo("web→capas: rango o tasa inválidos");
    }
    let documento = douno_estabilidad::web_ir::parsear_documento(fuente)
        .map_err(|a| err(format!("web {}: {}", a.codigo, a.motivo)))?;
    let mut abstenciones: Vec<String> = documento
        .abstenciones
        .iter()
        .map(|a| format!("{}: {}", a.codigo, a.motivo))
        .collect();
    let cuadro = documento.evaluar_fotograma(fotograma, tasa_num as u64, tasa_den as u64);
    if cuadro.ancho <= 0.0 || cuadro.alto <= 0.0 {
        return fallo("web→capas: lienzo sin tamaño");
    }
    use douno_estabilidad::web_ir::PrimitivaIr;
    let mut capas = Vec::new();
    for (i, primitiva) in cuadro.primitivas.iter().enumerate() {
        let id = format!("web:{i}");
        let capa = match primitiva {
            PrimitivaIr::Poligono {
                puntos,
                relleno,
                opacidad,
                ..
            } => capa_poligono(&id, puntos, *relleno, *opacidad, &cuadro, inicio, fin),
            PrimitivaIr::Ruta {
                segmentos,
                relleno,
                trazo,
                grosor_trazo,
                opacidad,
                ..
            } => {
                let puntos = aplanar_ruta(segmentos);
                if relleno.is_some() {
                    capa_poligono(&id, &puntos, *relleno, *opacidad, &cuadro, inicio, fin)
                } else if trazo.is_some() {
                    capa_trazo(
                        &id,
                        &puntos,
                        *trazo,
                        *grosor_trazo,
                        *opacidad,
                        &cuadro,
                        inicio,
                        fin,
                    )
                } else {
                    None
                }
            }
            PrimitivaIr::Elipse {
                centro,
                rx,
                ry,
                relleno,
                opacidad,
                ..
            } => relleno.map(|c| motion::Layer {
                id: id.clone(),
                start: inicio,
                end: fin,
                shape: motion::Shape::Ellipse,
                paint: motion::Paint::Solid {
                    rgb: [c.r, c.g, c.b],
                },
                x: motion::Scalar::Constant((centro[0] - cuadro.ancho / 2.0) / cuadro.alto),
                y: motion::Scalar::Constant((centro[1] - cuadro.alto / 2.0) / cuadro.alto),
                width: motion::Scalar::Constant(2.0 * rx / cuadro.alto),
                height: motion::Scalar::Constant(2.0 * ry / cuadro.alto),
                rotation: motion::Scalar::Constant(0.),
                opacity: motion::Scalar::Constant((opacidad * c.a).clamp(0.0, 1.0)),
                blend: motion::Blend::Normal,
            }),
            PrimitivaIr::Linea {
                desde,
                hasta,
                trazo,
                grosor_trazo,
                opacidad,
                ..
            } => trazo.map(|c| {
                let dx = hasta[0] - desde[0];
                let dy = hasta[1] - desde[1];
                motion::Layer {
                    id: id.clone(),
                    start: inicio,
                    end: fin,
                    shape: motion::Shape::Line {
                        width: (grosor_trazo / cuadro.alto).clamp(0.001, 1.0),
                    },
                    paint: motion::Paint::Solid {
                        rgb: [c.r, c.g, c.b],
                    },
                    x: motion::Scalar::Constant(
                        ((desde[0] + hasta[0]) / 2.0 - cuadro.ancho / 2.0) / cuadro.alto,
                    ),
                    y: motion::Scalar::Constant(
                        ((desde[1] + hasta[1]) / 2.0 - cuadro.alto / 2.0) / cuadro.alto,
                    ),
                    width: motion::Scalar::Constant((dx * dx + dy * dy).sqrt() / cuadro.alto),
                    height: motion::Scalar::Constant(
                        (grosor_trazo / cuadro.alto).clamp(0.001, 1.0),
                    ),
                    rotation: motion::Scalar::Constant(dy.atan2(dx).to_degrees()),
                    opacity: motion::Scalar::Constant((opacidad * c.a).clamp(0.0, 1.0)),
                    blend: motion::Blend::Normal,
                }
            }),
            PrimitivaIr::Texto { contenido, .. } => {
                abstenciones.push(format!(
                    "TEXTO_SIN_GLIFO_EN_RUTA_WEB: «{contenido}» entra por composición HTML o anuncio, no por la IR SVG"
                ));
                None
            }
        };
        match capa {
            Some(capa) => capas.push(capa),
            None => {
                if !matches!(primitiva, PrimitivaIr::Texto { .. }) {
                    abstenciones.push(format!(
                        "PRIMITIVA_SIN_RELLENO_NI_TRAZO: primitiva {i} no compone"
                    ));
                }
            }
        }
    }
    motion::Scene {
        layers: capas.clone(),
        ..Default::default()
    }
    .validate()
    .map_err(|e| err(e.to_string()))?;
    Ok((capas, abstenciones))
}

fn capa_poligono(
    id: &str,
    puntos: &[[f32; 2]],
    relleno: Option<douno_estabilidad::web_ir::ColorIr>,
    opacidad: f32,
    cuadro: &douno_estabilidad::web_ir::FotogramaIr,
    inicio: u64,
    fin: u64,
) -> Option<motion::Layer> {
    let color = relleno?;
    if puntos.len() < 3 {
        return None;
    }
    // Decimación declarada por zancada si supera el presupuesto de
    // la forma motion (128 puntos): se conserva el contorno grueso.
    let paso = puntos.len().div_ceil(128).max(1);
    let puntos: Vec<[f32; 2]> = puntos.iter().step_by(paso).copied().collect();
    let (mut min, mut max) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
    for p in &puntos {
        for k in 0..2 {
            min[k] = min[k].min(p[k]);
            max[k] = max[k].max(p[k]);
        }
    }
    let (w, h) = (max[0] - min[0], max[1] - min[1]);
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let centro = [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0];
    Some(motion::Layer {
        id: id.to_string(),
        start: inicio,
        end: fin,
        shape: motion::Shape::Polygon {
            points: puntos
                .iter()
                .map(|p| [(p[0] - centro[0]) / w, (p[1] - centro[1]) / h])
                .collect(),
        },
        paint: motion::Paint::Solid {
            rgb: [color.r, color.g, color.b],
        },
        x: motion::Scalar::Constant((centro[0] - cuadro.ancho / 2.0) / cuadro.alto),
        y: motion::Scalar::Constant((centro[1] - cuadro.alto / 2.0) / cuadro.alto),
        width: motion::Scalar::Constant(w / cuadro.alto),
        height: motion::Scalar::Constant(h / cuadro.alto),
        rotation: motion::Scalar::Constant(0.),
        opacity: motion::Scalar::Constant((opacidad * color.a).clamp(0.0, 1.0)),
        blend: motion::Blend::Normal,
    })
}

fn capa_trazo(
    id: &str,
    puntos: &[[f32; 2]],
    trazo: Option<douno_estabilidad::web_ir::ColorIr>,
    grosor: f32,
    opacidad: f32,
    cuadro: &douno_estabilidad::web_ir::FotogramaIr,
    inicio: u64,
    fin: u64,
) -> Option<motion::Layer> {
    let color = trazo?;
    if puntos.len() < 3 {
        return None;
    }
    let (mut min, mut max) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
    for p in puntos {
        for k in 0..2 {
            min[k] = min[k].min(p[k]);
            max[k] = max[k].max(p[k]);
        }
    }
    let (w, h) = ((max[0] - min[0]).max(1.0), (max[1] - min[1]).max(1.0));
    let centro = [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0];
    Some(motion::Layer {
        id: id.to_string(),
        start: inicio,
        end: fin,
        shape: motion::Shape::WindingStroke {
            contours: vec![
                puntos
                    .iter()
                    .map(|p| [(p[0] - centro[0]) / w, (p[1] - centro[1]) / h])
                    .collect(),
            ],
            width: (grosor / cuadro.alto).clamp(0.0001, 0.04),
        },
        paint: motion::Paint::Solid {
            rgb: [color.r, color.g, color.b],
        },
        x: motion::Scalar::Constant((centro[0] - cuadro.ancho / 2.0) / cuadro.alto),
        y: motion::Scalar::Constant((centro[1] - cuadro.alto / 2.0) / cuadro.alto),
        width: motion::Scalar::Constant(w / cuadro.alto),
        height: motion::Scalar::Constant(h / cuadro.alto),
        rotation: motion::Scalar::Constant(0.),
        opacity: motion::Scalar::Constant((opacidad * color.a).clamp(0.0, 1.0)),
        blend: motion::Blend::Normal,
    })
}

/// Aplana una ruta SVG (líneas y Bézier) a polígono determinista:
/// cúbica en 16 pasos, cuadrática en 12, declarados.
fn aplanar_ruta(segmentos: &[douno_estabilidad::web_ir::SegmentoRuta]) -> Vec<[f32; 2]> {
    use douno_estabilidad::web_ir::SegmentoRuta;
    let mut puntos = Vec::new();
    let mut actual = [0.0f32; 2];
    let mut inicio = [0.0f32; 2];
    for segmento in segmentos {
        match *segmento {
            SegmentoRuta::Mover(p) => {
                actual = p;
                inicio = p;
                puntos.push(p);
            }
            SegmentoRuta::Linea(p) => {
                actual = p;
                puntos.push(p);
            }
            SegmentoRuta::Cubica {
                control1,
                control2,
                fin,
            } => {
                for i in 1..=16 {
                    let t = i as f32 / 16.0;
                    let u = 1.0 - t;
                    puntos.push(std::array::from_fn(|k| {
                        u * u * u * actual[k]
                            + 3.0 * u * u * t * control1[k]
                            + 3.0 * u * t * t * control2[k]
                            + t * t * t * fin[k]
                    }));
                }
                actual = fin;
            }
            SegmentoRuta::Cuadratica { control, fin } => {
                for i in 1..=12 {
                    let t = i as f32 / 12.0;
                    let u = 1.0 - t;
                    puntos.push(std::array::from_fn(|k| {
                        u * u * actual[k] + 2.0 * u * t * control[k] + t * t * fin[k]
                    }));
                }
                actual = fin;
            }
            SegmentoRuta::Cerrar => {
                actual = inicio;
            }
        }
    }
    puntos
}

/// Imagen → malla PBR: foto a malla extruida editable (nucleos) y
/// de ahí a objeto de la escena 3D propia con material físico
/// (color medio de la malla en lineal, rugosidad/metalicidad
/// declaradas). Renderiza por el mismo motor que `scene3d`.
pub fn objeto_desde_foto(
    id: &str,
    foto: &Foto,
    parametros: &ParametrosFoto3d,
    rugosidad: f32,
    metalicidad: f32,
) -> Result<Objeto> {
    let malla = douno_nucleos::foto3d::foto_a_malla(foto, parametros)
        .map_err(|a| err(format!("foto→malla {}: {}", a.codigo, a.motivo)))?;
    Ok(objeto_desde_malla(id, &malla, rugosidad, metalicidad))
}

/// Malla extruida → objeto PBR de escena (UV desde la caja XY).
pub fn objeto_desde_malla(
    id: &str,
    malla: &MallaExtruida,
    rugosidad: f32,
    metalicidad: f32,
) -> Objeto {
    let (min, max) = malla.caja();
    let (w, h) = ((max[0] - min[0]).max(1e-6), (max[1] - min[1]).max(1e-6));
    let mut medio = [0.0f32; 3];
    for c in &malla.colores {
        for k in 0..3 {
            medio[k] += c[k];
        }
    }
    if !malla.colores.is_empty() {
        for v in &mut medio {
            *v /= malla.colores.len() as f32;
        }
    }
    // Color de foto sRGB → lineal (EOTF exacta) para el material.
    let lineal = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    Objeto {
        id: id.to_string(),
        nombre: String::new(),
        padre: None,
        geometria: Some(Geometria::Malla {
            posiciones: malla
                .vertices
                .iter()
                .map(|v| [v[0] as f64, v[1] as f64, v[2] as f64])
                .collect(),
            normales: malla
                .normales()
                .iter()
                .map(|n| [n[0] as f64, n[1] as f64, n[2] as f64])
                .collect(),
            uv: malla
                .vertices
                .iter()
                .map(|v| [((v[0] - min[0]) / w) as f64, ((v[1] - min[1]) / h) as f64])
                .collect(),
            indices: malla.indices.clone(),
        }),
        material: Material {
            base: medio.map(lineal),
            metalness: metalicidad.clamp(0.0, 1.0),
            roughness: rugosidad.clamp(0.03, 1.0),
            ..Default::default()
        },
        transform: Transform::default(),
        claves: Vec::new(),
        visible: true,
        proyecta_sombra: true,
        recibe_sombra: true,
    }
}

/// Morphing entre dos mallas de foto de igual topología (misma
/// rejilla): interpolación de vértices y colores en τ, extremos
/// exactos. Topologías distintas se abstienen nombrándolo: la
/// correspondencia entre rejillas distintas es el morphing de
/// planos journalado, no una interpolación inventada.
pub fn morph_mallas(a: &MallaExtruida, b: &MallaExtruida, tau: f32) -> Result<MallaExtruida> {
    if !(0.0..=1.0).contains(&tau) {
        return fallo(format!("morphing de mallas: τ fuera de 0..1: {tau}"));
    }
    if a.vertices.len() != b.vertices.len() || a.indices != b.indices {
        return fallo(format!(
            "morphing de mallas: topologías distintas ({} vs {} vértices); usa el morphing de planos con correspondencia",
            a.vertices.len(),
            b.vertices.len()
        ));
    }
    if tau == 0.0 {
        return Ok(a.clone());
    }
    if tau == 1.0 {
        return Ok(b.clone());
    }
    Ok(MallaExtruida {
        vertices: a
            .vertices
            .iter()
            .zip(&b.vertices)
            .map(|(x, y)| std::array::from_fn(|k| x[k] + (y[k] - x[k]) * tau))
            .collect(),
        colores: a
            .colores
            .iter()
            .zip(&b.colores)
            .map(|(x, y)| std::array::from_fn(|k| x[k] + (y[k] - x[k]) * tau))
            .collect(),
        indices: a.indices.clone(),
    })
}

/// Geometría procedural de la biblioteca (estrella, corazón,
/// engranaje…) → objeto PBR de escena, por la misma generación
/// determinista de `forma_rapida`.
pub fn objeto_procedural(
    id: &str,
    spec: &douno_linear_render::formas::FormaSpec,
    material: Material,
) -> Result<Objeto> {
    let (geometria, _inventario) = spec.generar().map_err(|e| err(e.to_string()))?;
    Ok(Objeto {
        id: id.to_string(),
        nombre: String::new(),
        padre: None,
        geometria: Some(geometria),
        material,
        transform: Transform::default(),
        claves: Vec::new(),
        visible: true,
        proyecta_sombra: true,
        recibe_sombra: true,
    })
}

/// Escena mínima para medir un objeto PBR (luz puntual + ambiente):
/// la misma preparación/render del motor 3D propio.
pub fn escena_de_objeto(objeto: Objeto, fin: u64) -> Escena {
    Escena {
        start: 0,
        end: fin.max(1),
        luces: vec![
            Luz {
                id: "ambiente".into(),
                tipo: LuzTipo::Ambiente {
                    color: [1., 1., 1.],
                    intensidad: 0.35,
                },
                claves_intensidad: Vec::new(),
                claves: Vec::new(),
            },
            Luz {
                id: "puntual".into(),
                tipo: LuzTipo::Puntual {
                    pos: [1.5, 1.5, 3.0],
                    color: [1., 1., 1.],
                    intensidad: 1.2,
                    alcance: 0.0,
                },
                claves_intensidad: Vec::new(),
                claves: Vec::new(),
            },
        ],
        objetos: vec![objeto],
        ..Default::default()
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use douno_nucleos::grafo_creativo::{
        ClaseFonema, ClaveSenal, InterpolacionSenal, grafo_canonico,
    };

    fn pista(nodo: &str, claves: Vec<(i64, f64)>) -> PistaSenal {
        PistaSenal {
            nodo: nodo.into(),
            tasa_num: 30_000,
            tasa_den: 1001,
            interpolacion: InterpolacionSenal::Lineal,
            claves: claves
                .into_iter()
                .map(|(ticks, valor)| ClaveSenal { ticks, valor })
                .collect(),
        }
    }

    fn pieza_canonica() -> PiezaGrafo {
        let (apertura, redondez) = ClaseFonema::VocalAbierta.senales();
        PiezaGrafo {
            inicio: 0,
            fin: 60,
            tasa_num: 30_000,
            tasa_den: 1001,
            grafo: grafo_canonico().persistir(),
            pistas: vec![
                pista("frecuencia_hz", vec![(0, 110.0), (59, 880.0)]),
                pista("fonema_apertura", vec![(0, apertura), (59, 0.0)]),
                pista("fonema_redondez", vec![(0, redondez), (59, 0.1)]),
                pista("tracking_x", vec![(0, -0.8), (59, 0.8)]),
                pista("tracking_confianza", vec![(0, 0.2), (59, 1.0)]),
                pista("impacto_energia_j", vec![(0, 0.0), (59, 150.0)]),
                pista("impacto_velocidad_ms", vec![(0, 0.0), (59, 25.0)]),
                pista("color_saturacion", vec![(0, 0.1), (59, 0.95)]),
                pista("color_luminancia", vec![(0, 0.9), (59, 0.1)]),
                pista("color_calidez", vec![(0, -0.8), (59, 0.9)]),
                pista("montaje_cortes_min", vec![(0, 6.0), (59, 48.0)]),
                pista("montaje_energia", vec![(0, 0.2), (59, 0.95)]),
            ],
            enlaces: vec![
                EnlaceReal {
                    nodo: "particulas_emision".into(),
                    destino: DestinoReal::ParticulasEmision,
                },
                EnlaceReal {
                    nodo: "tipografia_escala".into(),
                    destino: DestinoReal::TipografiaEscala,
                },
                EnlaceReal {
                    nodo: "mascara_opacidad".into(),
                    destino: DestinoReal::MascaraOpacidad,
                },
                EnlaceReal {
                    nodo: "mascara_x".into(),
                    destino: DestinoReal::MascaraX,
                },
                EnlaceReal {
                    nodo: "luz_intensidad".into(),
                    destino: DestinoReal::LuzIntensidad,
                },
                EnlaceReal {
                    nodo: "luz_x".into(),
                    destino: DestinoReal::LuzX,
                },
                EnlaceReal {
                    nodo: "foley_nivel_db".into(),
                    destino: DestinoReal::FoleyNivelDb,
                },
                EnlaceReal {
                    nodo: "foley_brillo_hz".into(),
                    destino: DestinoReal::FoleyBrilloHz,
                },
                EnlaceReal {
                    nodo: "foley_aspereza".into(),
                    destino: DestinoReal::FoleyAspereza,
                },
                EnlaceReal {
                    nodo: "textura_densidad".into(),
                    destino: DestinoReal::AtmosferaDensidad,
                },
                EnlaceReal {
                    nodo: "textura_brillo".into(),
                    destino: DestinoReal::AtmosferaBrillo,
                },
                EnlaceReal {
                    nodo: "textura_aspereza".into(),
                    destino: DestinoReal::AtmosferaAspereza,
                },
                EnlaceReal {
                    nodo: "espacializacion_pan".into(),
                    destino: DestinoReal::PanEspacial,
                },
                EnlaceReal {
                    nodo: "espacializacion_distancia_m".into(),
                    destino: DestinoReal::DistanciaEspacialM,
                },
                EnlaceReal {
                    nodo: "labial_apertura".into(),
                    destino: DestinoReal::LabialApertura,
                },
                EnlaceReal {
                    nodo: "labial_redondez".into(),
                    destino: DestinoReal::LabialRedondez,
                },
                EnlaceReal {
                    nodo: "labial_cierre".into(),
                    destino: DestinoReal::LabialCierre,
                },
                EnlaceReal {
                    nodo: "musica_tempo_bpm".into(),
                    destino: DestinoReal::TempoMusicalBpm,
                },
                EnlaceReal {
                    nodo: "musica_intensidad".into(),
                    destino: DestinoReal::IntensidadMusical,
                },
            ],
            capa: Some(CapaDestino {
                shape: motion::Shape::RoundedRect { radius: 0.2 },
                paint: motion::Paint::Solid {
                    rgb: [0.9, 0.3, 0.2],
                },
                x: 0.0,
                y: 0.3,
                width: 0.5,
                height: 0.12,
                opacity: 1.0,
            }),
        }
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|s| s * s).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    /// Centroide espectral aproximado por energía de la diferencia
    /// (proxy de brillo medible sin FFT en el test).
    fn brillo(x: &[f32]) -> f32 {
        let dif: f32 = x.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
        (dif / x.len().max(1) as f32).sqrt() / rms(x).max(1e-9)
    }

    #[test]
    fn pieza_canonica_valida_y_motivos_nombran_destinos() {
        let p = pieza_canonica();
        validar_pieza(&p).unwrap();
        let motivos = motivos_de(&p);
        assert!(motivos[0].contains("huella"));
        assert!(
            motivos
                .iter()
                .any(|m| m.contains("compone en revisión y entrega"))
        );
        assert!(motivos.iter().any(|m| m.contains("se aplica al generar")));
        // Ida y vuelta JSON del payload exacto.
        let json = serde_json::to_string(&p).unwrap();
        let leida: PiezaGrafo = serde_json::from_str(&json).unwrap();
        assert_eq!(leida, p);
    }

    #[test]
    fn enlaces_tipados_rechazan_unidad_y_rango() {
        let mut p = pieza_canonica();
        // frecuencia_hz (Hz) no puede dirigir la opacidad (0..1).
        p.enlaces.push(EnlaceReal {
            nodo: "frecuencia_hz".into(),
            destino: DestinoReal::MascaraY,
        });
        assert!(validar_pieza(&p).is_err());
        let mut p = pieza_canonica();
        p.enlaces[0].nodo = "no_existe".into();
        assert!(validar_pieza(&p).is_err());
        let mut p = pieza_canonica();
        p.capa = None;
        assert!(validar_pieza(&p).is_err(), "visual sin capa se rechaza");
        let mut p = pieza_canonica();
        p.enlaces.retain(|e| !e.destino.es_visual());
        assert!(validar_pieza(&p).is_err(), "capa sin visual se rechaza");
    }

    #[test]
    fn sonido_dirige_particulas_y_tipografia_medidos() {
        let p = pieza_canonica();
        let grave = p.parametros_en_frame(0).unwrap();
        let agudo = p.parametros_en_frame(59).unwrap();
        assert!(agudo.particulas_emision.unwrap() > grave.particulas_emision.unwrap() + 100.0);
        assert!(agudo.tipografia_escala.unwrap() > grave.tipografia_escala.unwrap());
        let mut sistema = Particulas::nuevo(4096, 7);
        let nacidas_grave = grave.emitir_particulas(&mut sistema, 0.5).unwrap();
        let mut sistema2 = Particulas::nuevo(4096, 7);
        let nacidas_agudo = agudo.emitir_particulas(&mut sistema2, 0.5).unwrap();
        assert!(
            nacidas_agudo > nacidas_grave + 50,
            "{nacidas_grave} vs {nacidas_agudo}"
        );
        assert_eq!(sistema2.vivas(), nacidas_agudo);
    }

    #[test]
    fn tracking_dirige_mascara_horneada_y_luz() {
        let p = pieza_canonica();
        let capas = capas_de_pieza(&p, "g1", 60).unwrap();
        assert_eq!(capas.len(), 1);
        let capa = &capas[0];
        // La máscara sigue al tracking: x de -0.8 a 0.8, opacidad crece.
        assert!((capa.x.at(0.0) + 0.4).abs() < 0.01);
        assert!((capa.x.at(59.0) - 0.4).abs() < 0.01);
        assert!(capa.opacity.at(59.0) > capa.opacity.at(0.0) + 0.5);
        // Compone de verdad: el píxel bajo la máscara al final difiere
        // del fondo; al principio (x=-0.8) ese píxel es fondo.
        let escena = motion::Scene {
            layers: capas.clone(),
            ..Default::default()
        };
        escena.validate().unwrap();
        let prep59 = escena.prepare(59);
        let con = prep59.pixel(90, 80, 100, 100, [0., 0., 0., 1.]);
        let prep0 = escena.prepare(0);
        let sin = prep0.pixel(90, 80, 100, 100, [0., 0., 0., 1.]);
        assert!(con[0] > sin[0] + 0.1, "{con:?} vs {sin:?}");
        // Luz puntual movida por el tracking.
        let mut luz = Luz {
            id: "l".into(),
            tipo: LuzTipo::Puntual {
                pos: [0., 0., 2.],
                color: [1., 1., 1.],
                intensidad: 1.0,
                alcance: 0.0,
            },
            claves_intensidad: Vec::new(),
            claves: Vec::new(),
        };
        p.parametros_en_frame(59)
            .unwrap()
            .aplicar_a_luz(&mut luz)
            .unwrap();
        let LuzTipo::Puntual {
            pos, intensidad, ..
        } = luz.tipo
        else {
            panic!("puntual")
        };
        assert!((pos[0] - 1.6).abs() < 0.05, "pos {pos:?}");
        assert!(intensidad > 0.5);
        // Luz ambiente con enlace X: abstención nombrada.
        let mut ambiente = Luz {
            id: "a".into(),
            tipo: LuzTipo::Ambiente {
                color: [1., 1., 1.],
                intensidad: 0.3,
            },
            claves_intensidad: Vec::new(),
            claves: Vec::new(),
        };
        assert!(
            p.parametros_en_frame(59)
                .unwrap()
                .aplicar_a_luz(&mut ambiente)
                .is_err()
        );
    }

    #[test]
    fn fonemas_dirigen_pose_facial_medida() {
        let p = pieza_canonica();
        let vocal = p.parametros_en_frame(0).unwrap().pose_facial();
        let bilabial = p.parametros_en_frame(59).unwrap().pose_facial();
        assert!(vocal.area_boca() > 0.1, "área vocal {}", vocal.area_boca());
        assert!(
            bilabial.area_boca() < vocal.area_boca() * 0.2,
            "área bilabial {}",
            bilabial.area_boca()
        );
        assert!(bilabial.cierre > 0.9);
    }

    #[test]
    fn fisica_dirige_foley_y_color_la_atmosfera() {
        let p = pieza_canonica();
        let suave = p.parametros_en_frame(0).unwrap();
        let fuerte = p.parametros_en_frame(59).unwrap();
        let foley_suave = suave.foley_impacto(0.5, 3);
        let foley_fuerte = fuerte.foley_impacto(0.5, 3);
        assert!(
            rms(&foley_fuerte) > rms(&foley_suave) * 4.0,
            "rms {} vs {}",
            rms(&foley_suave),
            rms(&foley_fuerte)
        );
        assert!(
            brillo(&foley_fuerte) > brillo(&foley_suave),
            "brillo {} vs {}",
            brillo(&foley_suave),
            brillo(&foley_fuerte)
        );
        let atmosfera_suave = suave.atmosfera(1.0, 5);
        let atmosfera_fuerte = fuerte.atmosfera(1.0, 5);
        assert!(
            rms(&atmosfera_fuerte) > rms(&atmosfera_suave) * 1.5,
            "atmósfera rms {} vs {}",
            rms(&atmosfera_suave),
            rms(&atmosfera_fuerte)
        );
        // Determinista bit a bit.
        assert_eq!(fuerte.foley_impacto(0.5, 3), foley_fuerte);
    }

    #[test]
    fn espacializacion_y_musica_reales() {
        let p = pieza_canonica();
        let izquierda = p.parametros_en_frame(0).unwrap();
        let derecha = p.parametros_en_frame(59).unwrap();
        let mono = vec![0.5f32; 480];
        let (l0, r0) = izquierda.espacializar(&mono);
        let (l1, r1) = derecha.espacializar(&mono);
        assert!(rms(&l0) > rms(&r0) * 2.0, "pan izquierda");
        assert!(rms(&r1) > rms(&l1) * 2.0, "pan derecha");
        let mut parametros = douno_gen_audio::musical::ParametrosMusica::default();
        let mut escena = douno_gen_audio::musical::Escena {
            duracion_s: 4.0,
            intensidad: 0.0,
        };
        derecha.aplicar_a_musica(&mut parametros, &mut escena);
        assert!(parametros.bpm > 120.0, "bpm {}", parametros.bpm);
        assert!(escena.intensidad > 0.7);
        let composicion = douno_gen_audio::musical::componer(&[escena], &parametros);
        assert!(composicion.duracion_muestras > 0);
    }

    #[test]
    fn web_svg_a_capas_motion_que_componen() {
        let svg = r##"<svg width="200" height="100" viewBox="0 0 200 100">
          <rect x="20" y="25" width="60" height="50" fill="#ff0000"/>
          <circle cx="150" cy="50" r="20" fill="#00ff00"/>
          <path d="M10 90 Q 100 10 190 90" stroke="#0000ff" fill="none" stroke-width="3"/>
          <text x="10" y="20">Hola</text>
        </svg>"##;
        let (capas, abstenciones) = web_a_capas(svg, 0, 30_000, 1001, 0, 60).unwrap();
        assert_eq!(capas.len(), 3, "rect+círculo+ruta: {abstenciones:?}");
        assert!(abstenciones.iter().any(|a| a.contains("TEXTO_SIN_GLIFO")));
        let escena = motion::Scene {
            layers: capas,
            ..Default::default()
        };
        escena.validate().unwrap();
        let prep = escena.prepare(0);
        // Centro del rect rojo (50,50) en lienzo 200x100 → píxel (25,50) de 100x100.
        let rojo = prep.pixel(50, 50, 200, 100, [0., 0., 0., 1.]);
        assert!(rojo[0] > 0.5 && rojo[1] < 0.2, "rojo {rojo:?}");
        // Centro del círculo verde (150,50) → píxel (75,50).
        let verde = prep.pixel(150, 50, 200, 100, [0., 0., 0., 1.]);
        assert!(verde[1] > 0.5 && verde[0] < 0.2, "verde {verde:?}");
        // Script: abstención dura del motor web, nombrada.
        assert!(web_a_capas("<svg><script>alert(1)</script></svg>", 0, 30, 1, 0, 10).is_err());
    }

    fn foto_sujeto() -> Foto {
        // Disco claro sobre fondo oscuro: silueta honesta.
        Foto::desde_fn(64, 64, |x, y| {
            let dx = x as i32 - 32;
            let dy = y as i32 - 32;
            if dx * dx + dy * dy < 20 * 20 {
                [220, 180, 90]
            } else {
                [18, 18, 24]
            }
        })
    }

    #[test]
    fn foto_a_objeto_pbr_renderiza_y_morph_mallas() {
        let foto = foto_sujeto();
        let objeto =
            objeto_desde_foto("foto", &foto, &ParametrosFoto3d::default(), 0.35, 0.0).unwrap();
        let Some(Geometria::Malla {
            posiciones,
            indices,
            ..
        }) = &objeto.geometria
        else {
            panic!("malla")
        };
        assert!(posiciones.len() > 100 && indices.len() > 100);
        assert!((objeto.material.roughness - 0.35).abs() < 1e-6);
        let escena = escena_de_objeto(objeto, 30);
        escena.validar().unwrap();
        let (pixeles, _, _) = escena.render(0, 64, 64, &|| false).unwrap();
        let centro = pixeles[32 * 64 + 32];
        let esquina = pixeles[2 * 64 + 2];
        assert!(centro.a > 0.5, "centro opaco {centro:?}");
        assert!(
            centro.rgb[0] > esquina.rgb[0] + 0.05,
            "sujeto {centro:?} vs fondo {esquina:?}"
        );
        // Morphing entre dos fotos de igual rejilla.
        let foto2 = Foto::desde_fn(64, 64, |x, y| {
            let dx = x as i32 - 32;
            let dy = y as i32 - 32;
            if dx * dx + dy * dy < 20 * 20 {
                [90, 160, 230]
            } else {
                [18, 18, 24]
            }
        });
        let a = douno_nucleos::foto3d::foto_a_malla(&foto, &ParametrosFoto3d::default()).unwrap();
        let b = douno_nucleos::foto3d::foto_a_malla(
            &foto2,
            &ParametrosFoto3d {
                profundidad_max: 0.7,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(morph_mallas(&a, &b, 0.0).unwrap(), a);
        assert_eq!(morph_mallas(&a, &b, 1.0).unwrap(), b);
        let medio = morph_mallas(&a, &b, 0.5).unwrap();
        assert_ne!(medio.digest_hex(), a.digest_hex());
        assert_ne!(medio.digest_hex(), b.digest_hex());
        assert!(morph_mallas(&a, &b, 1.5).is_err());
    }

    #[test]
    fn geometria_procedural_a_objeto_pbr() {
        let spec = douno_linear_render::formas::FormaSpec::Biblioteca {
            nombre: "estrella".into(),
            parametros: Default::default(),
        };
        let mut objeto = objeto_procedural(
            "estrella",
            &spec,
            Material {
                roughness: 0.25,
                metalness: 0.8,
                ..Default::default()
            },
        )
        .unwrap();
        objeto.transform.scale = [3.0, 3.0, 3.0];
        let escena = escena_de_objeto(objeto, 30);
        escena.validar().unwrap();
        let (pixeles, _, _) = escena.render(0, 64, 64, &|| false).unwrap();
        let opacos = pixeles.iter().filter(|p| p.a > 0.5).count();
        assert!(opacos > 100, "píxeles opacos {opacos}");
    }
}
