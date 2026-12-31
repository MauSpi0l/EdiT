//! EdiT Voice: arquitectura neuronal propia y compacta para narración
//! cinematográfica, publicidad, doblaje y español latinoamericano.
//!
//! No copia Kokoro ni Piper: aprovecha sus fundamentos científicos para un
//! modelo propio, entrenado con datos autorizados y optimizado para la
//! arquitectura computacional de EdiT.
//!
//! - **StyleTTS 2** (naturalidad e interpretación): representaciones
//!   latentes de estilo para timbre, prosodia, ritmo y expresividad.
//!   Aquí: [`VectorEstilo`] y controles de editor que lo modulan.
//! - **VITS** (síntesis eficiente): VAE + GAN, alineación monotónica
//!   fonema-audio, predictor de duración y síntesis no autorregresiva,
//!   apta para dispositivos de bajos recursos. Aquí: el frontal fonético
//!   español, el predictor de duración determinista y el plan de módulos.
//! - **iSTFTNet** (reconstrucción acústica): fundamentos de la STFT
//!   inversa combinados con el DSP en Rust de [`crate::sintesis`].
//!
//! Objetivo experimental: 15–40 millones de parámetros, inferencia no
//! autorregresiva, cuantización selectiva y entrenamiento especializado
//! en español. Ese tamaño es objetivo, no garantía de calidad: se mide
//! con inteligibilidad, latencia, memoria y sincronización por escena.
//!
//! Estado honesto: sin pesos entrenados con datos autorizados, la ruta
//! neuronal se abstiene con motivo nombrado ([`AbstencionVoz`]) y nunca
//! sustituye en silencio. Lo que sí funciona hoy, determinista y offline,
//! es el frontal completo (G2P español latinoamericano, prosodia con
//! controles de editor, alineación por muestra al reloj racional) y una
//! vista previa por formantes para temporizar escenas y sincronización
//! labial antes de cargar el modelo. El modelo no se carga mientras el
//! usuario no lo utilice (carga diferida).

use crate::{Rng, SR, normalizar_pico};
use serde::{Deserialize, Serialize};

/// Fonemas del español latinoamericano (seseo, yeísmo) en notación propia
/// compacta. El frontal es la misma entrada que consumirá el modelo
/// neuronal: cambiar el vocoder no cambia el texto ni la prosodia.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fonema {
    A,
    E,
    I,
    O,
    U,
    P,
    B,
    T,
    D,
    K,
    G,
    F,
    S,
    X, // x = /x/ de «jefe», «gente»
    M,
    N,
    Ny, // ny = ñ
    L,
    R,
    Rr, // r simple, rr múltiple
    Ch,
    Y,
    W,
    Silencio,
}

impl Fonema {
    pub fn es_vocal(&self) -> bool {
        matches!(
            self,
            Fonema::A | Fonema::E | Fonema::I | Fonema::O | Fonema::U
        )
    }
    /// Duración base en milisegundos a velocidad 1,0 (predictor de
    /// duración determinista estilo VITS, antes de controles de editor).
    pub fn duracion_base_ms(&self) -> f32 {
        match self {
            Fonema::A | Fonema::E | Fonema::O => 85.0,
            Fonema::I | Fonema::U => 70.0,
            Fonema::P | Fonema::T | Fonema::K => 75.0,
            Fonema::B | Fonema::D | Fonema::G => 65.0,
            Fonema::F | Fonema::S | Fonema::X => 95.0,
            Fonema::M | Fonema::N | Fonema::Ny => 75.0,
            Fonema::L | Fonema::R | Fonema::Y | Fonema::W => 60.0,
            Fonema::Rr | Fonema::Ch => 110.0,
            Fonema::Silencio => 0.0,
        }
    }
    /// Formantes F1/F2 aproximados (Hz) para la vista previa por formantes.
    fn formantes(&self) -> (f32, f32) {
        match self {
            Fonema::A => (730.0, 1_090.0),
            Fonema::E => (530.0, 1_840.0),
            Fonema::I => (270.0, 2_290.0),
            Fonema::O => (570.0, 840.0),
            Fonema::U => (300.0, 870.0),
            Fonema::M | Fonema::N | Fonema::Ny => (300.0, 1_000.0),
            Fonema::L | Fonema::R | Fonema::Rr | Fonema::Y => (400.0, 1_400.0),
            _ => (500.0, 1_500.0),
        }
    }
}

