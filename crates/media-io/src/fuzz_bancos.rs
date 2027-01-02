//! Paquete 3 (arquitectura integral 2026-12-29): fuzz determinista de
//! parsers hostiles + corpus sintético gobernado por hash + bancos
//! p95/p99 con RSS y gate de regresión >10%.
//!
//! Hueco nº1 de la auditoría: cero fuzzing en parsers que abren
//! archivos hostiles. Este módulo es el harness, sin dependencias
//! nuevas (ni proptest ni libFuzzer: PRNG propio con semilla fija,
//! mutaciones reproducibles byte a byte en cualquier máquina).
//!
//! Contrato por caso: el parser devuelve `Ok` o un error *nombrado*
//! (mensaje no vacío); nunca pánico, nunca cuelgue acotado por el
//! tamaño de semilla, nunca asignación sin presupuesto declarada por
//! el propio parser. El harness usa `catch_unwind` solo para contar
//! y reproducir el caso exacto (semilla + mutación) en vez de abortar
//! la corrida entera; el gate exige `panicos == 0`.
//!
//! Corpus: semillas sintéticas generadas por código determinista
//! (sin vídeos, sin binarios en el árbol). Su identidad es el
//! SHA-256 registrado en `corpus/sintetico/manifest.json`; el test
//! de gobernanza regenera cada semilla y exige hash y tamaño
//! idénticos, con split fuzz/banco/holdout declarado por semilla.
//!
//! Banco: medición única en release, ≥30 repeticiones por defecto,
//! muestras crudas en ns dentro del JSON (nada de solo promedios),
//! mediana/p95/p99, RSS pico (VmHWM en Linux; `null` =
//! NOT_MEASURED en otras plataformas) y huella de máquina. El gate
//! compara p95 y RSS contra una base JSON anterior y bloquea si la
//! regresión supera el 10%.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;

use sha2::{Digest, Sha256};

use crate::{camara, ffv1, filmcraft_sniff, jpeg, motor, native_nal, native_tracks, png, reconocimiento};

/// Serializa el harness: silencia el hook de pánico durante la
/// corrida para que un hallazgo no inunde el log, y lo restaura.
static CERROJO: Mutex<()> = Mutex::new(());

// ---------------------------------------------------------------- PRNG

/// xorshift64*: determinista entre plataformas y versiones de Rust.
pub struct Prng(u64);

impl Prng {
    pub fn nuevo(semilla: u64) -> Self {
        Self(semilla | 1)
    }
    pub fn siguiente(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    pub fn bajo(&mut self, n: usize) -> usize {
        if n == 0 {
            return 0;
        }
        (self.siguiente() % n as u64) as usize
    }
    pub fn byte(&mut self) -> u8 {
        (self.siguiente() >> 56) as u8
    }
}

// ---------------------------------------------------------------- corpus

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Split {
    Fuzz,
    Banco,
    Holdout,
}

impl Split {
    pub fn nombre(self) -> &'static str {
        match self {
            Split::Fuzz => "fuzz",
            Split::Banco => "banco",
            Split::Holdout => "holdout",
        }
    }
}

pub struct Semilla {
    pub nombre: &'static str,
    pub formato: &'static str,
    pub split: Split,
    pub datos: Vec<u8>,
}

impl Semilla {
    pub fn sha256(&self) -> String {
        format!("{:x}", Sha256::digest(&self.datos))
    }
}

fn caja_mp4(tipo: &[u8; 4], cuerpo: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(8 + cuerpo.len());
    v.extend_from_slice(&((8 + cuerpo.len()) as u32).to_be_bytes());
    v.extend_from_slice(tipo);
    v.extend_from_slice(cuerpo);
    v
}

fn semilla_png() -> Vec<u8> {
    let (w, h) = (16u32, 16u32);
    let mut pix = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            pix.extend_from_slice(&[(x * 16) as u8, (y * 16) as u8, ((x + y) * 8) as u8, 255]);
        }
    }
    png::codificar(w, h, &pix, 4).expect("semilla PNG sintética válida")
}

