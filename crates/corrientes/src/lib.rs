//! Sistema de corrientes componibles de EdiT.
//!
//! Dirección de Mau (2026-12-28): «todas las corrientes, no solo la
//! geodésica, todo complementado funcionando en conjunto, mejora sobre
//! mejora, pasar el límite». Este crate convierte esa dirección en un
//! contrato de ingeniería:
//!
//! * Cada corriente es una **capa** con invariantes declarados, una métrica
//!   propia, puertos de entrada/salida tipados y operaciones reversibles.
//! * Las capas **componen**: la salida tipada de una alimenta la entrada de
//!   otra (Respira acota a Geodésica, Entrega fija el objetivo de Sonido y
//!   Subtítulos, Tiempo Propio deforma el mapa que Geodésica eligió...).
//! * Todo es determinista, offline, sin IA esencial y explicable: cada
//!   propuesta lleva su coste desglosado y su inversa exacta.
//! * El flujo de un clic ([`flujo::proponer_todo`]) encadena las capas sobre
//!   una referencia y un material, y mide su DPM (decisiones humanas por
//!   minuto terminado, doctrina §3.4) con las excepciones ordenadas por
//!   impacto para que la persona solo revise lo incierto.
//!
//! Honestidad formal (doctrina §5.1): «geodésica» es el camino de menor
//! coste editorial calculado por programación dinámica exacta sobre un
//! grafo de candidatos; «tiempo propio» es contabilidad exacta del tiempo
//! de fuente recorrido. No hay física relativista ni modelos aprendidos.

pub mod entrega;
pub mod flujo;
pub mod geodesica;
pub mod iris;
pub mod presets;
pub mod respira;
pub mod sonido;
pub mod subtitulos;
pub mod tiempo_propio;

use serde::{Deserialize, Serialize};

/// Identidad de cada corriente del sistema. El orden del registro es el
/// orden canónico de composición del flujo de un clic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CorrienteId {
    /// Montaje que Respira: ritmo, pausas y energía de la referencia.
    Respira,
    /// Corriente Geodésica: camino de cortes de menor coste editorial (DP).
    Geodesica,
    /// Tiempo Propio: mapa temporal monótono τ(t) exacto y reversible.
    TiempoPropio,
    /// Invariante Iris: paleta/color de referencia transferidos como grade.
    Iris,
    /// Sonido: limpieza declarada y loudness hacia el objetivo de entrega.
    Sonido,
    /// Subtítulos: frases a cues legibles (CPS, duración, ancho).
    Subtitulos,
    /// Entrega por destino: perfil que fija geometría, loudness y texto.
    Entrega,
}

/// Puerto tipado de composición. Una capa solo puede alimentarse de puertos
/// que otra capa (o el material de entrada) produce; el registro lo declara
/// y [`validar_composicion`] lo verifica antes de ejecutar nada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Puerto {
    /// Referencia analizada: ritmo, paleta y loudness objetivo de estilo.
    Referencia,
    /// Material propio analizado: candidatos, frases, medición, paleta.
    Material,
    /// Ritmo objetivo derivado de la referencia (Respira → Geodésica).
    RitmoObjetivo,
    /// Plan de cortes con coste desglosado (Geodésica → TiempoPropio).
    PlanCortes,
    /// Mapa temporal τ(t) (TiempoPropio → Entrega/precisión).
    MapaTemporal,
    /// Grade propuesto desde la paleta (Iris → Entrega).
    GradePropuesto,
    /// Ganancia de loudness y limpieza (Sonido → Entrega).
    AjusteSonido,
    /// Cues de subtítulo legibles (Subtitulos → Entrega).
    Cues,
    /// Perfil de destino (Entrega fija objetivos de Sonido/Subtitulos).
    PerfilDestino,
    /// Propuesta completa de un clic, lista para aprobar por lote.
    PropuestaCompleta,
}

/// Dirección en la que la métrica de una corriente mejora.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direccion {
    MenorEsMejor,
    MayorEsMejor,
    /// La métrica debe acercarse a un objetivo declarado (p. ej. LUFS).
    CercaDelObjetivo,
}

/// Métrica propia de una corriente: qué se mide, en qué unidad y hacia dónde.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Metrica {
    pub nombre: &'static str,
    pub unidad: &'static str,
    pub direccion: Direccion,
}

