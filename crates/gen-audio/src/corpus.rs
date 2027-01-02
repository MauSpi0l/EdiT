//! EdiT Voice sin corpus inventado: manifiesto de corpus autorizado,
//! pipeline de entrenamiento como plan verificable, inteligibilidad
//! medida solo con datos legales y cuantización INT8/INT4 real.
//!
//! Contrato honesto (paquete 4-5-7):
//! - Sin corpus que pase [`ManifiestoCorpus::validar`] no hay plan de
//!   entrenamiento ni medición de inteligibilidad: abstención nombrada
//!   con cada motivo (consentimiento, licencia, hash, duplicados,
//!   fuga entre particiones…). Nunca se entrena «con lo que haya».
//! - El pipeline es un plan calculado (particiones disjuntas por
//!   hablante, etapas, pasos estimados, presupuesto de memoria con la
//!   cuantización elegida), no un entrenamiento ejecutado: ejecutar
//!   exige el corpus real y cómputo que este entorno no declara.
//! - La inteligibilidad se mide con WER/CER sobre pares
//!   referencia/hipótesis aportados (transcripción humana o ASR
//!   externo declarado por el llamador); sin pares legales no hay
//!   número, y el número nunca se presenta como MOS ni naturalidad.
//! - La cuantización es un codec real por grupos con escala: INT8 e
//!   INT4 empaquetado, ida y vuelta con error medido (máx, RMSE, SNR).
//!   El plan por módulo elige precisión para caber en un presupuesto
//!   o se abstiene nombrando el mínimo posible.

use crate::voz::{ArquitecturaEditVoice, g2p_es};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

// ------------------------------------------------------------ manifiesto
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LicenciaCorpus {
    /// Grabaciones propias con consentimiento explícito del hablante.
    PropiaAutorizada,
    Cc0,
    CcBy,
    CcBySa,
    DominioPublico,
    /// Sin licencia verificada: nunca entrena.
    Desconocida,
}