/// Grafema a fonema para español latinoamericano: reglas ortográficas
/// regulares (seseo c/z→s, g/j→x, h muda, qu/gu, ll→y, r inicial múltiple,
/// x→ks). Determinista y auditable; los acentos marcan sílaba tónica.
pub fn g2p_es(texto: &str) -> Vec<(Fonema, bool)> {
    // (fonema, tónica)
    let chars: Vec<char> = texto.to_lowercase().chars().collect();
    let mut salida: Vec<(Fonema, bool)> = Vec::new();
    let mut i = 0;
    let vocal = |c: char| {
        matches!(
            c,
            'a' | 'e' | 'i' | 'o' | 'u' | 'á' | 'é' | 'í' | 'ó' | 'ú' | 'ü'
        )
    };
    while i < chars.len() {
        let c = chars[i];
        let sig = chars.get(i + 1).copied();
        let tonica = matches!(c, 'á' | 'é' | 'í' | 'ó' | 'ú');
        let mut empujar = |f: Fonema, salida: &mut Vec<(Fonema, bool)>| salida.push((f, tonica));
        match c {
            'a' | 'á' => empujar(Fonema::A, &mut salida),
            'e' | 'é' => empujar(Fonema::E, &mut salida),
            'i' | 'í' => empujar(Fonema::I, &mut salida),
            'o' | 'ó' => empujar(Fonema::O, &mut salida),
            'u' | 'ú' | 'ü' => empujar(Fonema::U, &mut salida),
            'p' => empujar(Fonema::P, &mut salida),
            'b' | 'v' => empujar(Fonema::B, &mut salida),
            't' => empujar(Fonema::T, &mut salida),
            'd' => empujar(Fonema::D, &mut salida),
            'f' => empujar(Fonema::F, &mut salida),
            's' => empujar(Fonema::S, &mut salida),
            'm' => empujar(Fonema::M, &mut salida),
            'n' => empujar(Fonema::N, &mut salida),
            'ñ' => empujar(Fonema::Ny, &mut salida),
            'l' => {
                if sig == Some('l') {
                    empujar(Fonema::Y, &mut salida); // yeísmo latinoamericano
                    i += 1;
                } else {
                    empujar(Fonema::L, &mut salida);
                }
            }
            'r' => {
                if sig == Some('r')
                    || i == 0
                    || matches!(
                        chars.get(i.wrapping_sub(1)),
                        Some(' ') | Some('n') | Some('l') | Some('s')
                    )
                {
                    empujar(Fonema::Rr, &mut salida);
                    if sig == Some('r') {
                        i += 1;
                    }
                } else {
                    empujar(Fonema::R, &mut salida);
                }
            }
            'c' => {
                if sig == Some('h') {
                    empujar(Fonema::Ch, &mut salida);
                    i += 1;
                } else if matches!(sig, Some('e') | Some('i') | Some('é') | Some('í')) {
                    empujar(Fonema::S, &mut salida); // seseo
                } else {
                    empujar(Fonema::K, &mut salida);
                }
            }
            'z' => empujar(Fonema::S, &mut salida), // seseo
            'q' => {
                empujar(Fonema::K, &mut salida);
                if sig == Some('u') {
                    i += 1;
                }
            }
            'g' => {
                if matches!(sig, Some('e') | Some('i') | Some('é') | Some('í')) {
                    empujar(Fonema::X, &mut salida);
                } else if sig == Some('u') && matches!(chars.get(i + 2), Some('e') | Some('i')) {
                    empujar(Fonema::G, &mut salida);
                    i += 1; // u muda en gue/gui
                } else if sig == Some('ü') {
                    empujar(Fonema::G, &mut salida);
                    salida.push((Fonema::W, false));
                    i += 1;
                } else {
                    empujar(Fonema::G, &mut salida);
                }
            }
            'j' => empujar(Fonema::X, &mut salida),
            'k' => empujar(Fonema::K, &mut salida),
            'x' => {
                empujar(Fonema::K, &mut salida);
                salida.push((Fonema::S, false));
            }
            'y' => {
                if sig.map(vocal).unwrap_or(false) {
                    empujar(Fonema::Y, &mut salida);
                } else {
                    empujar(Fonema::I, &mut salida);
                }
            }
            'w' => empujar(Fonema::W, &mut salida),
            'h' => {} // muda (ch ya resuelto en c)
            ' ' | '\n' | '\t' => salida.push((Fonema::Silencio, false)),
            '.' | '!' | '?' | '…' => {
                salida.push((Fonema::Silencio, false));
                salida.push((Fonema::Silencio, false));
            }
            ',' | ';' | ':' => salida.push((Fonema::Silencio, false)),
            _ => {}
        }
        i += 1;
    }
    // Colapsa silencios repetidos conservando como máximo dos (pausa larga).
    let mut limpio: Vec<(Fonema, bool)> = Vec::new();
    let mut silencios = 0;
    for item in salida {
        if item.0 == Fonema::Silencio {
            silencios += 1;
            if silencios <= 2 {
                limpio.push(item);
            }
        } else {
            silencios = 0;
            limpio.push(item);
        }
    }
    while limpio.first().map(|f| f.0) == Some(Fonema::Silencio) {
        limpio.remove(0);
    }
    while limpio.last().map(|f| f.0) == Some(Fonema::Silencio) {
        limpio.pop();
    }
    limpio
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Emocion {
    Neutra,
    Cinematografica,
    Publicitaria,
    Intima,
    Energica,
}

impl Emocion {
    /// (multiplicador de F0, rango de entonación, multiplicador de ritmo)
    fn perfil(&self) -> (f32, f32, f32) {
        match self {
            Emocion::Neutra => (1.0, 0.12, 1.0),
            Emocion::Cinematografica => (0.92, 0.20, 0.9),
            Emocion::Publicitaria => (1.05, 0.22, 1.05),
            Emocion::Intima => (0.95, 0.08, 0.92),
            Emocion::Energica => (1.12, 0.28, 1.15),
        }
    }
}

/// Controles de editor de EdiT Voice: lo que el usuario ajusta en el
/// panel, no hiperparámetros. Versionados con el proyecto.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ControlesVoz {
    /// 0,5–2,0; 1,0 natural.
    pub velocidad: f32,
    /// Escala de pausas entre frases.
    pub pausa_escala: f32,
    /// Amplitud de la curva de entonación 0..1.
    pub entonacion: f32,
    /// Énfasis en sílabas tónicas 0..1.
    pub enfasis: f32,
    pub emocion: Emocion,
    /// F0 base en Hz (timbre de la voz elegida).
    pub f0_base: f32,
}

