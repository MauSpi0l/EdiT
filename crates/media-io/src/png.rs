//! PNG propio compartido: decoder con inflate completo
//! (stored/fijo/dinámico, cinco filtros, 8/16-bit, paleta y
//! tRNS) y encoder con filtros por fila + DEFLATE LZ77/Huffman
//! fijo propio (stored solo si comprimir no gana, declarado por
//! tamaño) para motor, QC de entrega e interop. Adam7 se abstiene
//! nombrado. Instrumentación: CRC por chunk y adler32 verificados;
//! notas de transformación declaradas (16→8, ICC ignorado).

use douno_core::Result;

fn err_png(m: impl Into<String>) -> Box<dyn std::error::Error + Send + Sync> {
    format!("abstención de motor: {}", m.into()).into()
}

/// PNG decodificado a RGBA8 con notas de transformación declarada.
pub struct PngRgba {
    pub ancho: u32,
    pub alto: u32,
    pub rgba: Vec<u8>,
    pub notas: Vec<String>,
}
type PngTextura = PngRgba;

pub fn crc32(datos: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in datos {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (0u32).wrapping_sub(crc & 1));
        }
    }
    !crc
}
pub fn adler32(datos: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in datos {
        a = (a + u32::from(x)) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

struct LectorBits<'a> {
    datos: &'a [u8],
    pos: usize,
    bit: u32,
}
impl LectorBits<'_> {
    fn bits(&mut self, n: u32) -> Result<u32> {
        let mut v = 0u32;
        for i in 0..n {
            if self.pos >= self.datos.len() {
                return Err(err_png("PNG: DEFLATE truncado"));
            }
            v |= u32::from((self.datos[self.pos] >> self.bit) & 1) << i;
            self.bit += 1;
            if self.bit == 8 {
                self.bit = 0;
                self.pos += 1;
            }
        }
        Ok(v)
    }
    fn alinear(&mut self) {
        if self.bit != 0 {
            self.bit = 0;
            self.pos += 1;
        }
    }
}

struct Huffman {
    conteos: [u16; 16],
    simbolos: Vec<u16>,
}
impl Huffman {
    fn nuevo(longitudes: &[u8]) -> Result<Self> {
        let mut conteos = [0u16; 16];
        for &l in longitudes {
            if l > 15 {
                return Err(err_png("PNG: longitud Huffman inválida"));
            }
            conteos[l as usize] += 1;
        }
        conteos[0] = 0;
        // Sobredeterminado = corrupto; incompleto solo se tolera con
        // un único símbolo (caso de distancias de un solo código).
        let mut libre = 1i32;
        for &cuenta in &conteos[1..16] {
            libre <<= 1;
            libre -= i32::from(cuenta);
            if libre < 0 {
                return Err(err_png("PNG: código Huffman sobredeterminado"));
            }
        }
        let mut desplazamientos = [0usize; 16];
        for len in 1..15 {
            desplazamientos[len + 1] = desplazamientos[len] + conteos[len] as usize;
        }
        let total: usize = conteos.iter().map(|c| *c as usize).sum();
        let mut simbolos = vec![0u16; total];
        for (simbolo, &l) in longitudes.iter().enumerate() {
            if l != 0 {
                simbolos[desplazamientos[l as usize]] = simbolo as u16;
                desplazamientos[l as usize] += 1;
            }
        }
        Ok(Self { conteos, simbolos })
    }
    fn decodificar(&self, lector: &mut LectorBits) -> Result<u16> {
        // Algoritmo canónico de puff (zlib): código acumulado por
        // longitud creciente.
        let (mut codigo, mut primero, mut indice) = (0i32, 0i32, 0usize);
        for len in 1..16 {
            codigo |= lector.bits(1)? as i32;
            let cuenta = i32::from(self.conteos[len]);
            if codigo - primero < cuenta {
                return self
                    .simbolos
                    .get(indice + (codigo - primero) as usize)
                    .copied()
                    .ok_or_else(|| err_png("PNG: símbolo Huffman fuera de tabla"));
            }
            indice += cuenta as usize;
            primero = (primero + cuenta) << 1;
            codigo <<= 1;
        }
        Err(err_png("PNG: código Huffman inválido"))
    }
}