/// Descriptor declarativo de una corriente: su contrato público.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Descriptor {
    pub id: CorrienteId,
    pub nombre: &'static str,
    /// Qué promete no romper nunca, en lenguaje verificable por pruebas.
    pub invariantes: &'static [&'static str],
    pub metrica: Metrica,
    pub entradas: &'static [Puerto],
    pub salidas: &'static [Puerto],
    /// Complejidad declarada (doctrina §4.3): sin esto, no entra.
    pub complejidad: &'static str,
    /// Punto de conexión tipado para paquetes paralelos que aterricen
    /// después; mientras tanto se usa la primitiva existente equivalente.
    pub conexion: &'static str,
}

const REGISTRO: &[Descriptor] = &[
    Descriptor {
        id: CorrienteId::Respira,
        nombre: "Montaje que Respira",
        invariantes: &[
            "ninguna pausa protegida de la referencia se acorta por debajo de su mínimo declarado",
            "el ritmo objetivo se deriva solo de la referencia: mismo análisis, mismo ritmo",
            "la frase manda sobre el beat: las pausas de diálogo quedan marcadas como protegidas",
        ],
        metrica: Metrica {
            nombre: "desviación de ritmo frente a la referencia",
            unidad: "log-ratio de duración de plano",
            direccion: Direccion::MenorEsMejor,
        },
        entradas: &[Puerto::Referencia],
        salidas: &[Puerto::RitmoObjetivo],
        complejidad: "O(n log n) sobre planos de referencia (cuantiles); memoria O(n)",
        conexion: "respira::RitmoObjetivo lo consumirá el paquete de edición/ritmo; hoy lo consume geodesica::planificar",
    },
    Descriptor {
        id: CorrienteId::Geodesica,
        nombre: "Corriente Geodésica",
        invariantes: &[
            "ningún corte atraviesa diálogo protegido: coste infinito, la geodésica rodea",
            "el plan es el óptimo exacto del coste declarado (DP), no una heurística",
            "todo peso es visible y todo corte lleva su coste desglosado",
            "desempate determinista: a igual coste, el camino lexicográficamente menor",
        ],
        metrica: Metrica {
            nombre: "coste editorial total del camino",
            unidad: "unidades de coste declaradas",
            direccion: Direccion::MenorEsMejor,
        },
        entradas: &[Puerto::Material, Puerto::RitmoObjetivo],
        salidas: &[Puerto::PlanCortes],
        complejidad: "O(n·k) DP con ventana k por duración máxima de plano; memoria O(n)",
        conexion: "geodesica::Candidato lo producirá el análisis de material; hoy se construye desde MusicMap/ClipMap de douno-core",
    },
    Descriptor {
        id: CorrienteId::TiempoPropio,
        nombre: "Tiempo Propio",
        invariantes: &[
            "τ(t) es monótona creciente: nunca invierte causalidad",
            "τ y su inversa componen a la identidad exacta en los nodos declarados",
            "la velocidad local ds/dt queda dentro de los límites declarados",
            "el tiempo propio total es la fuente realmente recorrida, sin flotantes acumulados",
        ],
        metrica: Metrica {
            nombre: "error de ida y vuelta τ⁻¹(τ(t)) − t",
            unidad: "muestras a 48 kHz",
            direccion: Direccion::MenorEsMejor,
        },
        entradas: &[Puerto::PlanCortes, Puerto::Material],
        salidas: &[Puerto::MapaTemporal],
        complejidad: "O(log m) por consulta (m tramos); composición O(m1+m2)",
        conexion: "tiempo_propio::MapaTau es el punto que el paquete τ/retime debe adoptar o convertir; formato: tramos (t,s) en muestras enteras",
    },
    Descriptor {
        id: CorrienteId::Iris,
        nombre: "Invariante Iris",
        invariantes: &[
            "si la paleta del material ya es la de la referencia, el grade es la identidad",
            "las ganancias por canal quedan acotadas y declaradas; nunca se inventa color fuera de rango",
            "lo que se transfiere es el estilo (paleta), nunca el contenido de la referencia",
        ],
        metrica: Metrica {
            nombre: "distancia de paleta tras aplicar el grade",
            unidad: "distancia euclídea en RGB lineal",
            direccion: Direccion::MenorEsMejor,
        },
        entradas: &[Puerto::Referencia, Puerto::Material],
        salidas: &[Puerto::GradePropuesto],
        complejidad: "O(1) por paleta; LUT 17³ O(4913) una vez por propuesta",
        conexion: "usa douno_color::reference_gain y Grade existentes; el paquete de color puede sustituir iris::proponer_grade conservando GradePropuesto",
    },
    Descriptor {
        id: CorrienteId::Sonido,
        nombre: "Sonido",
        invariantes: &[
            "la ganancia nunca empuja el pico declarado sobre el techo de entrega",
            "si la medición no existe, no se propone ganancia: se declara la excepción",
            "la limpieza propuesta es paramétrica y reversible (DC y ganancia), sin modelos",
        ],
        metrica: Metrica {
            nombre: "error de loudness frente al objetivo de destino",
            unidad: "LU",
            direccion: Direccion::CercaDelObjetivo,
        },
        entradas: &[Puerto::Material, Puerto::PerfilDestino],
        salidas: &[Puerto::AjusteSonido],
        complejidad: "O(1) sobre la medición; la medición BS.1770 vive en studio-runtime",
        conexion: "sonido::MedicionAudio es el puerto que el paquete de audio rellena desde audio_loudness::measure; hoy se construye a mano en el flujo sintético",
    },
    Descriptor {
        id: CorrienteId::Subtitulos,
        nombre: "Subtítulos",
        invariantes: &[
            "ningún cue supera el CPS ni el ancho declarados sin quedar marcado como excepción",
            "ningún cue dura menos del mínimo legible ni más del máximo declarado",
            "el texto nunca se reescribe: solo se parte por palabras y se temporiza",
        ],
        metrica: Metrica {
            nombre: "CPS máximo de los cues propuestos",
            unidad: "caracteres por segundo",
            direccion: Direccion::MenorEsMejor,
        },
        entradas: &[Puerto::Material, Puerto::PerfilDestino],
        salidas: &[Puerto::Cues],
        complejidad: "O(p) sobre palabras; memoria O(cues)",
        conexion: "subtitulos::CuePropuesto se convierte a studio_tools::Cue para captions::sidecar; el paquete de subtítulos puede sustituir el temporizado conservando el tipo",
    },
    Descriptor {
        id: CorrienteId::Entrega,
        nombre: "Entrega por destino",
        invariantes: &[
            "las dimensiones de entrega son pares y el fps es racional exacto",
            "cada destino declara su loudness y su ancho de subtítulo: Sonido y Subtítulos no adivinan",
            "cambiar de destino no re-analiza el material: solo re-deriva el perfil",
        ],
        metrica: Metrica {
            nombre: "conformidad del perfil (reglas cumplidas / reglas totales)",
            unidad: "fracción",
            direccion: Direccion::MayorEsMejor,
        },
        entradas: &[
            Puerto::PlanCortes,
            Puerto::MapaTemporal,
            Puerto::GradePropuesto,
            Puerto::AjusteSonido,
            Puerto::Cues,
        ],
        salidas: &[Puerto::PerfilDestino, Puerto::PropuestaCompleta],
        complejidad: "O(1) por destino",
        conexion: "entrega::PerfilDestino mapea a douno_core::OutputProfile; el export existente consume ese perfil",
    },
];

