//! JPEG propio (Rust, sin proceso externo): baseline y extendido
//! secuencial (SOF0/SOF1) y progresivo (SOF2) Huffman de 8 bits,
//! gris y color 4:4:4 / 4:2:2 / 4:2:0 / 4:1:1 (muestreo genérico
//! por MCU), marcadores de reinicio, tablas Huffman/quant propias
//! del archivo, IDCT flotante separable y sobremuestreo bilineal
//! de croma centrado (siting JPEG).
//!
//! Fuera de tabla se abstiene nombrando la variante exacta:
//! aritmético (SOF9–SOF11, SOF13–SOF15, DAC), sin pérdida
//! predictivo (SOF3/SOF7/SOF11/SOF15), diferencial (SOF5–SOF7),
//! precisión distinta de 8 bits (12/16), CMYK/YCCK de 4
//! componentes y altura diferida DNL. Nunca se reinterpreta.

use douno_core::Result;

fn err_jpeg(m: impl Into<String>) -> Box<dyn std::error::Error + Send + Sync> {
    format!("abstención de motor: {}", m.into()).into()
}

/// JPEG decodificado a RGB24 (rango completo JFIF/Adobe) con notas
/// de transformación declaradas.
#[derive(Debug)]
pub struct JpegRgb {
    pub ancho: u32,
    pub alto: u32,
    pub rgb: Vec<u8>,
    pub notas: Vec<String>,
    pub progresivo: bool,
    /// Muestreo en lenguaje de editor: «4:2:0», «4:2:2», «gris»…
    pub muestreo: String,
}

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

#[derive(Clone)]
struct Huffman {
    mincode: [i32; 17],
    maxcode: [i32; 17],
    valptr: [usize; 17],
    simbolos: Vec<u8>,
}

impl Huffman {
    fn nuevo(conteos: &[u8; 16], simbolos: Vec<u8>) -> Result<Self> {
        let total: usize = conteos.iter().map(|c| *c as usize).sum();
        if total != simbolos.len() || total > 256 {
            return Err(err_jpeg("JPEG: tabla Huffman con conteo que no casa"));
        }
        let mut mincode = [0i32; 17];
        let mut maxcode = [-1i32; 17];
        let mut valptr = [0usize; 17];
        let (mut codigo, mut indice) = (0i32, 0usize);
        for len in 1..=16 {
            let cuenta = i32::from(conteos[len - 1]);
            if cuenta > 0 {
                if codigo + cuenta > (1 << len) {
                    return Err(err_jpeg("JPEG: código Huffman sobredeterminado"));
                }
                valptr[len] = indice;
                mincode[len] = codigo;
                codigo += cuenta;
                maxcode[len] = codigo - 1;
                indice += cuenta as usize;
            }
            codigo <<= 1;
        }
        Ok(Self {
            mincode,
            maxcode,
            valptr,
            simbolos,
        })
    }
}

/// Lector de bits de entropía: deshace el relleno FF00 y se detiene
/// ante cualquier marcador (reinicio o fin de barrido), que queda
/// pendiente para el bucle de segmentos.
struct LectorBits<'a> {
    datos: &'a [u8],
    pos: usize,
    acumulador: u64,
    nbits: u32,
    /// Marcador encontrado (sin el FF) aún no consumido.
    marcador: Option<u8>,
}