fn semilla_wav() -> Vec<u8> {
    let muestras = 480usize; // 10 ms a 48 kHz, mono PCM16
    let datos = muestras * 2;
    let mut v = Vec::with_capacity(44 + datos);
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&((36 + datos) as u32).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes()); // PCM
    v.extend_from_slice(&1u16.to_le_bytes()); // mono
    v.extend_from_slice(&48_000u32.to_le_bytes());
    v.extend_from_slice(&96_000u32.to_le_bytes());
    v.extend_from_slice(&2u16.to_le_bytes());
    v.extend_from_slice(&16u16.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&(datos as u32).to_le_bytes());
    for i in 0..muestras {
        let s = ((i as f64 * 0.13).sin() * 12_000.0) as i16;
        v.extend_from_slice(&s.to_le_bytes());
    }
    v
}

fn semilla_mp4() -> Vec<u8> {
    let mut v = caja_mp4(b"ftyp", b"isom\0\0\0\0isomiso2avc1mp41");
    let mut mvhd = vec![0u8; 100];
    mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes()); // timescale
    mvhd[16..20].copy_from_slice(&2000u32.to_be_bytes()); // duración
    mvhd[80..84].copy_from_slice(&0x0001_0000u32.to_be_bytes()); // rate 1.0
    mvhd[96..100].copy_from_slice(&2u32.to_be_bytes()); // next track id
    let moov = caja_mp4(b"moov", &caja_mp4(b"mvhd", &mvhd));
    v.extend_from_slice(&moov);
    v.extend_from_slice(&caja_mp4(b"mdat", &[0u8; 64]));
    v
}

fn semilla_mkv() -> Vec<u8> {
    // EBML header + Segment con DocType matroska (cabecera mínima).
    let mut v = vec![
        0x1A, 0x45, 0xDF, 0xA3, 0x9F, // EBML, tamaño 31
        0x42, 0x86, 0x81, 0x01, // EBMLVersion 1
        0x42, 0xF7, 0x81, 0x01, // EBMLReadVersion 1
        0x42, 0xF2, 0x81, 0x04, // EBMLMaxIDLength 4
        0x42, 0xF3, 0x81, 0x08, // EBMLMaxSizeLength 8
        0x42, 0x82, 0x88, b'm', b'a', b't', b'r', b'o', b's', b'k', b'a',
        0x42, 0x87, 0x81, 0x04, // DocTypeVersion 4
        0x42, 0x85, 0x81, 0x02, // DocTypeReadVersion 2
    ];
    v.extend_from_slice(&[0x18, 0x53, 0x80, 0x67, 0xFF]); // Segment, tamaño desconocido
    v.extend_from_slice(&[0x15, 0x49, 0xA9, 0x66, 0x8B]); // Info, 11 bytes
    v.extend_from_slice(&[0x2A, 0xD7, 0xB1, 0x83, 0x0F, 0x42, 0x40]); // TimestampScale
    v.extend_from_slice(&[0x57, 0x41, 0x84, 0x00, 0x00, 0x00, 0x00]); // (relleno)
    v
}

fn semilla_jpeg() -> Vec<u8> {
    // SOI + APP0 JFIF + DQT + SOF0 8x8 gris + DHT mínimo + SOS.
    // Cabecera hostil-realista: el decodificador debe cerrar con
    // error nombrado o imagen, nunca pánico.
    let mut v = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
    v.extend_from_slice(b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
    v.extend_from_slice(&[0xFF, 0xDB, 0x00, 0x43, 0x00]);
    v.extend_from_slice(&[16u8; 64]);
    v.extend_from_slice(&[
        0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x08, 0x00, 0x08, 0x01, 0x01, 0x11, 0x00,
    ]);
    v.extend_from_slice(&[0xFF, 0xC4, 0x00, 0x1F, 0x00]);
    v.extend_from_slice(&[0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0]);
    v.extend_from_slice(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
    v.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00]);
    v.extend_from_slice(&[0x7F, 0xFF, 0xD9]);
    v
}

fn semilla_gif() -> Vec<u8> {
    let mut v = b"GIF89a".to_vec();
    v.extend_from_slice(&[8, 0, 8, 0, 0x70, 0, 0]); // LSD 8x8
    v.extend_from_slice(&[0x2C, 0, 0, 0, 0, 8, 0, 8, 0, 0, 2, 2, 0x44, 0x01, 0, 0x3B]);
    v
}