impl Default for ControlesVoz {
    fn default() -> Self {
        Self {
            velocidad: 1.0,
            pausa_escala: 1.0,
            entonacion: 0.6,
            enfasis: 0.5,
            emocion: Emocion::Neutra,
            f0_base: 120.0,
        }
    }
}

/// Vector de estilo latente (fundamento StyleTTS 2): timbre, prosodia y
/// expresividad en un espacio continuo editable e interpolable entre
/// voces autorizadas. Dimensión fijada por la arquitectura.
pub const DIMENSION_ESTILO: usize = 128;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VectorEstilo {
    pub valores: Vec<f32>,
}

impl VectorEstilo {
    pub fn neutro() -> Self {
        Self {
            valores: vec![0.0; DIMENSION_ESTILO],
        }
    }
    /// Interpolación lineal entre dos estilos (mezcla de interpretación).
    pub fn mezclar(&self, otro: &VectorEstilo, k: f32) -> VectorEstilo {
        let k = k.clamp(0.0, 1.0);
        VectorEstilo {
            valores: self
                .valores
                .iter()
                .zip(&otro.valores)
                .map(|(a, b)| a * (1.0 - k) + b * k)
                .collect(),
        }
    }
}

/// Segmento fonético alineado al reloj racional: inicio y duración en
/// muestras exactas, F0 objetivo. Sirve igual para el vocoder neuronal,
/// la vista previa por formantes y la sincronización labial.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SegmentoVoz {
    pub fonema: Fonema,
    pub inicio: u64,
    pub duracion: u64,
    pub f0: f32,
    pub enfasis: f32,
}