const LONG_BASE: [usize; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LONG_EXTRA: [u32; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [usize; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u32; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

fn inflar(zlib: &[u8], esperado: usize) -> Result<Vec<u8>> {
    if zlib.len() < 6
        || zlib[0] & 0x0F != 8
        || (u16::from(zlib[0]) << 8 | u16::from(zlib[1])) % 31 != 0
    {
        return Err(err_png("PNG: cabecera zlib inválida"));
    }
    if zlib[1] & 0x20 != 0 {
        return Err(err_png(
            "PNG: zlib con diccionario predefinido no entra",
        ));
    }
    let mut lector = LectorBits {
        datos: &zlib[2..],
        pos: 0,
        bit: 0,
    };
    let mut out: Vec<u8> = Vec::with_capacity(esperado);
    loop {
        let ultimo = lector.bits(1)?;
        match lector.bits(2)? {
            0 => {
                lector.alinear();
                let d = lector.datos;
                if lector.pos + 4 > d.len() {
                    return Err(err_png("PNG: bloque stored truncado"));
                }
                let n = u16::from_le_bytes(d[lector.pos..lector.pos + 2].try_into().unwrap());
                let n_inv =
                    u16::from_le_bytes(d[lector.pos + 2..lector.pos + 4].try_into().unwrap());
                if n != !n_inv || lector.pos + 4 + n as usize > d.len() {
                    return Err(err_png("PNG: bloque stored corrupto"));
                }
                out.extend_from_slice(&d[lector.pos + 4..lector.pos + 4 + n as usize]);
                lector.pos += 4 + n as usize;
            }
            tipo @ (1 | 2) => {
                let (lit, dist) = if tipo == 1 {
                    let mut longitudes = [8u8; 288];
                    longitudes[144..256].fill(9);
                    longitudes[256..280].fill(7);
                    (Huffman::nuevo(&longitudes)?, Huffman::nuevo(&[5u8; 32])?)
                } else {
                    let hlit = lector.bits(5)? as usize + 257;
                    let hdist = lector.bits(5)? as usize + 1;
                    let hclen = lector.bits(4)? as usize + 4;
                    const ORDEN: [usize; 19] = [
                        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
                    ];
                    let mut long_codigo = [0u8; 19];
                    for &i in &ORDEN[..hclen] {
                        long_codigo[i] = lector.bits(3)? as u8;
                    }
                    let codigo = Huffman::nuevo(&long_codigo)?;
                    let mut longitudes = vec![0u8; hlit + hdist];
                    let mut i = 0;
                    while i < longitudes.len() {
                        match codigo.decodificar(&mut lector)? {
                            s @ 0..=15 => {
                                longitudes[i] = s as u8;
                                i += 1;
                            }
                            16 => {
                                if i == 0 {
                                    return Err(err_png("PNG: repetición sin anterior"));
                                }
                                let anterior = longitudes[i - 1];
                                let repite = 3 + lector.bits(2)? as usize;
                                if i + repite > longitudes.len() {
                                    return Err(err_png("PNG: longitudes desbordadas"));
                                }
                                longitudes[i..i + repite].fill(anterior);
                                i += repite;
                            }
                            17 => {
                                let repite = 3 + lector.bits(3)? as usize;
                                if i + repite > longitudes.len() {
                                    return Err(err_png("PNG: longitudes desbordadas"));
                                }
                                i += repite;
                            }
                            18 => {
                                let repite = 11 + lector.bits(7)? as usize;
                                if i + repite > longitudes.len() {
                                    return Err(err_png("PNG: longitudes desbordadas"));
                                }
                                i += repite;
                            }
                            _ => return Err(err_png("PNG: símbolo de longitud inválido")),
                        }
                    }
                    if longitudes[256] == 0 {
                        return Err(err_png("PNG: sin código de fin de bloque"));
                    }
                    (
                        Huffman::nuevo(&longitudes[..hlit])?,
                        Huffman::nuevo(&longitudes[hlit..])?,
                    )
                };
                loop {
                    let simbolo = lit.decodificar(&mut lector)?;
                    match simbolo {
                        0..=255 => out.push(simbolo as u8),
                        256 => break,
                        257..=285 => {
                            let i = (simbolo - 257) as usize;
                            let longitud = LONG_BASE[i] + lector.bits(LONG_EXTRA[i])? as usize;
                            let d = dist.decodificar(&mut lector)? as usize;
                            if d > 29 {
                                return Err(err_png("PNG: distancia inválida"));
                            }
                            let distancia = DIST_BASE[d] + lector.bits(DIST_EXTRA[d])? as usize;
                            if distancia > out.len() {
                                return Err(err_png("PNG: distancia tras el inicio"));
                            }
                            let inicio = out.len() - distancia;
                            for k in 0..longitud {
                                let b = out[inicio + k];
                                out.push(b);
                            }
                        }
                        _ => return Err(err_png("PNG: símbolo literal inválido")),
                    }
                    if out.len() > esperado {
                        return Err(err_png("PNG: datos descomprimidos de más"));
                    }
                }
            }
            _ => return Err(err_png("PNG: tipo de bloque DEFLATE reservado")),
        }
        if out.len() > esperado {
            return Err(err_png("PNG: datos descomprimidos de más"));
        }
        if ultimo == 1 {
            break;
        }
    }
    lector.alinear();
    let resto = &lector.datos[lector.pos..];
    if resto.len() != 4 || u32::from_be_bytes(resto.try_into().unwrap()) != adler32(&out) {
        return Err(err_png("PNG: adler32 no casa"));
    }
    if out.len() != esperado {
        return Err(err_png(
            "PNG: tamaño descomprimido que no casa con IHDR",
        ));
    }
    Ok(out)
}

pub fn png_decodificar_rgba(datos: &[u8]) -> Result<PngTextura> {
    if datos.len() > 64 * 1024 * 1024 {
        return Err(err_png("PNG: presupuesto 64 MiB"));
    }
    if datos.len() < 8 || datos[..8] != [137, 80, 78, 71, 13, 10, 26, 10] {
        return Err(err_png("PNG: no es un PNG (firma)"));
    }
    let (mut ancho, mut alto, mut profundidad, mut tipo_color) = (0u32, 0u32, 0u8, 255u8);
    let (mut paleta, mut trns, mut idat) = (Vec::new(), Vec::new(), Vec::new());
    let mut notas = Vec::new();
    let mut pos = 8usize;
    let mut visto_iend = false;
    while pos + 12 <= datos.len() {
        let len = u32::from_be_bytes(datos[pos..pos + 4].try_into().unwrap()) as usize;
        let tipo: [u8; 4] = datos[pos + 4..pos + 8].try_into().unwrap();
        let fin = pos + 12 + len;
        if fin > datos.len() {
            return Err(err_png("PNG: chunk truncado"));
        }
        let cuerpo = &datos[pos + 8..pos + 8 + len];
        let crc = u32::from_be_bytes(datos[pos + 8 + len..fin].try_into().unwrap());
        let mut crc_datos = Vec::with_capacity(4 + len);
        crc_datos.extend_from_slice(&tipo);
        crc_datos.extend_from_slice(cuerpo);
        if crc32(&crc_datos) != crc {
            return Err(err_png(format!(
                "PNG: CRC incorrecto en {}",
                String::from_utf8_lossy(&tipo)
            )));
        }
        match &tipo {
            b"IHDR" => {
                if len != 13 {
                    return Err(err_png("PNG: IHDR inválido"));
                }
                ancho = u32::from_be_bytes(cuerpo[0..4].try_into().unwrap());
                alto = u32::from_be_bytes(cuerpo[4..8].try_into().unwrap());
                profundidad = cuerpo[8];
                tipo_color = cuerpo[9];
                if cuerpo[12] != 0 {
                    return Err(err_png(
                        "PNG entrelazado (Adam7): no entra todavía, declarado; expórtalo sin entrelazar",
                    ));
                }
                if !matches!(profundidad, 8 | 16) || !matches!(tipo_color, 0 | 2 | 3 | 4 | 6) {
                    return Err(err_png(format!(
                        "PNG: profundidad {profundidad} / tipo de color {tipo_color} fuera de perfil (8/16 bit, gris/RGB/paleta/gris+alfa/RGBA)"
                    )));
                }
                if tipo_color == 3 && profundidad != 8 {
                    return Err(err_png("PNG: paleta solo a 8 bit en esta ruta"));
                }
                if ancho == 0
                    || alto == 0
                    || ancho > 8192
                    || alto > 8192
                    || ancho as usize * alto as usize > 67_108_864
                {
                    return Err(err_png(format!(
                        "PNG {ancho}×{alto} fuera del presupuesto de textura"
                    )));
                }
            }
            b"PLTE" => paleta = cuerpo.to_vec(),
            b"tRNS" => trns = cuerpo.to_vec(),
            b"IDAT" => idat.extend_from_slice(cuerpo),
            b"iCCP" => notas.push(
                "perfil ICC del PNG ignorado: la textura se interpreta sRGB, como manda el color base"
                    .into(),
            ),
            b"IEND" => {
                visto_iend = true;
                break;
            }
            _ => {}
        }
        pos = fin;
    }
    if ancho == 0 || !visto_iend || idat.is_empty() {
        return Err(err_png("PNG: incompleto (IHDR/IDAT/IEND)"));
    }
    let canales = match tipo_color {
        0 | 3 => 1,
        4 => 2,
        2 => 3,
        _ => 4,
    };
    let bytes_muestra = (profundidad / 8) as usize;
    let bpp = canales * bytes_muestra;
    let fila = ancho as usize * bpp;
    let crudo = inflar(&idat, (fila + 1) * alto as usize)?;
    // Deshacer filtros.
    let mut pix = vec![0u8; fila * alto as usize];
    for y in 0..alto as usize {
        let filtro = crudo[y * (fila + 1)];
        let src = &crudo[y * (fila + 1) + 1..(y + 1) * (fila + 1)];
        let (antes, destino) = pix.split_at_mut(y * fila);
        let previa: &[u8] = if y == 0 {
            &[]
        } else {
            &antes[(y - 1) * fila..]
        };
        for x in 0..fila {
            let izq = if x >= bpp { destino[x - bpp] } else { 0 };
            let arr = if y == 0 { 0 } else { previa[x] };
            let arr_izq = if y == 0 || x < bpp {
                0
            } else {
                previa[x - bpp]
            };
            let pred = match filtro {
                0 => 0,
                1 => izq,
                2 => arr,
                3 => ((u16::from(izq) + u16::from(arr)) / 2) as u8,
                4 => {
                    let p = i32::from(izq) + i32::from(arr) - i32::from(arr_izq);
                    let (pa, pb, pc) = (
                        (p - i32::from(izq)).abs(),
                        (p - i32::from(arr)).abs(),
                        (p - i32::from(arr_izq)).abs(),
                    );
                    if pa <= pb && pa <= pc {
                        izq
                    } else if pb <= pc {
                        arr
                    } else {
                        arr_izq
                    }
                }
                otro => return Err(err_png(format!("PNG: filtro {otro} desconocido"))),
            };
            destino[x] = src[x].wrapping_add(pred);
        }
    }
    if profundidad == 16 {
        notas.push("PNG de 16 bit → 8 bit por canal (byte alto), declarado".into());
    }
    // Muestra (canal) de un píxel como u16 y su byte alto.
    let muestra = |datos: &[u8], canal: usize| -> u16 {
        let i = canal * bytes_muestra;
        if bytes_muestra == 2 {
            u16::from_be_bytes([datos[i], datos[i + 1]])
        } else {
            u16::from(datos[i])
        }
    };
    let byte = |v: u16| -> u8 {
        if profundidad == 16 {
            (v >> 8) as u8
        } else {
            v as u8
        }
    };
    let mut rgba = Vec::with_capacity(ancho as usize * alto as usize * 4);
    for datos in pix.chunks_exact(bpp) {
        let p: [u8; 4] = match tipo_color {
            0 => {
                let g = muestra(datos, 0);
                let transparente = trns.len() >= 2 && g == u16::from_be_bytes([trns[0], trns[1]]);
                [
                    byte(g),
                    byte(g),
                    byte(g),
                    if transparente { 0 } else { 255 },
                ]
            }
            3 => {
                let indice = datos[0] as usize;
                if indice * 3 + 2 >= paleta.len() {
                    return Err(err_png("PNG: índice de paleta fuera de PLTE"));
                }
                [
                    paleta[indice * 3],
                    paleta[indice * 3 + 1],
                    paleta[indice * 3 + 2],
                    trns.get(indice).copied().unwrap_or(255),
                ]
            }
            4 => {
                let g = byte(muestra(datos, 0));
                [g, g, g, byte(muestra(datos, 1))]
            }
            2 => {
                let rgb = [muestra(datos, 0), muestra(datos, 1), muestra(datos, 2)];
                let transparente = trns.len() >= 6
                    && (0..3).all(|c| rgb[c] == u16::from_be_bytes([trns[c * 2], trns[c * 2 + 1]]));
                [
                    byte(rgb[0]),
                    byte(rgb[1]),
                    byte(rgb[2]),
                    if transparente { 0 } else { 255 },
                ]
            }
            _ => [
                byte(muestra(datos, 0)),
                byte(muestra(datos, 1)),
                byte(muestra(datos, 2)),
                byte(muestra(datos, 3)),
            ],
        };
        rgba.extend_from_slice(&p);
    }
    Ok(PngTextura {
        ancho,
        alto,
        rgba,
        notas,
    })
}


#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn firma_invalida_se_abstiene() {
        assert!(png_decodificar_rgba(b"no png").is_err());
    }

    #[test]
    fn encoder_comprime_y_roundtrip_exacto() {
        // Degradado fotográfico 320x180: filtros + LZ77 ganan de
        // largo al stored y el decoder propio devuelve el píxel exacto.
        let (w, h) = (320u32, 180u32);
        let mut rgb = Vec::new();
        for y in 0..h {
            for x in 0..w {
                rgb.extend_from_slice(&[
                    (x * 255 / w) as u8,
                    (y * 255 / h) as u8,
                    ((x + y) * 255 / (w + h)) as u8,
                ]);
            }
        }
        let png = codificar(w, h, &rgb, 3).unwrap();
        let stored = rgb.len() + h as usize;
        println!(
            "PNG 320x180 degradado: {} bytes frente a ~{} stored ({:.1}%)",
            png.len(),
            stored,
            png.len() as f64 * 100.0 / stored as f64
        );
        assert!(png.len() < stored / 4, "{} bytes", png.len());
        let leido = png_decodificar_rgba(&png).unwrap();
        assert_eq!((leido.ancho, leido.alto), (w, h));
        for (px, esperado) in leido.rgba.chunks_exact(4).zip(rgb.chunks_exact(3)) {
            assert_eq!(&px[..3], esperado);
            assert_eq!(px[3], 255);
        }
        // Ruido incompresible: no crece sobre el stored declarado.
        let mut ruido = Vec::new();
        let mut estado = 0x1234_5678u32;
        for _ in 0..64 * 64 * 4 {
            estado = estado.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ruido.push((estado >> 24) as u8);
        }
        let png_ruido = codificar(64, 64, &ruido, 4).unwrap();
        assert!(png_ruido.len() <= ruido.len() + 64 + 128, "{}", png_ruido.len());
        let leido = png_decodificar_rgba(&png_ruido).unwrap();
        assert_eq!(leido.rgba, ruido);
        // Determinista: mismos píxeles, mismos bytes.
        assert_eq!(codificar(w, h, &rgb, 3).unwrap(), png);
    }
}


// ---------------------------------------------------------------- DEFLATE propio

struct EscritorBits {
    out: Vec<u8>,
    acc: u32,
    nbits: u32,
}
impl EscritorBits {
    fn bits(&mut self, valor: u32, n: u32) {
        self.acc |= valor << self.nbits;
        self.nbits += n;
        while self.nbits >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.nbits -= 8;
        }
    }
    /// Código Huffman: se escribe bit a bit desde el más significativo.
    fn huffman(&mut self, codigo: u32, n: u32) {
        self.bits(codigo.reverse_bits() >> (32 - n), n);
    }
    fn literal(&mut self, simbolo: u16) {
        let (codigo, n) = match simbolo {
            0..=143 => (0x30 + u32::from(simbolo), 8),
            144..=255 => (0x190 + u32::from(simbolo - 144), 9),
            256..=279 => (u32::from(simbolo - 256), 7),
            _ => (0xC0 + u32::from(simbolo - 280), 8),
        };
        self.huffman(codigo, n);
    }
    fn cerrar(mut self) -> Vec<u8> {
        if self.nbits > 0 {
            self.out.push(self.acc as u8);
        }
        self.out
    }
}