fn semilla_flac() -> Vec<u8> {
    let mut v = b"fLaC".to_vec();
    v.push(0x80); // último bloque, STREAMINFO
    v.extend_from_slice(&[0, 0, 34]);
    let mut info = [0u8; 34];
    info[0..2].copy_from_slice(&4096u16.to_be_bytes());
    info[2..4].copy_from_slice(&4096u16.to_be_bytes());
    // 48 kHz, 2 canales, 16 bps, 48000 muestras (empaquetado FLAC).
    let packed: u64 = (48_000u64 << 44) | (1u64 << 41) | (15u64 << 36) | 48_000;
    info[10..18].copy_from_slice(&packed.to_be_bytes());
    v.extend_from_slice(&info);
    v.extend_from_slice(&[0xFF, 0xF8, 0x69, 0x18, 0, 0, 0, 0]);
    v
}

fn semilla_nal_avc() -> Vec<u8> {
    // Length-prefixed (4 bytes): SPS, PPS, IDR truncado a propósito
    // en el último byte útil; el framing debe aceptarlo o nombrar.
    let mut v = Vec::new();
    for nal in [
        &[0x67, 100, 0, 40, 0xAC, 0x2B, 0x40, 0x78, 0x02, 0x27, 0xE5, 0x84][..],
        &[0x68, 0xEB, 0xE3, 0xCB, 0x22, 0xC0][..],
        &[0x65, 0x88, 0x84, 0x00, 0x33, 0xFF][..],
    ] {
        v.extend_from_slice(&(nal.len() as u32).to_be_bytes());
        v.extend_from_slice(nal);
    }
    v
}

fn semilla_avcc() -> Vec<u8> {
    let mut v = vec![1, 100, 0, 40, 0xFF, 0xE1];
    let sps: &[u8] = &[0x67, 100, 0, 40, 0xAC, 0x2B, 0x40, 0x78, 0x02, 0x27, 0xE5, 0x84];
    let pps: &[u8] = &[0x68, 0xEB, 0xE3, 0xCB, 0x22, 0xC0];
    v.extend_from_slice(&(sps.len() as u16).to_be_bytes());
    v.extend_from_slice(sps);
    v.push(1);
    v.extend_from_slice(&(pps.len() as u16).to_be_bytes());
    v.extend_from_slice(pps);
    v
}

fn semilla_y4m() -> Vec<u8> {
    let mut v = b"YUV4MPEG2 W16 H16 F25:1 Ip A1:1 C420jpeg\nFRAME\n".to_vec();
    v.extend_from_slice(&[128u8; 16 * 16]);
    v.extend_from_slice(&[128u8; 8 * 8 * 2]);
    v
}

fn semilla_mp3() -> Vec<u8> {
    let mut v = b"ID3\x03\x00\x00\x00\x00\x00\x21".to_vec();
    v.extend_from_slice(b"TIT2\0\0\0\x0D\0\0\0sintetico\0\0\0\0");
    v.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x00]); // frame MPEG1 L3 128k 44.1k
    v.extend_from_slice(&[0u8; 200]);
    v
}

fn semilla_avi() -> Vec<u8> {
    let mut v = Vec::new();
    let cuerpo = b"AVI LIST\0\0\0\0hdrlavih8\0\0\0\0\0\0\0";
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&(cuerpo.len() as u32).to_le_bytes());
    v.extend_from_slice(cuerpo);
    v
}

fn semilla_tiff() -> Vec<u8> {
    let mut v = b"II*\0\x08\0\0\0".to_vec();
    v.extend_from_slice(&2u16.to_le_bytes()); // 2 entradas IFD
    v.extend_from_slice(&[0x00, 0x01, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00]);
    v.extend_from_slice(&[0x01, 0x01, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00]);
    v.extend_from_slice(&0u32.to_le_bytes());
    v
}

fn semilla_ffv1() -> Vec<u8> {
    // Paquete crudo determinista: el decodificador v0/1 lee
    // Parameters del primer keyframe; debe nombrar la abstención.
    let mut prng = Prng::nuevo(0xFF71);
    (0..256).map(|_| prng.byte()).collect()
}

