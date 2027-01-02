//! Perfil nativo de imagen: Y4M progresivo BT.709 rango limitado.
//!
//! Perfil base histórico: 8-bit 4:2:0 (`C420`/`C420jpeg`), identidad
//! bit a bit. Perfil extendido (conform propio, declarado): 8-bit
//! 4:2:2 (`C422`), 10-bit 4:2:0 (`C420p10`) y 10-bit 4:2:2
//! (`C422p10`), muestras u16 LE en los 10 bits bajos. Todo lector
//! entrega el fotograma canónico del editor (8-bit 4:2:0 centrado,
//! `W·H·3/2` bytes): el conform vive aquí y ningún consumidor
//! reinterpreta planos. Conversión declarada:
//! - 10→8 bit: `(v+2)>>2` (el rango limitado 10-bit es 4× el de
//!   8-bit: 64↔16, 940↔235, 512↔128, 960↔240; exacto en múltiplos
//!   de 4, error ≤ 2 niveles de 10-bit al volver).
//! - 4:2:2→4:2:0: croma co-sitiado a la izquierda y por fila pasa a
//!   centrado con filtro horizontal [3,1]/4 y vertical [1,1]/2 en
//!   la profundidad de origen, borde replicado.
//! - Expansión (salida en perfil extendido): 8→10 bit `v<<2`
//!   exacto; 4:2:0→4:2:2 replica filas de croma (la ida/vuelta de
//!   croma no es identidad: se mide, no se finge).
//! Paquete C (2026-12-29) cierra C1/C2: entrada 4:4:4, mono y
//! 12/14/16-bit (4:2:0/4:2:2/4:4:4) con el mismo conform declarado
//! (croma 4:4:4→4:2:0 caja 2×2 en la profundidad de origen; mono
//! croma neutro 128; profundidad `(v+2^(s-1))>>s`, anclas de rango
//! limitado exactas), rango completo declarado
//! (`XCOLORRANGE=FULL`) conformado a limitado con la conversión
//! declarada (luma 0..máx→16..235, croma centro±112, en la
//! profundidad de origen), PAR≠1:1 conformado a píxel cuadrado por
//! remuestreo horizontal bilineal y dimensiones impares con borde
//! replicado a par. Cada conform queda nombrado en `Y4m::conform`:
//! nunca se reinterpreta en silencio. Abstenciones declaradas:
//! entrelazado, >8K, >120 fps y muestras fuera de la profundidad
//! declarada al leer el fotograma.
use douno_core::{Result, SR};
use std::{
    fs::File,
    io::{BufRead, BufReader, Read, Seek, SeekFrom, Write},
    path::Path,
};
const MAX_PIXELS: usize = 7680 * 4320;
const MAX_SECONDS: u64 = 1800;
fn line(r: &mut impl BufRead) -> Result<Vec<u8>> {
    let mut s = Vec::new();
    let n = (&mut *r).take(1024).read_until(b'\n', &mut s)?;
    if n > 0 && !s.ends_with(b"\n") {
        return Err("invalid or oversized Y4M header".into());
    }
    Ok(s)
}

/// Perfil de imagen Y4M del motor nativo. Enumeración canónica:
/// catálogo y superficies derivan de aquí.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PerfilY4m {
    /// 8-bit 4:2:0 centrado: el perfil histórico, identidad exacta.
    #[default]
    Base420,
    /// 8-bit 4:2:2: conform de croma al canónico.
    Extendido422,
    /// 10-bit 4:2:0: conform de profundidad al canónico.
    Extendido420Diez,
    /// 10-bit 4:2:2: conform de croma y profundidad.
    Extendido422Diez,
    /// 8-bit 4:4:4: conform de croma caja 2×2.
    Completo444,
    /// 10-bit 4:4:4.
    Completo444Diez,
    /// 12-bit 4:2:0.
    Profundo420Doce,
    /// 12-bit 4:2:2.
    Profundo422Doce,
    /// 12-bit 4:4:4.
    Completo444Doce,
    /// 14-bit 4:2:0.
    Profundo420Catorce,
    /// 14-bit 4:2:2.
    Profundo422Catorce,
    /// 14-bit 4:4:4.
    Completo444Catorce,
    /// 16-bit 4:2:0.
    Profundo420Dieciseis,
    /// 16-bit 4:2:2.
    Profundo422Dieciseis,
    /// 16-bit 4:4:4.
    Completo444Dieciseis,
    /// Mono 8-bit: croma neutro declarado.
    Mono,
    /// Mono 12-bit.
    MonoDoce,
}

/// Submuestreo de croma del perfil.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sub {
    S420,
    S422,
    S444,
    Mono,
}
impl PerfilY4m {
    /// Catálogo de salida histórico (4): la superficie de entrega
    /// no crece en silencio; la entrada acepta `TODOS_ENTRADA`.
    pub const TODOS: [Self; 4] = [
        Self::Base420,
        Self::Extendido422,
        Self::Extendido420Diez,
        Self::Extendido422Diez,
    ];
    /// Todo perfil que la entrada reconoce y conforma (C1).
    pub const TODOS_ENTRADA: [Self; 17] = [
        Self::Base420,
        Self::Extendido422,
        Self::Extendido420Diez,
        Self::Extendido422Diez,
        Self::Completo444,
        Self::Completo444Diez,
        Self::Profundo420Doce,
        Self::Profundo422Doce,
        Self::Completo444Doce,
        Self::Profundo420Catorce,
        Self::Profundo422Catorce,
        Self::Completo444Catorce,
        Self::Profundo420Dieciseis,
        Self::Profundo422Dieciseis,
        Self::Completo444Dieciseis,
        Self::Mono,
        Self::MonoDoce,
    ];
    /// Etiqueta `C…` de cabecera Y4M (detalle técnico).
    pub fn etiqueta(self) -> &'static str {
        match self {
            Self::Base420 => "C420jpeg",
            Self::Extendido422 => "C422",
            Self::Extendido420Diez => "C420p10",
            Self::Extendido422Diez => "C422p10",
            Self::Completo444 => "C444",
            Self::Completo444Diez => "C444p10",
            Self::Profundo420Doce => "C420p12",
            Self::Profundo422Doce => "C422p12",
            Self::Completo444Doce => "C444p12",
            Self::Profundo420Catorce => "C420p14",
            Self::Profundo422Catorce => "C422p14",
            Self::Completo444Catorce => "C444p14",
            Self::Profundo420Dieciseis => "C420p16",
            Self::Profundo422Dieciseis => "C422p16",
            Self::Completo444Dieciseis => "C444p16",
            Self::Mono => "Cmono",
            Self::MonoDoce => "Cmono12",
        }
    }
    /// Nombre canónico para CLI/journal (sin jerga de códec en la
    /// superficie principal; esto es el detalle avanzado).
    pub fn nombre(self) -> &'static str {
        match self {
            Self::Base420 => "base",
            Self::Extendido422 => "color-detallado",
            Self::Extendido420Diez => "profundidad-alta",
            Self::Extendido422Diez => "color-y-profundidad",
            Self::Completo444 => "color-completo",
            Self::Completo444Diez => "color-completo-profundo",
            Self::Profundo420Doce => "profundidad-12",
            Self::Profundo422Doce => "color-detallado-12",
            Self::Completo444Doce => "color-completo-12",
            Self::Profundo420Catorce => "profundidad-14",
            Self::Profundo422Catorce => "color-detallado-14",
            Self::Completo444Catorce => "color-completo-14",
            Self::Profundo420Dieciseis => "profundidad-16",
            Self::Profundo422Dieciseis => "color-detallado-16",
            Self::Completo444Dieciseis => "color-completo-16",
            Self::Mono => "blanco-y-negro",
            Self::MonoDoce => "blanco-y-negro-12",
        }
    }
    pub fn desde_nombre(texto: &str) -> Result<Self> {
        Self::TODOS_ENTRADA
            .into_iter()
            .find(|p| p.nombre() == texto || p.etiqueta().eq_ignore_ascii_case(texto))
            .ok_or_else(|| {
                format!(
                    "perfil desconocido {texto:?}: usa base, color-detallado, \
                     profundidad-alta, color-y-profundidad o una etiqueta C… declarada"
                )
                .into()
            })
    }
    /// Qué significa para quien edita, sin jerga.
    pub fn descripcion_editor(self) -> &'static str {
        match self {
            Self::Base420 => "el formato de trabajo de siempre",
            Self::Extendido422 => "más detalle de color, como graban muchas cámaras",
            Self::Extendido420Diez => "más niveles de tono, para corregir sin bandas",
            Self::Extendido422Diez => "más detalle de color y más niveles de tono",
            Self::Completo444
            | Self::Completo444Diez
            | Self::Completo444Doce
            | Self::Completo444Catorce
            | Self::Completo444Dieciseis => {
                "color completo en cada píxel, como el material de acabado"
            }
            Self::Mono | Self::MonoDoce => "blanco y negro, sin color",
            _ => "más niveles de tono, para corregir sin bandas",
        }
    }
    pub fn es_extendido(self) -> bool {
        self != Self::Base420
    }
    fn diez_bits(self) -> bool {
        self.bits() == 10
    }
    /// Profundidad declarada del perfil.
    pub fn bits(self) -> u32 {
        match self {
            Self::Base420 | Self::Extendido422 | Self::Completo444 | Self::Mono => 8,
            Self::Extendido420Diez | Self::Extendido422Diez | Self::Completo444Diez => 10,
            Self::Profundo420Doce
            | Self::Profundo422Doce
            | Self::Completo444Doce
            | Self::MonoDoce => 12,
            Self::Profundo420Catorce | Self::Profundo422Catorce | Self::Completo444Catorce => 14,
            Self::Profundo420Dieciseis
            | Self::Profundo422Dieciseis
            | Self::Completo444Dieciseis => 16,
        }
    }
    fn sub(self) -> Sub {
        match self {
            Self::Base420
            | Self::Extendido420Diez
            | Self::Profundo420Doce
            | Self::Profundo420Catorce
            | Self::Profundo420Dieciseis => Sub::S420,
            Self::Extendido422
            | Self::Extendido422Diez
            | Self::Profundo422Doce
            | Self::Profundo422Catorce
            | Self::Profundo422Dieciseis => Sub::S422,
            Self::Completo444
            | Self::Completo444Diez
            | Self::Completo444Doce
            | Self::Completo444Catorce
            | Self::Completo444Dieciseis => Sub::S444,
            Self::Mono | Self::MonoDoce => Sub::Mono,
        }
    }
    fn bytes_muestra(self) -> usize {
        if self.bits() > 8 { 2 } else { 1 }
    }
    /// Dimensiones de un plano de croma (techo en impares).
    fn dims_croma(self, w: usize, h: usize) -> (usize, usize) {
        match self.sub() {
            Sub::S420 => (w.div_ceil(2), h.div_ceil(2)),
            Sub::S422 => (w.div_ceil(2), h),
            Sub::S444 => (w, h),
            Sub::Mono => (0, 0),
        }
    }
    /// Bytes de un fotograma crudo en este perfil.
    pub fn bytes_fotograma(self, w: usize, h: usize) -> usize {
        let (cw, ch) = self.dims_croma(w, h);
        (w * h + 2 * cw * ch) * self.bytes_muestra()
    }
    fn desde_etiqueta(tag: &str) -> Option<Self> {
        if tag == "C420" || tag == "C420jpeg" {
            return Some(Self::Base420);
        }
        Self::TODOS_ENTRADA
            .into_iter()
            .find(|p| p.etiqueta() == tag)
    }
}