/// Registro completo de corrientes, en orden canónico de composición.
pub fn registro() -> &'static [Descriptor] {
    REGISTRO
}

/// Descriptor de una corriente por id.
pub fn descriptor(id: CorrienteId) -> &'static Descriptor {
    REGISTRO
        .iter()
        .find(|d| d.id == id)
        .expect("toda corriente está registrada")
}

/// Error de composición: la cadena pedida no respeta los puertos tipados.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorComposicion {
    Duplicada(CorrienteId),
    /// A la corriente le falta un puerto que nadie anterior produce.
    PuertoSinProductor {
        corriente: CorrienteId,
        puerto: Puerto,
    },
}

impl std::fmt::Display for ErrorComposicion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Duplicada(id) => write!(f, "corriente duplicada en la composición: {id:?}"),
            Self::PuertoSinProductor { corriente, puerto } => {
                write!(
                    f,
                    "{corriente:?} necesita {puerto:?} y nadie lo produce antes"
                )
            }
        }
    }
}
impl std::error::Error for ErrorComposicion {}

/// Verifica que una cadena de corrientes compone: sin duplicadas y con cada
/// entrada producida por el material/referencia o por una capa anterior.
/// `PerfilDestino` puede venir del destino elegido por la persona (es una
/// decisión de intención, no un cálculo), así que se siembra como disponible
/// junto a `Referencia` y `Material`.
pub fn validar_composicion(cadena: &[CorrienteId]) -> Result<(), ErrorComposicion> {
    let mut disponibles = vec![Puerto::Referencia, Puerto::Material, Puerto::PerfilDestino];
    for (i, id) in cadena.iter().enumerate() {
        if cadena[..i].contains(id) {
            return Err(ErrorComposicion::Duplicada(*id));
        }
        let d = descriptor(*id);
        for entrada in d.entradas {
            if !disponibles.contains(entrada) {
                return Err(ErrorComposicion::PuertoSinProductor {
                    corriente: *id,
                    puerto: *entrada,
                });
            }
        }
        for salida in d.salidas {
            if !disponibles.contains(salida) {
                disponibles.push(*salida);
            }
        }
    }
    Ok(())
}

