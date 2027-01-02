//! Decodificador FFV1 propio (Paquete C, A10), ingeniería limpia
//! desde la especificación pública RFC 9043 / draft-ietf-cellar-
//! ffv1-08: versiones 0, 1 y 3, range coder (coder_type 1 y 2 con
//! tabla de transición declarada) y Golomb-Rice (coder_type 0),
//! cuadros inter (el estado entrópico se conserva entre cuadros;
//! la predicción es siempre intra mediana), slices múltiples,
//! YCbCr con submuestreo/mono/alfa y JPEG2000-RCT.
//!
//! Conformidad: FFV1 es sin pérdida; la salida se contrasta
//! bit-exacta contra FFmpeg en el gate `tests/paquete_c_corpus.rs`
//! (hash de planos). Sin código de FFmpeg ni de craft: solo la
//! especificación (tablas de transición y log2_run son de la RFC).
//!
//! Abstenciones nombradas: versión distinta de 0/1/3, micro_version
//! desconocida, ec desconocido, intra desconocido, bits fuera de
//! 8..=16, submuestreo log2 > 3, primer cuadro no keyframe sin
//! parámetros, CRC de Configuration Record o de slice incorrecto.

use craft_video::frame::{ColorFamily, Plane, Samples, Subsampling, VideoFrame};

/// Tabla de transición por defecto (RFC 9043, figura de
/// default_state_transition).
const TRANSICION_DEFECTO: [i32; 256] = [
    0, 0, 0, 0, 0, 0, 0, 0, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36,
    37, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 56, 57,
    58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 75, 76, 77, 78, 79,
    80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 94, 94, 95, 96, 97, 98, 99, 100, 101,
    102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114, 114, 115, 116, 117, 118, 119,
    120, 121, 122, 123, 124, 125, 126, 127, 128, 129, 130, 131, 132, 133, 133, 134, 135, 136, 137,
    138, 139, 140, 141, 142, 143, 144, 145, 146, 147, 148, 149, 150, 151, 152, 152, 153, 154, 155,
    156, 157, 158, 159, 160, 161, 162, 163, 164, 165, 166, 167, 168, 169, 170, 171, 171, 172, 173,
    174, 175, 176, 177, 178, 179, 180, 181, 182, 183, 184, 185, 186, 187, 188, 189, 190, 190, 191,
    192, 194, 194, 195, 196, 197, 198, 199, 200, 201, 202, 202, 204, 205, 206, 207, 208, 209, 209,
    210, 211, 212, 213, 215, 215, 216, 217, 218, 219, 220, 220, 222, 223, 224, 225, 226, 227, 227,
    229, 229, 230, 231, 232, 234, 234, 235, 236, 237, 238, 239, 240, 241, 242, 243, 244, 245, 246,
    247, 248, 248, 0, 0, 0, 0, 0, 0, 0,
];

/// log2_run (RFC 9043, run mode Golomb-Rice).
const LOG2_RUN: [u32; 41] = [
    0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 9, 10, 11, 12, 13,
    14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24,
];

const CONTEXT_SIZE: usize = 32;

fn crc32_ieee(datos: &[u8]) -> u32 {
    // Polinomio IEEE 0x104C11DB7, valor inicial 0 (RFC 9043).
    let mut crc: u32 = 0;
    for &b in datos {
        crc ^= u32::from(b) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04C1_1DB7
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// Range coder de lectura (RFC 9043 §3.8.1.1). Lee 0 más allá del
/// fin del buffer (modo cerrado).
struct RangeCoder<'a> {
    datos: &'a [u8],
    pos: usize,
    low: u32,
    range: u32,
    uno: [u8; 256],
    cero: [u8; 256],
}

impl<'a> RangeCoder<'a> {
    fn nuevo(datos: &'a [u8], uno: [u8; 256], cero: [u8; 256]) -> Self {
        let b = |i: usize| u32::from(datos.get(i).copied().unwrap_or(0));
        Self {
            datos,
            pos: 2,
            low: (b(0) << 8) | b(1),
            range: 0xFF00,
            uno,
            cero,
        }
    }
    fn rac(&mut self, estado: &mut u8) -> u32 {
        let rangeoff = (self.range * u32::from(*estado)) >> 8;
        let bit = if self.low >= self.range - rangeoff {
            self.low -= self.range - rangeoff;
            self.range = rangeoff;
            *estado = self.uno[*estado as usize];
            1
        } else {
            self.range -= rangeoff;
            *estado = self.cero[*estado as usize];
            0
        };
        if self.range < 256 {
            self.range <<= 8;
            self.low = (self.low << 8)
                | u32::from(self.datos.get(self.pos).copied().unwrap_or(0));
            self.pos += 1;
        }
        bit
    }
    /// Símbolo escalar (RFC 9043 §3.8.1.2): cero, exponente,
    /// mantisa y signo opcional.
    fn simbolo(&mut self, estado: &mut [u8; CONTEXT_SIZE], con_signo: bool) -> Result<i32, String> {
        if self.rac(&mut estado[0]) == 1 {
            return Ok(0);
        }
        let mut e = 0usize;
        while self.rac(&mut estado[1 + e.min(9)]) == 1 {
            e += 1;
            if e > 30 {
                return Err("FFV1: exponente de símbolo fuera de rango".into());
            }
        }
        let mut a: i32 = 1 << e;
        for i in (0..e).rev() {
            if self.rac(&mut estado[22 + i.min(9)]) == 1 {
                a |= 1 << i;
            }
        }
        if con_signo && self.rac(&mut estado[11 + e.min(10)]) == 1 {
            a = -a;
        }
        Ok(a)
    }
    fn ur(&mut self, estado: &mut [u8; CONTEXT_SIZE]) -> Result<i32, String> {
        self.simbolo(estado, false)
    }
    fn sr(&mut self, estado: &mut [u8; CONTEXT_SIZE]) -> Result<i32, String> {
        self.simbolo(estado, true)
    }
    fn br(&mut self, estado: &mut [u8; CONTEXT_SIZE]) -> u32 {
        // Booleano de cabecera: un bit con el primer estado del
        // contexto compartido de cabecera.
        self.rac(&mut estado[0])
    }
}

/// Lector de bits MSB para Golomb-Rice.
struct Bits<'a> {
    datos: &'a [u8],
    pos: usize, // en bits
}
impl Bits<'_> {
    fn get(&mut self, n: u32) -> u32 {
        let mut v = 0u32;
        for _ in 0..n {
            let byte = self.datos.get(self.pos / 8).copied().unwrap_or(0);
            v = (v << 1) | u32::from((byte >> (7 - self.pos % 8)) & 1);
            self.pos += 1;
        }
        v
    }
    fn ur_golomb(&mut self, k: u32, bits: u32) -> i32 {
        for prefijo in 0..12u32 {
            if self.get(1) == 1 {
                return (self.get(k) + (prefijo << k)) as i32;
            }
        }
        self.get(bits) as i32 + 11
    }
    fn sr_golomb(&mut self, k: u32, bits: u32) -> i32 {
        let v = self.ur_golomb(k, bits);
        if v & 1 == 1 {
            -(v >> 1) - 1
        } else {
            v >> 1
        }
    }
}