impl LicenciaCorpus {
    pub fn permite_entrenar(self) -> bool {
        !matches!(self, LicenciaCorpus::Desconocida)
    }
    pub fn permite_uso_comercial(self) -> bool {
        // CC BY-SA permite uso comercial con compartir-igual; se
        // declara tal cual, la obligación viaja en el manifiesto.
        self.permite_entrenar()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Consentimiento {
    pub grabacion: bool,
    pub entrenamiento: bool,
    /// Clonación de la voz del hablante (distinto de entrenar un
    /// modelo genérico): sin esto, esa voz no se clona.
    pub clonacion: bool,
    pub uso_comercial: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntradaCorpus {
    pub id: String,
    /// Seudónimo estable del hablante (para particiones disjuntas);
    /// no hace falta su identidad real.
    pub hablante: String,
    pub texto: String,
    /// SHA-256 hex minúscula del audio exacto.
    pub audio_sha256: String,
    pub duracion_muestras: u64,
    pub frecuencia_muestreo: u32,
    pub idioma: String,
    pub licencia: LicenciaCorpus,
    pub consentimiento: Consentimiento,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifiestoCorpus {
    pub nombre: String,
    pub version: u32,
    /// Uso comercial previsto del modelo resultante.
    pub uso_comercial: bool,
    pub entradas: Vec<EntradaCorpus>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ResumenCorpus {
    pub entradas: usize,
    pub hablantes: usize,
    pub horas: f64,
    pub fonemas: usize,
    /// Cobertura del inventario fonético español presente (0..=1
    /// sobre los 24 fonemas del frontal, sin silencio).
    pub cobertura_fonetica: f64,
}

fn hex64(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

impl ManifiestoCorpus {
    /// Validación completa: devuelve TODOS los motivos de abstención,
    /// no solo el primero, para que corregir el corpus sea una pasada.
    pub fn validar(&self) -> Result<ResumenCorpus, Vec<String>> {
        let mut motivos: Vec<String> = Vec::new();
        if self.nombre.trim().is_empty() || self.version == 0 {
            motivos.push("manifiesto sin nombre o versión 0".into());
        }
        if self.entradas.is_empty() {
            motivos.push(
                "corpus vacío: sin datos autorizados no hay entrenamiento ni medición".into(),
            );
            return Err(motivos);
        }
        if self.entradas.len() > 1_000_000 {
            motivos.push(format!(
                "{} entradas superan el techo de 1M",
                self.entradas.len()
            ));
        }
        let mut ids = BTreeSet::new();
        let mut hashes = BTreeSet::new();
        let mut hablantes = BTreeSet::new();
        let mut muestras: u128 = 0;
        let mut fonemas = 0usize;
        let mut inventario = BTreeSet::new();
        for e in &self.entradas {
            if e.id.trim().is_empty() || !ids.insert(e.id.clone()) {
                motivos.push(format!("id vacío o duplicado: {:?}", e.id));
            }
            if e.hablante.trim().is_empty() {
                motivos.push(format!("{}: hablante vacío (particiones imposibles)", e.id));
            } else {
                hablantes.insert(e.hablante.clone());
            }
            if e.texto.trim().is_empty() || e.texto.chars().count() > 2000 {
                motivos.push(format!("{}: texto vacío o >2000 caracteres", e.id));
            }
            if !hex64(&e.audio_sha256) || !hashes.insert(e.audio_sha256.clone()) {
                motivos.push(format!("{}: audio_sha256 inválido o duplicado", e.id));
            }
            if e.frecuencia_muestreo != crate::SR {
                motivos.push(format!(
                    "{}: frecuencia {} ≠ {} del reloj de EdiT (remuestrear es etapa declarada, no silenciosa)",
                    e.id, e.frecuencia_muestreo, crate::SR
                ));
            }
            // 0,2 s..=60 s por entrada: fuera de ahí la alineación
            // fonema-audio del frontal deja de ser fiable.
            if !(9_600..=2_880_000).contains(&e.duracion_muestras) {
                motivos.push(format!(
                    "{}: duración {} muestras fuera de 0,2–60 s",
                    e.id, e.duracion_muestras
                ));
            }
            if !e.idioma.starts_with("es") {
                motivos.push(format!(
                    "{}: idioma {:?} no es español (EdiT Voice se especializa en es)",
                    e.id, e.idioma
                ));
            }
            if !e.licencia.permite_entrenar() {
                motivos.push(format!("{}: licencia desconocida, no entrena", e.id));
            }
            if self.uso_comercial && !e.licencia.permite_uso_comercial() {
                motivos.push(format!("{}: licencia sin uso comercial", e.id));
            }
            if !e.consentimiento.grabacion || !e.consentimiento.entrenamiento {
                motivos.push(format!(
                    "{}: sin consentimiento de grabación/entrenamiento",
                    e.id
                ));
            }
            if self.uso_comercial && !e.consentimiento.uso_comercial {
                motivos.push(format!("{}: sin consentimiento comercial", e.id));
            }
            muestras += e.duracion_muestras as u128;
            for (f, _) in g2p_es(&e.texto) {
                if f != crate::voz::Fonema::Silencio {
                    fonemas += 1;
                    inventario.insert(format!("{f:?}"));
                }
            }
            if motivos.len() > 200 {
                motivos.push("… (motivos truncados a 200)".into());
                break;
            }
        }
        if !motivos.is_empty() {
            return Err(motivos);
        }
        Ok(ResumenCorpus {
            entradas: self.entradas.len(),
            hablantes: hablantes.len(),
            horas: muestras as f64 / crate::SR as f64 / 3600.0,
            fonemas,
            cobertura_fonetica: inventario.len() as f64 / 24.0,
        })
    }

    /// Huella del manifiesto validado (FNV-1a sobre ids+hashes
    /// ordenados): ata plan, medición y pesos al corpus exacto sin
    /// depender de un hash criptográfico nuevo en este crate. No es
    /// firma; la integridad del audio la da su SHA-256 por entrada.
    pub fn huella(&self) -> String {
        let mut pares: Vec<(&str, &str)> = self
            .entradas
            .iter()
            .map(|e| (e.id.as_str(), e.audio_sha256.as_str()))
            .collect();
        pares.sort();
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for (id, hash) in pares {
            for b in id.bytes().chain(hash.bytes()) {
                h ^= b as u64;
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
        format!("{h:016x}")
    }
}

// ------------------------------------------------------------ particiones
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Particion {
    Entrenamiento,
    Validacion,
    Prueba,
}

/// Partición determinista y disjunta por hablante: el mismo hablante
/// nunca cae en dos particiones (fuga de identidad = medición falsa).
/// Hash estable del seudónimo + semilla declarada.
pub fn particion_de(hablante: &str, semilla: u64) -> Particion {
    let mut h = semilla ^ 0xcbf2_9ce4_8422_2325;
    for b in hablante.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    match h % 100 {
        0..=79 => Particion::Entrenamiento,
        80..=89 => Particion::Validacion,
        _ => Particion::Prueba,
    }
}

// ------------------------------------------------------------ pipeline
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EtapaPipeline {
    pub nombre: &'static str,
    pub detalle: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PlanEntrenamiento {
    pub huella_corpus: String,
    pub resumen: ResumenCorpus,
    pub entradas_por_particion: [usize; 3],
    pub horas_entrenamiento: f64,
    pub etapas: Vec<EtapaPipeline>,
    /// Pasos estimados: épocas × entradas de entrenamiento / lote.
    pub pasos_estimados: u64,
    pub epocas: u32,
    pub lote: usize,
    pub cuantizacion: PlanCuantizacion,
    /// Lo que el plan NO afirma.
    pub frontera: &'static str,
}

/// Horas mínimas declaradas para intentar entrenar la arquitectura
/// 15–40 M sin sobreajustar de inmediato. Por debajo: abstención con
/// el frontal por formantes como vía disponible. Es un umbral de
/// ingeniería declarado, no una garantía de calidad por encima.
pub const HORAS_MINIMAS_ENTRENAMIENTO: f64 = 5.0;

pub fn plan_entrenamiento(
    manifiesto: &ManifiestoCorpus,
    arquitectura: &ArquitecturaEditVoice,
    presupuesto_pesos_bytes: u64,
    semilla: u64,
) -> Result<PlanEntrenamiento, Vec<String>> {
    let resumen = manifiesto.validar()?;
    if resumen.hablantes < 3 {
        return Err(vec![format!(
            "solo {} hablante(s): hacen falta ≥3 para particiones disjuntas entrenamiento/validación/prueba",
            resumen.hablantes
        )]);
    }
    if resumen.horas < HORAS_MINIMAS_ENTRENAMIENTO {
        return Err(vec![format!(
            "corpus de {:.2} h < {HORAS_MINIMAS_ENTRENAMIENTO} h mínimas declaradas para 15–40 M parámetros; la vista previa por formantes sigue disponible y no se finge un modelo",
            resumen.horas
        )]);
    }
    let cuantizacion =
        plan_cuantizacion(arquitectura, presupuesto_pesos_bytes).map_err(|m| vec![m])?;
    let mut por_particion = [0usize; 3];
    let mut muestras_entrenamiento: u128 = 0;
    for e in &manifiesto.entradas {
        let idx = match particion_de(&e.hablante, semilla) {
            Particion::Entrenamiento => 0,
            Particion::Validacion => 1,
            Particion::Prueba => 2,
        };
        por_particion[idx] += 1;
        if idx == 0 {
            muestras_entrenamiento += e.duracion_muestras as u128;
        }
    }
    if por_particion.contains(&0) {
        return Err(vec![format!(
            "partición vacía {por_particion:?} con semilla {semilla}: cambia la semilla o amplía hablantes; no se reasigna a mano en silencio"
        )]);
    }
    let epocas = 300u32;
    let lote = 32usize;
    let pasos = (epocas as u64 * por_particion[0] as u64).div_ceil(lote as u64);
    Ok(PlanEntrenamiento {
        huella_corpus: manifiesto.huella(),
        horas_entrenamiento: muestras_entrenamiento as f64 / crate::SR as f64 / 3600.0,
        resumen,
        entradas_por_particion: por_particion,
        etapas: vec![
            EtapaPipeline {
                nombre: "normalizacion",
                detalle: "loudness a -23 LUFS por entrada, recorte de silencios con márgenes declarados; el audio original no se modifica, se deriva por hash".into(),
            },
            EtapaPipeline {
                nombre: "frontal_fonetico",
                detalle: "G2P español latinoamericano existente (g2p_es) + prosodia; la misma entrada que consume la vista previa".into(),
            },
            EtapaPipeline {
                nombre: "alineacion",
                detalle: "alineación monotónica fonema-audio estilo VITS con predictor de duración; entradas con alineación fallida se excluyen contadas, no se fuerzan".into(),
            },
            EtapaPipeline {
                nombre: "entrenamiento",
                detalle: format!(
                    "codificador + estilo latente + duración + vocoder iSTFTNet, {epocas} épocas, lote {lote}, semilla {semilla}, checkpoints por validación disjunta"
                ),
            },
            EtapaPipeline {
                nombre: "cuantizacion",
                detalle: format!(
                    "plan por módulo {} bytes (ver cuantizacion); error medido por tensor antes de aceptar",
                    cuantizacion.bytes_totales
                ),
            },
            EtapaPipeline {
                nombre: "evaluacion",
                detalle: "WER/CER sobre la partición de prueba con pares legales + latencia/memoria medidas; sin eso no se promete naturalidad".into(),
            },
        ],
        pasos_estimados: pasos,
        epocas,
        lote,
        cuantizacion,
        frontera: "plan calculado, entrenamiento no ejecutado en este entorno; calidad, inteligibilidad y naturalidad NOT_MEASURED hasta entrenar con el corpus y medir",
    })
}

// ------------------------------------------------------------ inteligibilidad
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MedicionInteligibilidad {
    pub pares: usize,
    pub palabras_referencia: usize,
    pub wer: f64,
    pub cer: f64,
    pub huella_corpus: String,
    pub frontera: &'static str,
}

fn normalizar_texto(s: &str) -> Vec<String> {
    s.to_lowercase()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c.is_whitespace() {
                c
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .map(|w| w.to_string())
        .collect()
}

fn distancia_edicion<T: PartialEq>(a: &[T], b: &[T]) -> usize {
    let mut fila: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut nueva = vec![i + 1];
        for (j, y) in b.iter().enumerate() {
            let coste = if x == y { 0 } else { 1 };
            nueva.push((fila[j] + coste).min(fila[j + 1] + 1).min(nueva[j] + 1));
        }
        fila = nueva;
    }
    fila[b.len()]
}

/// WER/CER medidos SOLO si el corpus es legal y hay pares de la
/// partición de prueba. `pares` = (referencia, hipótesis) donde la
/// hipótesis viene de transcripción humana o de un ASR que el
/// llamador declara fuera de aquí; este módulo no transcribe.
pub fn medir_inteligibilidad(
    manifiesto: &ManifiestoCorpus,
    pares: &[(String, String)],
) -> Result<MedicionInteligibilidad, Vec<String>> {
    manifiesto.validar()?;
    if pares.is_empty() || pares.len() > 100_000 {
        return Err(vec![format!(
            "inteligibilidad: {} pares fuera de 1..=100000; sin pares legales no hay número",
            pares.len()
        )]);
    }
    let (mut ed_palabras, mut ref_palabras, mut ed_chars, mut ref_chars) = (0usize, 0, 0, 0);
    for (referencia, hipotesis) in pares {
        let r = normalizar_texto(referencia);
        let h = normalizar_texto(hipotesis);
        if r.is_empty() {
            return Err(vec!["inteligibilidad: referencia vacía en un par".into()]);
        }
        ed_palabras += distancia_edicion(&r, &h);
        ref_palabras += r.len();
        let rc: Vec<char> = r.join(" ").chars().collect();
        let hc: Vec<char> = h.join(" ").chars().collect();
        ed_chars += distancia_edicion(&rc, &hc);
        ref_chars += rc.len();
    }
    Ok(MedicionInteligibilidad {
        pares: pares.len(),
        palabras_referencia: ref_palabras,
        wer: ed_palabras as f64 / ref_palabras as f64,
        cer: ed_chars as f64 / ref_chars.max(1) as f64,
        huella_corpus: manifiesto.huella(),
        frontera: "WER/CER sobre los pares aportados; no es MOS ni naturalidad, y hereda el sesgo del transcriptor/ASR que produjo las hipótesis",
    })
}

// ------------------------------------------------------------ cuantización
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrecisionPeso {
    Fp16,
    Int8,
    Int4,
}

impl PrecisionPeso {
    /// Bytes de pesos para `n` parámetros con grupos de 64 y una
    /// escala f32 por grupo (INT8/INT4). FP16 sin escalas.
    pub fn bytes(self, n: u64) -> u64 {
        match self {
            PrecisionPeso::Fp16 => n * 2,
            PrecisionPeso::Int8 => n + n.div_ceil(GRUPO_CUANTIZACION as u64) * 4,
            PrecisionPeso::Int4 => n.div_ceil(2) + n.div_ceil(GRUPO_CUANTIZACION as u64) * 4,
        }
    }
}

pub const GRUPO_CUANTIZACION: usize = 64;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TensorCuantizado {
    pub precision: PrecisionPeso,
    pub longitud: usize,
    pub escalas: Vec<f32>,
    /// INT8: un byte por peso (i8 reinterpretado). INT4: dos pesos
    /// por byte, nibble bajo primero, valor = código - 8.
    pub datos: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct ErrorCuantizacion {
    pub max_abs: f64,
    pub rmse: f64,
    /// SNR en dB frente a la señal original; +inf si error 0.
    pub snr_db: f64,
    pub bytes: usize,
}

/// Cuantiza un tensor f32 por grupos simétricos. Determinista.
pub fn cuantizar(pesos: &[f32], precision: PrecisionPeso) -> Result<TensorCuantizado, String> {
    if pesos.is_empty() || pesos.len() > 100_000_000 {
        return Err(format!("cuantizar: {} pesos fuera de cotas", pesos.len()));
    }
    if pesos.iter().any(|v| !v.is_finite()) {
        return Err("cuantizar: peso no finito".into());
    }
    if precision == PrecisionPeso::Fp16 {
        // Se guarda como bits f16 empaquetados en datos (2 B/peso)
        // usando la conversión propia del crate de color no
        // disponible aquí: redondeo a f16 vía f32->f16 manual.
        let mut datos = Vec::with_capacity(pesos.len() * 2);
        for v in pesos {
            datos.extend_from_slice(&f32_a_f16_bits(*v).to_le_bytes());
        }
        return Ok(TensorCuantizado {
            precision,
            longitud: pesos.len(),
            escalas: Vec::new(),
            datos,
        });
    }
    let max_codigo: f32 = if precision == PrecisionPeso::Int8 {
        127.0
    } else {
        7.0
    };
    let mut escalas = Vec::new();
    let mut codigos: Vec<i32> = Vec::with_capacity(pesos.len());
    for grupo in pesos.chunks(GRUPO_CUANTIZACION) {
        let max_abs = grupo.iter().fold(0.0f32, |a, v| a.max(v.abs()));
        let escala = if max_abs > 0.0 {
            max_abs / max_codigo
        } else {
            1.0
        };
        escalas.push(escala);
        for v in grupo {
            let c = (v / escala).round().clamp(-max_codigo, max_codigo) as i32;
            codigos.push(c);
        }
    }
    let datos = if precision == PrecisionPeso::Int8 {
        codigos.iter().map(|c| *c as i8 as u8).collect()
    } else {
        codigos
            .chunks(2)
            .map(|par| {
                let bajo = (par[0] + 8) as u8 & 0x0f;
                let alto = if par.len() > 1 {
                    ((par[1] + 8) as u8 & 0x0f) << 4
                } else {
                    0
                };
                bajo | alto
            })
            .collect()
    };
    Ok(TensorCuantizado {
        precision,
        longitud: pesos.len(),
        escalas,
        datos,
    })
}

pub fn descuantizar(t: &TensorCuantizado) -> Vec<f32> {
    match t.precision {
        PrecisionPeso::Fp16 => t
            .datos
            .chunks_exact(2)
            .map(|b| f16_bits_a_f32(u16::from_le_bytes([b[0], b[1]])))
            .collect(),
        PrecisionPeso::Int8 => t
            .datos
            .iter()
            .enumerate()
            .map(|(i, b)| *b as i8 as f32 * t.escalas[i / GRUPO_CUANTIZACION])
            .collect(),
        PrecisionPeso::Int4 => (0..t.longitud)
            .map(|i| {
                let byte = t.datos[i / 2];
                let nibble = if i % 2 == 0 { byte & 0x0f } else { byte >> 4 };
                (nibble as i32 - 8) as f32 * t.escalas[i / GRUPO_CUANTIZACION]
            })
            .collect(),
    }
}

pub fn error_cuantizacion(original: &[f32], t: &TensorCuantizado) -> ErrorCuantizacion {
    let rec = descuantizar(t);
    let (mut max_abs, mut suma2, mut senal2) = (0.0f64, 0.0, 0.0);
    for (a, b) in original.iter().zip(&rec) {
        let e = (*a - *b) as f64;
        max_abs = max_abs.max(e.abs());
        suma2 += e * e;
        senal2 += (*a as f64).powi(2);
    }
    let rmse = (suma2 / original.len().max(1) as f64).sqrt();
    ErrorCuantizacion {
        max_abs,
        rmse,
        snr_db: if suma2 > 0.0 {
            10.0 * (senal2 / suma2).log10()
        } else {
            f64::INFINITY
        },
        bytes: t.datos.len() + t.escalas.len() * 4,
    }
}

fn f32_a_f16_bits(v: f32) -> u16 {
    let bits = v.to_bits();
    let signo = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32 - 112;
    let mantisa = bits & 0x7f_ffff;
    if exp >= 31 {
        return signo | 0x7c00; // inf / saturación declarada a inf f16
    }
    if exp <= 0 {
        if exp < -10 {
            return signo;
        }
        let m = mantisa | 0x80_0000;
        let desplazamiento = (14 - exp) as u32;
        let mut mitad = (m >> desplazamiento) as u16;
        if (m >> (desplazamiento - 1)) & 1 == 1
            && (mitad & 1 == 1 || (m & ((1 << (desplazamiento - 1)) - 1)) != 0)
        {
            mitad += 1;
        }
        return signo | mitad;
    }
    let mut mitad = signo | ((exp as u16) << 10) | (mantisa >> 13) as u16;
    if mantisa & 0x1000 != 0 && (mantisa & 0x0fff != 0 || mitad & 1 == 1) {
        mitad += 1;
    }
    mitad
}

fn f16_bits_a_f32(h: u16) -> f32 {
    let signo = if h & 0x8000 != 0 { -1.0f32 } else { 1.0 };
    let exp = ((h >> 10) & 0x1f) as i32;
    let mantisa = (h & 0x3ff) as f32 / 1024.0;
    match exp {
        0 => signo * mantisa * 2f32.powi(-14),
        31 => {
            if mantisa == 0.0 {
                signo * f32::INFINITY
            } else {
                f32::NAN
            }
        }
        _ => signo * (1.0 + mantisa) * 2f32.powi(exp - 15),
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PlanCuantizacion {
    /// (módulo, parámetros, precisión elegida, bytes)
    pub modulos: Vec<(String, u64, PrecisionPeso, u64)>,
    pub bytes_totales: u64,
    pub presupuesto_bytes: u64,
}

/// Elige precisión por módulo para caber en el presupuesto degradando
/// primero lo menos sensible (vocoder → codificador → duración →
/// estilo, que es el más sensible a prosodia). Si ni todo INT4 cabe,
/// abstención con el mínimo.
pub fn plan_cuantizacion(
    arquitectura: &ArquitecturaEditVoice,
    presupuesto_bytes: u64,
) -> Result<PlanCuantizacion, String> {
    let modulos = arquitectura.parametros();
    // Orden de degradación por índice en parametros():
    // 0 codificador, 1 estilo, 2 duración, 3 vocoder.
    let orden_degradacion = [3usize, 0, 2, 1];
    let total = |p: &[PrecisionPeso; 4]| -> u64 {
        modulos
            .iter()
            .zip(p)
            .map(|((_, n), prec)| prec.bytes(*n))
            .sum()
    };
    // Primero el plan selectivo histórico (INT8 codificador/vocoder,
    // FP16 estilo/duración) si cabe: es el punto de partida, no se
    // degrada por deporte.
    let mut precisiones = [
        PrecisionPeso::Int8,
        PrecisionPeso::Fp16,
        PrecisionPeso::Fp16,
        PrecisionPeso::Int8,
    ];
    if total(&precisiones) > presupuesto_bytes {
        for &idx in &orden_degradacion {
            if total(&precisiones) <= presupuesto_bytes {
                break;
            }
            precisiones[idx] = match precisiones[idx] {
                PrecisionPeso::Fp16 => PrecisionPeso::Int8,
                _ => PrecisionPeso::Int4,
            };
        }
        // Segunda pasada: todo a INT4 si aún no cabe.
        for &idx in &orden_degradacion {
            if total(&precisiones) <= presupuesto_bytes {
                break;
            }
            precisiones[idx] = PrecisionPeso::Int4;
        }
    }
    let bytes = total(&precisiones);
    if bytes > presupuesto_bytes {
        return Err(format!(
            "cuantización: ni todo INT4 cabe ({bytes} bytes > presupuesto {presupuesto_bytes}); reduce la arquitectura o amplía el presupuesto, no se recorta el modelo en silencio"
        ));
    }
    Ok(PlanCuantizacion {
        modulos: modulos
            .iter()
            .zip(precisiones)
            .map(|((nombre, n), prec)| (nombre.to_string(), *n, prec, prec.bytes(*n)))
            .collect(),
        bytes_totales: bytes,
        presupuesto_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entrada(id: &str, hablante: &str, hash: u8, segundos: u64) -> EntradaCorpus {
        EntradaCorpus {
            id: id.into(),
            hablante: hablante.into(),
            texto: "La fiesta comienza ahora en la casa de Karen".into(),
            audio_sha256: format!("{hash:02x}").repeat(32),
            duracion_muestras: segundos * 48_000,
            frecuencia_muestreo: 48_000,
            idioma: "es-MX".into(),
            licencia: LicenciaCorpus::PropiaAutorizada,
            consentimiento: Consentimiento {
                grabacion: true,
                entrenamiento: true,
                clonacion: false,
                uso_comercial: true,
            },
        }
    }

    fn corpus_legal() -> ManifiestoCorpus {
        // 30 hablantes × 20 entradas × 30 s = 5 h exactas.
        let mut entradas = Vec::new();
        let mut h = 1u8;
        for hablante in 0..30 {
            for i in 0..20 {
                entradas.push(entrada(
                    &format!("e{hablante}-{i}"),
                    &format!("voz-{hablante}"),
                    h,
                    30,
                ));
                h = h.wrapping_add(1).max(1);
            }
        }
        // Hashes únicos garantizados por construcción (h cicla 1..=255
        // y hay 600 entradas: se rehacen únicos por índice).
        for (i, e) in entradas.iter_mut().enumerate() {
            e.audio_sha256 = format!("{:064x}", i + 1);
        }
        ManifiestoCorpus {
            nombre: "corpus-prueba".into(),
            version: 1,
            uso_comercial: true,
            entradas,
        }
    }

    #[test]
    fn sin_corpus_legal_no_hay_plan_ni_medicion() {
        let vacio = ManifiestoCorpus {
            nombre: "x".into(),
            version: 1,
            uso_comercial: false,
            entradas: vec![],
        };
        assert!(vacio.validar().is_err());
        assert!(
            plan_entrenamiento(&vacio, &ArquitecturaEditVoice::default(), 64_000_000, 1).is_err()
        );
        assert!(medir_inteligibilidad(&vacio, &[("hola".into(), "hola".into())]).is_err());
        // Licencia desconocida y sin consentimiento: motivos nombrados.
        let mut malo = corpus_legal();
        malo.entradas[0].licencia = LicenciaCorpus::Desconocida;
        malo.entradas[1].consentimiento.entrenamiento = false;
        malo.entradas[2].audio_sha256 = malo.entradas[3].audio_sha256.clone();
        let motivos = malo.validar().unwrap_err();
        assert!(
            motivos.iter().any(|m| m.contains("licencia desconocida")),
            "{motivos:?}"
        );
        assert!(
            motivos.iter().any(|m| m.contains("consentimiento")),
            "{motivos:?}"
        );
        assert!(
            motivos.iter().any(|m| m.contains("duplicado")),
            "{motivos:?}"
        );
    }

    #[test]
    fn corpus_legal_plan_y_particiones_disjuntas() {
        let corpus = corpus_legal();
        let resumen = corpus.validar().unwrap();
        assert_eq!(resumen.hablantes, 30);
        assert!((resumen.horas - 5.0).abs() < 1e-9, "{resumen:?}");
        assert!(resumen.cobertura_fonetica > 0.3);
        // Disjunción por hablante para cualquier semilla.
        for semilla in 0..20u64 {
            let mut vistas = std::collections::BTreeMap::new();
            for e in &corpus.entradas {
                let p = particion_de(&e.hablante, semilla);
                let anterior = vistas.entry(e.hablante.clone()).or_insert(p);
                assert_eq!(*anterior, p);
            }
        }
        // Encuentra una semilla con las tres particiones pobladas y
        // verifica el plan completo.
        let plan = (0..100u64)
            .find_map(|s| {
                plan_entrenamiento(&corpus, &ArquitecturaEditVoice::default(), 64_000_000, s).ok()
            })
            .expect("alguna semilla pobla las tres particiones");
        assert_eq!(plan.entradas_por_particion.iter().sum::<usize>(), 600);
        assert!(plan.pasos_estimados > 0);
        assert_eq!(plan.huella_corpus, corpus.huella());
        assert!(plan.frontera.contains("NOT_MEASURED"));
        // Corpus corto: abstención por horas, no plan fingido.
        let mut corto = corpus_legal();
        corto.entradas.truncate(60);
        let motivos = plan_entrenamiento(&corto, &ArquitecturaEditVoice::default(), 64_000_000, 1)
            .unwrap_err();
        assert!(motivos[0].contains("h mínimas"), "{motivos:?}");
    }

    #[test]
    fn wer_cer_medidos_solo_con_pares_legales() {
        let corpus = corpus_legal();
        let pares = vec![
            (
                "la fiesta comienza ahora".to_string(),
                "la fiesta comienza ahora".to_string(),
            ),
            (
                "el editor respira contigo".to_string(),
                "el editor respira conmigo".to_string(),
            ),
        ];
        let m = medir_inteligibilidad(&corpus, &pares).unwrap();
        assert_eq!(m.palabras_referencia, 8);
        assert!((m.wer - 0.125).abs() < 1e-12, "{m:?}");
        assert!(m.cer > 0.0 && m.cer < 0.2);
        assert!(medir_inteligibilidad(&corpus, &[]).is_err());
    }

    #[test]
    fn cuantizacion_int8_int4_ida_y_vuelta_medida() {
        // Pesos pseudoaleatorios deterministas en [-1,1] con outliers.
        let mut rng = crate::Rng::new(7);
        let pesos: Vec<f32> = (0..4096)
            .map(|i| {
                let v = rng.bipolar();
                if i % 997 == 0 { v * 8.0 } else { v }
            })
            .collect();
        let t8 = cuantizar(&pesos, PrecisionPeso::Int8).unwrap();
        let e8 = error_cuantizacion(&pesos, &t8);
        assert_eq!(e8.bytes, 4096 + 64 * 4);
        assert!(e8.snr_db > 30.0, "INT8 SNR {}", e8.snr_db);
        let t4 = cuantizar(&pesos, PrecisionPeso::Int4).unwrap();
        let e4 = error_cuantizacion(&pesos, &t4);
        assert_eq!(e4.bytes, 2048 + 64 * 4);
        assert!(
            e4.snr_db > 8.0 && e4.snr_db < e8.snr_db,
            "INT4 SNR {}",
            e4.snr_db
        );
        assert!(e4.max_abs > e8.max_abs);
        // Longitud impar en INT4 y FP16 ida y vuelta.
        let impar = vec![0.5f32, -0.25, 1.0];
        let t = cuantizar(&impar, PrecisionPeso::Int4).unwrap();
        assert_eq!(descuantizar(&t).len(), 3);
        let tf = cuantizar(&impar, PrecisionPeso::Fp16).unwrap();
        assert_eq!(descuantizar(&tf), impar);
        assert!(cuantizar(&[f32::NAN], PrecisionPeso::Int8).is_err());
        // Bytes del plan coinciden con el codec para un módulo.
        assert_eq!(PrecisionPeso::Int8.bytes(4096), e8.bytes as u64);
        assert_eq!(PrecisionPeso::Int4.bytes(4096), e4.bytes as u64);
    }

    #[test]
    fn plan_cuantizacion_cabe_o_se_abstiene() {
        let arq = ArquitecturaEditVoice::default();
        // Presupuesto amplio: plan selectivo histórico.
        let plan = plan_cuantizacion(&arq, 64_000_000).unwrap();
        assert_eq!(
            plan.bytes_totales,
            arq.bytes_cuantizado() + {
                // + escalas por grupo de los módulos INT8
                let p = arq.parametros();
                (p[0].1.div_ceil(64) + p[3].1.div_ceil(64)) * 4
            }
        );
        // Presupuesto justo: degrada y cabe.
        let justo = plan_cuantizacion(&arq, 12_000_000).unwrap();
        assert!(justo.bytes_totales <= 12_000_000, "{justo:?}");
        assert!(
            justo
                .modulos
                .iter()
                .any(|(_, _, p, _)| *p == PrecisionPeso::Int4)
        );
        // Imposible: abstención nombrada con el mínimo.
        let err = plan_cuantizacion(&arq, 1_000_000).unwrap_err();
        assert!(err.contains("ni todo INT4 cabe"), "{err}");
    }
}