impl<'a> LectorBits<'a> {
    fn nuevo(datos: &'a [u8], pos: usize) -> Self {
        Self {
            datos,
            pos,
            acumulador: 0,
            nbits: 0,
            marcador: None,
        }
    }
    fn rellenar(&mut self) {
        while self.nbits <= 56 && self.marcador.is_none() {
            if self.pos >= self.datos.len() {
                return;
            }
            let b = self.datos[self.pos];
            if b == 0xFF {
                match self.datos.get(self.pos + 1) {
                    Some(0x00) => {
                        self.pos += 2;
                        self.acumulador = (self.acumulador << 8) | 0xFF;
                        self.nbits += 8;
                    }
                    Some(0xFF) => {
                        self.pos += 1; // relleno entre marcadores
                    }
                    Some(&m) => {
                        self.marcador = Some(m);
                        self.pos += 2;
                    }
                    None => {
                        self.pos += 1;
                    }
                }
            } else {
                self.pos += 1;
                self.acumulador = (self.acumulador << 8) | u64::from(b);
                self.nbits += 8;
            }
        }
    }
    fn bits(&mut self, n: u32) -> Result<u32> {
        if n == 0 {
            return Ok(0);
        }
        if self.nbits < n {
            self.rellenar();
        }
        if self.nbits < n {
            return Err(err_jpeg(
                "JPEG truncado: el barrido se corta antes de completar la imagen",
            ));
        }
        let resto = self.nbits - n;
        let v = ((self.acumulador >> resto) & ((1u64 << n) - 1)) as u32;
        self.nbits = resto;
        self.acumulador &= (1u64 << resto) - 1;
        Ok(v)
    }
    fn bit(&mut self) -> Result<u32> {
        self.bits(1)
    }
    /// RECEIVE + EXTEND de la norma: magnitud con signo.
    fn recibir_extendido(&mut self, n: u32) -> Result<i32> {
        if n == 0 {
            return Ok(0);
        }
        let v = self.bits(n)? as i32;
        if v < (1 << (n - 1)) {
            Ok(v - (1 << n) + 1)
        } else {
            Ok(v)
        }
    }
    fn decodificar(&mut self, tabla: &Huffman) -> Result<u8> {
        let mut codigo = self.bit()? as i32;
        for len in 1..=16 {
            if tabla.maxcode[len] >= 0 && codigo <= tabla.maxcode[len] {
                let i = tabla.valptr[len] + (codigo - tabla.mincode[len]) as usize;
                return tabla
                    .simbolos
                    .get(i)
                    .copied()
                    .ok_or_else(|| err_jpeg("JPEG: símbolo Huffman fuera de tabla"));
            }
            codigo = (codigo << 1) | self.bit()? as i32;
        }
        Err(err_jpeg("JPEG: código Huffman inválido en el barrido"))
    }
    /// Fin de intervalo de reinicio: descarta el relleno a byte y
    /// consume el RST esperado; cualquier otro marcador es error
    /// exacto, no resincronización silenciosa.
    fn reinicio(&mut self, esperado: u8) -> Result<()> {
        // Al completar el intervalo, lo que queda en el acumulador
        // es solo el relleno del último byte (< 8 bits).
        self.nbits = 0;
        self.acumulador = 0;
        if self.marcador.is_none() {
            self.rellenar();
        }
        match self.marcador.take() {
            Some(m) if m == 0xD0 + esperado => Ok(()),
            Some(m) => Err(err_jpeg(format!(
                "JPEG: se esperaba el marcador de reinicio RST{esperado} y llegó FF{m:02X}; el barrido no casa con el intervalo DRI declarado"
            ))),
            None => Err(err_jpeg(
                "JPEG truncado: falta el marcador de reinicio del intervalo DRI",
            )),
        }
    }
    /// Cierra el barrido: devuelve la posición tras el marcador
    /// pendiente (o el fin de los datos) y el marcador, si lo hay.
    fn cerrar(mut self) -> (usize, Option<u8>) {
        if self.marcador.is_none() {
            self.rellenar();
        }
        (self.pos, self.marcador)
    }
}

#[derive(Clone)]
struct Componente {
    id: u8,
    h: usize,
    v: usize,
    tabla_quant: usize,
    ancho: usize,
    alto: usize,
    bloques_x: usize,
    bloques_y: usize,
    /// Coeficientes en orden zigzag, un bloque de 64 por entrada.
    coefs: Vec<[i32; 64]>,
    dc_pred: i32,
}

struct Cuadro {
    ancho: u32,
    alto: u32,
    progresivo: bool,
    componentes: Vec<Componente>,
    hmax: usize,
    vmax: usize,
}

fn nombre_sof(m: u8) -> &'static str {
    match m {
        0xC0 => "baseline (SOF0)",
        0xC1 => "extendido secuencial (SOF1)",
        0xC2 => "progresivo (SOF2)",
        0xC3 => "sin pérdida predictivo (SOF3)",
        0xC5 => "diferencial secuencial (SOF5)",
        0xC6 => "diferencial progresivo (SOF6)",
        0xC7 => "diferencial sin pérdida (SOF7)",
        0xC9 => "extendido secuencial aritmético (SOF9)",
        0xCA => "progresivo aritmético (SOF10)",
        0xCB => "sin pérdida aritmético (SOF11)",
        0xCD => "diferencial secuencial aritmético (SOF13)",
        0xCE => "diferencial progresivo aritmético (SOF14)",
        0xCF => "diferencial sin pérdida aritmético (SOF15)",
        _ => "desconocido",
    }
}

fn es_sof(m: u8) -> bool {
    matches!(
        m,
        0xC0 | 0xC1 | 0xC2 | 0xC3 | 0xC5 | 0xC6 | 0xC7 | 0xC9 | 0xCA | 0xCB | 0xCD | 0xCE | 0xCF
    )
}

/// Orientación EXIF (tag 0x0112) si el APP1 la declara; solo para
/// declararla en notas, la rotación es decisión del editor.
fn orientacion_exif(seg: &[u8]) -> Option<u16> {
    let tiff = seg.strip_prefix(b"Exif\0\0")?;
    let le = match tiff.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_en = |i: usize| -> Option<u16> {
        let b = tiff.get(i..i + 2)?;
        Some(if le {
            u16::from_le_bytes([b[0], b[1]])
        } else {
            u16::from_be_bytes([b[0], b[1]])
        })
    };
    let u32_en = |i: usize| -> Option<u32> {
        let b = tiff.get(i..i + 4)?;
        Some(if le {
            u32::from_le_bytes([b[0], b[1], b[2], b[3]])
        } else {
            u32::from_be_bytes([b[0], b[1], b[2], b[3]])
        })
    };
    let ifd = u32_en(4)? as usize;
    let entradas = u16_en(ifd)? as usize;
    for i in 0..entradas.min(256) {
        let e = ifd + 2 + i * 12;
        if u16_en(e)? == 0x0112 {
            return u16_en(e + 8);
        }
    }
    None
}