/// Estado VLC por contexto (Golomb-Rice, RFC 9043 §3.8.2.3).
#[derive(Clone, Copy)]
struct Vlc {
    count: i32,
    drift: i32,
    error_sum: i32,
    bias: i32,
}
impl Vlc {
    const INICIAL: Vlc = Vlc {
        count: 1,
        drift: 0,
        error_sum: 4,
        bias: 0,
    };
    fn simbolo(&mut self, bits: &mut Bits, bits_muestra: u32) -> i32 {
        let mut i = self.count;
        let mut k = 0u32;
        while i < self.error_sum {
            k += 1;
            i += i;
        }
        let mut v = bits.sr_golomb(k, bits_muestra);
        if 2 * self.drift < -self.count {
            v = -1 - v;
        }
        let ret = extender_signo(v + self.bias, bits_muestra);
        self.error_sum += v.abs();
        self.drift += v;
        if self.count == 128 {
            self.count >>= 1;
            self.drift >>= 1;
            self.error_sum >>= 1;
        }
        self.count += 1;
        if self.drift <= -self.count {
            self.bias = (self.bias - 1).max(-128);
            self.drift = (self.drift + self.count).max(-self.count + 1);
        } else if self.drift > 0 {
            self.bias = (self.bias + 1).min(127);
            self.drift = (self.drift - self.count).min(0);
        }
        ret
    }
}

fn extender_signo(v: i32, bits: u32) -> i32 {
    let shift = 32 - bits;
    (v << shift) >> shift
}

#[derive(Clone)]
struct QuantSet {
    /// 5 tablas × 256 entradas ya escaladas.
    tablas: [[i32; 256]; 5],
    contextos: usize,
    /// Estados iniciales range por contexto (None = todos 128).
    estados_iniciales: Option<Vec<[u8; CONTEXT_SIZE]>>,
}

#[derive(Clone)]
struct Parametros {
    version: i32,
    coder_type: i32,
    colorspace_type: i32, // 0 YCbCr, 1 JPEG2000-RCT
    bits: u32,
    chroma_planes: bool,
    log2_h: u32,
    log2_v: u32,
    extra_plane: bool,
    num_h_slices: usize,
    num_v_slices: usize,
    quant_sets: Vec<QuantSet>,
    ec: i32,
    intra: i32,
    uno: [u8; 256],
    cero: [u8; 256],
}

impl Parametros {
    fn planos(&self) -> usize {
        1 + if self.chroma_planes { 2 } else { 0 } + if self.extra_plane { 1 } else { 0 }
    }
    /// Índice de quant set por plano según cabecera de slice.
    fn quant_index(&self, indices: &[i32], plano: usize) -> usize {
        let idx = match plano {
            0 => indices.first().copied().unwrap_or(0),
            1 | 2 if self.chroma_planes => indices.get(1).copied().unwrap_or(0),
            _ => {
                let pos = if self.version <= 3 || self.chroma_planes {
                    2
                } else {
                    1
                };
                indices.get(pos).copied().unwrap_or(0)
            }
        };
        idx.max(0) as usize
    }
    fn descripcion(&self) -> String {
        format!(
            "FFV1 v{} {} {}-bit {}{}",
            self.version,
            match self.coder_type {
                0 => "Golomb-Rice",
                1 => "range coder",
                _ => "range coder (tabla alternativa)",
            },
            self.bits,
            if self.colorspace_type == 1 {
                "RGB (JPEG2000-RCT)".to_string()
            } else if self.chroma_planes {
                format!("YCbCr log2 {}×{}", self.log2_h, self.log2_v)
            } else {
                "mono".to_string()
            },
            if self.extra_plane { " + alfa" } else { "" }
        )
    }
}