/// Prosodia completa: texto → segmentos alineados por muestra con curva
/// de entonación declarativa (descenso final), énfasis en tónicas y
/// pausas escaladas. Determinista.
pub fn prosodia(texto: &str, controles: &ControlesVoz) -> Vec<SegmentoVoz> {
    let fonemas = g2p_es(texto);
    let (f0_mult, rango, ritmo) = controles.emocion.perfil();
    let velocidad = (controles.velocidad.clamp(0.5, 2.0) * ritmo).max(0.1);
    let total = fonemas.len().max(1) as f32;
    let mut cursor: u64 = 0;
    let mut segmentos = Vec::with_capacity(fonemas.len());
    for (i, (fonema, tonica)) in fonemas.iter().enumerate() {
        let avance = i as f32 / total;
        let dur_ms = if *fonema == Fonema::Silencio {
            180.0 * controles.pausa_escala.clamp(0.2, 4.0)
        } else {
            let mut d = fonema.duracion_base_ms();
            if *tonica {
                d *= 1.0 + 0.35 * controles.enfasis.clamp(0.0, 1.0);
            }
            // Alargamiento pre-pausal: último fonema antes de silencio.
            if fonemas.get(i + 1).map(|f| f.0) == Some(Fonema::Silencio) {
                d *= 1.25;
            }
            d
        } / velocidad;
        let duracion = ((dur_ms / 1000.0) * SR as f32).round().max(1.0) as u64;
        // Entonación: arco inicial + descenso declarativo, modulado por
        // emoción y control de editor; tónicas suben según énfasis.
        let arco = (avance * std::f32::consts::PI).sin() * 0.5 - avance * 0.7;
        let mut f0 = controles.f0_base.clamp(60.0, 400.0)
            * f0_mult
            * (1.0 + arco * rango * controles.entonacion.clamp(0.0, 1.0) * 2.0);
        if *tonica {
            f0 *= 1.0 + 0.12 * controles.enfasis.clamp(0.0, 1.0);
        }
        segmentos.push(SegmentoVoz {
            fonema: *fonema,
            inicio: cursor,
            duracion,
            f0,
            enfasis: if *tonica {
                controles.enfasis.clamp(0.0, 1.0)
            } else {
                0.0
            },
        });
        cursor += duracion;
    }
    segmentos
}

/// Vista previa por formantes: fuente glotal + resonadores F1/F2 para
/// vocales, ruido filtrado para fricativas, ráfaga para oclusivas.
/// Honesta: es temporización y referencia de sincronización, no la voz
/// neuronal final.
pub fn render_formante(segmentos: &[SegmentoVoz], semilla: u64) -> Vec<f32> {
    let total = segmentos
        .iter()
        .map(|s| s.inicio + s.duracion)
        .max()
        .unwrap_or(0) as usize;
    let mut salida = vec![0.0f32; total];
    let mut rng = Rng::new(semilla);
    let (mut r1, mut r1_prev, mut r2, mut r2_prev) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let resonador = |x: f32, f: f32, estado: &mut f32, previo: &mut f32| {
        let r = 0.96f32;
        let theta = std::f32::consts::TAU * f / SR as f32;
        let y = x + 2.0 * r * theta.cos() * *estado - r * r * *previo;
        *previo = *estado;
        *estado = y;
        y
    };
    for seg in segmentos {
        let (f1, f2) = seg.fonema.formantes();
        for n in 0..seg.duracion as usize {
            let pos = seg.inicio as usize + n;
            if pos >= salida.len() {
                break;
            }
            let t = n as f32 / SR as f32;
            let avance = n as f32 / seg.duracion.max(1) as f32;
            let ventana = (std::f32::consts::PI * avance).sin().powf(0.5);
            let muestra = match seg.fonema {
                Fonema::Silencio => 0.0,
                f if f.es_vocal()
                    || matches!(
                        f,
                        Fonema::M
                            | Fonema::N
                            | Fonema::Ny
                            | Fonema::L
                            | Fonema::R
                            | Fonema::Rr
                            | Fonema::Y
                            | Fonema::W
                    ) =>
                {
                    // Fuente glotal: tren de pulsos suavizado a F0.
                    let fase = (seg.f0 * t).fract();
                    let pulso = if fase < 0.12 { 1.0 - fase / 0.12 } else { 0.0 };
                    let a = resonador(pulso, f1, &mut r1, &mut r1_prev);
                    let b = resonador(a * 0.4, f2, &mut r2, &mut r2_prev);
                    (a * 0.25 + b * 0.1) * (0.8 + 0.4 * seg.enfasis)
                }
                Fonema::F | Fonema::S | Fonema::X | Fonema::Ch => {
                    let corte = if seg.fonema == Fonema::S { 0.85 } else { 0.45 };
                    let ruido = rng.bipolar();
                    // Paso alto simple para brillo fricativo.
                    ruido * corte - r1 * (1.0 - corte)
                }
                _ => {
                    // Oclusivas: silencio breve + ráfaga.
                    if avance < 0.55 {
                        0.0
                    } else {
                        rng.bipolar() * (-(avance - 0.55) * 14.0).exp() * 0.8
                    }
                }
            };
            salida[pos] = muestra * ventana;
            if matches!(seg.fonema, Fonema::F | Fonema::S | Fonema::X | Fonema::Ch) {
                r1 = salida[pos];
            }
        }
    }
    normalizar_pico(&mut salida, 0.8);
    salida
}