/// Excepción ordenada por impacto: lo único que la persona debe revisar.
/// El impacto es el coste declarado de equivocarse (diálogo cortado >
/// loudness fuera de objetivo > cue rápido), doctrina §3.3.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Excepcion {
    pub corriente: CorrienteId,
    pub impacto: f64,
    pub descripcion: String,
}

/// Una capa aplicada: datos, explicación legible, métrica medida e inversa.
/// La inversa es un valor serializable: deshacer no depende de estado oculto.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Capa<T, I> {
    pub corriente: CorrienteId,
    pub datos: T,
    pub explicacion: String,
    /// Valor de la métrica propia de la corriente tras aplicar la capa.
    pub metrica: f64,
    pub inversa: I,
}

/// DPM del flujo (doctrina §3.4): decisiones humanas por minuto terminado.
/// En el flujo de un clic las decisiones son 1 (aprobar el lote) más una por
/// excepción que la persona decida corregir; el resto lo hace el sistema.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Dpm {
    pub decisiones: usize,
    pub minutos_terminados: f64,
    pub dpm: f64,
}

impl Dpm {
    pub fn medir(decisiones: usize, muestras_terminadas: u64) -> Self {
        let minutos = muestras_terminadas as f64 / (douno_core::SR as f64 * 60.0);
        Self {
            decisiones,
            minutos_terminados: minutos,
            dpm: if minutos > 0.0 {
                decisiones as f64 / minutos
            } else {
                f64::INFINITY
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registro_completo_y_contrato() {
        assert_eq!(registro().len(), 7);
        for d in registro() {
            assert!(!d.invariantes.is_empty(), "{:?} sin invariantes", d.id);
            assert!(!d.entradas.is_empty() && !d.salidas.is_empty());
            assert!(!d.complejidad.is_empty() && !d.conexion.is_empty());
        }
    }

    #[test]
    fn composicion_canonica_valida_y_rota_rechazada() {
        let canonica: Vec<_> = registro().iter().map(|d| d.id).collect();
        validar_composicion(&canonica).unwrap();
        // Geodésica sin Respira antes: falta RitmoObjetivo.
        assert_eq!(
            validar_composicion(&[CorrienteId::Geodesica]),
            Err(ErrorComposicion::PuertoSinProductor {
                corriente: CorrienteId::Geodesica,
                puerto: Puerto::RitmoObjetivo
            })
        );
        assert_eq!(
            validar_composicion(&[CorrienteId::Respira, CorrienteId::Respira]),
            Err(ErrorComposicion::Duplicada(CorrienteId::Respira))
        );
    }

    #[test]
    fn dpm_un_clic_no_crece_con_la_duracion() {
        // Misma decisión (aprobar lote) para 1 min y para 10 min: el DPM
        // cae con la escala en vez de crecer linealmente (doctrina §4.1).
        let uno = Dpm::medir(1, douno_core::SR * 60);
        let diez = Dpm::medir(1, douno_core::SR * 600);
        assert!((uno.dpm - 1.0).abs() < 1e-9);
        assert!((diez.dpm - 0.1).abs() < 1e-9);
    }
}