fn leer_parametros(
    rc: &mut RangeCoder,
    cab: &mut [u8; CONTEXT_SIZE],
    con_config: bool,
) -> Result<Parametros, String> {
    let version = rc.ur(cab)?;
    if !matches!(version, 0 | 1 | 3) {
        return Err(format!(
            "FFV1 versión {version} fuera de la tabla medida (0, 1 y 3)"
        ));
    }
    if version >= 3 && !con_config {
        return Err("FFV1 v3 sin Configuration Record en el contenedor".into());
    }
    if version <= 1 && con_config {
        return Err("FFV1 v0/1 con Configuration Record: no conforme".into());
    }
    let micro = if version >= 3 { rc.ur(cab)? } else { 0 };
    if version >= 3 && micro > 4 {
        return Err(format!(
            "FFV1 v3 micro_version {micro} desconocida: abstención declarada"
        ));
    }
    let coder_type = rc.ur(cab)?;
    if !matches!(coder_type, 0 | 1 | 2) {
        return Err(format!("FFV1 coder_type {coder_type} desconocido"));
    }
    let mut delta = [0i32; 256];
    if coder_type > 1 {
        for d in delta.iter_mut().skip(1) {
            *d = rc.sr(cab)?;
        }
    }
    let mut uno = [0u8; 256];
    for i in 0..256 {
        uno[i] = (TRANSICION_DEFECTO[i] + delta[i]).clamp(0, 255) as u8;
    }
    let mut cero = [0u8; 256];
    for i in 1..256 {
        cero[i] = (256 - i32::from(uno[256 - i])).clamp(0, 255) as u8;
    }
    // La cabecera se sigue leyendo con la tabla por defecto; la
    // tabla declarada rige el contenido de los slices (medido:
    // cambiarla aquí desincroniza bits/croma en coder_type 2).
    let colorspace_type = rc.ur(cab)?;
    if !matches!(colorspace_type, 0 | 1) {
        return Err(format!(
            "FFV1 colorspace_type {colorspace_type} desconocido"
        ));
    }
    let bits = if version >= 1 {
        let b = rc.ur(cab)?;
        if b == 0 { 8 } else { b as u32 }
    } else {
        8
    };
    if !(8..=16).contains(&bits) {
        return Err(format!(
            "FFV1 {bits}-bit fuera de la tabla medida (8-16)"
        ));
    }
    let chroma_planes = rc.br(cab) == 1;
    let log2_h = rc.ur(cab)?.max(0) as u32;
    let log2_v = rc.ur(cab)?.max(0) as u32;
    if log2_h > 3 || log2_v > 3 {
        return Err(format!(
            "FFV1 submuestreo log2 {log2_h}×{log2_v} fuera de la tabla medida"
        ));
    }
    let extra_plane = rc.br(cab) == 1;
    let (num_h_slices, num_v_slices, quant_count) = if version >= 3 {
        (
            (rc.ur(cab)? + 1).max(1) as usize,
            (rc.ur(cab)? + 1).max(1) as usize,
            rc.ur(cab)?,
        )
    } else {
        (1, 1, 1)
    };
    if quant_count < 1 || quant_count > 64 {
        return Err(format!(
            "FFV1 quant_table_set_count {quant_count} fuera de rango"
        ));
    }
    let mut quant_sets = Vec::new();
    for _ in 0..quant_count {
        let mut tablas = [[0i32; 256]; 5];
        let mut scale: i64 = 1;
        for tabla in tablas.iter_mut() {
            // Cada tabla de cuantización tiene sus propios
            // estados iniciales 128, separados del contexto de
            // Parameters (que continúa en states_coded/ec/intra).
            let mut qcab = [128; CONTEXT_SIZE];
            let cab = &mut qcab;
            let mut v: i64 = 0;
            let mut k = 0usize;
            while k < 128 {
                let len = (rc.ur(cab)? + 1).max(1) as usize;
                for _ in 0..len {
                    if k < 128 {
                        tabla[k] = (scale * v) as i32;
                        k += 1;
                    }
                }
                v += 1;
                if v > 256 {
                    return Err("FFV1 tabla de cuantización desbordada".into());
                }
            }
            for k in 1..128 {
                tabla[256 - k] = -tabla[k];
            }
            tabla[128] = -tabla[127];
            scale *= 2 * v - 1;
            if scale > (1 << 28) {
                return Err("FFV1 escala de contextos desbordada".into());
            }
        }
        let contextos = ((scale + 1) / 2) as usize;
        quant_sets.push(QuantSet {
            tablas,
            contextos,
            estados_iniciales: None,
        });
    }
    let (mut ec, mut intra) = (0, 0);
    if version >= 3 {
        for set in quant_sets.iter_mut() {
            if rc.br(cab) == 1 {
                let mut estados = Vec::with_capacity(set.contextos);
                let mut pred = [128i32; CONTEXT_SIZE];
                for _ in 0..set.contextos {
                    let mut fila = [0u8; CONTEXT_SIZE];
                    for (k, celda) in fila.iter_mut().enumerate() {
                        let d = rc.sr(cab)?;
                        pred[k] = (pred[k] + d) & 255;
                        *celda = pred[k] as u8;
                    }
                    estados.push(fila);
                }
                set.estados_iniciales = Some(estados);
            }
        }
        ec = rc.ur(cab)?;
        intra = rc.ur(cab)?;
        if !matches!(ec, 0 | 1) {
            return Err(format!("FFV1 ec {ec} desconocido: abstención declarada"));
        }
        if !matches!(intra, 0 | 1) {
            return Err(format!(
                "FFV1 intra {intra} desconocido: abstención declarada"
            ));
        }
    }
    Ok(Parametros {
        version,
        coder_type,
        colorspace_type,
        bits,
        chroma_planes,
        log2_h,
        log2_v,
        extra_plane,
        num_h_slices,
        num_v_slices,
        quant_sets,
        ec,
        intra,
        uno,
        cero,
    })
}