fn muestra(crudo: &[u8], perfil: PerfilY4m, i: usize) -> Result<u32> {
    let bits = perfil.bits();
    if bits > 8 {
        let v = u32::from(u16::from_le_bytes([crudo[2 * i], crudo[2 * i + 1]]));
        let max = (1u32 << bits) - 1;
        if v > max {
            return Err(format!(
                "abstención de motor: muestra de {bits}-bit fuera de rango ({v} > {max}); \
                 el material no sigue el perfil declarado"
            )
            .into());
        }
        Ok(v)
    } else {
        Ok(u32::from(crudo[i]))
    }
}
fn a_ocho(perfil: PerfilY4m, v: u32) -> u8 {
    let s = perfil.bits().saturating_sub(8);
    if s == 0 {
        v.min(255) as u8
    } else {
        ((v + (1 << (s - 1))) >> s).min(255) as u8
    }
}
/// Rango completo → limitado en la profundidad de origen (C2):
/// luma 0..máx → 16..235 escalado, croma centro ±112 escalado.
fn completo_a_limitado(perfil: PerfilY4m, v: u32, es_luma: bool) -> u32 {
    let s = perfil.bits() - 8;
    let max = ((1u64 << perfil.bits()) - 1) as f64;
    let v = f64::from(v);
    let out = if es_luma {
        (16u32 << s) as f64 + v * ((219u32 << s) as f64) / max
    } else {
        (128u32 << s) as f64 + (v - max / 2.0) * ((224u32 << s) as f64) / max
    };
    out.round().clamp(0.0, max) as u32
}

/// Conform de un fotograma crudo del perfil al canónico del editor
/// (8-bit 4:2:0 rango limitado, dimensiones pares con borde
/// replicado si la fuente es impar). Base par = copia exacta.
pub fn conformar_a_canonico(
    perfil: PerfilY4m,
    w: usize,
    h: usize,
    crudo: &[u8],
    out: &mut Vec<u8>,
) -> Result<()> {
    conformar_a_canonico_ex(perfil, w, h, false, crudo, out)
}

/// Como [`conformar_a_canonico`] declarando rango completo de
/// origen (C2): la conversión a limitado va en la profundidad de
/// origen antes de bajar a 8-bit, nunca reinterpretación.
pub fn conformar_a_canonico_ex(
    perfil: PerfilY4m,
    w: usize,
    h: usize,
    rango_completo: bool,
    crudo: &[u8],
    out: &mut Vec<u8>,
) -> Result<()> {
    if crudo.len() != perfil.bytes_fotograma(w, h) {
        return Err("fotograma crudo de tamaño inesperado para su perfil".into());
    }
    let (wc, hc) = (w + w % 2, h + h % 2);
    out.resize(wc * hc * 3 / 2, 128);
    if perfil == PerfilY4m::Base420 && !rango_completo && wc == w && hc == h {
        out.copy_from_slice(crudo);
        return Ok(());
    }
    let conv = |v: u32, es_luma: bool| -> u8 {
        let v = if rango_completo {
            completo_a_limitado(perfil, v, es_luma)
        } else {
            v
        };
        a_ocho(perfil, v)
    };
    for y in 0..hc {
        for x in 0..wc {
            let (sx, sy) = (x.min(w - 1), y.min(h - 1));
            out[y * wc + x] = conv(muestra(crudo, perfil, sy * w + sx)?, true);
        }
    }
    let (cw, ch) = perfil.dims_croma(w, h);
    let (cwc, chc) = (wc / 2, hc / 2);
    for plano in 0..2 {
        let destino = wc * hc + plano * cwc * chc;
        let base = w * h + plano * cw * ch;
        match perfil.sub() {
            Sub::Mono => {
                for v in &mut out[destino..destino + cwc * chc] {
                    *v = 128;
                }
            }
            Sub::S420 => {
                for y in 0..chc {
                    for x in 0..cwc {
                        let (sx, sy) = (x.min(cw - 1), y.min(ch - 1));
                        out[destino + y * cwc + x] =
                            conv(muestra(crudo, perfil, base + sy * cw + sx)?, false);
                    }
                }
            }
            Sub::S422 => {
                // Croma co-sitiado a la izquierda: [3,1]/4 × [1,1]/2.
                for y in 0..chc {
                    for x in 0..cwc {
                        let sx = x.min(cw - 1);
                        let x1 = (sx + 1).min(cw - 1);
                        let mut suma = 0u32;
                        for fila in [(2 * y).min(ch - 1), (2 * y + 1).min(ch - 1)] {
                            let a = muestra(crudo, perfil, base + fila * cw + sx)?;
                            let b = muestra(crudo, perfil, base + fila * cw + x1)?;
                            suma += 3 * a + b;
                        }
                        out[destino + y * cwc + x] = conv((suma + 4) / 8, false);
                    }
                }
            }
            Sub::S444 => {
                // Croma por píxel → centrado: caja 2×2 en origen.
                for y in 0..chc {
                    for x in 0..cwc {
                        let mut suma = 0u32;
                        for dy in 0..2 {
                            for dx in 0..2 {
                                let sx = (2 * x + dx).min(cw - 1);
                                let sy = (2 * y + dy).min(ch - 1);
                                suma += muestra(crudo, perfil, base + sy * cw + sx)?;
                            }
                        }
                        out[destino + y * cwc + x] = conv((suma + 2) / 4, false);
                    }
                }
            }
        }
    }
    Ok(())
}