/// DEFLATE (RFC 1951) en un bloque Huffman fijo: LZ77 con hash de
/// 3 bytes y cadenas acotadas (64 candidatos, ventana 32 KiB,
/// match ≤258), determinista. Simétrico al inflate propio.
fn deflate_fijo(datos: &[u8]) -> Vec<u8> {
    let mut w = EscritorBits {
        out: Vec::with_capacity(datos.len() / 2 + 16),
        acc: 0,
        nbits: 0,
    };
    w.bits(1, 1); // BFINAL
    w.bits(1, 2); // BTYPE=01 fijo
    const HASH_BITS: u32 = 15;
    let hash = |i: usize| -> usize {
        let v = u32::from(datos[i]) << 16 | u32::from(datos[i + 1]) << 8 | u32::from(datos[i + 2]);
        ((v.wrapping_mul(0x9E37_79B1)) >> (32 - HASH_BITS)) as usize
    };
    let mut cabeza = vec![-1i64; 1 << HASH_BITS];
    let mut previo = vec![-1i64; datos.len()];
    let insertar = |cabeza: &mut [i64], previo: &mut [i64], i: usize| {
        if i + 2 < datos.len() {
            let h = hash(i);
            previo[i] = cabeza[h];
            cabeza[h] = i as i64;
        }
    };
    let mut i = 0usize;
    while i < datos.len() {
        let mut mejor_long = 0usize;
        let mut mejor_dist = 0usize;
        if i + 2 < datos.len() {
            let mut candidato = cabeza[hash(i)];
            let mut intentos = 0;
            while candidato >= 0 && intentos < 64 {
                let c = candidato as usize;
                if i - c > 32_768 {
                    break;
                }
                let maximo = (datos.len() - i).min(258);
                let mut long = 0usize;
                while long < maximo && datos[c + long] == datos[i + long] {
                    long += 1;
                }
                if long >= 3 && long > mejor_long {
                    mejor_long = long;
                    mejor_dist = i - c;
                    if long >= 128 {
                        break;
                    }
                }
                candidato = previo[c];
                intentos += 1;
            }
        }
        if mejor_long >= 3 {
            let simbolo = LONG_BASE
                .iter()
                .rposition(|&base| base <= mejor_long)
                .unwrap();
            w.literal(257 + simbolo as u16);
            if LONG_EXTRA[simbolo] > 0 {
                w.bits(
                    (mejor_long - LONG_BASE[simbolo]) as u32,
                    LONG_EXTRA[simbolo],
                );
            }
            let ds = DIST_BASE
                .iter()
                .rposition(|&base| base <= mejor_dist)
                .unwrap();
            w.huffman(ds as u32, 5);
            if DIST_EXTRA[ds] > 0 {
                w.bits(
                    (mejor_dist - DIST_BASE[ds]) as u32,
                    DIST_EXTRA[ds],
                );
            }
            for j in i..i + mejor_long {
                insertar(&mut cabeza, &mut previo, j);
            }
            i += mejor_long;
        } else {
            w.literal(u16::from(datos[i]));
            insertar(&mut cabeza, &mut previo, i);
            i += 1;
        }
    }
    w.literal(256);
    w.cerrar()
}