pub fn jpeg_decodificar_rgb(datos: &[u8]) -> Result<JpegRgb> {
    if datos.len() > 64 * 1024 * 1024 {
        return Err(err_jpeg("JPEG: presupuesto de archivo 64 MiB"));
    }
    if datos.len() < 4 || datos[..2] != [0xFF, 0xD8] {
        return Err(err_jpeg("JPEG: no es un JPEG (falta la firma SOI)"));
    }
    let mut quant: [Option<[i32; 64]>; 4] = [None; 4];
    let mut huff_dc: [Option<Huffman>; 4] = [None, None, None, None];
    let mut huff_ac: [Option<Huffman>; 4] = [None, None, None, None];
    let mut intervalo_reinicio = 0usize;
    let mut cuadro: Option<Cuadro> = None;
    let mut adobe_transform: Option<u8> = None;
    let mut notas: Vec<String> = Vec::new();
    let mut barridos = 0usize;
    let mut pos = 2usize;
    let mut marcador_pendiente: Option<u8> = None;

    loop {
        // Siguiente marcador: el pendiente tras un barrido o el que
        // sigue en el flujo de segmentos (con rellenos FF).
        let marcador = if let Some(m) = marcador_pendiente.take() {
            m
        } else {
            let mut m = None;
            while pos + 1 < datos.len() {
                if datos[pos] == 0xFF && datos[pos + 1] != 0x00 && datos[pos + 1] != 0xFF {
                    m = Some(datos[pos + 1]);
                    pos += 2;
                    break;
                }
                pos += 1;
            }
            match m {
                Some(m) => m,
                None => break,
            }
        };
        match marcador {
            0xD9 => break,                  // EOI
            0x01 | 0xD0..=0xD7 => continue, // TEM / RST suelto entre segmentos
            0xD8 => return Err(err_jpeg("JPEG: segundo SOI dentro del archivo")),
            _ => {}
        }
        if pos + 2 > datos.len() {
            return Err(err_jpeg("JPEG truncado: segmento sin longitud"));
        }
        let len = usize::from(u16::from_be_bytes([datos[pos], datos[pos + 1]]));
        if len < 2 || pos + len > datos.len() {
            return Err(err_jpeg(format!(
                "JPEG truncado: el segmento FF{marcador:02X} declara {len} bytes y no caben"
            )));
        }
        let seg = &datos[pos + 2..pos + len];
        let tras_segmento = pos + len;
        match marcador {
            0xDB => {
                // DQT: una o más tablas, 8 o 16 bits por valor.
                let mut i = 0;
                while i < seg.len() {
                    let pq = seg[i] >> 4;
                    let tq = usize::from(seg[i] & 0x0F);
                    i += 1;
                    if tq > 3 {
                        return Err(err_jpeg(format!(
                            "JPEG: tabla de cuantización {tq} inválida"
                        )));
                    }
                    let mut tabla = [0i32; 64];
                    match pq {
                        0 => {
                            if i + 64 > seg.len() {
                                return Err(err_jpeg("JPEG: DQT truncado"));
                            }
                            for (k, v) in tabla.iter_mut().enumerate() {
                                *v = i32::from(seg[i + k]);
                            }
                            i += 64;
                        }
                        1 => {
                            if i + 128 > seg.len() {
                                return Err(err_jpeg("JPEG: DQT de 16 bits truncado"));
                            }
                            for (k, v) in tabla.iter_mut().enumerate() {
                                *v = i32::from(u16::from_be_bytes([
                                    seg[i + 2 * k],
                                    seg[i + 2 * k + 1],
                                ]));
                            }
                            i += 128;
                        }
                        otro => {
                            return Err(err_jpeg(format!(
                                "JPEG: precisión de cuantización {otro} desconocida en DQT"
                            )));
                        }
                    }
                    if tabla.contains(&0) {
                        return Err(err_jpeg("JPEG: cuantización cero en DQT"));
                    }
                    quant[tq] = Some(tabla);
                }
            }
            0xC4 => {
                // DHT: una o más tablas DC/AC.
                let mut i = 0;
                while i < seg.len() {
                    let clase = seg[i] >> 4;
                    let id = usize::from(seg[i] & 0x0F);
                    i += 1;
                    if id > 3 || clase > 1 || i + 16 > seg.len() {
                        return Err(err_jpeg("JPEG: cabecera DHT inválida"));
                    }
                    let mut conteos = [0u8; 16];
                    conteos.copy_from_slice(&seg[i..i + 16]);
                    i += 16;
                    let total: usize = conteos.iter().map(|c| *c as usize).sum();
                    if i + total > seg.len() {
                        return Err(err_jpeg("JPEG: DHT truncado"));
                    }
                    let tabla = Huffman::nuevo(&conteos, seg[i..i + total].to_vec())?;
                    i += total;
                    if clase == 0 {
                        huff_dc[id] = Some(tabla);
                    } else {
                        huff_ac[id] = Some(tabla);
                    }
                }
            }
            0xCC => {
                return Err(err_jpeg(
                    "JPEG aritmético (segmento DAC): fuera de la tabla medida del decodificador propio (Huffman baseline/progresivo de 8 bits); ruta de cierre: decodificador aritmético QM propio",
                ));
            }
            0xDD => {
                if seg.len() != 2 {
                    return Err(err_jpeg("JPEG: DRI inválido"));
                }
                intervalo_reinicio = usize::from(u16::from_be_bytes([seg[0], seg[1]]));
            }
            0xDC => {
                return Err(err_jpeg(
                    "JPEG con altura diferida (DNL): fuera de la tabla medida del decodificador propio; ruta de cierre: leer la altura del segmento DNL tras el primer barrido",
                ));
            }
            m if es_sof(m) => {
                if cuadro.is_some() {
                    return Err(err_jpeg(
                        "JPEG jerárquico con varios cuadros (DHP/EXP): fuera de la tabla medida del decodificador propio; ruta de cierre: composición jerárquica propia",
                    ));
                }
                if !(0xC0..=0xC2).contains(&m) {
                    return Err(err_jpeg(format!(
                        "JPEG {}: fuera de la tabla medida del decodificador propio (Huffman baseline/progresivo de 8 bits); ruta de cierre: decodificador {} propio",
                        nombre_sof(m),
                        if matches!(m, 0xC9 | 0xCA | 0xCB | 0xCD | 0xCE | 0xCF) {
                            "aritmético"
                        } else if matches!(m, 0xC3 | 0xC7) {
                            "sin pérdida predictivo"
                        } else {
                            "diferencial"
                        }
                    )));
                }
                if seg.len() < 6 {
                    return Err(err_jpeg("JPEG: SOF truncado"));
                }
                let precision = seg[0];
                if precision != 8 {
                    return Err(err_jpeg(format!(
                        "JPEG de {precision} bits por muestra: fuera de la tabla medida del decodificador propio (8 bits); ruta de cierre: ruta de {precision} bits con IDCT y salida de mayor profundidad"
                    )));
                }
                let alto = u32::from(u16::from_be_bytes([seg[1], seg[2]]));
                let ancho = u32::from(u16::from_be_bytes([seg[3], seg[4]]));
                if alto == 0 {
                    return Err(err_jpeg(
                        "JPEG con altura diferida (SOF con alto 0, DNL): fuera de la tabla medida del decodificador propio; ruta de cierre: leer la altura del segmento DNL tras el primer barrido",
                    ));
                }
                if ancho == 0
                    || ancho > 16384
                    || alto > 16384
                    || u64::from(ancho) * u64::from(alto) > 67_108_864
                {
                    return Err(err_jpeg(format!(
                        "JPEG {ancho}×{alto} fuera del presupuesto de foto (16384 por lado, 64 Mpx)"
                    )));
                }
                let ncomp = usize::from(seg[5]);
                if seg.len() != 6 + 3 * ncomp {
                    return Err(err_jpeg("JPEG: SOF con componentes que no casan"));
                }
                if ncomp == 4 {
                    return Err(err_jpeg(
                        "JPEG de 4 componentes (CMYK/YCCK de imprenta): fuera de la tabla medida del decodificador propio (gris y color de 3 componentes); ruta de cierre: conversión CMYK/YCCK declarada a RGB",
                    ));
                }
                if !matches!(ncomp, 1 | 3) {
                    return Err(err_jpeg(format!(
                        "JPEG de {ncomp} componentes: fuera de la tabla medida del decodificador propio (gris y color de 3 componentes)"
                    )));
                }
                let mut componentes = Vec::with_capacity(ncomp);
                let (mut hmax, mut vmax) = (1usize, 1usize);
                for i in 0..ncomp {
                    let (id, hv, tq) = (seg[6 + 3 * i], seg[7 + 3 * i], seg[8 + 3 * i]);
                    let (h, v) = (usize::from(hv >> 4), usize::from(hv & 0x0F));
                    if !(1..=4).contains(&h) || !(1..=4).contains(&v) || tq > 3 {
                        return Err(err_jpeg(format!(
                            "JPEG: muestreo {h}×{v} / tabla {tq} del componente {id} fuera de la norma (1–4 por eje)"
                        )));
                    }
                    hmax = hmax.max(h);
                    vmax = vmax.max(v);
                    componentes.push(Componente {
                        id,
                        h,
                        v,
                        tabla_quant: usize::from(tq),
                        ancho: 0,
                        alto: 0,
                        bloques_x: 0,
                        bloques_y: 0,
                        coefs: Vec::new(),
                        dc_pred: 0,
                    });
                }
                if componentes.iter().map(|c| c.h * c.v).sum::<usize>() > 10 {
                    return Err(err_jpeg(
                        "JPEG: la MCU declara más de 10 bloques, fuera de la norma",
                    ));
                }
                for c in &mut componentes {
                    c.ancho = (ancho as usize * c.h).div_ceil(hmax);
                    c.alto = (alto as usize * c.v).div_ceil(vmax);
                    c.bloques_x = c.ancho.div_ceil(8);
                    c.bloques_y = c.alto.div_ceil(8);
                    c.coefs = vec![[0i32; 64]; c.bloques_x * c.bloques_y];
                }
                cuadro = Some(Cuadro {
                    ancho,
                    alto,
                    progresivo: m == 0xC2,
                    componentes,
                    hmax,
                    vmax,
                });
            }
            0xDA => {
                // SOS: barrido de entropía hasta el próximo marcador.
                let Some(cuadro) = cuadro.as_mut() else {
                    return Err(err_jpeg("JPEG: barrido SOS antes del cuadro SOF"));
                };
                if seg.is_empty() {
                    return Err(err_jpeg("JPEG: SOS truncado"));
                }
                let ns = usize::from(seg[0]);
                if ns == 0 || ns > 4 || seg.len() != 1 + 2 * ns + 3 {
                    return Err(err_jpeg("JPEG: SOS con componentes que no casan"));
                }
                let (ss, se, ah_al) = (seg[1 + 2 * ns], seg[2 + 2 * ns], seg[3 + 2 * ns]);
                let (ah, al) = (ah_al >> 4, ah_al & 0x0F);
                // Componentes del barrido: (índice, tabla DC, tabla AC).
                let mut en_barrido: Vec<(usize, usize, usize)> = Vec::with_capacity(ns);
                for i in 0..ns {
                    let (id, tt) = (seg[1 + 2 * i], seg[2 + 2 * i]);
                    let Some(idx) = cuadro.componentes.iter().position(|c| c.id == id) else {
                        return Err(err_jpeg(format!(
                            "JPEG: el barrido nombra el componente {id}, que el cuadro no declara"
                        )));
                    };
                    en_barrido.push((idx, usize::from(tt >> 4), usize::from(tt & 0x0F)));
                }
                let mut lector = LectorBits::nuevo(datos, tras_segmento);
                decodificar_barrido(
                    cuadro,
                    &en_barrido,
                    (ss, se, ah, al),
                    intervalo_reinicio,
                    &huff_dc,
                    &huff_ac,
                    &mut lector,
                )?;
                barridos += 1;
                let (nueva_pos, marcador) = lector.cerrar();
                pos = nueva_pos;
                marcador_pendiente = marcador;
                continue;
            }
            0xE1 => {
                if let Some(o) = orientacion_exif(seg)
                    && o != 1
                {
                    notas.push(format!(
                        "orientación EXIF {o} declarada y no aplicada: la foto se entrega tal como está codificada"
                    ));
                }
            }
            0xE2 if seg.starts_with(b"ICC_PROFILE") => {
                notas.push(
                    "perfil ICC del JPEG ignorado: la foto se interpreta sRGB, como manda el color base"
                        .into(),
                );
            }
            0xEE if seg.starts_with(b"Adobe") && seg.len() >= 12 => {
                adobe_transform = Some(seg[11]);
            }
            _ => {}
        }
        pos = tras_segmento;
    }

    let Some(cuadro) = cuadro else {
        return Err(err_jpeg(
            "JPEG sin segmento de cuadro (SOF): la firma está, la imagen no",
        ));
    };
    if barridos == 0 {
        return Err(err_jpeg("JPEG sin barrido (SOS): cabecera sin imagen"));
    }
    for c in &cuadro.componentes {
        if quant[c.tabla_quant].is_none() {
            return Err(err_jpeg(format!(
                "JPEG: falta la tabla de cuantización {} del componente {}",
                c.tabla_quant, c.id
            )));
        }
    }
    // Planos por componente tras IDCT.
    let planos: Vec<Vec<u8>> = cuadro
        .componentes
        .iter()
        .map(|c| plano_componente(c, &quant[c.tabla_quant].unwrap()))
        .collect();
    let (ancho, alto) = (cuadro.ancho as usize, cuadro.alto as usize);
    let mut rgb = vec![0u8; ancho * alto * 3];
    let ids: Vec<u8> = cuadro.componentes.iter().map(|c| c.id).collect();
    let es_rgb =
        cuadro.componentes.len() == 3 && (ids == [b'R', b'G', b'B'] || adobe_transform == Some(0));
    for y in 0..alto {
        for x in 0..ancho {
            let i = (y * ancho + x) * 3;
            if cuadro.componentes.len() == 1 {
                let g = muestra(&planos[0], &cuadro.componentes[0], x, y, ancho, alto);
                rgb[i] = g;
                rgb[i + 1] = g;
                rgb[i + 2] = g;
            } else {
                let a = f32::from(muestra(
                    &planos[0],
                    &cuadro.componentes[0],
                    x,
                    y,
                    ancho,
                    alto,
                ));
                let b = f32::from(muestra(
                    &planos[1],
                    &cuadro.componentes[1],
                    x,
                    y,
                    ancho,
                    alto,
                ));
                let c = f32::from(muestra(
                    &planos[2],
                    &cuadro.componentes[2],
                    x,
                    y,
                    ancho,
                    alto,
                ));
                if es_rgb {
                    rgb[i] = a as u8;
                    rgb[i + 1] = b as u8;
                    rgb[i + 2] = c as u8;
                } else {
                    // YCbCr de rango completo (JFIF/Adobe transform 1).
                    let (cb, cr) = (b - 128.0, c - 128.0);
                    rgb[i] = (a + 1.402 * cr).round().clamp(0.0, 255.0) as u8;
                    rgb[i + 1] = (a - 0.344_136 * cb - 0.714_136 * cr)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                    rgb[i + 2] = (a + 1.772 * cb).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
    let muestreo = if cuadro.componentes.len() == 1 {
        "gris".to_string()
    } else {
        // Relativo al croma: FFmpeg escribe p. ej. 4:2:2 como
        // Y 2×2 / croma 1×2, así que manda la razón, no el factor Y.
        let (y, c) = (&cuadro.componentes[0], &cuadro.componentes[1]);
        if cuadro.componentes.iter().all(|o| o.h == y.h && o.v == y.v) {
            "4:4:4".into()
        } else {
            match (y.h / c.h.max(1), y.v / c.v.max(1)) {
                (2, 1) => "4:2:2".into(),
                (2, 2) => "4:2:0".into(),
                (4, 1) => "4:1:1".into(),
                (1, 2) => "4:4:0".into(),
                _ => format!("muestreo Y {}×{} croma {}×{}", y.h, y.v, c.h, c.v),
            }
        }
    };
    Ok(JpegRgb {
        ancho: cuadro.ancho,
        alto: cuadro.alto,
        rgb,
        notas,
        progresivo: cuadro.progresivo,
        muestreo,
    })
}

/// Muestra bilineal centrada del plano de un componente en el
/// píxel (x, y) de la imagen completa.
fn muestra(plano: &[u8], c: &Componente, x: usize, y: usize, ancho: usize, alto: usize) -> u8 {
    let cx =
        ((x as f32 + 0.5) * c.ancho as f32 / ancho as f32 - 0.5).clamp(0.0, c.ancho as f32 - 1.0);
    let cy = ((y as f32 + 0.5) * c.alto as f32 / alto as f32 - 0.5).clamp(0.0, c.alto as f32 - 1.0);
    let (x0, y0) = (cx.floor() as usize, cy.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(c.ancho - 1), (y0 + 1).min(c.alto - 1));
    let (fx, fy) = (cx - x0 as f32, cy - y0 as f32);
    let p = |xx: usize, yy: usize| f32::from(plano[yy * c.ancho + xx]);
    let v = p(x0, y0) * (1.0 - fx) * (1.0 - fy)
        + p(x1, y0) * fx * (1.0 - fy)
        + p(x0, y1) * (1.0 - fx) * fy
        + p(x1, y1) * fx * fy;
    v.round().clamp(0.0, 255.0) as u8
}

/// IDCT separable flotante de un componente entero a su plano.
fn plano_componente(c: &Componente, quant: &[i32; 64]) -> Vec<u8> {
    // cos[(2x+1)·u·π/16] con el factor C(u)/2 de la IDCT 1D.
    let mut cos = [[0f32; 8]; 8];
    for (x, fila) in cos.iter_mut().enumerate() {
        for (u, v) in fila.iter_mut().enumerate() {
            let cu = if u == 0 {
                std::f64::consts::FRAC_1_SQRT_2
            } else {
                1.0
            };
            *v = (0.5 * cu * ((2 * x + 1) as f64 * u as f64 * std::f64::consts::PI / 16.0).cos())
                as f32;
        }
    }
    let mut plano = vec![0u8; c.ancho * c.alto];
    for by in 0..c.bloques_y {
        for bx in 0..c.bloques_x {
            let coefs = &c.coefs[by * c.bloques_x + bx];
            // Descuantizar a orden natural [fila][columna].
            let mut f = [[0f32; 8]; 8];
            for k in 0..64 {
                f[ZIGZAG[k] / 8][ZIGZAG[k] % 8] = (coefs[k] * quant[k]) as f32;
            }
            // Filas y después columnas.
            let mut tmp = [[0f32; 8]; 8];
            for y in 0..8 {
                for x in 0..8 {
                    tmp[y][x] = (0..8).map(|u| cos[x][u] * f[y][u]).sum();
                }
            }
            for y in 0..8 {
                for x in 0..8 {
                    let v: f32 = (0..8).map(|u| cos[y][u] * tmp[u][x]).sum();
                    let (px, py) = (bx * 8 + x, by * 8 + y);
                    if px < c.ancho && py < c.alto {
                        plano[py * c.ancho + px] = (v + 128.0).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }
    plano
}

fn tabla<'a>(tablas: &'a [Option<Huffman>; 4], id: usize, clase: &str) -> Result<&'a Huffman> {
    // El SOS declara la tabla en un nibble (0–15) pero solo existen
    // 4: un archivo hostil con id ≥4 debe abstenerse nombrado, no
    // panicar por índice (hallazgo del fuzz del paquete 3).
    tablas.get(id).and_then(|t| t.as_ref()).ok_or_else(|| {
        err_jpeg(format!(
            "JPEG: el barrido usa la tabla Huffman {clase} {id}, que el archivo no define (DHT)"
        ))
    })
}

/// Decodifica un barrido (secuencial o progresivo) sobre los
/// coeficientes del cuadro.
#[allow(clippy::too_many_arguments)]
fn decodificar_barrido(
    cuadro: &mut Cuadro,
    en_barrido: &[(usize, usize, usize)],
    (ss, se, ah, al): (u8, u8, u8, u8),
    intervalo_reinicio: usize,
    huff_dc: &[Option<Huffman>; 4],
    huff_ac: &[Option<Huffman>; 4],
    lector: &mut LectorBits,
) -> Result<()> {
    for c in &mut cuadro.componentes {
        c.dc_pred = 0;
    }
    let mut eobrun: usize = 0;
    // Unidades del barrido en orden: (componente, bloque_x, bloque_y)
    // por MCU entrelazada, o bloques sueltos si un solo componente.
    let mut unidades: Vec<Vec<(usize, usize, usize)>> = Vec::new();
    if en_barrido.len() == 1 {
        let idx = en_barrido[0].0;
        let c = &cuadro.componentes[idx];
        for by in 0..c.bloques_y {
            for bx in 0..c.bloques_x {
                unidades.push(vec![(idx, bx, by)]);
            }
        }
    } else {
        let mcus_x = cuadro.ancho as usize / (cuadro.hmax * 8)
            + usize::from(!(cuadro.ancho as usize).is_multiple_of(cuadro.hmax * 8));
        let mcus_y = cuadro.alto as usize / (cuadro.vmax * 8)
            + usize::from(!(cuadro.alto as usize).is_multiple_of(cuadro.vmax * 8));
        for my in 0..mcus_y {
            for mx in 0..mcus_x {
                let mut mcu = Vec::new();
                for &(idx, _, _) in en_barrido {
                    let c = &cuadro.componentes[idx];
                    for dy in 0..c.v {
                        for dx in 0..c.h {
                            mcu.push((idx, mx * c.h + dx, my * c.v + dy));
                        }
                    }
                }
                unidades.push(mcu);
            }
        }
    }
    let total = unidades.len();
    for (n, unidad) in unidades.into_iter().enumerate() {
        if intervalo_reinicio > 0 && n > 0 && n % intervalo_reinicio == 0 {
            lector.reinicio(((n / intervalo_reinicio - 1) % 8) as u8)?;
            for c in &mut cuadro.componentes {
                c.dc_pred = 0;
            }
            eobrun = 0;
        }
        let _ = total;
        for (idx, bx, by) in unidad {
            let (_, tdc, tac) = en_barrido
                .iter()
                .find(|(i, _, _)| *i == idx)
                .copied()
                .unwrap();
            // Bloque de relleno fuera del componente: se decodifica
            // en un sumidero para no perder la sincronía.
            let dentro =
                bx < cuadro.componentes[idx].bloques_x && by < cuadro.componentes[idx].bloques_y;
            let mut sumidero = [0i32; 64];
            let (bloque, dc_pred) = if dentro {
                let c = &mut cuadro.componentes[idx];
                let bi = by * c.bloques_x + bx;
                // SAFETY conceptual: préstamos separados de campos.
                let pred = &mut c.dc_pred;
                (&mut c.coefs[bi], pred)
            } else {
                (&mut sumidero, &mut cuadro.componentes[idx].dc_pred)
            };
            if cuadro.progresivo {
                // En barrido DC la tabla AC del SOS es relleno sin
                // definir; solo se exige la que el barrido usa.
                let dc = if ss == 0 {
                    Some(tabla(huff_dc, tdc, "DC")?)
                } else {
                    None
                };
                let ac = if ss > 0 {
                    Some(tabla(huff_ac, tac, "AC")?)
                } else {
                    None
                };
                decodificar_bloque_progresivo(
                    bloque,
                    dc_pred,
                    (ss, se, ah, al),
                    dc,
                    ac,
                    lector,
                    &mut eobrun,
                )?;
            } else {
                decodificar_bloque_secuencial(
                    bloque,
                    dc_pred,
                    tabla(huff_dc, tdc, "DC")?,
                    tabla(huff_ac, tac, "AC")?,
                    lector,
                )?;
            }
        }
    }
    Ok(())
}

fn decodificar_bloque_secuencial(
    bloque: &mut [i32; 64],
    dc_pred: &mut i32,
    dc: &Huffman,
    ac: &Huffman,
    lector: &mut LectorBits,
) -> Result<()> {
    let t = u32::from(lector.decodificar(dc)?);
    if t > 15 {
        return Err(err_jpeg("JPEG: categoría DC imposible en el barrido"));
    }
    *dc_pred += lector.recibir_extendido(t)?;
    bloque[0] = *dc_pred;
    let mut k = 1usize;
    while k < 64 {
        let rs = lector.decodificar(ac)?;
        let (r, s) = (usize::from(rs >> 4), u32::from(rs & 0x0F));
        if s == 0 {
            if r == 15 {
                k += 16;
                continue;
            }
            break; // EOB
        }
        if s > 15 {
            return Err(err_jpeg("JPEG: tamaño AC imposible en el barrido"));
        }
        k += r;
        if k >= 64 {
            return Err(err_jpeg("JPEG: coeficiente AC fuera del bloque"));
        }
        bloque[k] = lector.recibir_extendido(s)?;
        k += 1;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn decodificar_bloque_progresivo(
    bloque: &mut [i32; 64],
    dc_pred: &mut i32,
    (ss, se, ah, al): (u8, u8, u8, u8),
    dc: Option<&Huffman>,
    ac: Option<&Huffman>,
    lector: &mut LectorBits,
    eobrun: &mut usize,
) -> Result<()> {
    let (ss, se) = (usize::from(ss), usize::from(se));
    if ss == 0 {
        // DC: primera pasada diferencial o refinamiento de un bit.
        if ah == 0 {
            let t = u32::from(lector.decodificar(dc.expect("tabla DC del barrido"))?);
            if t > 15 {
                return Err(err_jpeg("JPEG progresivo: categoría DC imposible"));
            }
            *dc_pred += lector.recibir_extendido(t)? << al;
            bloque[0] = *dc_pred;
        } else if lector.bit()? == 1 {
            bloque[0] += 1 << al;
        }
        return Ok(());
    }
    if se > 63 || ss > se {
        return Err(err_jpeg(format!(
            "JPEG progresivo: selección espectral {ss}–{se} inválida"
        )));
    }
    let p1 = 1i32 << al;
    if ah == 0 {
        // AC primera pasada con EOBRUN.
        if *eobrun > 0 {
            *eobrun -= 1;
            return Ok(());
        }
        let mut k = ss;
        while k <= se {
            let rs = lector.decodificar(ac.expect("tabla AC del barrido"))?;
            let (r, s) = (usize::from(rs >> 4), rs & 0x0F);
            if s == 0 {
                if r < 15 {
                    *eobrun = 1 << r;
                    if r > 0 {
                        *eobrun += lector.bits(r as u32)? as usize;
                    }
                    *eobrun -= 1;
                    break;
                }
                k += 16;
                continue;
            }
            // Primera pasada: SSSS es la categoría de la magnitud
            // ya desplazada por Al (como en secuencial); el
            // refinamiento posterior aporta los bits bajos.
            k += r;
            if k > se {
                return Err(err_jpeg("JPEG progresivo: coeficiente fuera de la banda"));
            }
            bloque[k] = lector.recibir_extendido(u32::from(s))? << al;
            k += 1;
        }
        return Ok(());
    }
    // AC refinamiento: bits de corrección para coeficientes ya
    // no nulos, intercalados con los nuevos.
    let corregir = |bloque: &mut [i32; 64], k: usize, lector: &mut LectorBits| -> Result<()> {
        if bloque[k] != 0 && lector.bit()? == 1 && bloque[k] & p1 == 0 {
            bloque[k] += if bloque[k] > 0 { p1 } else { -p1 };
        }
        Ok(())
    };
    if *eobrun > 0 {
        for k in ss..=se {
            corregir(bloque, k, lector)?;
        }
        *eobrun -= 1;
        return Ok(());
    }
    let mut k = ss;
    while k <= se {
        let rs = lector.decodificar(ac.expect("tabla AC del barrido"))?;
        let (mut r, s) = (usize::from(rs >> 4), rs & 0x0F);
        if s == 0 {
            if r < 15 {
                *eobrun = 1 << r;
                if r > 0 {
                    *eobrun += lector.bits(r as u32)? as usize;
                }
                // El resto del bloque aún lleva bits de corrección.
                for kk in k..=se {
                    corregir(bloque, kk, lector)?;
                }
                *eobrun -= 1;
                break;
            }
            // ZRL: saltar 16 coeficientes aún nulos corrigiendo.
            let mut saltar = 16usize;
            while k <= se && saltar > 0 {
                if bloque[k] != 0 {
                    corregir(bloque, k, lector)?;
                } else {
                    saltar -= 1;
                }
                k += 1;
            }
            continue;
        }
        if s != 1 {
            return Err(err_jpeg(
                "JPEG progresivo: tamaño AC distinto de 1 en refinamiento",
            ));
        }
        let signo = if lector.bit()? == 1 { 1 } else { -1 };
        // Avanzar r coeficientes aún nulos corrigiendo los no nulos.
        loop {
            if k > se {
                return Err(err_jpeg("JPEG progresivo: coeficiente fuera de la banda"));
            }
            if bloque[k] != 0 {
                corregir(bloque, k, lector)?;
                k += 1;
            } else if r == 0 {
                bloque[k] = signo * p1;
                k += 1;
                break;
            } else {
                r -= 1;
                k += 1;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firma_y_variantes_fuera_de_tabla_se_nombran() {
        assert!(jpeg_decodificar_rgb(b"no jpeg").is_err());
        // SOF9 aritmético: abstención exacta, no «no reconocido».
        let mut b = vec![0xFF, 0xD8, 0xFF, 0xC9, 0, 17, 8, 0, 16, 0, 16, 3];
        b.extend([1, 0x11, 0, 2, 0x11, 1, 3, 0x11, 1]);
        let e = jpeg_decodificar_rgb(&b).unwrap_err().to_string();
        assert!(
            e.contains("aritmético") && e.contains("ruta de cierre"),
            "{e}"
        );
        // SOF3 sin pérdida.
        b[3] = 0xC3;
        let e = jpeg_decodificar_rgb(&b).unwrap_err().to_string();
        assert!(e.contains("sin pérdida"), "{e}");
        // 12 bits en SOF0.
        b[3] = 0xC0;
        b[6] = 12;
        let e = jpeg_decodificar_rgb(&b).unwrap_err().to_string();
        assert!(e.contains("12 bits"), "{e}");
        // 4 componentes CMYK.
        let mut b = vec![0xFF, 0xD8, 0xFF, 0xC0, 0, 20, 8, 0, 16, 0, 16, 4];
        b.extend([1, 0x11, 0, 2, 0x11, 1, 3, 0x11, 1, 4, 0x11, 1]);
        let e = jpeg_decodificar_rgb(&b).unwrap_err().to_string();
        assert!(e.contains("CMYK"), "{e}");
    }
}