/// Remuestreo horizontal bilineal del canónico a píxel cuadrado
/// (PAR declarado, C2): ancho destino par, alto intacto, croma con
/// la misma razón. Declarado en `Y4m::conform`.
fn par_a_cuadrado(canonico: &[u8], w: usize, h: usize, destino_w: usize, out: &mut Vec<u8>) {
    out.resize(destino_w * h * 3 / 2, 128);
    let remuestrea = |src: &[u8], sw: usize, sh: usize, dw: usize, dst: &mut [u8]| {
        for y in 0..sh {
            for x in 0..dw {
                let sx = (x as f64 + 0.5) * sw as f64 / dw as f64 - 0.5;
                let x0 = sx.floor().clamp(0.0, (sw - 1) as f64) as usize;
                let x1 = (x0 + 1).min(sw - 1);
                let fx = (sx - x0 as f64).clamp(0.0, 1.0);
                let v = f64::from(src[y * sw + x0]) * (1.0 - fx) + f64::from(src[y * sw + x1]) * fx;
                dst[y * dw + x] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
    };
    remuestrea(
        &canonico[..w * h],
        w,
        h,
        destino_w,
        &mut out[..destino_w * h],
    );
    for plano in 0..2 {
        let (sw, sh, dw) = (w / 2, h / 2, destino_w / 2);
        let src = &canonico[w * h + plano * sw * sh..w * h + (plano + 1) * sw * sh];
        let base = destino_w * h + plano * dw * sh;
        let mut tmp = vec![0u8; dw * sh];
        remuestrea(src, sw, sh, dw, &mut tmp);
        out[base..base + dw * sh].copy_from_slice(&tmp);
    }
}

/// Expansión del fotograma canónico a un perfil de salida. Base =
/// copia exacta; profundidad `v<<s` exacto en anclas; 4:2:2/4:4:4
/// replican croma (la ida/vuelta no es identidad: se mide); mono
/// descarta el croma, declarado por el nombre del perfil elegido.
pub fn expandir_desde_canonico(
    perfil: PerfilY4m,
    w: usize,
    h: usize,
    canonico: &[u8],
    out: &mut Vec<u8>,
) -> Result<()> {
    if canonico.len() != w * h * 3 / 2 {
        return Err("fotograma canónico de tamaño inesperado".into());
    }
    out.resize(perfil.bytes_fotograma(w, h), 0);
    if perfil == PerfilY4m::Base420 {
        out.copy_from_slice(canonico);
        return Ok(());
    }
    let s = perfil.bits() - 8;
    let poner = |out: &mut [u8], i: usize, v: u8| {
        if perfil.bits() > 8 {
            let v16 = u16::from(v) << s;
            out[2 * i..2 * i + 2].copy_from_slice(&v16.to_le_bytes());
        } else {
            out[i] = v;
        }
    };
    for (i, &v) in canonico.iter().take(w * h).enumerate() {
        poner(out, i, v);
    }
    let (cw, ch) = perfil.dims_croma(w, h);
    for plano in 0..2 {
        let fuente = w * h + plano * (w / 2) * (h / 2);
        let base = w * h + plano * cw * ch;
        for y in 0..ch {
            for x in 0..cw {
                let (sx, sy) = match perfil.sub() {
                    Sub::S420 => (x, y),
                    Sub::S422 => (x, y / 2),
                    Sub::S444 => (x / 2, y / 2),
                    Sub::Mono => (0, 0),
                };
                if perfil.sub() != Sub::Mono {
                    poner(out, base + y * cw + x, canonico[fuente + sy * (w / 2) + sx]);
                }
            }
        }
    }
    Ok(())
}

pub struct Y4m {
    reader: BufReader<File>,
    /// Geometría canónica (par, píxel cuadrado): la que ve el editor.
    pub width: usize,
    pub height: usize,
    pub fps_num: u64,
    pub fps_den: u64,
    pub perfil: PerfilY4m,
    /// Geometría de la fuente tal como la declara la cabecera.
    pub fuente_width: usize,
    pub fuente_height: usize,
    pub rango_completo: bool,
    /// PAR declarado (0,0 = sin declarar = cuadrado).
    pub par: (u64, u64),
    /// Conform aplicado al leer, nombrado; `None` = identidad.
    pub conform: Option<String>,
    offsets: Vec<u64>,
    size: usize,
    crudo: Vec<u8>,
}
impl Y4m {
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_mode(path, false)
    }
    pub fn open_strict(path: &Path) -> Result<Self> {
        Self::open_mode(path, true)
    }
    fn open_mode(path: &Path, strict: bool) -> Result<Self> {
        let f = File::open(path)?;
        let len = f.metadata()?.len();
        let mut reader = BufReader::new(f);
        let hdr = line(&mut reader)?;
        let text = std::str::from_utf8(&hdr)?;
        let mut tokens = text.split_whitespace();
        if tokens.next() != Some("YUV4MPEG2") {
            return Err("not Y4M".into());
        }
        let (mut w, mut h, mut rate, mut progressive, mut perfil) =
            (0usize, 0usize, (0u64, 0u64), false, None);
        let (mut rango_completo, mut par) = (false, (0u64, 0u64));
        for t in tokens {
            if let Some(v) = t.strip_prefix('W') {
                w = v.parse()?;
            } else if let Some(v) = t.strip_prefix('H') {
                h = v.parse()?;
            } else if let Some(v) = t.strip_prefix('F') {
                let (a, b) = v.split_once(':').ok_or("bad Y4M fps")?;
                rate = (a.parse()?, b.parse()?);
            } else if t.starts_with('I') {
                progressive = t == "Ip";
            } else if t.starts_with('C') {
                perfil = PerfilY4m::desde_etiqueta(t);
                if perfil.is_none() {
                    return Err(format!(
                        "abstención de motor: material Y4M {t} fuera de los perfiles                          declarados (C420/C422/C444/mono, 8/10/12/14/16-bit); no se reinterpreta"
                    )
                    .into());
                }
            } else if t == "XCOLORRANGE=FULL" {
                rango_completo = true;
            } else if t == "XCOLORRANGE=LIMITED" {
                rango_completo = false;
            } else if let Some(v) = t.strip_prefix('A') {
                let (a, b) = v.split_once(':').ok_or("bad Y4M PAR")?;
                par = (a.parse()?, b.parse()?);
                if (par.0 == 0) != (par.1 == 0) || par.0 > 1000 || par.1 > 1000 {
                    return Err("abstención de motor: PAR Y4M inválido".into());
                }
            }
        }
        let pixels = w.checked_mul(h).ok_or("Y4M dimensions overflow")?;
        let Some(perfil) = perfil else {
            return Err("unsupported Y4M profile (missing chroma tag)".into());
        };
        if w == 0
            || h == 0
            || pixels > MAX_PIXELS
            || !progressive
            || rate.0 == 0
            || rate.1 == 0
            || rate.0 > 120_000
            || rate.1 > 100_000
            || rate.0 > 120 * rate.1
        {
            return Err(
                "abstención de motor: Y4M fuera de presupuesto declarado                  (progresivo, ≤8K, ≤120 fps)"
                    .into(),
            );
        }
        // Geometría canónica: par con borde replicado y píxel
        // cuadrado si el PAR declarado no es 1:1 (C2).
        let (mut wc, hc) = (w + w % 2, h + h % 2);
        let mut notas: Vec<String> = Vec::new();
        if perfil != PerfilY4m::Base420 {
            notas.push(format!(
                "{} → canónico 8-bit 4:2:0 (conform declarado)",
                perfil.etiqueta()
            ));
        }
        if rango_completo {
            notas.push("rango completo → limitado (conversión declarada)".into());
        }
        if wc != w || hc != h {
            notas.push(format!(
                "dimensiones impares {w}×{h} → {wc}×{hc} con borde replicado"
            ));
        }
        if par.0 > 0 && par.0 != par.1 {
            let destino = ((wc as f64 * par.0 as f64 / par.1 as f64).round() as usize).max(2);
            let destino = destino + destino % 2;
            notas.push(format!(
                "PAR {}:{} → píxel cuadrado {wc}→{destino} bilineal horizontal",
                par.0, par.1
            ));
            wc = destino;
        }
        let conform = (!notas.is_empty()).then(|| notas.join("; "));
        let size = perfil.bytes_fotograma(w, h);
        let mut offsets = Vec::new();
        loop {
            let frame = line(&mut reader)?;
            if frame.is_empty() {
                break;
            }
            if !(frame == b"FRAME\n" || (!strict && frame.starts_with(b"FRAME "))) {
                return Err("bad Y4M frame header".into());
            }
            let start = reader.stream_position()?;
            let end = start.checked_add(size as u64).ok_or("frame overflow")?;
            if end > len {
                return Err("truncated Y4M frame".into());
            }
            offsets.push(start);
            if offsets.len() as u64 * rate.1 >= MAX_SECONDS * rate.0 {
                return Err("Y4M duration limit <30 min".into());
            }
            reader.seek(SeekFrom::Start(end))?;
        }
        if offsets.is_empty() {
            return Err("empty Y4M".into());
        }
        Ok(Self {
            reader,
            width: wc,
            height: hc,
            fps_num: rate.0,
            fps_den: rate.1,
            perfil,
            fuente_width: w,
            fuente_height: h,
            rango_completo,
            par,
            conform,
            offsets,
            size,
            crudo: Vec::new(),
        })
    }
    pub fn duration(&self) -> u64 {
        ((self.offsets.len() as u128 * SR as u128 * self.fps_den as u128) / self.fps_num as u128)
            as u64
    }
    pub fn frame_count(&self) -> usize {
        self.offsets.len()
    }
    pub fn frame_at(&mut self, sample: u64, buf: &mut Vec<u8>) -> Result<()> {
        let i = ((sample as u128 * self.fps_num as u128) / (SR as u128 * self.fps_den as u128))
            as usize;
        self.read_ordinal(i, buf)
    }
    /// Fotograma canónico del editor (8-bit 4:2:0 limitado, par,
    /// píxel cuadrado): el conform declarado en `conform` se aplica
    /// al leer; identidad solo en base par sin notas.
    pub fn read_ordinal(&mut self, i: usize, buf: &mut Vec<u8>) -> Result<()> {
        let start = *self.offsets.get(i).ok_or("sample outside Y4M")?;
        self.reader.seek(SeekFrom::Start(start))?;
        if self.conform.is_none() {
            buf.resize(self.size, 0);
            self.reader.read_exact(buf)?;
            return Ok(());
        }
        let mut crudo = std::mem::take(&mut self.crudo);
        crudo.resize(self.size, 0);
        let r = self
            .reader
            .read_exact(&mut crudo)
            .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { Box::new(e) })
            .and_then(|()| {
                let (w, h) = (self.fuente_width, self.fuente_height);
                let (wc, hc) = (w + w % 2, h + h % 2);
                if wc == self.width {
                    conformar_a_canonico_ex(self.perfil, w, h, self.rango_completo, &crudo, buf)
                } else {
                    let mut intermedio = Vec::new();
                    conformar_a_canonico_ex(
                        self.perfil,
                        w,
                        h,
                        self.rango_completo,
                        &crudo,
                        &mut intermedio,
                    )?;
                    par_a_cuadrado(&intermedio, wc, hc, self.width, buf);
                    Ok(())
                }
            });
        self.crudo = crudo;
        r
    }
    /// Gris 96×54 del fotograma en `sample`. Camino rápido histórico
    /// (solo filas luma) cuando no hay conform; con conform se lee
    /// el canónico y se muestrea igual: mismo resultado declarado.
    pub fn gray96x54_at(
        &mut self,
        sample: u64,
        row: &mut Vec<u8>,
        out: &mut Vec<u8>,
    ) -> Result<()> {
        let i = ((sample as u128 * self.fps_num as u128) / (SR as u128 * self.fps_den as u128))
            as usize;
        if self.rango_completo
            || self.fuente_width % 2 == 1
            || self.fuente_height % 2 == 1
            || (self.par.0 > 0 && self.par.0 != self.par.1)
        {
            let mut frame = Vec::new();
            self.read_ordinal(i, &mut frame)?;
            out.clear();
            for y in 0..54 {
                for x in 0..96 {
                    out.push(frame[(y * self.height / 54) * self.width + x * self.width / 96]);
                }
            }
            return Ok(());
        }
        let start = *self.offsets.get(i).ok_or("sample outside Y4M")?;
        let bytes = self.perfil.bytes_muestra();
        let perfil = self.perfil;
        let gris =
            |fila: &[u8], x: usize| -> Result<u8> { Ok(a_ocho(perfil, muestra(fila, perfil, x)?)) };
        out.clear();
        if self.height <= 36 {
            self.reader.seek(SeekFrom::Start(start))?;
            row.resize(self.size, 0);
            self.reader.read_exact(row)?;
            for y in 0..54 {
                for x in 0..96 {
                    out.push(gris(
                        row,
                        (y * self.height / 54) * self.width + x * self.width / 96,
                    )?);
                }
            }
            return Ok(());
        }
        row.resize(self.width * bytes, 0);
        let mut fila_anterior: Option<usize> = None;
        for y in 0..54 {
            let sy = y * self.height / 54;
            if fila_anterior != Some(sy) {
                self.reader
                    .seek(SeekFrom::Start(start + (sy * self.width * bytes) as u64))?;
                self.reader.read_exact(row)?;
                fila_anterior = Some(sy);
            }
            for x in 0..96 {
                out.push(gris(row, x * self.width / 96)?);
            }
        }
        Ok(())
    }
}
pub fn is_y4m(p: &Path) -> bool {
    p.extension().is_some_and(|s| s.eq_ignore_ascii_case("y4m"))
}
pub fn is_wav(p: &Path) -> bool {
    p.extension().is_some_and(|s| s.eq_ignore_ascii_case("wav"))
}
pub struct Pcm {
    pub channels: u16,
    pub data: Vec<i16>,
}
impl Pcm {
    pub fn frames(&self) -> usize {
        self.data.len() / self.channels as usize
    }
    pub fn mono(&self) -> Vec<f32> {
        self.data
            .chunks_exact(self.channels as usize)
            .map(|c| c.iter().map(|&v| v as f32 / 32768.).sum::<f32>() / self.channels as f32)
            .collect()
    }
}
fn u16le(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}
fn u32le(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

/// Lector WAV PCM16 48 kHz en flujo con acceso aleatorio y memoria
/// acotada: una caché de bloque de 4096 cuadros (≤16 KiB) en vez de
/// la pista entera (`read_wav48` cuesta 4 B/muestra estéreo: a
/// 30 min, ~346 MB por pista). Mismas muestras exactas que
/// `read_wav48`; fuera de rango devuelve 0, como el relleno
/// histórico de la mezcla. A 44,1 kHz devuelve `None`: el
/// resampleo sinc necesita contexto y sigue materializado
/// (declarado, no disfrazado).
pub struct WavFlujo {
    file: File,
    pub channels: u16,
    data_start: u64,
    frames: usize,
    cache_start: usize,
    cache: Vec<i16>,
}
impl WavFlujo {
    pub fn abrir(p: &Path) -> Result<Option<Self>> {
        let (mut file, channels, size, rate) = wav_layout_rates(p, &[44_100, SR as u32])?;
        if rate != SR as u32 {
            return Ok(None);
        }
        let data_start = file.stream_position()?;
        Ok(Some(Self {
            file,
            channels,
            data_start,
            frames: (size / (channels as u64 * 2)) as usize,
            cache_start: usize::MAX,
            cache: Vec::new(),
        }))
    }
    pub fn frames(&self) -> usize {
        self.frames
    }
    /// Muestra exacta del cuadro/canal pedido (0 fuera de rango).
    /// Errores de E/S tras la apertura se propagan: nunca un cero
    /// silencioso por un disco que falla a mitad.
    pub fn muestra(&mut self, frame: usize, canal: usize) -> Result<i16> {
        if frame >= self.frames || canal >= self.channels as usize {
            return Ok(0);
        }
        const BLOQUE: usize = 4096;
        if self.cache.is_empty()
            || frame < self.cache_start
            || frame >= self.cache_start + self.cache.len() / self.channels as usize
        {
            let inicio = frame / BLOQUE * BLOQUE;
            let n = BLOQUE.min(self.frames - inicio);
            let mut bytes = vec![0u8; n * self.channels as usize * 2];
            self.file.seek(SeekFrom::Start(
                self.data_start + (inicio * self.channels as usize * 2) as u64,
            ))?;
            self.file.read_exact(&mut bytes)?;
            self.cache = bytes
                .chunks_exact(2)
                .map(|b| i16::from_le_bytes([b[0], b[1]]))
                .collect();
            self.cache_start = inicio;
        }
        Ok(self.cache[(frame - self.cache_start) * self.channels as usize + canal])
    }
}

/// Sondeo WAV ancho (C3/C4): RIFF y RF64 (`ds64`), BWF (`bext`
/// declarado y saltado), `WAVE_FORMAT_EXTENSIBLE`, PCM 8/16/24/32
/// y float 32/64, 1-16 canales, cualquier rate 8-192 kHz. El
/// conform a la mezcla del editor (48 kHz, i16, estéreo si >2) va
/// nombrado en `conform`: nunca silencioso.
#[derive(Debug, Clone)]
pub struct WavInfo {
    pub canales: u16,
    pub rate: u32,
    pub bits: u16,
    pub flotante: bool,
    pub mascara_canales: u32,
    pub frames: u64,
    pub rf64: bool,
    pub bwf: bool,
    pub conform: Option<String>,
    data_start: u64,
    data_size: u64,
}

fn wav_sondear_interno(p: &Path) -> Result<(File, WavInfo)> {
    let mut f = File::open(p)?;
    let len = f.metadata()?.len();
    let mut h = [0; 12];
    f.read_exact(&mut h)?;
    let rf64 = &h[..4] == b"RF64";
    if !(&h[..4] == b"RIFF" || rf64) || &h[8..] != b"WAVE" {
        return Err("not RIFF/RF64 WAVE".into());
    }
    let mut limit = if rf64 {
        len
    } else {
        8 + u64::from(u32le(&h[4..8]))
    };
    if limit > len || limit < 12 {
        return Err("invalid RIFF size".into());
    }
    let mut fmt: Option<(u16, u32, u16, bool, u32)> = None;
    let mut data: Option<(u64, u64)> = None;
    let mut ds64_data: Option<u64> = None;
    let mut bwf = false;
    let mut chunks = 0usize;
    while f.stream_position()? + 8 <= limit {
        chunks += 1;
        if chunks > 4096 {
            return Err("Exceso de bloques WAV".into());
        }
        let mut c = [0; 8];
        f.read_exact(&mut c)?;
        let mut size = u64::from(u32le(&c[4..]));
        let start = f.stream_position()?;
        if &c[..4] == b"ds64" {
            if size < 28 {
                return Err("ds64 corto".into());
            }
            let mut b = [0; 28];
            f.read_exact(&mut b)?;
            let riff_size = u64::from_le_bytes(b[..8].try_into().unwrap());
            ds64_data = Some(u64::from_le_bytes(b[8..16].try_into().unwrap()));
            if riff_size > 0 {
                limit = (8 + riff_size).min(len);
            }
        } else if &c[..4] == b"bext" {
            bwf = true;
        } else if &c[..4] == b"fmt " {
            if size < 16 || size > 4096 {
                return Err("fmt WAV inválido".into());
            }
            let mut b = vec![0u8; size as usize];
            f.read_exact(&mut b)?;
            let mut formato = u16le(&b[..2]);
            let canales = u16le(&b[2..4]);
            let rate = u32le(&b[4..8]);
            let bits = u16le(&b[14..16]);
            let mut mascara = 0u32;
            if formato == 65534 {
                // Extensible: valid bits + máscara + SubFormat GUID.
                if size < 40 {
                    return Err("fmt extensible corto".into());
                }
                mascara = u32le(&b[20..24]);
                formato = u16le(&b[24..26]);
                let cola = [0, 0, 0, 0, 16, 0, 128, 0, 0, 170, 0, 56, 155, 113];
                if b[26..40] != cola {
                    return Err("abstención de motor: SubFormat WAV desconocido".into());
                }
            }
            let flotante = match formato {
                1 => false,
                3 => true,
                otro => {
                    return Err(format!(
                        "abstención de motor: WAV formato {otro} fuera del perfil                          (PCM/float); no se reinterpreta"
                    )
                    .into());
                }
            };
            let bits_ok = if flotante {
                matches!(bits, 32 | 64)
            } else {
                matches!(bits, 8 | 16 | 24 | 32)
            };
            if !bits_ok
                || !(1..=16).contains(&canales)
                || !(8_000..=192_000).contains(&rate)
                || u16le(&b[12..14]) != canales * (bits / 8)
            {
                return Err(format!(
                    "abstención de motor: WAV {canales} canales {bits}-bit {rate} Hz                      fuera del perfil declarado (1-16 canales, PCM 8/16/24/32,                      float 32/64, 8-192 kHz)"
                )
                .into());
            }
            fmt = Some((canales, rate, bits, flotante, mascara));
        } else if &c[..4] == b"data" {
            if data.is_some() {
                return Err("multiple WAV data chunks".into());
            }
            if size == u64::from(u32::MAX) {
                size = ds64_data.ok_or("RF64 sin ds64 antes de data")?;
            }
            data = Some((start, size));
            // data puede ser el último bloque y enorme: no se salta
            // más allá de lo declarado si ya tenemos fmt.
            if fmt.is_some() {
                break;
            }
        }
        let end = start
            .checked_add(size + size % 2)
            .ok_or("WAV overflow")?;
        if end > limit && &c[..4] != b"data" {
            return Err("truncated WAV chunk".into());
        }
        f.seek(SeekFrom::Start(end.min(limit)))?;
    }
    let (canales, rate, bits, flotante, mascara) = fmt.ok_or("missing WAV fmt")?;
    let (data_start, data_size) = data.ok_or("missing WAV data")?;
    let stride = u64::from(canales) * u64::from(bits / 8);
    if data_size == 0
        || data_size % stride != 0
        || data_start + data_size > len
        || data_size / stride >= MAX_SECONDS * u64::from(rate)
    {
        return Err("invalid WAV duration/alignment".into());
    }
    let mut notas: Vec<String> = Vec::new();
    if rf64 {
        notas.push("RF64".into());
    }
    if bwf {
        notas.push("BWF (bext declarado, metadatos no mezclados)".into());
    }
    if flotante || bits != 16 {
        notas.push(format!(
            "{} {bits}-bit → i16 canónico (redondeo y saturación declarados)",
            if flotante { "float" } else { "PCM" }
        ));
    }
    if rate != SR as u32 {
        notas.push(format!("{rate} Hz → 48 kHz sinc-Blackman propio"));
    }
    if canales > 2 {
        notas.push(format!(
            "{canales} canales → estéreo downmix ITU (centro/traseros 0,7071, LFE fuera, declarado)"
        ));
    }
    Ok((
        f,
        WavInfo {
            canales,
            rate,
            bits,
            flotante,
            mascara_canales: mascara,
            frames: data_size / stride,
            rf64,
            bwf,
            conform: (!notas.is_empty()).then(|| notas.join("; ")),
            data_start,
            data_size,
        },
    ))
}

/// Sondeo WAV ancho sin decodificar (C3/C4).
pub fn wav_sondear(p: &Path) -> Result<WavInfo> {
    Ok(wav_sondear_interno(p)?.1)
}

/// Downmix multicanal → estéreo con coeficientes ITU-R BS.775
/// declarados (centro y traseros/laterales 0,7071; LFE fuera).
/// Sin máscara se asume el orden WAVE estándar FL FR FC LFE BL BR…
/// Saturación i16 nombrada en el conform del sondeo.
pub fn downmix_estereo(pcm: &Pcm, mascara: u32) -> Pcm {
    let canales = usize::from(pcm.channels);
    if canales <= 2 {
        return Pcm {
            channels: pcm.channels,
            data: pcm.data.clone(),
        };
    }
    // Posiciones WAVE en orden de máscara; coeficiente (izq, der).
    const POSICIONES: [(u32, f64, f64); 11] = [
        (0x1, 1.0, 0.0),        // FL
        (0x2, 0.0, 1.0),        // FR
        (0x4, 0.7071, 0.7071),  // FC
        (0x8, 0.0, 0.0),        // LFE: fuera, declarado
        (0x10, 0.7071, 0.0),    // BL
        (0x20, 0.0, 0.7071),    // BR
        (0x40, 1.0, 0.0),       // FLC
        (0x80, 0.0, 1.0),       // FRC
        (0x100, 0.7071, 0.7071), // BC
        (0x200, 0.7071, 0.0),   // SL
        (0x400, 0.0, 0.7071),   // SR
    ];
    let orden: Vec<(f64, f64)> = if mascara != 0 {
        POSICIONES
            .iter()
            .filter(|(bit, _, _)| mascara & bit != 0)
            .map(|(_, l, r)| (*l, *r))
            .collect()
    } else {
        POSICIONES[..canales.min(11)]
            .iter()
            .map(|(_, l, r)| (*l, *r))
            .collect()
    };
    let mut data = Vec::with_capacity(pcm.frames() * 2);
    for frame in pcm.data.chunks_exact(canales) {
        let (mut l, mut r) = (0.0f64, 0.0f64);
        for (i, &v) in frame.iter().enumerate() {
            let (cl, cr) = orden.get(i).copied().unwrap_or((0.5, 0.5));
            l += cl * f64::from(v);
            r += cr * f64::from(v);
        }
        data.push(l.round().clamp(-32768.0, 32767.0) as i16);
        data.push(r.round().clamp(-32768.0, 32767.0) as i16);
    }
    Pcm {
        channels: 2,
        data,
    }
}

/// Downmix multicanal f32 → estéreo ITU declarado (A12): mismo
/// criterio que [`downmix_estereo`] sin cuantizar a i16. Orden sin
/// máscara: FL FR FC LFE BL BR… (el de AAC/AC-3/WAVE).
pub fn downmix_estereo_f32(canales: &[Vec<f32>], mascara: u32) -> Vec<[f32; 2]> {
    let frames = canales.first().map(|c| c.len()).unwrap_or(0);
    if canales.len() <= 2 {
        return (0..frames)
            .map(|i| {
                let l = canales.first().map(|c| c[i]).unwrap_or(0.0);
                let r = canales.get(1).map(|c| c[i]).unwrap_or(l);
                [l, r]
            })
            .collect();
    }
    const POSICIONES: [(u32, f32, f32); 11] = [
        (0x1, 1.0, 0.0),
        (0x2, 0.0, 1.0),
        (0x4, 0.7071, 0.7071),
        (0x8, 0.0, 0.0),
        (0x10, 0.7071, 0.0),
        (0x20, 0.0, 0.7071),
        (0x40, 1.0, 0.0),
        (0x80, 0.0, 1.0),
        (0x100, 0.7071, 0.7071),
        (0x200, 0.7071, 0.0),
        (0x400, 0.0, 0.7071),
    ];
    let orden: Vec<(f32, f32)> = if mascara != 0 {
        POSICIONES
            .iter()
            .filter(|(bit, _, _)| mascara & bit != 0)
            .map(|(_, l, r)| (*l, *r))
            .collect()
    } else {
        POSICIONES[..canales.len().min(11)]
            .iter()
            .map(|(_, l, r)| (*l, *r))
            .collect()
    };
    (0..frames)
        .map(|i| {
            let (mut l, mut r) = (0.0f32, 0.0f32);
            for (c, canal) in canales.iter().enumerate() {
                let (cl, cr) = orden.get(c).copied().unwrap_or((0.5, 0.5));
                l += cl * canal[i];
                r += cr * canal[i];
            }
            [l, r]
        })
        .collect()
}

/// Lee WAV ancho conservando todos los canales a 48 kHz i16
/// (C3/C4): PCM 8/16/24/32, float 32/64, RF64/BWF, cualquier rate
/// 8-192 kHz resampleado con el sinc propio. La cuantización a
/// i16 va declarada en [`wav_sondear`].
pub fn read_wav48_canales(p: &Path) -> Result<Pcm> {
    let (mut f, info) = wav_sondear_interno(p)?;
    f.seek(SeekFrom::Start(info.data_start))?;
    let bytes_muestra = usize::from(info.bits / 8);
    let total = (info.data_size as usize) / bytes_muestra;
    let mut samples = Vec::with_capacity(total);
    let mut remain = info.data_size;
    let mut buf = vec![0u8; 8192 * bytes_muestra];
    while remain > 0 {
        let n = remain.min(buf.len() as u64) as usize;
        f.read_exact(&mut buf[..n])?;
        for b in buf[..n].chunks_exact(bytes_muestra) {
            let v: i16 = match (info.flotante, info.bits) {
                (false, 8) => ((i32::from(b[0]) - 128) * 256).clamp(-32768, 32767) as i16,
                (false, 16) => i16::from_le_bytes([b[0], b[1]]),
                (false, 24) => {
                    let v = i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8;
                    ((v + 128) >> 8).clamp(-32768, 32767) as i16
                }
                (false, 32) => {
                    let v = i32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                    ((i64::from(v) + 32768) >> 16).clamp(-32768, 32767) as i16
                }
                (true, 32) => {
                    let v = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                    if !v.is_finite() {
                        return Err("abstención de motor: muestra float no finita".into());
                    }
                    (v * 32768.0).round().clamp(-32768.0, 32767.0) as i16
                }
                (true, 64) => {
                    let v = f64::from_le_bytes(b.try_into().unwrap());
                    if !v.is_finite() {
                        return Err("abstención de motor: muestra float no finita".into());
                    }
                    (v * 32768.0).round().clamp(-32768.0, 32767.0) as i16
                }
                _ => unreachable!(),
            };
            samples.push(v);
        }
        remain -= n as u64;
    }
    let pcm = Pcm {
        channels: info.canales,
        data: samples,
    };
    if info.rate == SR as u32 {
        Ok(pcm)
    } else {
        Ok(resample_a_48000(&pcm, info.rate))
    }
}

fn wav_layout(p: &Path) -> Result<(File, u16, u64)> {
    let (f, ch, size, _) = wav_layout_rates(p, &[SR as u32])?;
    Ok((f, ch, size))
}
fn wav_layout_rates(p: &Path, rates: &[u32]) -> Result<(File, u16, u64, u32)> {
    let mut f = File::open(p)?;
    let len = f.metadata()?.len();
    let mut h = [0; 12];
    f.read_exact(&mut h)?;
    if &h[..4] != b"RIFF" || &h[8..] != b"WAVE" {
        return Err("not RIFF/WAVE".into());
    }
    let limit = 8 + u32le(&h[4..8]) as u64;
    if limit > len || limit < 12 {
        return Err("invalid RIFF size".into());
    }
    let mut fmt = None;
    let mut data = None;
    while f.stream_position()? + 8 <= limit {
        let mut c = [0; 8];
        f.read_exact(&mut c)?;
        let size = u32le(&c[4..]) as u64;
        let start = f.stream_position()?;
        let end = start.checked_add(size + size % 2).ok_or("WAV overflow")?;
        if end > limit {
            return Err("truncated WAV chunk".into());
        }
        if &c[..4] == b"fmt " {
            if size < 16 {
                return Err("short WAV format".into());
            }
            let mut b = [0; 16];
            f.read_exact(&mut b)?;
            let ch = u16le(&b[2..4]);
            if u16le(&b[..2]) != 1
                || !matches!(ch, 1 | 2)
                || !rates.contains(&u32le(&b[4..8]))
                || u16le(&b[14..16]) != 16
                || u16le(&b[12..14]) != ch * 2
                || u32le(&b[8..12]) != u32le(&b[4..8]) * ch as u32 * 2
            {
                return Err("native WAV requires PCM16 mono/stereo at a supported rate".into());
            }
            fmt = Some((ch, u32le(&b[4..8])));
        } else if &c[..4] == b"data" {
            if data.is_some() {
                return Err("multiple WAV data chunks".into());
            }
            data = Some((start, size));
        }
        f.seek(SeekFrom::Start(end))?;
    }
    let (channels, rate) = fmt.ok_or("missing WAV fmt")?;
    let (start, size) = data.ok_or("missing WAV data")?;
    if size == 0
        || size % (channels as u64 * 2) != 0
        || size >= MAX_SECONDS * rate as u64 * channels as u64 * 2
    {
        return Err("invalid WAV duration/alignment".into());
    }
    f.seek(SeekFrom::Start(start))?;
    Ok((f, channels, size, rate))
}

/// Audio mono 48 kHz en flujo: entrega bloques de ≤4096 muestras a
/// `sink` con memoria acotada (un bloque de bytes + uno f32), sin
/// materializar la pista entera (la API que devuelve `Vec` cuesta
/// 4 B/muestra: 30 min = 345 MB). Misma aritmética y validación
/// PCM16 que la ruta histórica; devuelve el total de muestras.
pub fn wav_mono48_streaming(p: &Path, sink: &mut dyn FnMut(&[f32]) -> Result<()>) -> Result<u64> {
    let (mut file, channels, mut remaining) = wav_layout(p)?;
    let stride = usize::from(channels) * 2;
    let mut bytes = [0u8; 4096 * 4];
    let mut bloque: Vec<f32> = Vec::with_capacity(4096);
    let mut total = 0u64;
    while remaining > 0 {
        let n = remaining.min((4096 * stride) as u64) as usize;
        file.read_exact(&mut bytes[..n])?;
        // Bucle directo por nº de canales, misma aritmética exacta
        // que la cadena de iteradores histórica (suma de canales
        // normalizados / canales): en debug la cadena costaba
        // ~2,7 µs/muestra y el ratio 1×/10× medido era 13,8.
        bloque.resize(n / stride, 0.0);
        if channels == 1 {
            for (i, muestra) in bloque.iter_mut().enumerate() {
                *muestra = i16::from_le_bytes([bytes[2 * i], bytes[2 * i + 1]]) as f32 / 32768.;
            }
        } else {
            for (i, muestra) in bloque.iter_mut().enumerate() {
                let l = i16::from_le_bytes([bytes[4 * i], bytes[4 * i + 1]]) as f32 / 32768.;
                let r = i16::from_le_bytes([bytes[4 * i + 2], bytes[4 * i + 3]]) as f32 / 32768.;
                *muestra = (l + r) / 2.;
            }
        }
        total += bloque.len() as u64;
        sink(&bloque)?;
        remaining -= n as u64;
    }
    Ok(total)
}

/// Block-based conversion inspired by FilmCraft media/wav.rs. Retain the
/// original PCM16 validation and avoid a second file-sized interleaved buffer.
/// Para material largo preferir [`wav_mono48_streaming`]: esta API
/// devuelve la pista entera en RAM por contrato.
pub fn wav_mono48(p: &Path) -> Result<Vec<f32>> {
    // Fuera del perfil exacto PCM16 mono/estéreo 48 kHz (otro rate,
    // profundidad o multicanal): conform declarado materializado.
    if let Ok(info) = wav_sondear(p)
        && (info.rate != SR as u32 || info.bits != 16 || info.flotante || info.canales > 2)
    {
        return Ok(read_wav48(p)?.mono());
    }
    let (_, channels, size) = wav_layout(p)?;
    let mut output = Vec::with_capacity((size / (u64::from(channels) * 2)) as usize);
    wav_mono48_streaming(p, &mut |bloque| {
        output.extend_from_slice(bloque);
        Ok(())
    })?;
    Ok(output)
}

/// Probe WAV PCM16 sin decodificar: (canales, muestras por canal).
pub fn wav_info(p: &Path) -> Result<(u16, u64)> {
    let (_, channels, size) = wav_layout(p)?;
    Ok((channels, size / (channels as u64 * 2)))
}
pub fn read_wav(p: &Path) -> Result<Pcm> {
    let (f, channels, size) = wav_layout(p)?;
    let mut r = BufReader::new(f);
    let mut samples = Vec::with_capacity((size / 2) as usize);
    let mut buf = [0u8; 8192];
    let mut remain = size;
    while remain > 0 {
        let n = remain.min(buf.len() as u64) as usize;
        r.read_exact(&mut buf[..n])?;
        samples.extend(
            buf[..n]
                .chunks_exact(2)
                .map(|b| i16::from_le_bytes([b[0], b[1]])),
        );
        remain -= n as u64;
    }
    Ok(Pcm {
        channels,
        data: samples,
    })
}
pub fn write_wav(w: &mut impl Write, pcm: &Pcm, frames: usize) -> Result<()> {
    if !matches!(pcm.channels, 1 | 2 | 6) {
        return Err("unsupported channel count".into());
    }
    let count = frames
        .checked_mul(pcm.channels as usize)
        .ok_or("audio size overflow")?;
    let size = u32::try_from(count.checked_mul(2).ok_or("audio size overflow")?)?;
    let riff = size.checked_add(36).ok_or("RIFF overflow")?;
    w.write_all(b"RIFF")?;
    w.write_all(&riff.to_le_bytes())?;
    w.write_all(b"WAVEfmt ")?;
    w.write_all(&16u32.to_le_bytes())?;
    w.write_all(&1u16.to_le_bytes())?;
    w.write_all(&pcm.channels.to_le_bytes())?;
    w.write_all(&(SR as u32).to_le_bytes())?;
    w.write_all(&(SR as u32 * pcm.channels as u32 * 2).to_le_bytes())?;
    w.write_all(&(pcm.channels * 2).to_le_bytes())?;
    w.write_all(&16u16.to_le_bytes())?;
    w.write_all(b"data")?;
    w.write_all(&size.to_le_bytes())?;
    let mut buf = Vec::with_capacity(8192);
    for i in 0..count {
        buf.extend_from_slice(&pcm.data.get(i).copied().unwrap_or(0).to_le_bytes());
        if buf.len() >= 8192 {
            w.write_all(&buf)?;
            buf.clear();
        }
    }
    w.write_all(&buf)?;
    Ok(())
}
/// Gris 96×54 a 5 fps en flujo: un fotograma (5184 B) por llamada
/// a `sink`, memoria acotada a una fila fuente + ese fotograma,
/// sin fotograma fuente completo ni salida entera en RAM (la API
/// `Vec` cuesta 25,9 KB/s de material: 30 min = 46,6 MB).
/// Devuelve el número de fotogramas entregados.
pub fn gray_streaming(path: &Path, sink: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<usize> {
    let mut v = Y4m::open(path)?;
    let mut row = Vec::new();
    let mut out = Vec::with_capacity(96 * 54);
    let mut fotogramas = 0usize;
    for sample in (0..v.duration()).step_by((SR / 5) as usize) {
        v.gray96x54_at(sample, &mut row, &mut out)?;
        sink(&out)?;
        fotogramas += 1;
    }
    Ok(fotogramas)
}
pub fn gray(path: &Path) -> Result<Vec<u8>> {
    let mut result = Vec::new();
    gray_streaming(path, &mut |fotograma| {
        result.extend_from_slice(fotograma);
        Ok(())
    })?;
    Ok(result)
}

/// Probe WAV PCM16 44,1/48 kHz sin decodificar: (canales, muestras
/// por canal ya expresadas a 48 kHz, frecuencia de origen). A 44,1
/// la duración a 48 kHz es `round(n·160/147)`, la que produce
/// [`read_wav48`].
/// Rates WAV PCM16 del perfil nativo: 48 kHz exacto y conform
/// propio sinc-Blackman desde estos rates declarados.
pub const RATES_WAV_NATIVO: [u32; 8] = [
    8_000, 16_000, 22_050, 32_000, 44_100, 48_000, 88_200, 96_000,
];

fn razon_a_48k(rate: u32) -> (u64, u64) {
    // 48000/rate reducida: salida = entrada · p/q.
    let (mut a, mut b) = (48_000u64, u64::from(rate));
    let (mut x, mut y) = (a, b);
    while y != 0 {
        (x, y) = (y, x % y);
    }
    a /= x;
    b /= x;
    (a, b)
}

pub fn wav_info48(p: &Path) -> Result<(u16, u64, u32)> {
    let info = wav_sondear(p)?;
    let (pp, q) = razon_a_48k(info.rate);
    let frames48 = (info.frames * pp + q / 2) / q;
    Ok((info.canales, frames48, info.rate))
}

/// Lee WAV a la mezcla del editor: 48 kHz i16, mono/estéreo (si
/// la fuente es multicanal, downmix ITU declarado; para conservar
/// canales, [`read_wav48_canales`]). Perfil ancho C3/C4: PCM
/// 8/16/24/32, float 32/64, RF64/BWF, rates 8-192 kHz con el
/// resampleador propio sinc-Blackman (radio 64, corte en el
/// Nyquist menor). El conform completo lo nombra [`wav_sondear`].
pub fn read_wav48(p: &Path) -> Result<Pcm> {
    let info = wav_sondear(p)?;
    let pcm = read_wav48_canales(p)?;
    if info.canales > 2 {
        Ok(downmix_estereo(&pcm, info.mascara_canales))
    } else {
        Ok(pcm)
    }
}

/// Resampleo 44 100 → 48 000 histórico (razón 160/147), byte a
/// byte el de siempre: es el caso particular de
/// [`resample_a_48000`].
pub fn resample_44100_a_48000(pcm: &Pcm) -> Pcm {
    resample_a_48000(pcm, 44_100)
}

/// Resampleo rate→48 000 por canal, sinc ventaneado Blackman de
/// radio 64 muestras de entrada, corte en el Nyquist menor
/// (anti-alias al bajar). Bordes: fuera del archivo se asume
/// silencio (declarado; el transitorio dura el radio del núcleo).
pub fn resample_a_48000(pcm: &Pcm, rate: u32) -> Pcm {
    const RADIO: i64 = 64;
    let canales = pcm.channels as usize;
    let frames_in = pcm.frames();
    let (pp, q) = razon_a_48k(rate);
    let (pp, q) = (pp as usize, q as usize);
    let frames_out = (frames_in * pp + q / 2) / q;
    let mut data = vec![0i16; frames_out * canales];
    // Núcleo por fase: la fracción de entrada de la salida i es
    // (i·q mod p)/p. Tabla de fases solo si p es razonable; con
    // rates primos (p enorme) el núcleo se calcula por muestra con
    // la misma matemática, sin explotar memoria (C3).
    let corte = (48_000.0f64 / f64::from(rate)).min(1.0);
    let fases_tabla = if pp <= 8192 { pp } else { 0 };
    let mut nucleos = vec![[0.0f64; (2 * RADIO + 1) as usize]; fases_tabla];
    let nucleo_de = |frac: f64| -> [f64; (2 * RADIO + 1) as usize] {
        let mut nucleo = [0.0f64; (2 * RADIO + 1) as usize];
        let mut suma = 0.0;
        for (j, coef) in nucleo.iter_mut().enumerate() {
            let d = j as f64 - RADIO as f64 - frac;
            let ventana = {
                let x = (d + RADIO as f64) / (2.0 * RADIO as f64);
                if (0.0..=1.0).contains(&x) {
                    0.42 - 0.5 * (2.0 * std::f64::consts::PI * x).cos()
                        + 0.08 * (4.0 * std::f64::consts::PI * x).cos()
                } else {
                    0.0
                }
            };
            let sinc = if d.abs() < 1e-12 {
                corte
            } else {
                (std::f64::consts::PI * corte * d).sin() / (std::f64::consts::PI * d)
            };
            *coef = sinc * ventana;
            suma += *coef;
        }
        // Ganancia unidad en DC por fase: un constante cruza exacto.
        for coef in nucleo.iter_mut() {
            *coef /= suma;
        }
        nucleo
    };
    for (fase, nucleo) in nucleos.iter_mut().enumerate() {
        *nucleo = nucleo_de(fase as f64 / pp as f64);
    }
    for i in 0..frames_out {
        let centro = (i * q) / pp;
        let calculado;
        let nucleo = if fases_tabla > 0 {
            &nucleos[(i * q) % pp]
        } else {
            calculado = nucleo_de(((i * q) % pp) as f64 / pp as f64);
            &calculado
        };
        for c in 0..canales {
            let mut acc = 0.0f64;
            for (j, coef) in nucleo.iter().enumerate() {
                let idx = centro as i64 + j as i64 - RADIO;
                if idx >= 0 && (idx as usize) < frames_in {
                    acc += coef * f64::from(pcm.data[idx as usize * canales + c]);
                }
            }
            data[i * canales + c] = acc.round().clamp(-32768.0, 32767.0) as i16;
        }
    }
    Pcm {
        channels: pcm.channels,
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    fn temp(ext: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "native-media-{}-{}.{ext}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }
    #[test]
    fn block_mono_matches_pcm_at_block_boundaries() {
        for channels in [1u16, 2] {
            let p = temp("wav");
            let pcm = Pcm {
                channels,
                data: (0..8193 * usize::from(channels))
                    .map(|i| (i * 257) as i16)
                    .collect(),
            };
            let mut bytes = Cursor::new(Vec::new());
            write_wav(&mut bytes, &pcm, 8193).unwrap();
            let mut bytes = bytes.into_inner();
            std::fs::write(&p, &bytes).unwrap();
            assert_eq!(
                crate::audio_with(&p, false).unwrap(),
                read_wav(&p).unwrap().mono()
            );
            bytes.pop();
            std::fs::write(&p, bytes).unwrap();
            assert!(crate::audio_with(&p, false).is_err());
            std::fs::remove_file(p).unwrap();
        }
    }
    #[test]
    fn wav_roundtrip() {
        let p = temp("wav");
        let pcm = Pcm {
            channels: 2,
            data: vec![100, -100, 32767, -32768],
        };
        let mut bytes = Cursor::new(Vec::new());
        write_wav(&mut bytes, &pcm, 2).unwrap();
        std::fs::write(&p, bytes.into_inner()).unwrap();
        let got = read_wav(&p).unwrap();
        assert_eq!(got.channels, 2);
        assert_eq!(got.data, pcm.data);
        std::fs::remove_file(p).unwrap();
    }
    #[test]
    fn y4m_index() {
        let p = temp("y4m");
        let mut b = b"YUV4MPEG2 W2 H2 F30:1 Ip A1:1 C420jpeg\nFRAME\n".to_vec();
        b.extend([16, 20, 30, 40, 128, 128]);
        b.extend(b"FRAME\n");
        b.extend([40, 30, 20, 16, 128, 128]);
        std::fs::write(&p, b).unwrap();
        let mut v = Y4m::open(&p).unwrap();
        assert_eq!(v.duration(), 3200);
        let mut f = Vec::new();
        v.frame_at(1600, &mut f).unwrap();
        assert_eq!(f[0], 40);
        drop(v);
        std::fs::remove_file(p).unwrap();
    }
    #[test]
    fn truncated_y4m() {
        let p = temp("y4m");
        std::fs::write(&p, b"YUV4MPEG2 W2 H2 F30:1 Ip A1:1 C420jpeg\nFRAME\n123").unwrap();
        assert!(Y4m::open(&p).is_err());
        std::fs::remove_file(p).unwrap();
    }
    #[test]
    fn resample_constante_exacto_y_longitud() {
        let pcm = Pcm {
            channels: 2,
            data: vec![12345; 44100 * 2],
        };
        let out = resample_44100_a_48000(&pcm);
        assert_eq!(out.frames(), 48000);
        // Interior exacto (DC ganancia unidad por fase); bordes con
        // silencio asumido declarado.
        assert!(
            out.data[1000..out.data.len() - 1000]
                .iter()
                .all(|&v| v == 12345)
        );
    }
    #[test]
    fn resample_seno_contra_referencia_matematica() {
        // Seno 440 Hz a 44,1 kHz → debe ser el mismo seno a 48 kHz.
        let n = 44100usize;
        let pcm = Pcm {
            channels: 1,
            data: (0..n)
                .map(|i| {
                    ((2.0 * std::f64::consts::PI * 440.0 * i as f64 / 44100.0).sin()
                        * 0.8
                        * 32767.0)
                        .round() as i16
                })
                .collect(),
        };
        let out = resample_44100_a_48000(&pcm);
        assert_eq!(out.frames(), 48000);
        let (mut suma, mut max, mut cuenta) = (0.0f64, 0.0f64, 0usize);
        for i in 480..48000 - 480 {
            let esperado =
                (2.0 * std::f64::consts::PI * 440.0 * i as f64 / 48000.0).sin() * 0.8 * 32767.0;
            let dif = (f64::from(out.data[i]) - esperado).abs();
            suma += dif;
            max = max.max(dif);
            cuenta += 1;
        }
        let mae = suma / cuenta as f64;
        println!("RESAMPLE 44,1→48 seno 440Hz: MAE={mae:.3} LSB máx={max:.3} LSB");
        assert!(mae < 2.0 && max < 16.0, "MAE={mae} máx={max}");
        // Seno agudo 15 kHz: dentro de banda, amplitud conservada.
        let pcm = Pcm {
            channels: 1,
            data: (0..n)
                .map(|i| {
                    ((2.0 * std::f64::consts::PI * 15000.0 * i as f64 / 44100.0).sin()
                        * 0.8
                        * 32767.0)
                        .round() as i16
                })
                .collect(),
        };
        let out = resample_44100_a_48000(&pcm);
        let pico = out.data[480..48000 - 480]
            .iter()
            .map(|v| v.unsigned_abs())
            .max()
            .unwrap();
        println!("RESAMPLE seno 15kHz: pico={pico} (esperado ~26214)");
        assert!(pico > 25000 && pico < 27500, "pico={pico}");
    }
    #[test]
    fn resample_otros_rates_contra_referencia() {
        // Constante exacto y longitud exacta en cada rate del perfil;
        // seno 440 Hz contra referencia matemática; alias: tono de
        // 30 kHz a 96 kHz debe atenuarse al bajar a 48 kHz.
        for rate in RATES_WAV_NATIVO {
            let pcm = Pcm {
                channels: 2,
                data: vec![12345; (rate as usize) * 2],
            };
            let out = resample_a_48000(&pcm, rate);
            assert_eq!(out.frames(), 48000, "rate {rate}");
            assert!(
                out.data[2000..94000].iter().all(|&v| v == 12345),
                "constante rate {rate}"
            );
            let n = rate as usize;
            let pcm = Pcm {
                channels: 1,
                data: (0..n)
                    .map(|i| {
                        ((2.0 * std::f64::consts::PI * 440.0 * i as f64 / rate as f64).sin()
                            * 0.8
                            * 32767.0)
                            .round() as i16
                    })
                    .collect(),
            };
            let out = resample_a_48000(&pcm, rate);
            let (mut suma, mut cuenta) = (0.0f64, 0usize);
            for i in 480..48000 - 480 {
                let esperado =
                    (2.0 * std::f64::consts::PI * 440.0 * i as f64 / 48000.0).sin() * 0.8 * 32767.0;
                suma += (f64::from(out.data[i]) - esperado).abs();
                cuenta += 1;
            }
            let mae = suma / cuenta as f64;
            println!("RESAMPLE {rate}→48000 seno 440Hz MAE={mae:.3} LSB");
            assert!(mae < 4.0, "rate {rate} MAE={mae}");
        }
        let pcm = Pcm {
            channels: 1,
            data: (0..96000)
                .map(|i| {
                    ((2.0 * std::f64::consts::PI * 30000.0 * i as f64 / 96000.0).sin()
                        * 0.8
                        * 32767.0)
                        .round() as i16
                })
                .collect(),
        };
        let out = resample_a_48000(&pcm, 96000);
        let pico = out.data[480..48000 - 480]
            .iter()
            .map(|v| v.unsigned_abs())
            .max()
            .unwrap();
        println!("RESAMPLE alias 30kHz@96k→48k pico={pico} (entrada ~26214)");
        assert!(pico < 2621, "alias atenuado >20 dB: pico={pico}");
    }
    #[test]
    fn gris_en_flujo_identico_al_muestreo_historico() {
        // Geometrías: bajo el umbral de filas (H≤36), sobre él y no
        // múltiplos de 96×54. Referencia: muestreo directo del
        // fotograma completo, como hacía `gray` antes del flujo.
        for (w, h) in [
            (2usize, 2usize),
            (96, 54),
            (128, 72),
            (320, 180),
            (190, 106),
        ] {
            let p = temp("y4m");
            let mut b = format!("YUV4MPEG2 W{w} H{h} F30:1 Ip A1:1 C420jpeg\n").into_bytes();
            for i in 0..12usize {
                b.extend(b"FRAME\n");
                b.extend((0..w * h * 3 / 2).map(|j| ((j * 31 + i * 17) % 251) as u8));
            }
            std::fs::write(&p, &b).unwrap();
            let mut v = Y4m::open(&p).unwrap();
            let mut referencia = Vec::new();
            let mut frame = Vec::new();
            for sample in (0..v.duration()).step_by((SR / 5) as usize) {
                v.frame_at(sample, &mut frame).unwrap();
                for y in 0..54 {
                    for x in 0..96 {
                        referencia.push(frame[(y * h / 54) * w + x * w / 96]);
                    }
                }
            }
            drop(v);
            assert_eq!(gray(&p).unwrap(), referencia, "{w}x{h}");
            let mut en_flujo = Vec::new();
            let n = gray_streaming(&p, &mut |f| {
                assert_eq!(f.len(), 96 * 54);
                en_flujo.extend_from_slice(f);
                Ok(())
            })
            .unwrap();
            assert_eq!(n * 96 * 54, referencia.len());
            assert_eq!(en_flujo, referencia, "{w}x{h} flujo");
            std::fs::remove_file(p).unwrap();
        }
    }
    #[test]
    fn audio_en_flujo_identico_y_acotado() {
        for channels in [1u16, 2] {
            let p = temp("wav");
            let pcm = Pcm {
                channels,
                data: (0..10_000 * usize::from(channels))
                    .map(|i| (i * 257) as i16)
                    .collect(),
            };
            let mut bytes = Cursor::new(Vec::new());
            write_wav(&mut bytes, &pcm, 10_000).unwrap();
            std::fs::write(&p, bytes.into_inner()).unwrap();
            let mut en_flujo = Vec::new();
            let n = wav_mono48_streaming(&p, &mut |b| {
                assert!(b.len() <= 4096);
                en_flujo.extend_from_slice(b);
                Ok(())
            })
            .unwrap();
            assert_eq!(n, 10_000);
            assert_eq!(en_flujo, wav_mono48(&p).unwrap());
            std::fs::remove_file(p).unwrap();
        }
    }
    #[test]
    fn wav_flujo_acceso_aleatorio_identico_a_read_wav48() {
        for channels in [1u16, 2] {
            let p = temp("wav");
            let frames = 20_000usize;
            let pcm = Pcm {
                channels,
                data: (0..frames * usize::from(channels))
                    .map(|i| (((i * 131) % 60000) as i32 - 30000) as i16)
                    .collect(),
            };
            let mut bytes = Cursor::new(Vec::new());
            write_wav(&mut bytes, &pcm, frames).unwrap();
            std::fs::write(&p, bytes.into_inner()).unwrap();
            let referencia = read_wav48(&p).unwrap();
            let mut flujo = WavFlujo::abrir(&p).unwrap().expect("48 kHz en flujo");
            assert_eq!(flujo.channels, channels);
            assert_eq!(flujo.frames(), frames);
            // Acceso desordenado cruzando bloques de caché (4096).
            for &frame in &[0usize, 4095, 4096, 19_999, 8_192, 1, 12_345, 4097] {
                for canal in 0..usize::from(channels) {
                    assert_eq!(
                        flujo.muestra(frame, canal).unwrap(),
                        referencia.data[frame * usize::from(channels) + canal],
                        "{frame}/{canal}"
                    );
                }
            }
            assert_eq!(flujo.muestra(frames + 100, 0).unwrap(), 0);
            std::fs::remove_file(p).unwrap();
        }
    }

    #[test]
    fn conform_10bit_contra_referencia_flotante() {
        // Barrido completo 0..=1023 en luma y croma 4:2:0: la
        // conversión entera debe ser el redondeo exacto de v/4.
        let (w, h) = (64usize, 32usize);
        let mut crudo = Vec::new();
        for i in 0..w * h * 3 / 2 {
            crudo.extend_from_slice(&((i % 1024) as u16).to_le_bytes());
        }
        let mut out = Vec::new();
        conformar_a_canonico(PerfilY4m::Extendido420Diez, w, h, &crudo, &mut out).unwrap();
        let mut max = 0.0f64;
        for i in 0..w * h * 3 / 2 {
            let esperado = ((i % 1024) as f64 / 4.0).round().min(255.0);
            max = max.max((f64::from(out[i]) - esperado).abs());
        }
        println!("CONFORM 10→8 bit barrido 0..1023: error máx vs v/4 = {max}");
        assert_eq!(max, 0.0);
        // Anclas de rango limitado exactas.
        for (v, esperado) in [
            (64u16, 16u8),
            (940, 235),
            (512, 128),
            (960, 240),
            (0, 0),
            (1023, 255),
        ] {
            let mut c = vec![0u8; 2 * 2 * 3 / 2 * 2];
            for i in 0..6 {
                c[2 * i..2 * i + 2].copy_from_slice(&v.to_le_bytes());
            }
            let mut o = Vec::new();
            conformar_a_canonico(PerfilY4m::Extendido420Diez, 2, 2, &c, &mut o).unwrap();
            assert!(o.iter().all(|&x| x == esperado), "{v}→{o:?}");
        }
    }
    #[test]
    fn conform_422_contra_referencia_de_siting() {
        // Referencia flotante independiente: croma 4:2:2 co-sitiado a
        // la izquierda/por fila → centrado 4:2:0 interpolando en la
        // posición exacta (horizontal 3/4+1/4, vertical 1/2+1/2).
        for perfil in [PerfilY4m::Extendido422, PerfilY4m::Extendido422Diez] {
            let (w, h) = (32usize, 16usize);
            let diez = perfil.diez_bits();
            let maxv = if diez { 1023u32 } else { 255 };
            let valor = |i: usize| ((i * 37 + 11) % (maxv as usize + 1)) as u32;
            let mut crudo = Vec::new();
            for i in 0..w * h * 2 {
                if diez {
                    crudo.extend_from_slice(&(valor(i) as u16).to_le_bytes());
                } else {
                    crudo.push(valor(i) as u8);
                }
            }
            let mut out = Vec::new();
            conformar_a_canonico(perfil, w, h, &crudo, &mut out).unwrap();
            let escala = if diez { 4.0 } else { 1.0 };
            let (cw, ch) = (w / 2, h / 2);
            let mut max = 0.0f64;
            for plano in 0..2 {
                let base = w * h + plano * cw * h;
                for y in 0..ch {
                    for x in 0..cw {
                        let x1 = (x + 1).min(cw - 1);
                        let f = |fila: usize, col: usize| f64::from(valor(base + fila * cw + col));
                        let esperado = ((0.75 * f(2 * y, x) + 0.25 * f(2 * y, x1))
                            + (0.75 * f(2 * y + 1, x) + 0.25 * f(2 * y + 1, x1)))
                            / 2.0
                            / escala;
                        let got = f64::from(out[w * h + plano * cw * ch + y * cw + x]);
                        max = max.max((got - esperado).abs());
                    }
                }
            }
            println!(
                "CONFORM {perfil:?} croma vs referencia siting: error máx = {max:.3} niveles 8-bit"
            );
            assert!(max <= 1.0, "{perfil:?} error {max}");
            // Luma: identidad (8-bit) o v/4 exacto (10-bit).
            for i in 0..w * h {
                assert_eq!(
                    f64::from(out[i]),
                    (f64::from(valor(i)) / escala).round().min(255.0)
                );
            }
        }
    }
    #[test]
    fn ida_y_vuelta_perfiles_extendidos_medida() {
        let (w, h) = (32usize, 16usize);
        let canonico: Vec<u8> = (0..w * h * 3 / 2)
            .map(|i| ((i * 53 + 7) % 256) as u8)
            .collect();
        for perfil in PerfilY4m::TODOS {
            let mut expandido = Vec::new();
            expandir_desde_canonico(perfil, w, h, &canonico, &mut expandido).unwrap();
            assert_eq!(expandido.len(), perfil.bytes_fotograma(w, h));
            let mut vuelta = Vec::new();
            conformar_a_canonico(perfil, w, h, &expandido, &mut vuelta).unwrap();
            let max = canonico
                .iter()
                .zip(&vuelta)
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap();
            println!("IDA/VUELTA canónico→{perfil:?}→canónico: error máx = {max} niveles");
            match perfil {
                PerfilY4m::Base420 | PerfilY4m::Extendido420Diez => {
                    assert_eq!(max, 0, "{perfil:?} debe ser exacto")
                }
                _ => assert!(max <= 64, "{perfil:?} error de croma acotado: {max}"),
            }
        }
        // 10-bit → canónico → 10-bit: cuantización ≤2 niveles de 10-bit.
        let mut crudo = Vec::new();
        for i in 0..w * h * 3 / 2 {
            crudo.extend_from_slice(&(((i * 29) % 1024) as u16).to_le_bytes());
        }
        let mut canon = Vec::new();
        conformar_a_canonico(PerfilY4m::Extendido420Diez, w, h, &crudo, &mut canon).unwrap();
        let mut vuelta = Vec::new();
        expandir_desde_canonico(PerfilY4m::Extendido420Diez, w, h, &canon, &mut vuelta).unwrap();
        let max = (0..w * h * 3 / 2)
            .map(|i| {
                let a = u16::from_le_bytes([crudo[2 * i], crudo[2 * i + 1]]);
                let b = u16::from_le_bytes([vuelta[2 * i], vuelta[2 * i + 1]]);
                a.abs_diff(b)
            })
            .max()
            .unwrap();
        println!("IDA/VUELTA 10-bit→canónico→10-bit: error máx = {max} niveles de 10-bit");
        assert!(
            max <= 3,
            "cuantización ≤2 y 3 en el tope 1023 por clamp: {max}"
        );
    }
    #[test]
    fn y4m_extendido_importa_analiza_y_se_abstiene() {
        // Importar + analizar (gris) en cada perfil extendido.
        for perfil in [
            PerfilY4m::Extendido422,
            PerfilY4m::Extendido420Diez,
            PerfilY4m::Extendido422Diez,
        ] {
            let (w, h) = (96usize, 54usize);
            let p = temp("y4m");
            let mut b =
                format!("YUV4MPEG2 W{w} H{h} F30:1 Ip A1:1 {}\n", perfil.etiqueta()).into_bytes();
            let canonico: Vec<u8> = (0..w * h * 3 / 2)
                .map(|i| (16 + (i * 7) % 220) as u8)
                .collect();
            let mut crudo = Vec::new();
            expandir_desde_canonico(perfil, w, h, &canonico, &mut crudo).unwrap();
            for _ in 0..3 {
                b.extend(b"FRAME\n");
                b.extend(&crudo);
            }
            std::fs::write(&p, &b).unwrap();
            let mut v = Y4m::open(&p).unwrap();
            assert_eq!(v.perfil, perfil);
            assert_eq!(v.frame_count(), 3);
            let mut frame = Vec::new();
            v.read_ordinal(0, &mut frame).unwrap();
            assert_eq!(frame.len(), w * h * 3 / 2);
            // Luma exacta en los tres perfiles (expansión v<<2 / copia).
            assert_eq!(&frame[..w * h], &canonico[..w * h], "{perfil:?} luma");
            drop(v);
            let gris = gray(&p).unwrap();
            assert_eq!(gris.len(), 96 * 54);
            assert_eq!(&gris[..], &canonico[..96 * 54], "{perfil:?} gris=luma");
            std::fs::remove_file(&p).unwrap();
        }
        // Abstenciones declaradas, nombrando el motivo (C1/C2 ya
        // entran con conform; quedan entrelazado, fps y etiqueta ajena).
        for (cabecera, aguja) in [
            ("YUV4MPEG2 W4 H4 F30:1 Ip A1:1 C420paldv\n", "C420paldv"),
            (
                "YUV4MPEG2 W4 H4 F30:1 It A1:1 C420jpeg\n",
                "presupuesto declarado",
            ),
            (
                "YUV4MPEG2 W4 H4 F240:1 Ip A1:1 C420jpeg\n",
                "presupuesto declarado",
            ),
        ] {
            let p = temp("y4m");
            std::fs::write(&p, cabecera).unwrap();
            let e = Y4m::open(&p).err().unwrap().to_string();
            assert!(e.contains(aguja), "{cabecera:?} → {e}");
            std::fs::remove_file(&p).unwrap();
        }
        // Muestra de 10-bit corrupta (>1023): abstención al leer, no
        // reinterpretación como <<6.
        let p = temp("y4m");
        let mut b = b"YUV4MPEG2 W2 H2 F30:1 Ip A1:1 C420p10\nFRAME\n".to_vec();
        for _ in 0..6 {
            b.extend_from_slice(&4000u16.to_le_bytes());
        }
        std::fs::write(&p, &b).unwrap();
        let mut v = Y4m::open(&p).unwrap();
        let mut frame = Vec::new();
        let e = v.read_ordinal(0, &mut frame).unwrap_err().to_string();
        assert!(e.contains("fuera de rango"), "{e}");
        drop(v);
        std::fs::remove_file(&p).unwrap();
    }
    #[test]
    fn y4m_c1_c2_conform_medido() {
        // C1: cada perfil de entrada importa, analiza (gris) y nombra
        // su conform; luma exacta tras expansión v<<s.
        for perfil in PerfilY4m::TODOS_ENTRADA {
            let (w, h) = (96usize, 54usize);
            let p = temp("y4m");
            let mut b =
                format!("YUV4MPEG2 W{w} H{h} F30:1 Ip A1:1 {}\n", perfil.etiqueta()).into_bytes();
            let canonico: Vec<u8> = (0..w * h * 3 / 2)
                .map(|i| (16 + (i * 7) % 220) as u8)
                .collect();
            let mut crudo = Vec::new();
            expandir_desde_canonico(perfil, w, h, &canonico, &mut crudo).unwrap();
            for _ in 0..3 {
                b.extend(b"FRAME\n");
                b.extend(&crudo);
            }
            std::fs::write(&p, &b).unwrap();
            let mut v = Y4m::open(&p).unwrap();
            assert_eq!(v.perfil, perfil);
            assert_eq!((v.width, v.height), (w, h), "{perfil:?}");
            if perfil == PerfilY4m::Base420 {
                assert!(v.conform.is_none());
            } else {
                assert!(
                    v.conform
                        .as_deref()
                        .unwrap_or("")
                        .contains(perfil.etiqueta()),
                    "{perfil:?} conform nombrado"
                );
            }
            let mut frame = Vec::new();
            v.read_ordinal(0, &mut frame).unwrap();
            assert_eq!(
                &frame[..w * h],
                &canonico[..w * h],
                "{perfil:?} luma exacta"
            );
            if perfil.sub() == Sub::Mono {
                assert!(
                    frame[w * h..].iter().all(|&c| c == 128),
                    "{perfil:?} croma neutro"
                );
            }
            drop(v);
            assert_eq!(gray(&p).unwrap().len(), 96 * 54, "{perfil:?} gris");
            std::fs::remove_file(&p).unwrap();
        }
        // C1 profundidad: anclas de rango limitado exactas 12/14/16-bit.
        for (perfil, negro, blanco, centro) in [
            (PerfilY4m::Profundo420Doce, 256u16, 3760u16, 2048u16),
            (PerfilY4m::Profundo420Catorce, 1024, 15040, 8192),
            (PerfilY4m::Profundo420Dieciseis, 4096, 60160, 32768),
        ] {
            for (v, esperado) in [(negro, 16u8), (blanco, 235), (centro, 128)] {
                let mut c = Vec::new();
                for _ in 0..6 {
                    c.extend_from_slice(&v.to_le_bytes());
                }
                let mut o = Vec::new();
                conformar_a_canonico(perfil, 2, 2, &c, &mut o).unwrap();
                assert!(o.iter().all(|&x| x == esperado), "{perfil:?} {v}→{o:?}");
            }
        }
        // C1 4:4:4: croma caja 2×2 contra referencia flotante.
        let (w, h) = (32usize, 16usize);
        let valor = |i: usize| ((i * 37 + 11) % 256) as u8;
        let crudo: Vec<u8> = (0..w * h * 3).map(valor).collect();
        let mut out = Vec::new();
        conformar_a_canonico(PerfilY4m::Completo444, w, h, &crudo, &mut out).unwrap();
        let mut max = 0.0f64;
        for plano in 0..2 {
            let base = w * h + plano * w * h;
            for y in 0..h / 2 {
                for x in 0..w / 2 {
                    let esperado = (f64::from(valor(base + 2 * y * w + 2 * x))
                        + f64::from(valor(base + 2 * y * w + 2 * x + 1))
                        + f64::from(valor(base + (2 * y + 1) * w + 2 * x))
                        + f64::from(valor(base + (2 * y + 1) * w + 2 * x + 1)))
                        / 4.0;
                    max = max.max(
                        (f64::from(out[w * h + plano * (w / 2) * (h / 2) + y * (w / 2) + x])
                            - esperado)
                            .abs(),
                    );
                }
            }
        }
        println!("CONFORM C444 caja 2x2 vs referencia: error máx = {max:.3}");
        assert!(max <= 0.5);
        // C2 rango completo: anclas exactas y referencia flotante.
        let mut crudo = vec![0u8; 4 * 4 * 3 / 2];
        for (i, v) in [0u8, 255, 128, 64].iter().enumerate() {
            crudo[i] = *v;
        }
        for i in 16..24 {
            crudo[i] = [0u8, 255, 128, 64][i % 4];
        }
        let mut out = Vec::new();
        conformar_a_canonico_ex(PerfilY4m::Base420, 4, 4, true, &crudo, &mut out).unwrap();
        assert_eq!(&out[..4], &[16, 235, 126, 71], "luma completo→limitado");
        assert_eq!(&out[16..20], &[16, 240, 128, 72], "croma completo→limitado");
        // C2 impares + PAR: geometría canónica y conform nombrado.
        let p = temp("y4m");
        let mut b = b"YUV4MPEG2 W5 H3 F30:1 Ip A2:1 C420jpeg\n".to_vec();
        // 5×3 4:2:0: luma 15, croma 3×2 ×2.
        let frame: Vec<u8> = (0..15 + 12).map(|i| (16 + i * 3) as u8).collect();
        for _ in 0..2 {
            b.extend(b"FRAME\n");
            b.extend(&frame);
        }
        std::fs::write(&p, &b).unwrap();
        let mut v = Y4m::open(&p).unwrap();
        assert_eq!((v.fuente_width, v.fuente_height), (5, 3));
        assert_eq!(
            (v.width, v.height),
            (12, 4),
            "impar→par y PAR 2:1 duplica ancho"
        );
        let conform = v.conform.clone().unwrap();
        assert!(
            conform.contains("impares") && conform.contains("PAR 2:1"),
            "{conform}"
        );
        let mut f = Vec::new();
        v.read_ordinal(0, &mut f).unwrap();
        assert_eq!(f.len(), 12 * 4 * 3 / 2);
        // Borde replicado: última fila luma = fila fuente 2 remuestreada;
        // extremo derecho bilineal = último píxel fuente (16+4*3=28).
        assert_eq!(f[11], 28);
        drop(v);
        assert_eq!(gray(&p).unwrap().len(), 96 * 54);
        std::fs::remove_file(&p).unwrap();
        // Ida/vuelta de perfiles C1 medida (no fingida identidad).
        let (w, h) = (32usize, 16usize);
        let canonico: Vec<u8> = (0..w * h * 3 / 2)
            .map(|i| ((i * 53 + 7) % 256) as u8)
            .collect();
        for perfil in PerfilY4m::TODOS_ENTRADA {
            let mut expandido = Vec::new();
            expandir_desde_canonico(perfil, w, h, &canonico, &mut expandido).unwrap();
            let mut vuelta = Vec::new();
            conformar_a_canonico(perfil, w, h, &expandido, &mut vuelta).unwrap();
            let max_luma = canonico[..w * h]
                .iter()
                .zip(&vuelta[..w * h])
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap();
            assert_eq!(max_luma, 0, "{perfil:?} luma ida/vuelta exacta");
            let max_croma = canonico[w * h..]
                .iter()
                .zip(&vuelta[w * h..])
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap();
            println!("IDA/VUELTA {perfil:?}: croma error máx = {max_croma}");
            if perfil.sub() == Sub::S420 {
                assert_eq!(max_croma, 0, "{perfil:?}");
            }
        }
    }
 #[test]
 fn wav_c3_c4_ancho_medido(){
    fn wav_manual(formato:u16,canales:u16,rate:u32,bits:u16,mascara:u32,datos:&[u8],rf64:bool,bwf:bool)->Vec<u8>{
        let extensible=mascara!=0;
        let fmt_size=if extensible{40}else{16};
        let mut b=Vec::new();
        let riff_size=4+(8+fmt_size)+(8+datos.len())+if bwf{8+602}else{0}+if rf64{8+28}else{0};
        b.extend(if rf64{b"RF64"}else{b"RIFF"});
        b.extend(&(if rf64{u32::MAX}else{riff_size as u32}).to_le_bytes());
        b.extend(b"WAVE");
        if rf64{
            b.extend(b"ds64");b.extend(&28u32.to_le_bytes());
            b.extend(&(riff_size as u64).to_le_bytes());
            b.extend(&(datos.len() as u64).to_le_bytes());
            b.extend(&((datos.len()/(usize::from(canales)*usize::from(bits/8))) as u64).to_le_bytes());
            b.extend(&0u32.to_le_bytes());
        }
        if bwf{b.extend(b"bext");b.extend(&602u32.to_le_bytes());b.extend(vec![0u8;602]);}
        b.extend(b"fmt ");b.extend(&(fmt_size as u32).to_le_bytes());
        b.extend(&(if extensible{65534u16}else{formato}).to_le_bytes());
        b.extend(&canales.to_le_bytes());b.extend(&rate.to_le_bytes());
        b.extend(&(rate*u32::from(canales)*u32::from(bits/8)).to_le_bytes());
        b.extend(&(canales*(bits/8)).to_le_bytes());b.extend(&bits.to_le_bytes());
        if extensible{
            b.extend(&22u16.to_le_bytes());b.extend(&bits.to_le_bytes());
            b.extend(&mascara.to_le_bytes());
            b.extend(&[formato as u8,0,0,0,0,0,16,0,128,0,0,170,0,56,155,113]);
        }
        b.extend(b"data");
        b.extend(&(if rf64{u32::MAX}else{datos.len() as u32}).to_le_bytes());
        b.extend(datos);
        b
    }
    // PCM24 estéreo: cuantización declarada exacta en anclas.
    let mut datos=Vec::new();
    for v in [0i32,8388607,-8388608,4194304]{datos.extend(&v.to_le_bytes()[..3]);}
    let p=temp("wav");std::fs::write(&p,wav_manual(1,2,48000,24,0,&datos,false,false)).unwrap();
    let info=wav_sondear(&p).unwrap();
    assert!(info.conform.as_deref().unwrap().contains("PCM 24-bit"),"{info:?}");
    assert_eq!(read_wav48(&p).unwrap().data,vec![0,32767,-32768,16384]);
    std::fs::remove_file(&p).unwrap();
    // Float32 + RF64 + BWF.
    let mut datos=Vec::new();
    for v in [0.5f32,-0.5,1.0,-1.0]{datos.extend(&v.to_le_bytes());}
    let p=temp("wav");std::fs::write(&p,wav_manual(3,2,48000,32,0,&datos,true,true)).unwrap();
    let info=wav_sondear(&p).unwrap();
    assert!(info.rf64&&info.bwf);
    assert_eq!(read_wav48(&p).unwrap().data,vec![16384,-16384,32767,-32768]);
    std::fs::remove_file(&p).unwrap();
    // PCM8 unsigned y PCM32.
    let p=temp("wav");std::fs::write(&p,wav_manual(1,1,48000,8,0,&[0,128,255],false,false)).unwrap();
    assert_eq!(read_wav48(&p).unwrap().data,vec![-32768,0,32512]);
    std::fs::remove_file(&p).unwrap();
    // 5.1 con máscara: downmix ITU contra referencia manual.
    let mascara=0x1|0x2|0x4|0x8|0x10|0x20;
    let mut datos=Vec::new();
    // FL=10000 FR=20000 FC=10000 LFE=30000(no entra) BL=10000 BR=0
    for v in [10000i16,20000,10000,30000,10000,0]{datos.extend(&v.to_le_bytes());}
    let p=temp("wav");std::fs::write(&p,wav_manual(1,6,48000,16,mascara,&datos,false,false)).unwrap();
    let info=wav_sondear(&p).unwrap();
    assert!(info.conform.as_deref().unwrap().contains("downmix ITU"),"{info:?}");
    assert_eq!(read_wav48_canales(&p).unwrap().channels,6);
    let estereo=read_wav48(&p).unwrap();
    let esperado_l=(10000.0+0.7071*10000.0+0.7071*10000.0_f64).round() as i16;
    let esperado_r=(20000.0+0.7071*10000.0_f64).round() as i16;
    assert_eq!(estereo.data,vec![esperado_l,esperado_r]);
    assert_eq!(wav_mono48(&p).unwrap().len(),1);
    std::fs::remove_file(&p).unwrap();
    // Rates fuera de la tabla histórica: 11025, 192000 y primo 47999.
    for rate in [11025u32,192000,47999]{
        let n=rate as usize;
        let mut datos=Vec::new();
        for i in 0..n{
            let v=((2.0*std::f64::consts::PI*440.0*i as f64/rate as f64).sin()*0.8*32767.0).round() as i16;
            datos.extend(&v.to_le_bytes());
        }
        let p=temp("wav");std::fs::write(&p,wav_manual(1,1,rate,16,0,&datos,false,false)).unwrap();
        let out=read_wav48(&p).unwrap();
        assert_eq!(out.frames(),48000,"rate {rate}");
        let (mut suma,mut cuenta)=(0.0f64,0usize);
        for i in 480..48000-480{
            let esperado=(2.0*std::f64::consts::PI*440.0*i as f64/48000.0).sin()*0.8*32767.0;
            suma+=(f64::from(out.data[i])-esperado).abs();cuenta+=1;
        }
        let mae=suma/cuenta as f64;
        println!("WAV C3 {rate}→48000 seno 440Hz MAE={mae:.3} LSB");
        assert!(mae<4.0,"rate {rate} MAE={mae}");
        std::fs::remove_file(&p).unwrap();
    }
    // Fuera de perfil: abstención nombrada.
    let p=temp("wav");std::fs::write(&p,wav_manual(6,2,48000,16,0,&[0;8],false,false)).unwrap();
    assert!(wav_sondear(&p).unwrap_err().to_string().contains("formato 6"));
    std::fs::remove_file(&p).unwrap();
 }
}