/// Filas PNG con el filtro (0..=4) de menor suma de residuos con
/// signo por fila: determinista, empate al filtro menor.
fn filtrar(pixeles: &[u8], fila: usize, alto: usize, bpp: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity((fila + 1) * alto);
    for y in 0..alto {
        let actual = &pixeles[y * fila..(y + 1) * fila];
        let previa: &[u8] = if y == 0 {
            &[]
        } else {
            &pixeles[(y - 1) * fila..y * fila]
        };
        let mut mejor: Option<(u64, u8, Vec<u8>)> = None;
        for filtro in 0..=4u8 {
            let mut datos = Vec::with_capacity(fila);
            let mut coste = 0u64;
            for x in 0..fila {
                let a = if x >= bpp { actual[x - bpp] } else { 0 };
                let b = previa.get(x).copied().unwrap_or(0);
                let c = if x >= bpp {
                    previa.get(x - bpp).copied().unwrap_or(0)
                } else {
                    0
                };
                let prediccion = match filtro {
                    0 => 0,
                    1 => a,
                    2 => b,
                    3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                    _ => {
                        let p = i32::from(a) + i32::from(b) - i32::from(c);
                        let (pa, pb, pc) = (
                            (p - i32::from(a)).abs(),
                            (p - i32::from(b)).abs(),
                            (p - i32::from(c)).abs(),
                        );
                        if pa <= pb && pa <= pc {
                            a
                        } else if pb <= pc {
                            b
                        } else {
                            c
                        }
                    }
                };
                let residuo = actual[x].wrapping_sub(prediccion);
                coste += u64::from((residuo as i8).unsigned_abs());
                datos.push(residuo);
            }
            if mejor.as_ref().is_none_or(|(c, _, _)| coste < *c) {
                mejor = Some((coste, filtro, datos));
            }
        }
        let (_, filtro, datos) = mejor.unwrap();
        out.push(filtro);
        out.extend_from_slice(&datos);
    }
    out
}