/// Estado entrópico conservado entre cuadros (inter), por slice y
/// quant set: range o Golomb según coder_type.
enum EstadoSlice {
    Range(Vec<Vec<[u8; CONTEXT_SIZE]>>),
    Golomb(Vec<Vec<Vlc>>),
}

pub struct DecodificadorFfv1 {
    ancho: u32,
    alto: u32,
    params: Option<Parametros>,
    /// Estados por slice (índice en orden de aparición).
    estados: Vec<EstadoSlice>,
    /// Geometría de slices del último keyframe (restricción inter).
    slices_keyframe: Vec<(usize, usize, usize, usize)>,
    pub descripcion: String,
}

impl DecodificadorFfv1 {
    /// `extradata`: Configuration Record si el contenedor lo trae
    /// (v3); vacío para v0/1 (parámetros en el primer keyframe).
    pub fn nuevo(ancho: u32, alto: u32, extradata: &[u8]) -> Result<Self, String> {
        let mut dec = Self {
            ancho,
            alto,
            params: None,
            estados: Vec::new(),
            slices_keyframe: Vec::new(),
            descripcion: "FFV1".into(),
        };
        if !extradata.is_empty() {
            if extradata.len() < 5 {
                return Err("FFV1 Configuration Record truncado".into());
            }
            if crc32_ieee(extradata) != 0 {
                return Err(
                    "FFV1 Configuration Record con CRC incorrecto: abstención declarada".into(),
                );
            }
            let (uno, cero) = tablas_defecto();
            // Modo cerrado (RFC 9043): la longitud del flujo
            // range-coded es el registro sin su CRC de 4 bytes;
            // más allá se lee 0, nunca los bytes del CRC.
            let mut rc = RangeCoder::nuevo(&extradata[..extradata.len() - 4], uno, cero);
            let mut cab = [128u8; CONTEXT_SIZE];
            let params = leer_parametros(&mut rc, &mut cab, true)?;
            dec.descripcion = params.descripcion();
            dec.params = Some(params);
        }
        Ok(dec)
    }