fn semilla_basura() -> Vec<u8> {
    let mut prng = Prng::nuevo(0xB45_0A);
    (0..512).map(|_| prng.byte()).collect()
}

/// Corpus completo. El orden es parte del manifiesto.
pub fn corpus() -> Vec<Semilla> {
    vec![
        Semilla { nombre: "png-16x16", formato: "png", split: Split::Banco, datos: semilla_png() },
        Semilla { nombre: "wav-pcm16-48k", formato: "wav", split: Split::Banco, datos: semilla_wav() },
        Semilla { nombre: "mp4-ftyp-moov", formato: "mp4", split: Split::Fuzz, datos: semilla_mp4() },
        Semilla { nombre: "mkv-ebml", formato: "mkv", split: Split::Fuzz, datos: semilla_mkv() },
        Semilla { nombre: "jpeg-cabecera", formato: "jpeg", split: Split::Fuzz, datos: semilla_jpeg() },
        Semilla { nombre: "gif89a-8x8", formato: "gif", split: Split::Holdout, datos: semilla_gif() },
        Semilla { nombre: "flac-streaminfo", formato: "flac", split: Split::Holdout, datos: semilla_flac() },
        Semilla { nombre: "nal-avc-largo", formato: "h264", split: Split::Fuzz, datos: semilla_nal_avc() },
        Semilla { nombre: "avcc-config", formato: "h264", split: Split::Fuzz, datos: semilla_avcc() },
        Semilla { nombre: "y4m-16x16", formato: "y4m", split: Split::Banco, datos: semilla_y4m() },
        Semilla { nombre: "mp3-id3", formato: "mp3", split: Split::Holdout, datos: semilla_mp3() },
        Semilla { nombre: "avi-riff", formato: "avi", split: Split::Holdout, datos: semilla_avi() },
        Semilla { nombre: "tiff-ifd", formato: "tiff", split: Split::Holdout, datos: semilla_tiff() },
        Semilla { nombre: "ffv1-paquete", formato: "ffv1", split: Split::Fuzz, datos: semilla_ffv1() },
        Semilla { nombre: "basura-512", formato: "desconocido", split: Split::Fuzz, datos: semilla_basura() },
    ]
}

/// Manifiesto gobernado: identidad por hash, sin binarios ni vídeos.
pub fn manifiesto_json() -> String {
    let semillas: Vec<_> = corpus()
        .iter()
        .map(|s| {
            serde_json::json!({
                "nombre": s.nombre,
                "formato": s.formato,
                "split": s.split.nombre(),
                "bytes": s.datos.len(),
                "sha256": s.sha256(),
                "origen": "sintetico-determinista (fuzz_bancos::corpus)",
            })
        })
        .collect();
    serde_json::to_string_pretty(&serde_json::json!({
        "corpus": "sintetico",
        "version": 1,
        "regla": "regenerar con fuzz_bancos::corpus() debe reproducir bytes y sha256 exactos; ningun video ni binario en el arbol",
        "semillas": semillas,
    }))
    .expect("manifiesto serializable")
}

// ---------------------------------------------------------------- mutación

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mutacion {
    Prefijo(usize),
    Volteo { pos: usize, mascara: u8 },
    CampoLongitud { pos: usize, valor: u32, grande: bool },
    Relleno { pos: usize, largo: usize, byte: u8 },
    TruncarYVoltear { largo: usize, pos: usize, mascara: u8 },
}