/// zlib del PNG: DEFLATE fijo si gana, stored si no (ruido
/// incompresible no crece más que la cabecera stored).
fn zlib_png(crudo: &[u8]) -> Vec<u8> {
    let comprimido = deflate_fijo(crudo);
    let mut stored = Vec::with_capacity(crudo.len() + crudo.len() / 65_535 * 5 + 11);
    stored.extend_from_slice(&[0x78, 0x01]);
    let mut resto = crudo;
    loop {
        let n = resto.len().min(65_535);
        stored.push(u8::from(n == resto.len()));
        stored.extend_from_slice(&(n as u16).to_le_bytes());
        stored.extend_from_slice(&(!(n as u16)).to_le_bytes());
        stored.extend_from_slice(&resto[..n]);
        resto = &resto[n..];
        if resto.is_empty() {
            break;
        }
    }
    stored.extend_from_slice(&adler32(crudo).to_be_bytes());
    if comprimido.len() + 6 < stored.len() {
        let mut zlib = Vec::with_capacity(comprimido.len() + 6);
        zlib.extend_from_slice(&[0x78, 0x9C]);
        zlib.extend_from_slice(&comprimido);
        zlib.extend_from_slice(&adler32(crudo).to_be_bytes());
        zlib
    } else {
        stored
    }
}