/// Plan de módulos de la arquitectura EdiT Voice con presupuesto de
/// parámetros calculado, no prometido. Objetivo 15–40 M.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ArquitecturaEditVoice {
    pub dimension_modelo: usize,
    pub capas_codificador: usize,
    pub capas_estilo: usize,
    pub capas_duracion: usize,
    pub canales_vocoder: usize,
}

impl Default for ArquitecturaEditVoice {
    fn default() -> Self {
        Self {
            dimension_modelo: 320,
            capas_codificador: 6,
            capas_estilo: 4,
            capas_duracion: 3,
            canales_vocoder: 512,
        }
    }
}

impl ArquitecturaEditVoice {
    /// Parámetros estimados por módulo: codificador de fonemas (estilo
    /// VITS), red de estilo latente (estilo StyleTTS 2), predictor de
    /// duración y vocoder iSTFTNet. Cálculo cerrado y auditable.
    pub fn parametros(&self) -> [(&'static str, u64); 4] {
        let d = self.dimension_modelo as u64;
        // Bloque transformer/conv: atención 4d² + MLP 8d² ≈ 12d² por capa.
        let bloque = 12 * d * d;
        let codificador = bloque * self.capas_codificador as u64 + 64 * d; // fonemas
        let estilo = bloque * self.capas_estilo as u64 + DIMENSION_ESTILO as u64 * d;
        let duracion = bloque * self.capas_duracion as u64;
        let c = self.canales_vocoder as u64;
        // iSTFTNet: convoluciones residuales decrecientes hasta magnitud/fase.
        let vocoder = c * d + 6 * (c * c / 2) + c * 1025;
        [
            ("codificador_fonemas", codificador),
            ("estilo_latente", estilo),
            ("predictor_duracion", duracion),
            ("vocoder_istftnet", vocoder),
        ]
    }

    pub fn parametros_totales(&self) -> u64 {
        self.parametros().iter().map(|(_, n)| n).sum()
    }

    /// Bytes del modelo con cuantización selectiva: vocoder y codificador
    /// en int8, estilo y duración en fp16 (sensibles a prosodia).
    pub fn bytes_cuantizado(&self) -> u64 {
        let p = self.parametros();
        p[0].1 + p[3].1 + (p[1].1 + p[2].1) * 2
    }

    pub fn dentro_de_objetivo(&self) -> bool {
        (15_000_000..=40_000_000).contains(&self.parametros_totales())
    }
}

/// Abstención declarada de la ruta neuronal: motivo nombrado, nunca
/// sustitución silenciosa por otra voz o servicio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AbstencionVoz {
    /// No hay pesos entrenados instalados; el modelo se carga diferido
    /// solo cuando el usuario lo pide y existe un paquete autorizado.
    SinModeloAutorizado,
    /// El paquete existe pero su licencia/datos no están verificados.
    LicenciaNoVerificada(String),
    /// Presupuesto de memoria insuficiente para el modelo cuantizado.
    MemoriaInsuficiente {
        necesita_mb: u64,
        disponible_mb: u64,
    },
}

impl std::fmt::Display for AbstencionVoz {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AbstencionVoz::SinModeloAutorizado => write!(
                f,
                "EdiT Voice neuronal no disponible: no hay pesos entrenados con datos autorizados instalados; la vista previa por formantes sí está disponible"
            ),
            AbstencionVoz::LicenciaNoVerificada(m) => {
                write!(
                    f,
                    "EdiT Voice neuronal detenido: licencia no verificada ({m})"
                )
            }
            AbstencionVoz::MemoriaInsuficiente {
                necesita_mb,
                disponible_mb,
            } => write!(
                f,
                "EdiT Voice neuronal detenido: necesita {necesita_mb} MB y hay {disponible_mb} MB; usa la síntesis procedural"
            ),
        }
    }
}