impl Mutacion {
    pub fn aplicar(&self, semilla: &[u8]) -> Vec<u8> {
        match *self {
            Mutacion::Prefijo(n) => semilla[..n.min(semilla.len())].to_vec(),
            Mutacion::Volteo { pos, mascara } => {
                let mut v = semilla.to_vec();
                if pos < v.len() {
                    v[pos] ^= mascara;
                }
                v
            }
            Mutacion::CampoLongitud { pos, valor, grande } => {
                let mut v = semilla.to_vec();
                let bytes = if grande { valor.to_be_bytes() } else { valor.to_le_bytes() };
                for (i, b) in bytes.iter().enumerate() {
                    if pos + i < v.len() {
                        v[pos + i] = *b;
                    }
                }
                v
            }
            Mutacion::Relleno { pos, largo, byte } => {
                let mut v = semilla.to_vec();
                for i in 0..largo {
                    if pos + i < v.len() {
                        v[pos + i] = byte;
                    }
                }
                v
            }
            Mutacion::TruncarYVoltear { largo, pos, mascara } => {
                let mut v = semilla[..largo.min(semilla.len())].to_vec();
                if pos < v.len() {
                    v[pos] ^= mascara;
                }
                v
            }
        }
    }
}

/// Plan de mutaciones determinista para una semilla: todos los
/// prefijos (frontera de truncado) + `mutaciones` mutaciones PRNG.
pub fn plan(semilla: &[u8], mutaciones: usize, semilla_prng: u64) -> Vec<Mutacion> {
    let mut plan: Vec<Mutacion> = (0..=semilla.len()).map(Mutacion::Prefijo).collect();
    let mut prng = Prng::nuevo(semilla_prng);
    let n = semilla.len().max(1);
    for _ in 0..mutaciones {
        plan.push(match prng.bajo(5) {
            0 => Mutacion::Volteo { pos: prng.bajo(n), mascara: prng.byte() | 1 },
            1 => Mutacion::CampoLongitud {
                pos: prng.bajo(n),
                valor: [0, 1, 0x7FFF_FFFF, 0xFFFF_FFFF, 0x0100_0000][prng.bajo(5)],
                grande: prng.bajo(2) == 0,
            },
            2 => Mutacion::Relleno {
                pos: prng.bajo(n),
                largo: 1 + prng.bajo(32),
                byte: [0x00, 0xFF, 0x41][prng.bajo(3)],
            },
            3 => Mutacion::TruncarYVoltear {
                largo: prng.bajo(n + 1),
                pos: prng.bajo(n),
                mascara: prng.byte() | 1,
            },
            _ => Mutacion::Volteo { pos: prng.bajo(n.min(64)), mascara: 0xFF },
        });
    }
    plan
}

// ---------------------------------------------------------------- harness

#[derive(Debug, Default, Clone)]
pub struct Conteo {
    pub casos: usize,
    pub ok: usize,
    pub error_nombrado: usize,
    pub error_sin_nombre: usize,
    pub panicos: usize,
    /// Primeros hallazgos reproducibles: `semilla/mutación/parser`.
    pub hallazgos: Vec<String>,
}

impl Conteo {
    fn registrar(&mut self, resultado: Resultado, contexto: &str) {
        self.casos += 1;
        match resultado {
            Resultado::Ok => self.ok += 1,
            Resultado::ErrorNombrado => self.error_nombrado += 1,
            Resultado::ErrorSinNombre => {
                self.error_sin_nombre += 1;
                if self.hallazgos.len() < 16 {
                    self.hallazgos.push(format!("{contexto}: error sin nombre"));
                }
            }
            Resultado::Panico => {
                self.panicos += 1;
                if self.hallazgos.len() < 16 {
                    self.hallazgos.push(format!("{contexto}: PANICO"));
                }
            }
        }
    }
    pub fn limpio(&self) -> bool {
        self.panicos == 0 && self.error_sin_nombre == 0
    }
    pub fn a_json(&self) -> serde_json::Value {
        serde_json::json!({
            "casos": self.casos, "ok": self.ok,
            "error_nombrado": self.error_nombrado,
            "error_sin_nombre": self.error_sin_nombre,
            "panicos": self.panicos,
            "hallazgos": self.hallazgos,
        })
    }
}

enum Resultado {
    Ok,
    ErrorNombrado,
    ErrorSinNombre,
    Panico,
}

fn clasificar<T, E: std::fmt::Display>(r: Result<T, E>) -> Resultado {
    match r {
        Ok(_) => Resultado::Ok,
        Err(e) if !e.to_string().trim().is_empty() => Resultado::ErrorNombrado,
        Err(_) => Resultado::ErrorSinNombre,
    }
}