    pub fn decodificar(&mut self, paquete: &[u8]) -> Result<VideoFrame, String> {
        if paquete.len() < 2 {
            return Err("FFV1 cuadro truncado".into());
        }
        // Primer slice: range coder desde el inicio del cuadro;
        // keyframe (br) y, en v0/1 keyframe, Parameters.
        // En v0/1 la cabecera del cuadro (keyframe +
        // Parameters) se lee siempre con la tabla por defecto;
        // la declarada rige solo el contenido. En v3 el
        // keyframe ya usa la tabla del Configuration Record.
        let (uno0, cero0) = match &self.params {
            Some(p) if p.version >= 3 => (p.uno, p.cero),
            _ => tablas_defecto(),
        };
        let mut rc = RangeCoder::nuevo(paquete, uno0, cero0);
        let mut cab = [128u8; CONTEXT_SIZE];
        let keyframe = rc.br(&mut cab) == 1;
        if keyframe && self.params.is_none() {
            cab = [128; CONTEXT_SIZE];
            let params = leer_parametros(&mut rc, &mut cab, false)?;
            rc.uno = params.uno;
            rc.cero = params.cero;
            self.descripcion = params.descripcion();
            self.params = Some(params);
        } else if keyframe
            && self
                .params
                .as_ref()
                .is_some_and(|p| p.version <= 1)
        {
            // v0/1: cada keyframe repite Parameters.
            cab = [128; CONTEXT_SIZE];
            let params = leer_parametros(&mut rc, &mut cab, false)?;
            rc.uno = params.uno;
            rc.cero = params.cero;
            self.descripcion = params.descripcion();
            self.params = Some(params);
        }
        let params = self
            .params
            .clone()
            .ok_or("FFV1 cuadro inter sin keyframe previo: abstención declarada")?;
        if !keyframe {
            rc.uno = params.uno;
            rc.cero = params.cero;
        }
        if params.intra == 1 && !keyframe {
            return Err("FFV1 intra=1 con cuadro no keyframe: no conforme".into());
        }
        let (w, h) = (self.ancho as usize, self.alto as usize);
        let n_planos = params.planos();
        // Planos codificados completos (i32 por muestra).
        let mut planos: Vec<Vec<i32>> = (0..n_planos)
            .map(|p| vec![0i32; ancho_plano(&params, p, w) * alto_plano(&params, p, h)])
            .collect();
        let mut rc = Some(rc);
        let mut offset = 0usize;
        let mut slice_idx = 0usize;
        let mut geometrias = Vec::new();
        loop {
            if offset >= paquete.len() {
                break;
            }
            let inicio_slice = offset;
            // Cabecera de slice (v3) con range coder propio; el
            // primer slice comparte el del keyframe/parámetros.
            // Slice Header tiene sus propios estados iniciales
            // 128, separados de keyframe/Parameters.
            let (mut src, mut scab) = if slice_idx == 0 {
                (rc.take().expect("primer slice"), [128; CONTEXT_SIZE])
            } else {
                (
                    RangeCoder::nuevo(&paquete[offset..], params.uno, params.cero),
                    [128u8; CONTEXT_SIZE],
                )
            };
            let (sx, sy, sw, sh, indices, sar) = if params.version >= 3 {
                let sx = src.ur(&mut scab)?.max(0) as usize;
                let sy = src.ur(&mut scab)?.max(0) as usize;
                let sw = (src.ur(&mut scab)? + 1).max(1) as usize;
                let sh = (src.ur(&mut scab)? + 1).max(1) as usize;
                let n_idx = 1
                    + usize::from(params.chroma_planes || params.version <= 3)
                    + usize::from(params.extra_plane);
                let mut indices = Vec::new();
                for _ in 0..n_idx {
                    indices.push(src.ur(&mut scab)?);
                }
                let _picture_structure = src.ur(&mut scab)?;
                let sar_num = src.ur(&mut scab)?;
                let sar_den = src.ur(&mut scab)?;
                let sar = if sar_num > 0 && sar_den > 0 {
                    Some((sar_num as u32, sar_den as u32))
                } else {
                    None
                };
                (sx, sy, sw, sh, indices, sar)
            } else {
                (0, 0, 1, 1, vec![0, 0, 0], None)
            };
            geometrias.push((sx, sy, sw, sh));
            // Píxeles del slice en el raster.
            let px = sx * w / params.num_h_slices;
            let py = sy * h / params.num_v_slices;
            let pw = (sx + sw) * w / params.num_h_slices - px;
            let ph = (sy + sh) * h / params.num_v_slices - py;
            if pw == 0 || ph == 0 || px + pw > w || py + ph > h {
                return Err("FFV1 slice fuera del cuadro".into());
            }
            // Estado del slice: keyframe reinicia, inter conserva.
            while self.estados.len() <= slice_idx {
                self.estados.push(estado_inicial(&params, &indices));
            }
            if keyframe {
                self.estados[slice_idx] = estado_inicial(&params, &indices);
            }
            let estado = &mut self.estados[slice_idx];
            if params.coder_type == 0 {
                // Sentinel: símbolo con estado 129 descartado; el
                // lector Golomb arranca un byte antes de lo leído.
                let mut centinela = 129u8;
                src.rac(&mut centinela);
                let inicio_golomb = inicio_slice + src.pos.saturating_sub(1);
                let mut bits = Bits {
                    datos: &paquete[inicio_golomb..],
                    pos: 0,
                };
                decodificar_slice(
                    &params,
                    &indices,
                    (px, py, pw, ph),
                    (w, h),
                    &mut planos,
                    Codificador::Golomb(&mut bits, estado),
                )?;
                // Pie de slice / siguiente slice.
                offset = siguiente_slice(&params, paquete, inicio_slice, slice_idx == 0)?;
                let _ = sar;
            } else {
                decodificar_slice(
                    &params,
                    &indices,
                    (px, py, pw, ph),
                    (w, h),
                    &mut planos,
                    Codificador::Range(&mut src, estado),
                )?;
                offset = siguiente_slice(&params, paquete, inicio_slice, slice_idx == 0)?;
                let _ = sar;
            }
            slice_idx += 1;
            if params.version <= 1 {
                break;
            }
        }
        if slice_idx == 0 {
            return Err("FFV1 cuadro sin slices".into());
        }
        if keyframe {
            self.slices_keyframe = geometrias;
        } else if !self.slices_keyframe.is_empty() && geometrias != self.slices_keyframe {
            return Err(
                "FFV1 cuadro inter con geometría de slices distinta del keyframe".into(),
            );
        }
        construir_frame(&params, self.ancho, self.alto, planos)
    }
}

fn tablas_defecto() -> ([u8; 256], [u8; 256]) {
    let mut uno = [0u8; 256];
    for i in 0..256 {
        uno[i] = TRANSICION_DEFECTO[i].clamp(0, 255) as u8;
    }
    let mut cero = [0u8; 256];
    for i in 1..256 {
        cero[i] = (256 - i32::from(uno[256 - i])).clamp(0, 255) as u8;
    }
    (uno, cero)
}