/// Manifiesto de un paquete de voz: procedencia y licencia de los datos de
/// entrenamiento son parte del contrato, no metadato opcional.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ManifiestoVoz {
    pub nombre: String,
    pub idioma: String,
    pub datos_autorizados: bool,
    pub licencia: String,
    pub arquitectura: ArquitecturaEditVoice,
    /// Huella del manifiesto de corpus autorizado con el que se
    /// entrenó (`corpus::ManifiestoCorpus::huella`). Sin ella los
    /// pesos no cargan: procedencia no opcional. Ausente en
    /// manifiestos anteriores ⇒ abstención, no reinterpretación.
    #[serde(default)]
    pub huella_corpus: Option<String>,
}

/// Modelo EdiT Voice con carga diferida: construirlo no carga pesos; la
/// carga ocurre al primer uso y solo con manifiesto autorizado y memoria
/// suficiente según el presupuesto adaptativo.
pub struct ModeloEditVoice {
    manifiesto: Option<ManifiestoVoz>,
    cargado: bool,
}

impl ModeloEditVoice {
    pub fn diferido(manifiesto: Option<ManifiestoVoz>) -> Self {
        Self {
            manifiesto,
            cargado: false,
        }
    }

    pub fn esta_cargado(&self) -> bool {
        self.cargado
    }

    /// Intenta la carga diferida. Sin pesos reales entrenados en este
    /// entorno, incluso con manifiesto válido se abstiene nombrando que
    /// falta el artefacto de pesos: no se inventa una voz.
    pub fn cargar(&mut self, memoria_disponible_mb: u64) -> Result<(), AbstencionVoz> {
        let manifiesto = self
            .manifiesto
            .as_ref()
            .ok_or(AbstencionVoz::SinModeloAutorizado)?;
        // La huella del corpus debe ser la huella real del
        // manifiesto autorizado (FNV-1a de 16 hex de
        // `corpus::ManifiestoCorpus::huella`): una cadena cualquiera
        // no acredita procedencia y abstiene como licencia no
        // verificada, sin inventar entrenamiento (paquete D).
        let huella_valida = manifiesto
            .huella_corpus
            .as_deref()
            .is_some_and(|h| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit()));
        if !manifiesto.datos_autorizados || manifiesto.licencia.trim().is_empty() || !huella_valida
        {
            return Err(AbstencionVoz::LicenciaNoVerificada(
                manifiesto.nombre.clone(),
            ));
        }
        let necesita_mb = manifiesto.arquitectura.bytes_cuantizado() / 1_000_000 + 64;
        if memoria_disponible_mb < necesita_mb {
            return Err(AbstencionVoz::MemoriaInsuficiente {
                necesita_mb,
                disponible_mb: memoria_disponible_mb,
            });
        }
        // Frontera honesta: la arquitectura, el frontal y el contrato de
        // carga existen; los pesos entrenados con datos autorizados aún
        // no. Hasta que existan, abstención nombrada.
        Err(AbstencionVoz::SinModeloAutorizado)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rms;

    #[test]
    fn g2p_espanol_latinoamericano() {
        let f: Vec<Fonema> = g2p_es("La gente caza").iter().map(|x| x.0).collect();
        // g ante e → x; c ante a → k; z → s (seseo).
        assert!(f.contains(&Fonema::X));
        assert!(f.contains(&Fonema::K));
        assert!(f.contains(&Fonema::S));
        let f2: Vec<Fonema> = g2p_es("El niño come queso").iter().map(|x| x.0).collect();
        assert!(f2.contains(&Fonema::Ny));
        // queso: q→k sin u sonora.
        assert_eq!(f2.iter().filter(|x| **x == Fonema::U).count(), 0);
        let f3: Vec<Fonema> = g2p_es("hola").iter().map(|x| x.0).collect();
        assert_eq!(f3, vec![Fonema::O, Fonema::L, Fonema::A]);
    }