fn correr<F: FnOnce() -> Resultado>(f: F) -> Resultado {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(_) => Resultado::Panico,
    }
}

/// Parsers en memoria sobre bytes hostiles. Todos contra todas las
/// semillas mutadas: un MP4 mutado también entra al decoder PNG.
fn parsers_bytes(datos: &[u8], es_ffv1: bool, conteo: &mut Conteo, ctx: &str) {
    conteo.registrar(
        correr(|| match filmcraft_sniff::identify(datos) {
            Some(_) => Resultado::Ok,
            None => Resultado::ErrorNombrado, // abstención por firma
        }),
        &format!("{ctx}/sniff"),
    );
    conteo.registrar(correr(|| clasificar(png::png_decodificar_rgba(datos))), &format!("{ctx}/png"));
    conteo.registrar(correr(|| clasificar(jpeg::jpeg_decodificar_rgb(datos))), &format!("{ctx}/jpeg"));
    for (codec, nombre) in [(native_nal::Codec::Avc, "avc"), (native_nal::Codec::Hevc, "hevc")] {
        for ancho in [1usize, 2, 4] {
            conteo.registrar(
                correr(|| clasificar(native_nal::length_prefixed(codec, datos, ancho))),
                &format!("{ctx}/nal-{nombre}-{ancho}"),
            );
        }
        conteo.registrar(
            correr(|| clasificar(native_nal::configuration(codec, datos))),
            &format!("{ctx}/config-{nombre}"),
        );
    }
    conteo.registrar(correr(|| clasificar(native_nal::avc_sps_identity(datos))), &format!("{ctx}/sps"));
    conteo.registrar(correr(|| clasificar(native_nal::rbsp(datos))), &format!("{ctx}/rbsp"));
    conteo.registrar(
        correr(|| {
            let mut bits = native_nal::Bits::new(datos);
            for _ in 0..64 {
                match bits.ue() {
                    Ok(_) => {}
                    Err(e) => return clasificar::<(), _>(Err(e)),
                }
                match bits.se() {
                    Ok(_) => {}
                    Err(e) => return clasificar::<(), _>(Err(e)),
                }
            }
            Resultado::Ok
        }),
        &format!("{ctx}/bits"),
    );
    if es_ffv1 {
        // FFV1 solo sobre su semilla: leer_parametros no tiene
        // presupuesto de iteraciones declarado frente a basura
        // arbitraria de otros formatos (frontera documentada).
        conteo.registrar(
            correr(|| clasificar(ffv1::DecodificadorFfv1::nuevo(16, 16, datos))),
            &format!("{ctx}/ffv1-extradata"),
        );
        conteo.registrar(
            correr(|| {
                let mut dec = match ffv1::DecodificadorFfv1::nuevo(16, 16, &[]) {
                    Ok(d) => d,
                    Err(e) => return clasificar::<(), _>(Err(e)),
                };
                clasificar(dec.decodificar(datos))
            }),
            &format!("{ctx}/ffv1-cuadro"),
        );
    }
}

/// Parsers que abren archivo: reconocer, cámara, pistas ISO-BMFF y
/// probe nativo. Escribe el caso en un temporal reutilizado.
fn parsers_archivo(ruta: &std::path::Path, conteo: &mut Conteo, ctx: &str) {
    conteo.registrar(correr(|| clasificar(reconocimiento::reconocer(ruta))), &format!("{ctx}/reconocer"));
    conteo.registrar(correr(|| clasificar(camara::inspeccionar(ruta))), &format!("{ctx}/camara"));
    conteo.registrar(correr(|| clasificar(native_tracks::inspect(ruta))), &format!("{ctx}/pistas"));
    conteo.registrar(
        correr(|| match motor::probe_nativo(ruta) {
            Ok(_) => Resultado::Ok,
            Err(a) if !a.motivo.trim().is_empty() => Resultado::ErrorNombrado,
            Err(_) => Resultado::ErrorSinNombre,
        }),
        &format!("{ctx}/probe"),
    );
}

pub struct InformeFuzz {
    pub bytes: Conteo,
    pub archivo: Conteo,
    pub mutaciones_por_semilla: usize,
}