fn slot_plano(params: &Parametros, plano: usize) -> usize {
    match plano {
        0 => 0,
        1 | 2 if params.chroma_planes => 1,
        _ => {
            if params.chroma_planes {
                2
            } else {
                1
            }
        }
    }
}

/// Estado entrópico por slot de quant_table_set_index (Y,
/// Cb/Cr compartido, extra): cada slot tiene su copia, inicial
/// en keyframe según el set seleccionado y conservada en inter.
fn estado_inicial(params: &Parametros, indices: &[i32]) -> EstadoSlice {
    let slots = 1 + usize::from(params.chroma_planes) + usize::from(params.extra_plane);
    let set_de_slot = |slot: usize| {
        let plano = match slot {
            0 => 0,
            1 if params.chroma_planes => 1,
            _ => params.planos() - 1,
        };
        params.quant_index(indices, plano)
    };
    if params.coder_type == 0 {
        EstadoSlice::Golomb(
            (0..slots)
                .map(|slot| {
                    vec![
                        Vlc::INICIAL;
                        params.quant_sets[set_de_slot(slot).min(params.quant_sets.len() - 1)]
                            .contextos
                    ]
                })
                .collect(),
        )
    } else {
        EstadoSlice::Range(
            (0..slots)
                .map(|slot| {
                    let set = &params.quant_sets
                        [set_de_slot(slot).min(params.quant_sets.len() - 1)];
                    match &set.estados_iniciales {
                        Some(e) => e.clone(),
                        None => vec![[128u8; CONTEXT_SIZE]; set.contextos],
                    }
                })
                .collect(),
        )
    }
}

/// Offset del siguiente slice: v3 usa slice_size del pie (u24 BE
/// al final, con error_status+crc si ec=1); v0/1 un solo slice.
fn siguiente_slice(
    params: &Parametros,
    paquete: &[u8],
    inicio: usize,
    _primero: bool,
) -> Result<usize, String> {
    if params.version <= 1 {
        return Ok(paquete.len());
    }
    // slice_size (u24 BE en el pie) cuenta los bytes del slice
    // antes del pie; el slice completo es slice_size + pie
    // (3 bytes, u 8 con ec=1: error_status + CRC). Se busca el
    // fin coherente con el u24 leído en fin-pie.
    let pie = if params.ec == 1 { 8 } else { 3 };
    let mut fin = inicio + pie + 1;
    while fin <= paquete.len() {
        let pos_size = fin - pie;
        let size = (usize::from(paquete[pos_size]) << 16)
            | (usize::from(paquete[pos_size + 1]) << 8)
            | usize::from(paquete[pos_size + 2]);
        if inicio + size + pie == fin && size >= 1 {
            if params.ec == 1 {
                // Un candidato con error_status/CRC incoherente
                // es una coincidencia del u24 dentro del slice:
                // se sigue buscando el fin real. Solo si ningún
                // candidato valida se abstiene.
                if paquete[fin - 5] > 2 || crc32_ieee(&paquete[inicio..fin]) != 0 {
                    fin += 1;
                    continue;
                }
            }
            return Ok(fin);
        }
        fin += 1;
    }
    Err(
        "FFV1 slice_size del pie no coherente: abstención declarada".into(),
    )
}

fn ancho_plano(params: &Parametros, plano: usize, w: usize) -> usize {
    if plano == 0 || !params.chroma_planes || plano > 2 {
        w
    } else {
        w.div_ceil(1 << params.log2_h)
    }
}
fn alto_plano(params: &Parametros, plano: usize, h: usize) -> usize {
    if plano == 0 || !params.chroma_planes || plano > 2 {
        h
    } else {
        h.div_ceil(1 << params.log2_v)
    }
}