/// Encoder PNG único (RGB24 o RGBA8, filtros por fila + DEFLATE
/// propio: píxeles exactos, determinista). Lo usan entrega e
/// interop; antes había dos copias del mismo stored.
pub fn codificar(ancho: u32, alto: u32, pixeles: &[u8], canales: usize) -> Result<Vec<u8>> {
    if ancho == 0
        || alto == 0
        || !matches!(canales, 3 | 4)
        || pixeles.len() != ancho as usize * alto as usize * canales
    {
        return Err(err_png(format!(
            "PNG {ancho}×{alto} con {} bytes no casa con {canales} canales",
            pixeles.len()
        )));
    }
    let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let chunk = |out: &mut Vec<u8>, tipo: &[u8; 4], datos: &[u8]| {
        out.extend_from_slice(&(datos.len() as u32).to_be_bytes());
        out.extend_from_slice(tipo);
        out.extend_from_slice(datos);
        let mut crc_datos = Vec::with_capacity(4 + datos.len());
        crc_datos.extend_from_slice(tipo);
        crc_datos.extend_from_slice(datos);
        out.extend_from_slice(&crc32(&crc_datos).to_be_bytes());
    };
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&ancho.to_be_bytes());
    ihdr.extend_from_slice(&alto.to_be_bytes());
    ihdr.extend_from_slice(&[8, if canales == 4 { 6 } else { 2 }, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    let fila = ancho as usize * canales;
    let crudo = filtrar(pixeles, fila, alto as usize, canales);
    chunk(&mut out, b"IDAT", &zlib_png(&crudo));
    chunk(&mut out, b"IEND", &[]);
    Ok(out)
}