impl InformeFuzz {
    pub fn a_json(&self) -> serde_json::Value {
        serde_json::json!({
            "mutaciones_por_semilla": self.mutaciones_por_semilla,
            "semillas": corpus().len(),
            "bytes": self.bytes.a_json(),
            "archivo": self.archivo.a_json(),
            "limpio": self.bytes.limpio() && self.archivo.limpio(),
        })
    }
}

/// Corrida completa determinista. `archivo_cada`: submuestreo del
/// plan para parsers de archivo (1 = todos los prefijos+mutaciones).
pub fn correr_fuzz(mutaciones_por_semilla: usize, archivo_cada: usize) -> InformeFuzz {
    let _guardia = CERROJO.lock().unwrap_or_else(|e| e.into_inner());
    let hook_previo = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let informe = correr_fuzz_interno(mutaciones_por_semilla, archivo_cada.max(1));
    std::panic::set_hook(hook_previo);
    informe
}

fn correr_fuzz_interno(mutaciones_por_semilla: usize, archivo_cada: usize) -> InformeFuzz {
    let mut bytes = Conteo::default();
    let mut archivo = Conteo::default();
    let temporal: PathBuf = std::env::temp_dir().join(format!(
        "edit-fuzz-hostil-{}.bin",
        std::process::id()
    ));
    for (i, semilla) in corpus().iter().enumerate() {
        let plan = plan(&semilla.datos, mutaciones_por_semilla, 0xED17_0000 + i as u64);
        for (j, mutacion) in plan.iter().enumerate() {
            let datos = mutacion.aplicar(&semilla.datos);
            let ctx = format!("{}/{mutacion:?}", semilla.nombre);
            parsers_bytes(&datos, semilla.formato == "ffv1", &mut bytes, &ctx);
            if j % archivo_cada == 0 {
                if std::fs::write(&temporal, &datos).is_ok() {
                    parsers_archivo(&temporal, &mut archivo, &ctx);
                }
            }
        }
    }
    let _ = std::fs::remove_file(&temporal);
    InformeFuzz { bytes, archivo, mutaciones_por_semilla }
}

// ---------------------------------------------------------------- banco

/// Percentil nearest-rank sobre muestras ordenadas (ns).
pub fn percentil(muestras_ordenadas: &[u64], p: f64) -> u64 {
    if muestras_ordenadas.is_empty() {
        return 0;
    }
    let rango = (p / 100.0 * muestras_ordenadas.len() as f64).ceil() as usize;
    muestras_ordenadas[rango.saturating_sub(1).min(muestras_ordenadas.len() - 1)]
}

/// RSS pico del proceso en KiB (VmHWM). `None` = NOT_MEASURED.
pub fn rss_pico_kib() -> Option<u64> {
    let estado = std::fs::read_to_string("/proc/self/status").ok()?;
    estado.lines().find_map(|l| {
        l.strip_prefix("VmHWM:")?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    })
}

pub struct Banco {
    pub nombre: &'static str,
    pub muestras_ns: Vec<u64>,
    pub rss_pico_kib: Option<u64>,
}

impl Banco {
    pub fn mediana_ns(&self) -> u64 {
        let mut m = self.muestras_ns.clone();
        m.sort_unstable();
        percentil(&m, 50.0)
    }
    pub fn p95_ns(&self) -> u64 {
        let mut m = self.muestras_ns.clone();
        m.sort_unstable();
        percentil(&m, 95.0)
    }
    pub fn p99_ns(&self) -> u64 {
        let mut m = self.muestras_ns.clone();
        m.sort_unstable();
        percentil(&m, 99.0)
    }
    pub fn a_json(&self) -> serde_json::Value {
        serde_json::json!({
            "nombre": self.nombre,
            "repeticiones": self.muestras_ns.len(),
            "muestras_ns": self.muestras_ns,
            "mediana_ns": self.mediana_ns(),
            "p95_ns": self.p95_ns(),
            "p99_ns": self.p99_ns(),
            "rss_pico_kib": self.rss_pico_kib,
        })
    }
}