enum Codificador<'x, 'a> {
    Range(&'x mut RangeCoder<'a>, &'x mut EstadoSlice),
    Golomb(&'x mut Bits<'a>, &'x mut EstadoSlice),
}

/// Decodifica el contenido de un slice sobre los planos completos.
fn decodificar_slice(
    params: &Parametros,
    indices: &[i32],
    (px, py, pw, ph): (usize, usize, usize, usize),
    (w_frame, h_frame): (usize, usize),
    planos: &mut [Vec<i32>],
    mut cod: Codificador,
) -> Result<(), String> {
    let n_planos = params.planos();
    // Orden: YCbCr plano a plano; RCT por filas entre planos.
    let orden: Vec<(usize, usize)> = if params.colorspace_type == 1 {
        (0..ph)
            .flat_map(|y| (0..n_planos).map(move |p| (p, y)))
            .collect()
    } else {
        (0..n_planos)
            .flat_map(|p| {
                let alto = alto_plano(params, p, ph);
                (0..alto).map(move |y| (p, y))
            })
            .collect()
    };
    // Estado run por plano (Golomb): se reinicia por plano y slice.
    let mut run_index = vec![0usize; n_planos];
    let mut run_count = vec![0i32; n_planos];
    // 0 escalar, 1 en run, 2 nivel tras interrupción del run.
    let mut run_mode = vec![0u8; n_planos];
    for (p, y_local) in orden {
        let qidx = params.quant_index(indices, p);
        let set = params
            .quant_sets
            .get(qidx)
            .ok_or("FFV1 quant_table_set_index fuera de rango")?;
        // Geometría del plano dentro del slice.
        let (pw_p, ph_p, px_p, py_p) = if p == 0 || !params.chroma_planes || p > 2 {
            (pw, ph, px, py)
        } else {
            (
                pw.div_ceil(1 << params.log2_h),
                ph.div_ceil(1 << params.log2_v),
                px >> params.log2_h,
                py >> params.log2_v,
            )
        };
        let _ = ph_p;
        let y = py_p + y_local;
        let ancho_real = ancho_plano(params, p, w_frame);
        let _ = h_frame;
        // Acceso con borde de la RFC sobre el slice.
        let muestra = |planos: &[Vec<i32>], x: i32, yy: i32| -> i32 {
            let (x0, y0) = (px_p as i32, py_p as i32);
            let (lx, ly) = (x - x0, yy - y0);
            if ly < 0 {
                return 0;
            }
            if lx < -1 {
                return 0;
            }
            if lx == -1 {
                if ly == 0 {
                    return 0;
                }
                return planos[p][(y0 + ly - 1) as usize * ancho_real + x0 as usize];
            }
            let cx = if lx >= pw_p as i32 {
                x0 + pw_p as i32 - 1
            } else {
                x
            };
            planos[p][yy as usize * ancho_real + cx as usize]
        };
        for x_local in 0..pw_p {
            let x = (px_p + x_local) as i32;
            let yy = y as i32;
            let l = muestra(planos, x - 1, yy);
            let t = muestra(planos, x, yy - 1);
            let tl = muestra(planos, x - 1, yy - 1);
            let tr = muestra(planos, x + 1, yy - 1);
            let ll = muestra(planos, x - 2, yy);
            let tt = muestra(planos, x, yy - 2);
            let contexto = set.tablas[0][(l - tl) as u8 as usize]
                + set.tablas[1][(tl - t) as u8 as usize]
                + set.tablas[2][(t - tr) as u8 as usize]
                + set.tablas[3][(ll - l) as u8 as usize]
                + set.tablas[4][(tt - t) as u8 as usize];
            let pred = if params.colorspace_type == 0
                && params.bits == 16
                && params.coder_type != 0
            {
                let s = |v: i32| if v >= 32768 { v - 65536 } else { v };
                mediana(s(l), s(t), s(l) + s(t) - s(tl))
            } else {
                mediana(l, t, l + t - tl)
            };
            let bits_cod = params.bits + u32::from(params.colorspace_type == 1);
            let diff = match &mut cod {
                Codificador::Range(rc, estado) => {
                    let EstadoSlice::Range(estados) = estado else {
                        return Err("FFV1 estado interno incoherente".into());
                    };
                    let ctx = contexto.unsigned_abs() as usize;
                    if ctx >= set.contextos {
                        return Err("FFV1 contexto fuera de rango".into());
                    }
                    let d = rc.simbolo(&mut estados[slot_plano(params, p)][ctx], true)?;
                    if contexto < 0 { -d } else { d }
                }
                Codificador::Golomb(bits, estado) => {
                    let EstadoSlice::Golomb(estados) = estado else {
                        return Err("FFV1 estado interno incoherente".into());
                    };
                    let ctx = contexto.unsigned_abs() as usize;
                    if ctx >= set.contextos {
                        return Err("FFV1 contexto fuera de rango".into());
                    }
                    // En RCT las filas de los planos se
                    // entrelazan y el estado run es único por
                    // slice; en YCbCr es por plano.
                    let rp = if params.colorspace_type == 1 { 0 } else { p };
                    if x_local == 0 {
                        // La racha no cruza el fin de fila: cada
                        // fila reevalúa la entrada en run mode
                        // (run_index sí persiste por plano).
                        run_mode[rp] = 0;
                        run_count[rp] = 0;
                    }
                    // Run mode: se entra con contexto 0 y se
                    // permanece hasta la interrupción (bit 0 +
                    // resto de la racha + nivel), aunque el
                    // contexto deje de ser 0 dentro de la racha.
                    if run_mode[rp] == 0 && contexto == 0 {
                        run_mode[rp] = 1;
                    }
                    let nivel = |estados: &mut Vec<Vec<Vlc>>, bits: &mut Bits| {
                        let mut d = estados[slot_plano(params, p)][ctx].simbolo(bits, bits_cod);
                        if d >= 0 {
                            d += 1;
                        }
                        if contexto < 0 { -d } else { d }
                    };
                    let d = if run_count[rp] > 0 {
                        run_count[rp] -= 1;
                        0
                    } else if run_mode[rp] == 1 {
                        let ri = run_index[rp].min(40);
                        if bits.get(1) == 1 {
                            run_count[rp] = 1 << LOG2_RUN[ri];
                            if x_local as i32 + run_count[rp] <= pw_p as i32 {
                                if run_index[rp] < 40 {
                                    run_index[rp] += 1;
                                }
                            } else {
                                // La racha no cruza el fin de fila.
                                run_count[rp] = pw_p as i32 - x_local as i32;
                            }
                            run_count[rp] -= 1;
                            0
                        } else {
                            run_count[rp] = bits.get(LOG2_RUN[ri]) as i32;
                            if run_index[rp] > 0 {
                                run_index[rp] -= 1;
                            }
                            run_mode[rp] = 2;
                            if run_count[rp] > 0 {
                                run_count[rp] -= 1;
                                0
                            } else {
                                run_mode[rp] = 0;
                                nivel(estados, bits)
                            }
                        }
                    } else if run_mode[rp] == 2 {
                        run_mode[rp] = 0;
                        nivel(estados, bits)
                    } else {
                        let d = estados[slot_plano(params, p)][ctx].simbolo(bits, bits_cod);
                        if contexto < 0 { -d } else { d }
                    };
                    d
                }
            };
            // RCT: Cb/Cr codificados llevan offset 1<<bits
            // (dominio almacenado 0..2^(bits+1)); predicción y
            // contexto operan en ese dominio, con borde 0.
            let valor = if params.colorspace_type == 1 && (p == 1 || p == 2) {
                (pred + diff) & ((1i32 << bits_cod) - 1)
            } else {
                (pred + diff) & ((1i32 << params.bits) - 1)
            };
            planos[p][y * ancho_real + px_p + x_local] = valor;
        }
    }
    Ok(())
}

fn mediana(a: i32, b: i32, c: i32) -> i32 {
    let mut v = [a, b, c];
    v.sort_unstable();
    v[1]
}

fn construir_frame(
    params: &Parametros,
    ancho: u32,
    alto: u32,
    planos: Vec<Vec<i32>>,
) -> Result<VideoFrame, String> {
    let bits = params.bits as u8;
    let a_plano = |datos: &[i32], w: u32, h: u32| -> Result<Plane, String> {
        if params.bits <= 8 {
            Plane::packed(
                w,
                h,
                bits,
                Samples::U8(datos.iter().map(|&v| v as u8).collect()),
            )
        } else {
            Plane::packed(
                w,
                h,
                bits,
                Samples::U16(datos.iter().map(|&v| v as u16).collect()),
            )
        }
        .map_err(|e| format!("FFV1 plano: {e:?}"))
    };
    if params.colorspace_type == 1 {
        // JPEG2000-RCT inverso a RGB (con la excepción 9-15 bit sin
        // alfa de la RFC: planos BGR).
        let (y, cb_cod, cr_cod) = (&planos[0], &planos[1], &planos[2]);
        let offset = 1i32 << params.bits;
        let cb: Vec<i32> = cb_cod.iter().map(|&v| v - offset).collect();
        let cr: Vec<i32> = cr_cod.iter().map(|&v| v - offset).collect();
        let (cb, cr) = (&cb, &cr);
        let n = y.len();
        let (mut r, mut g, mut b) = (vec![0i32; n], vec![0i32; n], vec![0i32; n]);
        let excepcion = (9..=15).contains(&params.bits) && !params.extra_plane;
        for i in 0..n {
            if excepcion {
                let bb = y[i] - ((cb[i] + cr[i]) >> 2);
                b[i] = bb;
                r[i] = cr[i] + bb;
                g[i] = cb[i] + bb;
            } else {
                let gg = y[i] - ((cb[i] + cr[i]) >> 2);
                g[i] = gg;
                r[i] = cr[i] + gg;
                b[i] = cb[i] + gg;
            }
        }
        let mascara = (1i32 << params.bits) - 1;
        for v in r.iter_mut().chain(g.iter_mut()).chain(b.iter_mut()) {
            *v &= mascara;
        }
        let alfa = if params.extra_plane {
            Some(a_plano(&planos[3], ancho, alto)?)
        } else {
            None
        };
        return VideoFrame::new(
            ancho,
            alto,
            ColorFamily::Rgb,
            Subsampling::S444,
            vec![
                a_plano(&r, ancho, alto)?,
                a_plano(&g, ancho, alto)?,
                a_plano(&b, ancho, alto)?,
            ],
            alfa,
        )
        .map_err(|e| format!("FFV1 cuadro RGB: {e:?}"));
    }
    if !params.chroma_planes {
        let alfa = if params.extra_plane {
            Some(a_plano(&planos[1], ancho, alto)?)
        } else {
            None
        };
        return VideoFrame::new(
            ancho,
            alto,
            ColorFamily::Gray,
            Subsampling::S444,
            vec![a_plano(&planos[0], ancho, alto)?],
            alfa,
        )
        .map_err(|e| format!("FFV1 cuadro mono: {e:?}"));
    }
    let cw = ancho.div_ceil(1 << params.log2_h);
    let ch = alto.div_ceil(1 << params.log2_v);
    let alfa = if params.extra_plane {
        Some(a_plano(&planos[3], ancho, alto)?)
    } else {
        None
    };
    VideoFrame::new(
        ancho,
        alto,
        ColorFamily::YCbCr,
        Subsampling {
            x: params.log2_h as u8,
            y: params.log2_v as u8,
        },
        vec![
            a_plano(&planos[0], ancho, alto)?,
            a_plano(&planos[1], cw, ch)?,
            a_plano(&planos[2], cw, ch)?,
        ],
        alfa,
    )
    .map_err(|e| format!("FFV1 cuadro YCbCr: {e:?}"))
}