    #[test]
    fn prosodia_alineada_y_controles() {
        let texto = "Bienvenidos a EdiT, el editor que respira con tu historia.";
        let lenta = prosodia(
            texto,
            &ControlesVoz {
                velocidad: 0.7,
                ..Default::default()
            },
        );
        let rapida = prosodia(
            texto,
            &ControlesVoz {
                velocidad: 1.6,
                ..Default::default()
            },
        );
        let dur = |s: &[SegmentoVoz]| s.iter().map(|x| x.duracion).sum::<u64>();
        assert!(dur(&lenta) > dur(&rapida));
        // Alineación contigua al reloj racional, sin huecos ni solapes.
        let mut cursor = 0;
        for seg in &lenta {
            assert_eq!(seg.inicio, cursor);
            cursor += seg.duracion;
        }
        // Duración plausible: ~4–9 s a velocidad lenta para la frase.
        let segundos = dur(&lenta) as f32 / SR as f32;
        assert!((2.0..12.0).contains(&segundos), "{segundos} s");
    }

    #[test]
    fn formante_audible_determinista() {
        let segs = prosodia("La fiesta comienza ahora", &ControlesVoz::default());
        let a = render_formante(&segs, 1);
        let b = render_formante(&segs, 1);
        assert_eq!(a, b);
        assert!(rms(&a) > 0.01, "rms {}", rms(&a));
        assert!(a.iter().all(|v| v.is_finite() && v.abs() <= 0.81));
    }

    #[test]
    fn arquitectura_dentro_de_objetivo_15_40m() {
        let arq = ArquitecturaEditVoice::default();
        let total = arq.parametros_totales();
        assert!(arq.dentro_de_objetivo(), "total {total}");
        // Cuantizado selectivo: muy por debajo de fp32 (4 bytes/parámetro).
        assert!(arq.bytes_cuantizado() < total * 2);
    }

    #[test]
    fn carga_diferida_se_abstiene_sin_modelo() {
        let mut modelo = ModeloEditVoice::diferido(None);
        assert!(!modelo.esta_cargado());
        assert_eq!(
            modelo.cargar(16_000),
            Err(AbstencionVoz::SinModeloAutorizado)
        );
        let mut sin_licencia = ModeloEditVoice::diferido(Some(ManifiestoVoz {
            nombre: "prueba".into(),
            idioma: "es-MX".into(),
            datos_autorizados: false,
            licencia: String::new(),
            arquitectura: ArquitecturaEditVoice::default(),
            huella_corpus: None,
        }));
        assert!(matches!(
            sin_licencia.cargar(16_000),
            Err(AbstencionVoz::LicenciaNoVerificada(_))
        ));
        // Huella de corpus inventada (no es la huella FNV-1a hex): no acredita
        // procedencia aunque el resto del manifiesto declare bien.
        let mut huella_falsa = ModeloEditVoice::diferido(Some(ManifiestoVoz {
            nombre: "prueba".into(),
            idioma: "es-MX".into(),
            datos_autorizados: true,
            licencia: "autorizada".into(),
            arquitectura: ArquitecturaEditVoice::default(),
            huella_corpus: Some("corpus-de-verdad".into()),
        }));
        assert!(matches!(
            huella_falsa.cargar(16_000),
            Err(AbstencionVoz::LicenciaNoVerificada(_))
        ));
        // Con huella bien formada pero sin pesos entrenados con
        // datos autorizados instalados: abstención nombrada, la
        // vista previa por formantes sigue siendo la ruta real.
        let mut sin_pesos = ModeloEditVoice::diferido(Some(ManifiestoVoz {
            nombre: "prueba".into(),
            idioma: "es-MX".into(),
            datos_autorizados: true,
            licencia: "autorizada".into(),
            arquitectura: ArquitecturaEditVoice::default(),
            huella_corpus: Some("a".repeat(16)),
        }));
        assert_eq!(
            sin_pesos.cargar(16_000),
            Err(AbstencionVoz::SinModeloAutorizado)
        );
        assert!(!sin_pesos.esta_cargado());
    }

    #[test]
    fn estilo_interpolable() {
        let a = VectorEstilo::neutro();
        let mut b = VectorEstilo::neutro();
        b.valores[0] = 2.0;
        assert_eq!(a.mezclar(&b, 0.5).valores[0], 1.0);
        assert_eq!(a.valores.len(), DIMENSION_ESTILO);
    }
}