fn medir<F: FnMut()>(nombre: &'static str, repeticiones: usize, mut f: F) -> Banco {
    for _ in 0..3 {
        f(); // calentamiento, no medido
    }
    let mut muestras = Vec::with_capacity(repeticiones);
    for _ in 0..repeticiones {
        let inicio = Instant::now();
        f();
        muestras.push(inicio.elapsed().as_nanos() as u64);
    }
    Banco { nombre, muestras_ns: muestras, rss_pico_kib: rss_pico_kib() }
}

/// Bancos sobre el split banco/holdout del corpus sintético:
/// reconocimiento y probe (archivo), decodificación PNG, sniff y
/// framing NAL (memoria). Latencia por operación completa.
pub fn correr_bancos(repeticiones: usize) -> Vec<Banco> {
    let repeticiones = repeticiones.max(1);
    let semillas = corpus();
    let buscar = |nombre: &str| {
        semillas
            .iter()
            .find(|s| s.nombre == nombre)
            .map(|s| s.datos.clone())
            .unwrap_or_default()
    };
    let png_datos = buscar("png-16x16");
    let nal_datos = buscar("nal-avc-largo");
    let temporal = std::env::temp_dir().join(format!("edit-banco-{}.wav", std::process::id()));
    let _ = std::fs::write(&temporal, buscar("wav-pcm16-48k"));
    let ruta = temporal.clone();
    let bancos = vec![
        medir("reconocer-wav", repeticiones, || {
            let _ = reconocimiento::reconocer(&ruta);
        }),
        medir("probe-nativo-wav", repeticiones, || {
            let _ = motor::probe_nativo(&ruta);
        }),
        medir("png-decodificar-16x16", repeticiones, || {
            let _ = png::png_decodificar_rgba(&png_datos);
        }),
        medir("sniff-identify", repeticiones, || {
            let _ = filmcraft_sniff::identify(&png_datos);
        }),
        medir("nal-length-prefixed-avc", repeticiones, || {
            let _ = native_nal::length_prefixed(native_nal::Codec::Avc, &nal_datos, 4);
        }),
    ];
    let _ = std::fs::remove_file(&temporal);
    bancos
}

pub fn huella_maquina() -> serde_json::Value {
    serde_json::json!({
        "so": std::env::consts::OS,
        "arquitectura": std::env::consts::ARCH,
        "cpus": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0),
        "perfil": if cfg!(debug_assertions) { "debug" } else { "release" },
    })
}

pub fn bancos_json(bancos: &[Banco]) -> serde_json::Value {
    serde_json::json!({
        "banco": "p95-p99-latencia-rss",
        "version": 1,
        "maquina": huella_maquina(),
        "rss": if rss_pico_kib().is_some() { "VmHWM /proc/self/status" } else { "NOT_MEASURED" },
        "resultados": bancos.iter().map(|b| b.a_json()).collect::<Vec<_>>(),
    })
}

/// Gate de regresión: p95 o RSS pico >10% sobre la base bloquea.
/// Devuelve la lista de regresiones (vacía = pasa). Bancos ausentes
/// en la base se nombran, no se inventan.
pub fn regresiones(base: &serde_json::Value, actual: &serde_json::Value) -> Vec<String> {
    let mut salida = Vec::new();
    let (Some(base_r), Some(actual_r)) = (
        base["resultados"].as_array(),
        actual["resultados"].as_array(),
    ) else {
        return vec!["base o actual sin resultados: gate no comparable".into()];
    };
    for b in base_r {
        let nombre = b["nombre"].as_str().unwrap_or("?");
        let Some(a) = actual_r.iter().find(|a| a["nombre"].as_str() == Some(nombre)) else {
            salida.push(format!("{nombre}: ausente en la corrida actual"));
            continue;
        };
        for (campo, etiqueta) in [("p95_ns", "p95"), ("rss_pico_kib", "RSS pico")] {
            if let (Some(bv), Some(av)) = (b[campo].as_u64(), a[campo].as_u64()) {
                if bv > 0 && av as f64 > bv as f64 * 1.10 {
                    salida.push(format!(
                        "{nombre}: {etiqueta} {av} supera la base {bv} en {:.1}% (>10%)",
                        (av as f64 / bv as f64 - 1.0) * 100.0
                    ));
                }
            }
        }
    }
    salida
}
