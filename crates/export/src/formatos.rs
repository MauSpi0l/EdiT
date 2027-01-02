//! Formatos de entrega propios, sin FFmpeg ni dependencias nuevas:
//! secuencia PNG (encoder/decoder Rust nativo) y muxer ISO-BMFF
//! (MP4 máster con vídeo sin comprimir `raw ` RGB24 y audio PCM16
//! `sowt`), con parser propio para QC sobre el archivo producido.
//!
//! Declarado sin disfraz:
//! - El PNG escrito usa filtros por fila + DEFLATE LZ77/Huffman
//!   fijo propio (stored solo si comprimir no gana): píxeles
//!   exactos y archivo ligero. El decoder propio compartido infla
//!   PNG ajeno comprimido (fijo/dinámico) con CRC/adler verificados.
//! - El MP4 no lleva encoder de vídeo con pérdida: cada cuadro es
//!   RGB24 crudo (`raw `, depth 24) y el audio PCM16 little-endian
//!   (`sowt`) a 48 kHz. Es máster reproducible sin códecs con
//!   patente. La distribución comprimida H.264/AAC es otra ruta
//!   propia (`douno_media_io::distribucion`, encoders medidos
//!   2026-12-28), no este máster.
//!   `moov` va tras `mdat` (sin faststart): válido ISO-BMFF,
//!   streaming de escritura con memoria acotada por cuadro.
//! - Fechas de cabecera a cero (época 1904): mismos bytes para el
//!   mismo material, determinista.
//! - Pista de subtítulos `tx3g` (el `mov_text` de ISO 14496-17)
//!   dentro del MP4 propio: muestras de texto UTF-8 con longitud
//!   u16, huecos como muestras vacías que cubren `[0, duración)`
//!   sin edit list, `stsd`/`stts`/`stsz`/`stco` exactos y QC
//!   releyendo cue a cue con el parser propio. Sin estilo por
//!   cue (negrita/color por tramo): texto plano con caja y fuente
//!   por defecto declaradas en la entrada `tx3g`; el estilo fino
//!   sigue en los sidecars SRT/VTT/TTML y en los quemados.

use douno_core::Result;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
};

/// Capacidad de formato propia, para el inventario del editor: el
/// catálogo deriva una fila por entrada y su prueba de contrato
/// falla si una capacidad de este módulo no tiene fila visible.
/// Añadir una función pública de formato exige añadir su entrada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapacidadFormato {
    pub id: &'static str,
    /// Nombre en lenguaje de editor (superficie principal).
    pub nombre_editor: &'static str,
    pub descripcion: &'static str,
    pub abstencion: &'static str,
}

pub const CAPACIDADES: &[CapacidadFormato] = &[
    CapacidadFormato {
        id: "png_escribir",
        nombre_editor: "Imagen PNG por cuadro",
        descripcion: "cada cuadro como PNG exacto, sin pérdida, para composición y archivo",
        abstencion: "sin pérdida: en ruido incompresible el archivo crece como el crudo y se declara; no es distribución con pérdida",
    },
    CapacidadFormato {
        id: "png_leer_qc",
        nombre_editor: "Verificar las imágenes entregadas",
        descripcion: "relee los PNG producidos y comprueba píxel a píxel que son los prometidos",
        abstencion: "PNG entrelazado (Adam7) se abstiene nombrado; el comprimido normal se lee y verifica entero",
    },
    CapacidadFormato {
        id: "mp4_mux",
        nombre_editor: "MP4 máster sin comprimir",
        descripcion: "un solo archivo con imagen y sonido exactos, listo para archivo o revisión de máxima calidad",
        abstencion: "sin compresión de distribución: el archivo es grande y se declara antes de entregar",
    },
    CapacidadFormato {
        id: "mp4_distribucion",
        nombre_editor: "MP4 de distribución (comprimido)",
        descripcion: "un solo archivo ligero con imagen y sonido, listo para publicar o compartir, verificado re-decodificándolo antes de entregarlo",
        abstencion: "geometría impar, mayor que 7680×4320 o más de 120 fps: se declara antes de crear el archivo",
    },
    CapacidadFormato {
        id: "mp4_parse_qc",
        nombre_editor: "Verificar el MP4 entregado",
        descripcion: "relee el archivo producido (duración, cuadros, muestras) antes de darlo por bueno",
        abstencion: "si lo producido no casa con lo prometido, la entrega se retira y se dice por qué",
    },
    CapacidadFormato {
        id: "mp4_subtitulos_dentro",
        nombre_editor: "Subtítulos dentro del MP4",
        descripcion: "la pista de subtítulos viaja dentro del archivo MP4/MOV (máster y comprimido) y del MKV, cue a cue, además de los archivos de subtítulos aparte",
        abstencion: "texto plano sin estilo por cue dentro del archivo: el estilo fino queda en los archivos de subtítulos aparte y en los quemados; en WebM/HDR/GIF aún viajan aparte y se declara",
    },
    CapacidadFormato {
        id: "mp4_comprimido_bitrate_fijo",
        nombre_editor: "MP4 comprimido con tamaño fijo por segundo",
        descripcion: "entrega comprimida a un bitrate de imagen y sonido fijado por el perfil de destino",
        abstencion: "aún no propio: el ajuste de bitrate fijo no está expuesto por la ruta comprimida, así que se declara antes de crear el archivo y no se entrega otro ajuste fingiendo el pedido",
    },
    CapacidadFormato {
        id: "gif_animado",
        nombre_editor: "GIF animado",
        descripcion: "animación ligera en bucle para compartir, verificada releyendo cada cuadro",
        abstencion: "paleta de 256 colores declarada: es distribución ligera, no máster; el sonido no viaja en GIF y se declara",
    },
    CapacidadFormato {
        id: "mov_distribucion",
        nombre_editor: "MOV de distribución (comprimido)",
        descripcion: "un solo archivo ligero con imagen y sonido para intercambio profesional, verificado re-decodificándolo",
        abstencion: "geometría impar, mayor que 7680×4320 o más de 120 fps: se declara antes de crear el archivo",
    },
    CapacidadFormato {
        id: "mkv_distribucion",
        nombre_editor: "MKV de distribución (comprimido)",
        descripcion: "un solo archivo ligero con imagen, sonido y subtítulos dentro, verificado re-decodificándolo",
        abstencion: "geometría impar, mayor que 7680×4320 o más de 120 fps: se declara antes de crear el archivo",
    },
    CapacidadFormato {
        id: "mp4_hdr10",
        nombre_editor: "MP4 HDR10 (PQ)",
        descripcion: "HDR10 PQ BT.2020 10 bits con metadata de luminancia medida, verificado re-decodificándolo",
        abstencion: "HLG y Dolby Vision/HDR10+ se abstienen declarados; blanco SDR 203 cd/m² declarado, sin inventar rango",
    },
    CapacidadFormato {
        id: "webm_distribucion",
        nombre_editor: "WebM de distribución (comprimido)",
        descripcion: "un solo archivo WebM ligero con imagen y sonido, verificado re-decodificándolo",
        abstencion: "alfa, Vorbis y subtítulos dentro del WebM se abstienen declarados; los subtítulos viajan aparte",
    },
    CapacidadFormato {
        id: "yuv420_a_rgb",
        nombre_editor: "Color del máster a imagen revisable",
        descripcion: "convierte el color del máster a imagen exacta para PNG y MP4 máster",
        abstencion: "geometría impar o cuadro incompleto: se abstiene nombrando el tamaño",
    },
];

// ---------------------------------------------------------------- CRC/Adler



/// YUV420 (convención del perfil nativo: BT.709 rango limitado) a
/// RGB24 empaquetado, misma conversión que el color en salida
/// (`aplicar_lut`): croma nearest al subir. Determinista.
pub fn yuv420_a_rgb(frame: &[u8], w: usize, h: usize) -> Result<Vec<u8>> {
    if w == 0 || h == 0 || w % 2 != 0 || h % 2 != 0 || frame.len() != w * h * 3 / 2 {
        return Err(format!(
            "abstención de motor: cuadro YUV420 {w}×{h} de {} bytes no casa con la geometría",
            frame.len()
        )
        .into());
    }
    let (cw, ch) = (w / 2, h / 2);
    let mut rgb = vec![0u8; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let ci = (y / 2) * cw + x / 2;
            let yy = (f32::from(frame[i]) - 16.0) / 219.0;
            let cb = (f32::from(frame[w * h + ci]) - 128.0) / 224.0;
            let cr = (f32::from(frame[w * h + cw * ch + ci]) - 128.0) / 224.0;
            let canales = [
                yy + 1.5748 * cr,
                yy - 0.1873 * cb - 0.4681 * cr,
                yy + 1.8556 * cb,
            ];
            for (c, v) in canales.iter().enumerate() {
                rgb[i * 3 + c] = (v * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Ok(rgb)
}

// ---------------------------------------------------------------- PNG

/// Escribe un PNG RGB24 (8 bit, color tipo 2, sin entrelazar) con
/// filtros por fila y DEFLATE propio. Píxeles exactos.
pub fn escribir_png(w: &mut impl Write, rgb: &[u8], ancho: u32, alto: u32) -> Result<()> {
    w.write_all(&douno_media_io::png::codificar(ancho, alto, rgb, 3)?)?;
    Ok(())
}

/// Decoder PNG propio para QC y PNG ajeno: inflate completo
/// compartido (`douno_media_io::png`: stored/fijo/dinámico, cinco
/// filtros, 8/16-bit, paleta/tRNS), CRC y adler verificados.
/// Adam7 se abstiene nombrado. Devuelve (ancho, alto, RGB24);
/// el alfa se descarta en esta superficie RGB declarada.
pub fn leer_png(datos: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    let png = douno_media_io::png::png_decodificar_rgba(datos)?;
    let rgb = png
        .rgba
        .chunks_exact(4)
        .flat_map(|c| [c[0], c[1], c[2]])
        .collect();
    Ok((png.ancho, png.alto, rgb))
}

// ---------------------------------------------------------------- MP4 muxer

fn caja(tipo: &[u8; 4], cuerpo: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + cuerpo.len());
    out.extend_from_slice(&u32::try_from(8 + cuerpo.len()).unwrap().to_be_bytes());
    out.extend_from_slice(tipo);
    out.extend_from_slice(cuerpo);
    out
}

fn caja_full(tipo: &[u8; 4], version: u8, flags: u32, cuerpo: &[u8]) -> Vec<u8> {
    let mut c = Vec::with_capacity(4 + cuerpo.len());
    c.push(version);
    c.extend_from_slice(&flags.to_be_bytes()[1..]);
    c.extend_from_slice(cuerpo);
    caja(tipo, &c)
}

fn u32be(v: u32) -> [u8; 4] {
    v.to_be_bytes()
}
fn u16be(v: u16) -> [u8; 2] {
    v.to_be_bytes()
}

#[derive(Debug, Clone, Copy)]
pub struct InfoVideoMp4 {
    pub ancho: u32,
    pub alto: u32,
    /// fps racional exacto: timescale = num, delta por cuadro = den.
    pub fps_num: u32,
    pub fps_den: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct InfoAudioMp4 {
    pub canales: u16,
    pub sample_rate: u32,
}

/// Pista de subtítulos `tx3g` (`mov_text`) del MP4 propio: caja
/// de texto del tamaño del cuadro y timescale propio (la entrega
/// usa 48 000, la unidad de los cues del documento: cero
/// redondeo entre la pista y el archivo).
#[derive(Debug, Clone, Copy)]
pub struct InfoTextoMp4 {
    pub ancho: u32,
    pub alto: u32,
    pub timescale: u32,
}

/// Cue para la pista `tx3g`: tiempos en ticks del timescale de
/// [`InfoTextoMp4`], líneas de texto plano (se unen con `\n` en
/// la muestra, como hace `mov_text`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CueTextoMp4 {
    pub inicio: u64,
    pub fin: u64,
    pub lineas: Vec<String>,
}

#[derive(Default)]
struct TablaMuestras {
    tamanos: Vec<u32>,
    offsets: Vec<u64>,
}

/// Muxer ISO-BMFF en flujo: `ftyp` + `mdat` (largesize parcheado
/// al cerrar) + `moov`. Vídeo `raw ` RGB24 y/o audio `sowt`
/// PCM16; al menos una pista. Memoria: tablas de muestras +
/// un cuadro/chunk de audio (1024 muestras por canal).
pub struct MuxerMp4 {
    f: File,
    video: Option<InfoVideoMp4>,
    audio: Option<InfoAudioMp4>,
    texto: Option<InfoTextoMp4>,
    tabla_video: TablaMuestras,
    tabla_audio: TablaMuestras,
    tabla_texto: TablaMuestras,
    /// Duración de cada muestra de texto en ticks (cues y huecos
    /// vacíos); la suma es la duración `mdhd` de la pista.
    deltas_texto: Vec<u32>,
    cues_texto: u64,
    muestras_audio: u64,
    buffer_audio: Vec<i16>,
    inicio_mdat: u64,
    pos: u64,
}

const CHUNK_AUDIO: usize = 1024;

impl MuxerMp4 {
    pub fn crear(
        path: &Path,
        video: Option<InfoVideoMp4>,
        audio: Option<InfoAudioMp4>,
    ) -> Result<Self> {
        Self::crear_con_texto(path, video, audio, None)
    }

    /// Como [`MuxerMp4::crear`] con pista de subtítulos `tx3g`
    /// opcional; los cues se escriben con
    /// [`MuxerMp4::escribir_cues_texto`] antes de finalizar.
    pub fn crear_con_texto(
        path: &Path,
        video: Option<InfoVideoMp4>,
        audio: Option<InfoAudioMp4>,
        texto: Option<InfoTextoMp4>,
    ) -> Result<Self> {
        if video.is_none() && audio.is_none() && texto.is_none() {
            return Err("abstención de motor: MP4 sin pistas no se muxea".into());
        }
        if let Some(t) = texto
            && (t.ancho == 0
                || t.alto == 0
                || t.ancho > 32_767
                || t.alto > 32_767
                || t.timescale == 0)
        {
            return Err(format!(
                "abstención de motor: pista de subtítulos MP4 {}×{} a timescale {} fuera de perfil",
                t.ancho, t.alto, t.timescale
            )
            .into());
        }
        if let Some(v) = video
            && (v.ancho == 0
                || v.alto == 0
                || v.ancho > 65_535
                || v.alto > 65_535
                || v.fps_num == 0
                || v.fps_den == 0)
        {
            return Err(format!(
                "abstención de motor: vídeo MP4 {}×{} a {}/{} fps fuera de perfil",
                v.ancho, v.alto, v.fps_num, v.fps_den
            )
            .into());
        }
        if let Some(a) = audio
            && (!matches!(a.canales, 1 | 2 | 6) || a.sample_rate == 0)
        {
            return Err(format!(
                "abstención de motor: audio MP4 {} canales a {} Hz fuera de perfil (PCM16 mono/estéreo/5.1)",
                a.canales, a.sample_rate
            )
            .into());
        }
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?;
        let mut ftyp_cuerpo = Vec::new();
        ftyp_cuerpo.extend_from_slice(b"isom");
        ftyp_cuerpo.extend_from_slice(&u32be(512));
        ftyp_cuerpo.extend_from_slice(b"isomiso2");
        let ftyp = caja(b"ftyp", &ftyp_cuerpo);
        f.write_all(&ftyp)?;
        let inicio_mdat = ftyp.len() as u64;
        // mdat con largesize (size=1), parcheado en finalizar.
        f.write_all(&u32be(1))?;
        f.write_all(b"mdat")?;
        f.write_all(&0u64.to_be_bytes())?;
        Ok(Self {
            pos: inicio_mdat + 16,
            f,
            video,
            audio,
            texto,
            tabla_video: TablaMuestras::default(),
            tabla_audio: TablaMuestras::default(),
            tabla_texto: TablaMuestras::default(),
            deltas_texto: Vec::new(),
            cues_texto: 0,
            muestras_audio: 0,
            buffer_audio: Vec::new(),
            inicio_mdat,
        })
    }

    pub fn escribir_cuadro_rgb(&mut self, rgb: &[u8]) -> Result<()> {
        let v = self
            .video
            .ok_or("abstención de motor: MP4 sin pista de vídeo declarada")?;
        if rgb.len() != v.ancho as usize * v.alto as usize * 3 {
            return Err(format!(
                "abstención de motor: cuadro RGB de {} bytes no casa con {}×{}",
                rgb.len(),
                v.ancho,
                v.alto
            )
            .into());
        }
        self.tabla_video.offsets.push(self.pos);
        self.tabla_video.tamanos.push(rgb.len() as u32);
        self.f.write_all(rgb)?;
        self.pos += rgb.len() as u64;
        Ok(())
    }

    /// Audio PCM16 entrelazado; se agrupa en chunks de 1024
    /// muestras por canal (el último puede ser parcial).
    pub fn escribir_audio(&mut self, pcm: &[i16]) -> Result<()> {
        let a = self
            .audio
            .ok_or("abstención de motor: MP4 sin pista de audio declarada")?;
        if pcm.len() % a.canales as usize != 0 {
            return Err("abstención de motor: PCM no múltiplo de canales".into());
        }
        self.buffer_audio.extend_from_slice(pcm);
        while self.buffer_audio.len() >= CHUNK_AUDIO * a.canales as usize {
            let n = CHUNK_AUDIO * a.canales as usize;
            let chunk: Vec<i16> = self.buffer_audio.drain(..n).collect();
            self.volcar_audio(&chunk)?;
        }
        Ok(())
    }

    fn volcar_audio(&mut self, chunk: &[i16]) -> Result<()> {
        let a = self.audio.expect("audio declarado");
        let bytes: Vec<u8> = chunk.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.tabla_audio.offsets.push(self.pos);
        self.tabla_audio.tamanos.push(bytes.len() as u32);
        self.muestras_audio += (chunk.len() / a.canales as usize) as u64;
        self.f.write_all(&bytes)?;
        self.pos += bytes.len() as u64;
        Ok(())
    }

    /// Escribe la pista de subtítulos completa en una llamada:
    /// muestras `tx3g` (longitud u16 + UTF-8, líneas unidas con
    /// `\n`) para cada cue y muestras vacías para los huecos, de
    /// modo que la pista cubre `[0, duracion_total)` sin edit
    /// list y `stts` suma exactamente la duración `mdhd`. Todo
    /// se valida antes de escribir un byte: cues ordenados sin
    /// solape dentro de la duración, texto no vacío sin
    /// caracteres de control y muestra ≤65 535 bytes de texto
    /// (el límite del prefijo u16 de `mov_text`); fuera de eso,
    /// abstención nombrando el cue y nada escrito.
    pub fn escribir_cues_texto(&mut self, cues: &[CueTextoMp4], duracion_total: u64) -> Result<()> {
        if self.texto.is_none() {
            return Err("abstención de motor: MP4 sin pista de subtítulos declarada".into());
        }
        if !self.tabla_texto.tamanos.is_empty() {
            return Err(
                "abstención de motor: la pista de subtítulos ya se escribió; una sola pasada cue a cue"
                    .into(),
            );
        }
        if cues.is_empty() {
            return Err(
                "abstención de motor: pista de subtítulos sin cues; no se muxea una pista vacía fingiendo subtítulos"
                    .into(),
            );
        }
        if duracion_total == 0 || duracion_total > u64::from(u32::MAX) {
            return Err(format!(
                "abstención de motor: duración de subtítulos {duracion_total} ticks fuera de perfil"
            )
            .into());
        }
        // Validación completa + muestras preparadas antes de tocar el archivo.
        let mut muestras: Vec<(u32, Vec<u8>)> = Vec::new();
        let mut cursor = 0u64;
        for (i, cue) in cues.iter().enumerate() {
            let mal = |motivo: String| -> Box<dyn std::error::Error + Send + Sync> {
                format!("abstención de motor: cue {i} de subtítulos MP4 {motivo}").into()
            };
            if cue.fin <= cue.inicio {
                return Err(mal(format!("con fin {} ≤ inicio {}", cue.fin, cue.inicio)));
            }
            if cue.inicio < cursor {
                return Err(mal(format!(
                    "solapa o desordena la pista (inicio {} < cursor {cursor})",
                    cue.inicio
                )));
            }
            if cue.fin > duracion_total {
                return Err(mal(format!(
                    "termina en {} fuera de la duración {duracion_total}; no se recorta en silencio",
                    cue.fin
                )));
            }
            if cue.lineas.is_empty() || cue.lineas.iter().any(|l| l.trim().is_empty()) {
                return Err(mal("sin texto".into()));
            }
            if cue.lineas.iter().any(|l| l.chars().any(|c| c.is_control())) {
                return Err(mal("con caracteres de control".into()));
            }
            let texto = cue.lineas.join("\n");
            if texto.len() > u16::MAX as usize {
                return Err(mal(format!(
                    "de {} bytes de texto, sobre el límite u16 de mov_text",
                    texto.len()
                )));
            }
            if cue.inicio > cursor {
                muestras.push(((cue.inicio - cursor) as u32, vec![0, 0]));
            }
            let mut muestra = Vec::with_capacity(2 + texto.len());
            muestra.extend_from_slice(&(texto.len() as u16).to_be_bytes());
            muestra.extend_from_slice(texto.as_bytes());
            muestras.push(((cue.fin - cue.inicio) as u32, muestra));
            cursor = cue.fin;
        }
        if cursor < duracion_total {
            muestras.push(((duracion_total - cursor) as u32, vec![0, 0]));
        }
        for (delta, muestra) in muestras {
            self.tabla_texto.offsets.push(self.pos);
            self.tabla_texto.tamanos.push(muestra.len() as u32);
            self.deltas_texto.push(delta);
            self.f.write_all(&muestra)?;
            self.pos += muestra.len() as u64;
        }
        self.cues_texto = cues.len() as u64;
        Ok(())
    }

    /// Cues de subtítulos escritos (sin contar huecos vacíos).
    pub fn cues_texto(&self) -> u64 {
        self.cues_texto
    }

    pub fn cuadros(&self) -> u64 {
        self.tabla_video.tamanos.len() as u64
    }
    pub fn muestras_audio(&self) -> u64 {
        self.muestras_audio
            + (self.buffer_audio.len() / self.audio.map_or(1, |a| a.canales as usize)) as u64
    }

    /// Cierra: parchea el largesize de `mdat` y escribe `moov`
    /// con las tablas exactas. Devuelve (cuadros, muestras audio).
    pub fn finalizar(mut self) -> Result<(u64, u64)> {
        if !self.buffer_audio.is_empty() {
            let resto = std::mem::take(&mut self.buffer_audio);
            self.volcar_audio(&resto)?;
        }
        if self.video.is_some() && self.tabla_video.tamanos.is_empty() {
            return Err("abstención de motor: MP4 de vídeo sin cuadros".into());
        }
        if self.audio.is_some() && self.muestras_audio == 0 {
            return Err("abstención de motor: MP4 de audio sin muestras".into());
        }
        if self.texto.is_some() && self.cues_texto == 0 {
            return Err(
                "abstención de motor: MP4 con pista de subtítulos declarada y sin cues escritos"
                    .into(),
            );
        }
        let tamano_mdat = self.pos - self.inicio_mdat;
        self.f.seek(SeekFrom::Start(self.inicio_mdat + 8))?;
        self.f.write_all(&tamano_mdat.to_be_bytes())?;
        self.f.seek(SeekFrom::Start(self.pos))?;
        let moov = self.moov();
        self.f.write_all(&moov)?;
        self.f.flush()?;
        Ok((self.cuadros(), self.muestras_audio))
    }

    fn moov(&self) -> Vec<u8> {
        // Duración de película en timescale 1000: máximo de pistas,
        // redondeo al ms más cercano (las duraciones exactas viven
        // en mdhd de cada pista).
        let dur_video_ms = self.video.map_or(0, |v| {
            (self.cuadros() * u64::from(v.fps_den) * 1000 + u64::from(v.fps_num) / 2)
                / u64::from(v.fps_num)
        });
        let dur_audio_ms = self.audio.map_or(0, |a| {
            (self.muestras_audio * 1000 + u64::from(a.sample_rate) / 2) / u64::from(a.sample_rate)
        });
        let dur_texto_ticks: u64 = self.deltas_texto.iter().map(|d| u64::from(*d)).sum();
        let dur_texto_ms = self.texto.map_or(0, |t| {
            (dur_texto_ticks * 1000 + u64::from(t.timescale) / 2) / u64::from(t.timescale)
        });
        let mut mvhd = Vec::new();
        mvhd.extend_from_slice(&u32be(0)); // creation
        mvhd.extend_from_slice(&u32be(0)); // modification
        mvhd.extend_from_slice(&u32be(1000));
        mvhd.extend_from_slice(&u32be(
            dur_video_ms.max(dur_audio_ms).max(dur_texto_ms) as u32
        ));
        mvhd.extend_from_slice(&u32be(0x0001_0000)); // rate 1.0
        mvhd.extend_from_slice(&u16be(0x0100)); // volume 1.0
        mvhd.extend_from_slice(&u16be(0));
        mvhd.extend_from_slice(&[0; 8]);
        for v in [0x0001_0000u32, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000] {
            mvhd.extend_from_slice(&u32be(v));
        }
        mvhd.extend_from_slice(&[0; 24]);
        let pistas = u32::from(self.video.is_some())
            + u32::from(self.audio.is_some())
            + u32::from(self.texto.is_some());
        mvhd.extend_from_slice(&u32be(pistas + 1));
        let mut cuerpo = caja_full(b"mvhd", 0, 0, &mvhd);
        let mut id = 1u32;
        if let Some(v) = self.video {
            cuerpo.extend_from_slice(&self.trak_video(id, v, dur_video_ms as u32));
            id += 1;
        }
        if let Some(a) = self.audio {
            cuerpo.extend_from_slice(&self.trak_audio(id, a, dur_audio_ms as u32));
            id += 1;
        }
        if let Some(t) = self.texto {
            cuerpo.extend_from_slice(&self.trak_texto(id, t, dur_texto_ms as u32, dur_texto_ticks));
        }
        caja(b"moov", &cuerpo)
    }

    fn tkhd(&self, id: u32, dur_ms: u32, ancho: u32, alto: u32, volumen: u16) -> Vec<u8> {
        let mut c = Vec::new();
        c.extend_from_slice(&u32be(0));
        c.extend_from_slice(&u32be(0));
        c.extend_from_slice(&u32be(id));
        c.extend_from_slice(&u32be(0));
        c.extend_from_slice(&u32be(dur_ms));
        c.extend_from_slice(&[0; 8]);
        c.extend_from_slice(&u16be(0)); // layer
        c.extend_from_slice(&u16be(0)); // alternate group
        c.extend_from_slice(&u16be(volumen));
        c.extend_from_slice(&u16be(0));
        for v in [0x0001_0000u32, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000] {
            c.extend_from_slice(&u32be(v));
        }
        c.extend_from_slice(&u32be(ancho << 16));
        c.extend_from_slice(&u32be(alto << 16));
        caja_full(b"tkhd", 0, 7, &c) // enabled | in_movie | in_preview
    }

    fn mdhd(&self, timescale: u32, duracion: u64) -> Vec<u8> {
        let mut c = Vec::new();
        c.extend_from_slice(&u32be(0));
        c.extend_from_slice(&u32be(0));
        c.extend_from_slice(&u32be(timescale));
        c.extend_from_slice(&u32be(duracion as u32));
        c.extend_from_slice(&u16be(0x55C4)); // 'und'
        c.extend_from_slice(&u16be(0));
        caja_full(b"mdhd", 0, 0, &c)
    }

    fn hdlr(&self, handler: &[u8; 4], nombre: &[u8]) -> Vec<u8> {
        let mut c = Vec::new();
        c.extend_from_slice(&u32be(0));
        c.extend_from_slice(handler);
        c.extend_from_slice(&[0; 12]);
        c.extend_from_slice(nombre);
        c.push(0);
        caja_full(b"hdlr", 0, 0, &c)
    }

    fn dinf(&self) -> Vec<u8> {
        let url = caja_full(b"url ", 0, 1, &[]);
        let mut dref = Vec::new();
        dref.extend_from_slice(&u32be(1));
        dref.extend_from_slice(&url);
        caja(b"dinf", &caja_full(b"dref", 0, 0, &dref))
    }

    fn stbl(&self, stsd: Vec<u8>, tabla: &TablaMuestras, deltas: &[(u32, u32)]) -> Vec<u8> {
        let mut cuerpo = stsd;
        let mut stts = Vec::new();
        stts.extend_from_slice(&u32be(deltas.len() as u32));
        for (cuenta, delta) in deltas {
            stts.extend_from_slice(&u32be(*cuenta));
            stts.extend_from_slice(&u32be(*delta));
        }
        cuerpo.extend_from_slice(&caja_full(b"stts", 0, 0, &stts));
        let mut stsc = Vec::new();
        stsc.extend_from_slice(&u32be(1));
        stsc.extend_from_slice(&u32be(1)); // primer chunk
        stsc.extend_from_slice(&u32be(1)); // 1 muestra por chunk
        stsc.extend_from_slice(&u32be(1)); // descripción 1
        cuerpo.extend_from_slice(&caja_full(b"stsc", 0, 0, &stsc));
        let mut stsz = Vec::new();
        stsz.extend_from_slice(&u32be(0));
        stsz.extend_from_slice(&u32be(tabla.tamanos.len() as u32));
        for t in &tabla.tamanos {
            stsz.extend_from_slice(&u32be(*t));
        }
        cuerpo.extend_from_slice(&caja_full(b"stsz", 0, 0, &stsz));
        if tabla.offsets.iter().all(|o| *o <= u64::from(u32::MAX)) {
            let mut stco = Vec::new();
            stco.extend_from_slice(&u32be(tabla.offsets.len() as u32));
            for o in &tabla.offsets {
                stco.extend_from_slice(&u32be(*o as u32));
            }
            cuerpo.extend_from_slice(&caja_full(b"stco", 0, 0, &stco));
        } else {
            let mut co64 = Vec::new();
            co64.extend_from_slice(&u32be(tabla.offsets.len() as u32));
            for o in &tabla.offsets {
                co64.extend_from_slice(&o.to_be_bytes());
            }
            cuerpo.extend_from_slice(&caja_full(b"co64", 0, 0, &co64));
        }
        caja(b"stbl", &cuerpo)
    }

    fn trak_video(&self, id: u32, v: InfoVideoMp4, dur_ms: u32) -> Vec<u8> {
        // VisualSampleEntry `raw ` RGB24 + colr nclc BT.709/GBR.
        let mut entrada = Vec::new();
        entrada.extend_from_slice(&[0; 6]);
        entrada.extend_from_slice(&u16be(1)); // data reference
        entrada.extend_from_slice(&u16be(0)); // version
        entrada.extend_from_slice(&u16be(0)); // revision
        entrada.extend_from_slice(&u32be(0)); // vendor
        entrada.extend_from_slice(&u32be(0)); // temporal quality
        entrada.extend_from_slice(&u32be(0)); // spatial quality
        entrada.extend_from_slice(&u16be(v.ancho as u16));
        entrada.extend_from_slice(&u16be(v.alto as u16));
        entrada.extend_from_slice(&u32be(0x0048_0000)); // 72 dpi
        entrada.extend_from_slice(&u32be(0x0048_0000));
        entrada.extend_from_slice(&u32be(0));
        entrada.extend_from_slice(&u16be(1)); // frame count
        entrada.extend_from_slice(&[0; 32]); // compressor name
        entrada.extend_from_slice(&u16be(24)); // depth RGB24
        entrada.extend_from_slice(&u16be(0xFFFF)); // pre_defined -1
        let mut colr = Vec::new();
        colr.extend_from_slice(b"nclc");
        colr.extend_from_slice(&u16be(1)); // primaries BT.709
        colr.extend_from_slice(&u16be(1)); // transfer BT.709
        colr.extend_from_slice(&u16be(0)); // matrix GBR (RGB)
        entrada.extend_from_slice(&caja(b"colr", &colr));
        let mut stsd_cuerpo = Vec::new();
        stsd_cuerpo.extend_from_slice(&u32be(1));
        stsd_cuerpo.extend_from_slice(&caja(b"raw ", &entrada));
        let stsd = caja_full(b"stsd", 0, 0, &stsd_cuerpo);
        let deltas = [(self.cuadros() as u32, v.fps_den)];
        let vmhd = caja_full(b"vmhd", 0, 1, &[0; 8]);
        let mut minf = vmhd;
        minf.extend_from_slice(&self.dinf());
        minf.extend_from_slice(&self.stbl(stsd, &self.tabla_video, &deltas));
        let mut mdia = self.mdhd(v.fps_num, self.cuadros() * u64::from(v.fps_den));
        mdia.extend_from_slice(&self.hdlr(b"vide", b"VideoHandler"));
        mdia.extend_from_slice(&caja(b"minf", &minf));
        let mut trak = self.tkhd(id, dur_ms, v.ancho, v.alto, 0);
        trak.extend_from_slice(&caja(b"mdia", &mdia));
        caja(b"trak", &trak)
    }

    fn trak_audio(&self, id: u32, a: InfoAudioMp4, dur_ms: u32) -> Vec<u8> {
        // AudioSampleEntry `sowt` PCM16 little-endian.
        let mut entrada = Vec::new();
        entrada.extend_from_slice(&[0; 6]);
        entrada.extend_from_slice(&u16be(1));
        entrada.extend_from_slice(&[0; 8]);
        entrada.extend_from_slice(&u16be(a.canales));
        entrada.extend_from_slice(&u16be(16));
        entrada.extend_from_slice(&u16be(0));
        entrada.extend_from_slice(&u16be(0));
        entrada.extend_from_slice(&u32be(a.sample_rate << 16));
        if a.canales == 6 {
            // `chan` QuickTime: layout por bitmap L|R|C|LFE|Ls|Rs
            // (orden WAVE 5.1 del PCM entrelazado), sin descripciones.
            let mut chan = Vec::new();
            chan.extend_from_slice(&u32be(0)); // version/flags
            chan.extend_from_slice(&u32be(0)); // tag: manda el bitmap
            chan.extend_from_slice(&u32be(1 | 2 | 4 | 8 | 16 | 32));
            chan.extend_from_slice(&u32be(0)); // descripciones
            entrada.extend_from_slice(&caja(b"chan", &chan));
        }
        let mut stsd_cuerpo = Vec::new();
        stsd_cuerpo.extend_from_slice(&u32be(1));
        stsd_cuerpo.extend_from_slice(&caja(b"sowt", &entrada));
        let stsd = caja_full(b"stsd", 0, 0, &stsd_cuerpo);
        // Deltas: chunks completos de 1024 + resto si lo hay.
        let completos = (self.muestras_audio / CHUNK_AUDIO as u64) as u32;
        let resto = (self.muestras_audio % CHUNK_AUDIO as u64) as u32;
        let mut deltas = Vec::new();
        if completos > 0 {
            deltas.push((completos, CHUNK_AUDIO as u32));
        }
        if resto > 0 {
            deltas.push((1, resto));
        }
        let smhd = caja_full(b"smhd", 0, 0, &[0; 4]);
        let mut minf = smhd;
        minf.extend_from_slice(&self.dinf());
        minf.extend_from_slice(&self.stbl(stsd, &self.tabla_audio, &deltas));
        let mut mdia = self.mdhd(a.sample_rate, self.muestras_audio);
        mdia.extend_from_slice(&self.hdlr(b"soun", b"SoundHandler"));
        mdia.extend_from_slice(&caja(b"minf", &minf));
        let mut trak = self.tkhd(id, dur_ms, 0, 0, 0x0100);
        trak.extend_from_slice(&caja(b"mdia", &mdia));
        caja(b"trak", &trak)
    }

    fn trak_texto(&self, id: u32, t: InfoTextoMp4, dur_ms: u32, dur_ticks: u64) -> Vec<u8> {
        // TextSampleEntry `tx3g` (ISO 14496-17): caja a cuadro
        // completo, centrado horizontal y pegado abajo, fondo
        // transparente, texto blanco, fuente por defecto en
        // `ftab`. Tamaño de fuente determinista según el alto.
        let mut entrada = Vec::new();
        entrada.extend_from_slice(&[0; 6]);
        entrada.extend_from_slice(&u16be(1)); // data reference
        entrada.extend_from_slice(&u32be(0)); // displayFlags
        entrada.push(1); // horizontalJustification: centro
        entrada.push(0xFF); // verticalJustification: -1, abajo
        entrada.extend_from_slice(&[0, 0, 0, 0]); // backgroundColorRGBA transparente
        // defaultTextBox: top, left, bottom, right (i16).
        entrada.extend_from_slice(&u16be(0));
        entrada.extend_from_slice(&u16be(0));
        entrada.extend_from_slice(&u16be(t.alto as u16));
        entrada.extend_from_slice(&u16be(t.ancho as u16));
        entrada.extend_from_slice(&u16be(1)); // fontID
        entrada.push(0); // fontFace: normal
        entrada.push((t.alto / 20).clamp(12, 72) as u8); // fontSize
        entrada.extend_from_slice(&[255, 255, 255, 255]); // textColorRGBA blanco
        let mut ftab = Vec::new();
        ftab.extend_from_slice(&u16be(1)); // una fuente
        ftab.extend_from_slice(&u16be(1)); // fontID
        ftab.push(4);
        ftab.extend_from_slice(b"Sans");
        entrada.extend_from_slice(&caja(b"ftab", &ftab));
        let mut stsd_cuerpo = Vec::new();
        stsd_cuerpo.extend_from_slice(&u32be(1));
        stsd_cuerpo.extend_from_slice(&caja(b"tx3g", &entrada));
        let stsd = caja_full(b"stsd", 0, 0, &stsd_cuerpo);
        // stts con run-length sobre los deltas reales (cues y huecos).
        let mut deltas: Vec<(u32, u32)> = Vec::new();
        for delta in &self.deltas_texto {
            match deltas.last_mut() {
                Some((cuenta, d)) if *d == *delta => *cuenta += 1,
                _ => deltas.push((1, *delta)),
            }
        }
        let nmhd = caja_full(b"nmhd", 0, 0, &[]);
        let mut minf = nmhd;
        minf.extend_from_slice(&self.dinf());
        minf.extend_from_slice(&self.stbl(stsd, &self.tabla_texto, &deltas));
        let mut mdia = self.mdhd(t.timescale, dur_ticks);
        mdia.extend_from_slice(&self.hdlr(b"text", b"TextHandler"));
        mdia.extend_from_slice(&caja(b"minf", &minf));
        let mut trak = self.tkhd(id, dur_ms, t.ancho, t.alto, 0);
        trak.extend_from_slice(&caja(b"mdia", &mdia));
        caja(b"trak", &trak)
    }
}

// ---------------------------------------------------------------- MP4 parser QC

/// Cue de subtítulos releído de una pista `tx3g`: tiempos en
/// ticks del timescale de la pista y texto tal cual viajó en la
/// muestra (líneas unidas con `\n`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CueLeidoMp4 {
    pub inicio: u64,
    pub fin: u64,
    pub texto: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PistaMp4 {
    pub handler: String,
    pub codec: String,
    pub timescale: u32,
    /// Duración exacta en unidades de timescale (mdhd).
    pub duracion: u64,
    pub muestras: u64,
    pub bytes_muestras: u64,
    pub ancho: u32,
    pub alto: u32,
    pub canales: u16,
    pub sample_rate: u32,
    /// Cues no vacíos si la pista es `tx3g`; vacío en el resto.
    pub cues_texto: Vec<CueLeidoMp4>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InformeMp4 {
    pub marca_mayor: String,
    pub pistas: Vec<PistaMp4>,
    pub bytes: u64,
}

struct CajaLeida<'a> {
    tipo: [u8; 4],
    cuerpo: &'a [u8],
}

fn cajas(datos: &[u8]) -> Result<Vec<CajaLeida<'_>>> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos + 8 <= datos.len() {
        let size32 = u32::from_be_bytes(datos[pos..pos + 4].try_into().unwrap());
        let tipo: [u8; 4] = datos[pos + 4..pos + 8].try_into().unwrap();
        let (size, cabecera) = match size32 {
            1 => {
                if pos + 16 > datos.len() {
                    return Err("abstención de motor: caja MP4 truncada (largesize)".into());
                }
                (
                    u64::from_be_bytes(datos[pos + 8..pos + 16].try_into().unwrap()) as usize,
                    16,
                )
            }
            0 => (datos.len() - pos, 8),
            n => (n as usize, 8),
        };
        if size < cabecera || pos + size > datos.len() {
            return Err(format!(
                "abstención de motor: caja MP4 {} de {size} bytes fuera del archivo",
                String::from_utf8_lossy(&tipo)
            )
            .into());
        }
        out.push(CajaLeida {
            tipo,
            cuerpo: &datos[pos + cabecera..pos + size],
        });
        pos += size;
    }
    if pos != datos.len() {
        return Err("abstención de motor: bytes sueltos entre cajas MP4".into());
    }
    Ok(out)
}

fn buscar<'a>(lista: &[CajaLeida<'a>], tipo: &[u8; 4]) -> Option<&'a [u8]> {
    lista.iter().find(|c| &c.tipo == tipo).map(|c| c.cuerpo)
}

fn be32(d: &[u8], pos: usize) -> Result<u32> {
    d.get(pos..pos + 4)
        .map(|b| u32::from_be_bytes(b.try_into().unwrap()))
        .ok_or_else(|| "abstención de motor: campo MP4 truncado".into())
}
fn be16(d: &[u8], pos: usize) -> Result<u16> {
    d.get(pos..pos + 2)
        .map(|b| u16::from_be_bytes(b.try_into().unwrap()))
        .ok_or_else(|| "abstención de motor: campo MP4 truncado".into())
}

/// Reparsea un MP4 producido por el muxer propio (o compatible):
/// marcas, pistas con códec/timescale/duración exacta y tablas de
/// muestras validadas contra el tamaño del archivo (offsets +
/// tamaños dentro del archivo, stts suma la duración mdhd).
pub fn parsear_mp4(path: &Path) -> Result<InformeMp4> {
    let mut datos = Vec::new();
    File::open(path)?.read_to_end(&mut datos)?;
    parsear_mp4_bytes(&datos)
}

pub fn parsear_mp4_bytes(datos: &[u8]) -> Result<InformeMp4> {
    let raiz = cajas(datos)?;
    let ftyp = buscar(&raiz, b"ftyp").ok_or("abstención de motor: MP4 sin ftyp")?;
    if ftyp.len() < 8 {
        return Err("abstención de motor: ftyp MP4 truncado".into());
    }
    let marca_mayor = String::from_utf8_lossy(&ftyp[0..4]).into_owned();
    let moov = buscar(&raiz, b"moov").ok_or("abstención de motor: MP4 sin moov")?;
    if buscar(&raiz, b"mdat").is_none() {
        return Err("abstención de motor: MP4 sin mdat".into());
    }
    let mut pistas = Vec::new();
    for trak in cajas(moov)?.iter().filter(|c| &c.tipo == b"trak") {
        let mdia = buscar(&cajas(trak.cuerpo)?, b"mdia")
            .ok_or("abstención de motor: trak sin mdia")?
            .to_vec();
        let mdia_cajas = cajas(&mdia)?;
        let mdhd = buscar(&mdia_cajas, b"mdhd").ok_or("abstención de motor: sin mdhd")?;
        // version/flags(4) + creation(4) + modification(4)
        let timescale = be32(mdhd, 12)?;
        let duracion = u64::from(be32(mdhd, 16)?);
        let hdlr = buscar(&mdia_cajas, b"hdlr").ok_or("abstención de motor: sin hdlr")?;
        let handler = String::from_utf8_lossy(
            hdlr.get(8..12)
                .ok_or("abstención de motor: hdlr truncado")?,
        )
        .into_owned();
        let minf = buscar(&mdia_cajas, b"minf")
            .ok_or("abstención de motor: sin minf")?
            .to_vec();
        let stbl = buscar(&cajas(&minf)?, b"stbl")
            .ok_or("abstención de motor: sin stbl")?
            .to_vec();
        let stbl_cajas = cajas(&stbl)?;
        let stsd = buscar(&stbl_cajas, b"stsd").ok_or("abstención de motor: sin stsd")?;
        if be32(stsd, 4)? != 1 {
            return Err("abstención de motor: stsd con ≠1 entradas".into());
        }
        let entradas = cajas(&stsd[8..])?;
        let entrada = entradas.first().ok_or("abstención de motor: stsd vacío")?;
        let codec = String::from_utf8_lossy(&entrada.tipo).into_owned();
        let (mut ancho, mut alto, mut canales, mut sample_rate) = (0, 0, 0, 0);
        if handler == "vide" {
            ancho = u32::from(be16(entrada.cuerpo, 24)?);
            alto = u32::from(be16(entrada.cuerpo, 26)?);
        } else if handler == "soun" {
            canales = be16(entrada.cuerpo, 16)?;
            sample_rate = be32(entrada.cuerpo, 24)? >> 16;
        }
        // stts suma la duración; stsz/stco dentro del archivo.
        let stts = buscar(&stbl_cajas, b"stts").ok_or("abstención de motor: sin stts")?;
        let mut suma_stts = 0u64;
        let mut muestras_stts = 0u64;
        let mut duraciones: Vec<u64> = Vec::new();
        for i in 0..be32(stts, 4)? as usize {
            let cuenta = u64::from(be32(stts, 8 + i * 8)?);
            let delta = u64::from(be32(stts, 12 + i * 8)?);
            muestras_stts += cuenta;
            suma_stts += cuenta * delta;
            if codec == "tx3g" {
                duraciones.extend(std::iter::repeat_n(delta, cuenta as usize));
            }
        }
        if suma_stts != duracion {
            return Err(format!(
                "abstención de motor: stts suma {suma_stts} ≠ duración mdhd {duracion} en pista {handler}"
            )
            .into());
        }
        let stsz = buscar(&stbl_cajas, b"stsz").ok_or("abstención de motor: sin stsz")?;
        let tamano_fijo = be32(stsz, 4)?;
        let cuenta = be32(stsz, 8)? as usize;
        let tamanos: Vec<u64> = if tamano_fijo != 0 {
            vec![u64::from(tamano_fijo); cuenta]
        } else {
            (0..cuenta)
                .map(|i| be32(stsz, 12 + i * 4).map(u64::from))
                .collect::<Result<Vec<_>>>()?
        };
        if tamanos.len() as u64 != muestras_stts {
            return Err("abstención de motor: stsz y stts no casan en nº de muestras".into());
        }
        let offsets: Vec<u64> = if let Some(stco) = buscar(&stbl_cajas, b"stco") {
            (0..be32(stco, 4)? as usize)
                .map(|i| be32(stco, 8 + i * 4).map(u64::from))
                .collect::<Result<Vec<_>>>()?
        } else if let Some(co64) = buscar(&stbl_cajas, b"co64") {
            (0..be32(co64, 4)? as usize)
                .map(|i| {
                    co64.get(8 + i * 8..16 + i * 8)
                        .map(|b| u64::from_be_bytes(b.try_into().unwrap()))
                        .ok_or_else(|| "abstención de motor: co64 truncado".into())
                })
                .collect::<Result<Vec<_>>>()?
        } else {
            return Err("abstención de motor: sin stco/co64".into());
        };
        // Offsets por muestra vía stsc (muestras por chunk): el
        // mux propio escribe 1/chunk y el de distribución agrupa;
        // ambos se leen exactos, sin asumir el perfil.
        let stsc = buscar(&stbl_cajas, b"stsc").ok_or("abstención de motor: sin stsc")?;
        let mut entradas_stsc: Vec<(u32, u32)> = Vec::new();
        for i in 0..be32(stsc, 4)? as usize {
            entradas_stsc.push((be32(stsc, 8 + i * 12)?, be32(stsc, 12 + i * 12)?));
        }
        let mut offsets_muestra: Vec<u64> = Vec::with_capacity(tamanos.len());
        let mut muestra = 0usize;
        for (chunk, &offset_chunk) in offsets.iter().enumerate() {
            let por_chunk = entradas_stsc
                .iter()
                .rev()
                .find(|(desde, _)| *desde <= chunk as u32 + 1)
                .map(|(_, n)| *n as usize)
                .ok_or("abstención de motor: stsc sin entrada para un chunk")?;
            let mut cursor = offset_chunk;
            for _ in 0..por_chunk {
                let Some(&tamano) = tamanos.get(muestra) else {
                    return Err(
                        "abstención de motor: stsc declara más muestras que stsz".into()
                    );
                };
                offsets_muestra.push(cursor);
                cursor += tamano;
                muestra += 1;
            }
        }
        if muestra != tamanos.len() {
            return Err(format!(
                "abstención de motor: stsc cubre {muestra} muestras ≠ {} de stsz",
                tamanos.len()
            )
            .into());
        }
        let offsets = offsets_muestra;
        let mut bytes_muestras = 0u64;
        for (offset, tamano) in offsets.iter().zip(&tamanos) {
            if offset + tamano > datos.len() as u64 {
                return Err("abstención de motor: muestra MP4 fuera del archivo".into());
            }
            bytes_muestras += tamano;
        }
        // Pista tx3g: releer cada muestra (longitud u16 + UTF-8;
        // modificadores de estilo tras el texto se toleran y no
        // se fingen leídos) y reconstruir los cues con su tiempo
        // exacto desde stts. Muestra corrupta = abstención.
        let mut cues_texto = Vec::new();
        if codec == "tx3g" {
            let mut cursor = 0u64;
            for ((offset, tamano), delta) in offsets.iter().zip(&tamanos).zip(&duraciones) {
                let muestra = &datos[*offset as usize..(*offset + *tamano) as usize];
                if muestra.len() < 2 {
                    return Err("abstención de motor: muestra tx3g sin prefijo de longitud".into());
                }
                let len = usize::from(u16::from_be_bytes([muestra[0], muestra[1]]));
                if 2 + len > muestra.len() {
                    return Err(format!(
                        "abstención de motor: muestra tx3g declara {len} bytes de texto en {} de muestra",
                        muestra.len()
                    )
                    .into());
                }
                if len > 0 {
                    let texto = std::str::from_utf8(&muestra[2..2 + len])
                        .map_err(|_| "abstención de motor: texto tx3g no es UTF-8")?
                        .to_string();
                    cues_texto.push(CueLeidoMp4 {
                        inicio: cursor,
                        fin: cursor + delta,
                        texto,
                    });
                }
                cursor += delta;
            }
        }
        pistas.push(PistaMp4 {
            handler,
            codec,
            timescale,
            duracion,
            muestras: tamanos.len() as u64,
            bytes_muestras,
            ancho,
            alto,
            canales,
            sample_rate,
            cues_texto,
        });
    }
    if pistas.is_empty() {
        return Err("abstención de motor: MP4 sin pistas".into());
    }
    Ok(InformeMp4 {
        marca_mayor,
        pistas,
        bytes: datos.len() as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb_gradiente(w: usize, h: usize) -> Vec<u8> {
        (0..w * h * 3)
            .map(|i| ((i * 37 + 11) % 256) as u8)
            .collect()
    }

    #[test]
    fn png_ida_y_vuelta_exacta_y_crc_protege() {
        // 200×120: crudo > 65 535 bytes, varios bloques stored.
        let rgb = rgb_gradiente(200, 120);
        let mut png = Vec::new();
        escribir_png(&mut png, &rgb, 200, 120).unwrap();
        let (w, h, leido) = leer_png(&png).unwrap();
        assert_eq!((w, h), (200, 120));
        assert_eq!(leido, rgb, "píxeles exactos");
        let mut corrupto = png.clone();
        let n = corrupto.len();
        corrupto[n - 20] ^= 0xFF;
        assert!(leer_png(&corrupto).is_err(), "CRC/adler detecta corrupción");
        assert!(escribir_png(&mut Vec::new(), &rgb, 201, 120).is_err());
        assert!(leer_png(b"no png").is_err());
    }

    #[test]
    fn yuv_a_rgb_contra_referencia() {
        // Negro limitado Y=16 croma neutro → RGB 0; blanco 235 → 255.
        let mut f = vec![16u8; 4 * 2 * 3 / 2];
        f[8..].fill(128);
        assert!(yuv420_a_rgb(&f, 4, 2).unwrap().iter().all(|&v| v == 0));
        f[..8].fill(235);
        assert!(yuv420_a_rgb(&f, 4, 2).unwrap().iter().all(|&v| v == 255));
        assert!(yuv420_a_rgb(&f, 3, 2).is_err());
    }

    #[test]
    fn mp4_mux_y_reparseo_exactos() {
        let dir = std::env::temp_dir().join(format!("edit-mp4-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("master.mp4");
        let _ = std::fs::remove_file(&path);
        let mut mux = MuxerMp4::crear(
            &path,
            Some(InfoVideoMp4 {
                ancho: 64,
                alto: 36,
                fps_num: 30000,
                fps_den: 1001,
            }),
            Some(InfoAudioMp4 {
                canales: 2,
                sample_rate: 48_000,
            }),
        )
        .unwrap();
        for i in 0..90u8 {
            let rgb = vec![i; 64 * 36 * 3];
            mux.escribir_cuadro_rgb(&rgb).unwrap();
        }
        // 144 001 muestras: chunks de 1024 + resto de 705.
        let pcm: Vec<i16> = (0..144_001 * 2)
            .map(|i| (i % 20_000) as i16 - 10_000)
            .collect();
        mux.escribir_audio(&pcm).unwrap();
        let (cuadros, muestras) = mux.finalizar().unwrap();
        assert_eq!((cuadros, muestras), (90, 144_001));
        let informe = parsear_mp4(&path).unwrap();
        println!("{informe:?}");
        assert_eq!(informe.marca_mayor, "isom");
        let (v, a) = (&informe.pistas[0], &informe.pistas[1]);
        assert_eq!((v.handler.as_str(), v.codec.as_str()), ("vide", "raw "));
        assert_eq!(
            (v.timescale, v.duracion, v.muestras),
            (30000, 90 * 1001, 90)
        );
        assert_eq!((v.ancho, v.alto), (64, 36));
        assert_eq!(v.bytes_muestras, 90 * 64 * 36 * 3);
        assert_eq!((a.handler.as_str(), a.codec.as_str()), ("soun", "sowt"));
        assert_eq!((a.timescale, a.duracion), (48_000, 144_001));
        assert_eq!((a.canales, a.sample_rate), (2, 48_000));
        assert_eq!(a.bytes_muestras, 144_001 * 4);
        // Abstenciones sin crear archivo nuevo.
        assert!(MuxerMp4::crear(&dir.join("x.mp4"), None, None).is_err());
        assert!(!dir.join("x.mp4").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mp4_tx3g_huecos_y_relectura_cue_a_cue() {
        let dir = std::env::temp_dir().join(format!("edit-tx3g-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("con-subtitulos.mp4");
        let _ = std::fs::remove_file(&path);
        let mut mux = MuxerMp4::crear_con_texto(
            &path,
            Some(InfoVideoMp4 {
                ancho: 64,
                alto: 36,
                fps_num: 30,
                fps_den: 1,
            }),
            Some(InfoAudioMp4 {
                canales: 1,
                sample_rate: 48_000,
            }),
            Some(InfoTextoMp4 {
                ancho: 64,
                alto: 36,
                timescale: 48_000,
            }),
        )
        .unwrap();
        for i in 0..60u8 {
            mux.escribir_cuadro_rgb(&vec![i; 64 * 36 * 3]).unwrap();
        }
        mux.escribir_audio(&vec![0i16; 96_000]).unwrap();
        // Hueco inicial, cue multilínea con UTF-8, hueco, cue que
        // cierra justo en la duración total (96 000 muestras).
        let cues = vec![
            CueTextoMp4 {
                inicio: 12_000,
                fin: 48_000,
                lineas: vec!["Hola ñandú".into(), "segunda línea".into()],
            },
            CueTextoMp4 {
                inicio: 72_000,
                fin: 96_000,
                lineas: vec!["¡sí!".into()],
            },
        ];
        mux.escribir_cues_texto(&cues, 96_000).unwrap();
        assert_eq!(mux.cues_texto(), 2);
        // Segunda pasada: abstención, no se duplica la pista.
        assert!(mux.escribir_cues_texto(&cues, 96_000).is_err());
        let (cuadros, muestras) = mux.finalizar().unwrap();
        assert_eq!((cuadros, muestras), (60, 96_000));
        let informe = parsear_mp4(&path).unwrap();
        println!("{informe:?}");
        assert_eq!(informe.pistas.len(), 3);
        let t = &informe.pistas[2];
        assert_eq!((t.handler.as_str(), t.codec.as_str()), ("text", "tx3g"));
        assert_eq!((t.timescale, t.duracion), (48_000, 96_000));
        // 2 cues + hueco inicial + hueco medio = 4 muestras; el
        // parser ya exigió stts suma == mdhd y stsz/stco dentro
        // del archivo.
        assert_eq!(t.muestras, 4);
        assert_eq!(
            t.cues_texto,
            vec![
                CueLeidoMp4 {
                    inicio: 12_000,
                    fin: 48_000,
                    texto: "Hola ñandú\nsegunda línea".into(),
                },
                CueLeidoMp4 {
                    inicio: 72_000,
                    fin: 96_000,
                    texto: "¡sí!".into(),
                },
            ]
        );
        // Las otras pistas no inventan cues.
        assert!(informe.pistas[0].cues_texto.is_empty());
        assert!(informe.pistas[1].cues_texto.is_empty());
        // Muestra tx3g corrupta (longitud que desborda): el QC se
        // abstiene nombrándola, no devuelve cues a medias.
        let mut datos = std::fs::read(&path).unwrap();
        let pos = datos
            .windows(4)
            .position(|w| w == "Hola".as_bytes())
            .unwrap();
        datos[pos - 2] = 0xFF;
        datos[pos - 1] = 0xFF;
        let err = parsear_mp4_bytes(&datos).unwrap_err();
        assert!(err.to_string().contains("tx3g"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mp4_tx3g_abstenciones_sin_escribir() {
        let dir = std::env::temp_dir().join(format!("edit-tx3g-abst-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cue = |inicio: u64, fin: u64, texto: &str| CueTextoMp4 {
            inicio,
            fin,
            lineas: vec![texto.into()],
        };
        let mut mux = MuxerMp4::crear_con_texto(
            &dir.join("a.mp4"),
            None,
            None,
            Some(InfoTextoMp4 {
                ancho: 64,
                alto: 36,
                timescale: 1000,
            }),
        )
        .unwrap();
        for (cues, total, motivo) in [
            (vec![], 2000, "sin cues"),
            (vec![cue(500, 500, "x")], 2000, "fin"),
            (vec![cue(0, 3000, "x")], 2000, "fuera de la duración"),
            (vec![cue(0, 1000, "x"), cue(500, 1500, "y")], 2000, "solapa"),
            (vec![cue(0, 1000, "  ")], 2000, "sin texto"),
            (vec![cue(0, 1000, "a\tb")], 2000, "control"),
        ] {
            let err = mux.escribir_cues_texto(&cues, total).unwrap_err();
            assert!(err.to_string().contains(motivo), "{motivo}: {err}");
            assert_eq!(mux.cues_texto(), 0, "nada escrito tras abstención");
        }
        // Sin cues escritos, finalizar también se abstiene.
        assert!(mux.finalizar().is_err());
        // Cues sin pista declarada: abstención.
        let mut sin_pista = MuxerMp4::crear(
            &dir.join("b.mp4"),
            None,
            Some(InfoAudioMp4 {
                canales: 1,
                sample_rate: 48_000,
            }),
        )
        .unwrap();
        assert!(
            sin_pista
                .escribir_cues_texto(&[cue(0, 1000, "x")], 1000)
                .is_err()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// ---------------------------------------------------------------- GIF
// GIF89a propio: paleta uniforme 3-3-2 declarada (256 colores,
// cuantización determinista sin dither), LZW propio, retardo por
// cuadro en centésimas y bucle infinito. Es distribución ligera,
// no máster: la cuantización se declara y el QC relee con el
// decoder propio comprobando cuadros, geometría, retardo y los
// píxeles cuantizados exactos.

pub struct GifLeido {
    pub ancho: u32,
    pub alto: u32,
    pub retardos_cs: Vec<u16>,
    /// Índices de paleta por cuadro.
    pub cuadros: Vec<Vec<u8>>,
}

fn indice_gif(rgb: [u8; 3]) -> u8 {
    ((rgb[0] >> 5) << 5) | ((rgb[1] >> 5) << 2) | (rgb[2] >> 6)
}
fn paleta_gif() -> Vec<u8> {
    let mut p = Vec::with_capacity(768);
    for i in 0..256u16 {
        let r = ((i >> 5) & 7) as u8;
        let g = ((i >> 2) & 7) as u8;
        let b = (i & 3) as u8;
        p.extend_from_slice(&[(u16::from(r) * 255 / 7) as u8, (u16::from(g) * 255 / 7) as u8, (u16::from(b) * 255 / 3) as u8]);
    }
    p
}

fn lzw_gif(indices: &[u8]) -> Vec<u8> {
    // Código mínimo 8: clear=256, fin=257, diccionario desde 258.
    let mut out: Vec<u8> = Vec::new();
    let (mut acumulador, mut bits) = (0u32, 0u32);
    let mut emitir = |out: &mut Vec<u8>, codigo: u32, ancho: u32, acumulador: &mut u32, bits: &mut u32| {
        *acumulador |= codigo << *bits;
        *bits += ancho;
        while *bits >= 8 {
            out.push((*acumulador & 0xFF) as u8);
            *acumulador >>= 8;
            *bits -= 8;
        }
    };
    let mut diccionario: std::collections::HashMap<Vec<u8>, u32> = std::collections::HashMap::new();
    let mut siguiente = 258u32;
    let mut ancho = 9u32;
    emitir(&mut out, 256, ancho, &mut acumulador, &mut bits);
    let mut actual: Vec<u8> = Vec::new();
    for &px in indices {
        let mut candidato = actual.clone();
        candidato.push(px);
        if candidato.len() == 1 || diccionario.contains_key(&candidato) {
            actual = candidato;
            continue;
        }
        let codigo = if actual.len() == 1 {
            u32::from(actual[0])
        } else {
            diccionario[&actual]
        };
        emitir(&mut out, codigo, ancho, &mut acumulador, &mut bits);
        if siguiente < 4096 {
            diccionario.insert(candidato, siguiente);
            siguiente += 1;
            if siguiente > (1 << ancho) && ancho < 12 {
                ancho += 1;
            }
        } else {
            emitir(&mut out, 256, ancho, &mut acumulador, &mut bits);
            diccionario.clear();
            siguiente = 258;
            ancho = 9;
        }
        actual = vec![px];
    }
    if !actual.is_empty() {
        let codigo = if actual.len() == 1 {
            u32::from(actual[0])
        } else {
            diccionario[&actual]
        };
        emitir(&mut out, codigo, ancho, &mut acumulador, &mut bits);
    }
    emitir(&mut out, 257, ancho, &mut acumulador, &mut bits);
    if bits > 0 {
        out.push((acumulador & 0xFF) as u8);
    }
    out
}

/// Escribe GIF89a animado desde cuadros RGB24. Retardo en
/// centésimas (2..=65535); geometría 1..=65535 por lado.
pub fn escribir_gif(
    w: &mut impl Write,
    cuadros_rgb: &[Vec<u8>],
    ancho: u32,
    alto: u32,
    retardo_cs: u16,
) -> Result<()> {
    if ancho == 0 || alto == 0 || ancho > 65_535 || alto > 65_535 || cuadros_rgb.is_empty() {
        return Err(format!(
            "abstención de motor: GIF {ancho}×{alto} con {} cuadros fuera de perfil",
            cuadros_rgb.len()
        )
        .into());
    }
    if retardo_cs < 2 {
        return Err("abstención de motor: retardo GIF menor de 2 centésimas no se honra en reproductores; se declara".into());
    }
    let esperado = ancho as usize * alto as usize * 3;
    if cuadros_rgb.iter().any(|c| c.len() != esperado) {
        return Err("abstención de motor: cuadro GIF que no casa con la geometría".into());
    }
    w.write_all(b"GIF89a")?;
    w.write_all(&(ancho as u16).to_le_bytes())?;
    w.write_all(&(alto as u16).to_le_bytes())?;
    w.write_all(&[0xF7, 0, 0])?; // paleta global 256, fondo 0
    w.write_all(&paleta_gif())?;
    // Bucle infinito NETSCAPE2.0.
    w.write_all(&[0x21, 0xFF, 11])?;
    w.write_all(b"NETSCAPE2.0")?;
    w.write_all(&[3, 1, 0, 0, 0])?;
    for cuadro in cuadros_rgb {
        // Graphic Control Extension: retardo, sin transparencia.
        w.write_all(&[0x21, 0xF9, 4, 0])?;
        w.write_all(&retardo_cs.to_le_bytes())?;
        w.write_all(&[0, 0])?;
        // Image Descriptor sin paleta local.
        w.write_all(&[0x2C, 0, 0, 0, 0])?;
        w.write_all(&(ancho as u16).to_le_bytes())?;
        w.write_all(&(alto as u16).to_le_bytes())?;
        w.write_all(&[0])?;
        let indices: Vec<u8> = cuadro
            .chunks_exact(3)
            .map(|c| indice_gif([c[0], c[1], c[2]]))
            .collect();
        w.write_all(&[8])?; // código LZW mínimo
        for bloque in lzw_gif(&indices).chunks(255) {
            w.write_all(&[bloque.len() as u8])?;
            w.write_all(bloque)?;
        }
        w.write_all(&[0])?;
    }
    w.write_all(&[0x3B])?;
    Ok(())
}

fn deshacer_lzw_gif(datos: &[u8], minimo: u8, esperado: usize) -> Result<Vec<u8>> {
    if minimo != 8 {
        return Err(format!(
            "abstención de motor: GIF con código LZW mínimo {minimo} fuera de perfil (8)"
        )
        .into());
    }
    let (mut pos, mut bit) = (0usize, 0u32);
    let mut leer = |ancho: u32, pos: &mut usize, bit: &mut u32| -> Option<u32> {
        let mut v = 0u32;
        for i in 0..ancho {
            if *pos >= datos.len() {
                return None;
            }
            v |= u32::from((datos[*pos] >> *bit) & 1) << i;
            *bit += 1;
            if *bit == 8 {
                *bit = 0;
                *pos += 1;
            }
        }
        Some(v)
    };
    let mut salida: Vec<u8> = Vec::with_capacity(esperado);
    let mut diccionario: Vec<Vec<u8>> = (0..256).map(|i| vec![i as u8]).collect();
    diccionario.push(Vec::new()); // 256 clear
    diccionario.push(Vec::new()); // 257 fin
    let mut ancho = 9u32;
    let mut anterior: Option<Vec<u8>> = None;
    loop {
        let Some(codigo) = leer(ancho, &mut pos, &mut bit) else {
            return Err("abstención de motor: GIF LZW truncado".into());
        };
        match codigo {
            256 => {
                diccionario.truncate(258);
                ancho = 9;
                anterior = None;
            }
            257 => break,
            _ => {
                let entrada = if (codigo as usize) < diccionario.len()
                    && !diccionario[codigo as usize].is_empty()
                {
                    diccionario[codigo as usize].clone()
                } else if codigo as usize == diccionario.len() {
                    let prev = anterior
                        .as_ref()
                        .ok_or("abstención de motor: GIF LZW sin anterior")?;
                    let mut e = prev.clone();
                    e.push(prev[0]);
                    e
                } else {
                    return Err("abstención de motor: GIF LZW código fuera de diccionario".into());
                };
                salida.extend_from_slice(&entrada);
                if salida.len() > esperado {
                    return Err("abstención de motor: GIF con más píxeles que su geometría".into());
                }
                if let Some(prev) = &anterior
                    && diccionario.len() < 4096
                {
                    let mut nueva = prev.clone();
                    nueva.push(entrada[0]);
                    diccionario.push(nueva);
                    if diccionario.len() >= (1usize << ancho) && ancho < 12 {
                        ancho += 1;
                    }
                }
                anterior = Some(entrada);
            }
        }
    }
    if salida.len() != esperado {
        return Err(format!(
            "abstención de motor: GIF con {} píxeles ≠ {esperado} de su geometría",
            salida.len()
        )
        .into());
    }
    Ok(salida)
}

/// Relee un GIF producido (o compatible en perfil): geometría,
/// retardos y píxeles índice exactos por cuadro.
pub fn leer_gif(datos: &[u8]) -> Result<GifLeido> {
    if datos.len() < 13 || &datos[0..6] != b"GIF89a" && &datos[0..6] != b"GIF87a" {
        return Err("abstención de motor: no es un GIF (firma)".into());
    }
    let ancho = u32::from(u16::from_le_bytes([datos[6], datos[7]]));
    let alto = u32::from(u16::from_le_bytes([datos[8], datos[9]]));
    let empaquetado = datos[10];
    let mut pos = 13usize;
    if empaquetado & 0x80 != 0 {
        pos += 3 * (1usize << ((empaquetado & 7) + 1));
    }
    let mut retardos = Vec::new();
    let mut cuadros = Vec::new();
    let mut retardo = 0u16;
    loop {
        let Some(&marca) = datos.get(pos) else {
            return Err("abstención de motor: GIF truncado sin terminador".into());
        };
        pos += 1;
        match marca {
            0x3B => break,
            0x21 => {
                let etiqueta = *datos
                    .get(pos)
                    .ok_or("abstención de motor: extensión GIF truncada")?;
                pos += 1;
                if etiqueta == 0xF9 {
                    let n = *datos.get(pos).ok_or("abstención de motor: GCE truncado")? as usize;
                    if n >= 3 && pos + 1 + n <= datos.len() {
                        retardo = u16::from_le_bytes([datos[pos + 2], datos[pos + 3]]);
                    }
                    pos += 1 + n;
                    if datos.get(pos) != Some(&0) {
                        return Err("abstención de motor: GCE GIF sin terminador".into());
                    }
                    pos += 1;
                } else {
                    loop {
                        let n = *datos
                            .get(pos)
                            .ok_or("abstención de motor: extensión GIF truncada")?
                            as usize;
                        pos += 1;
                        if n == 0 {
                            break;
                        }
                        pos += n;
                        if pos > datos.len() {
                            return Err("abstención de motor: extensión GIF fuera del archivo".into());
                        }
                    }
                }
            }
            0x2C => {
                if pos + 9 > datos.len() {
                    return Err("abstención de motor: descriptor GIF truncado".into());
                }
                let (iw, ih) = (
                    u32::from(u16::from_le_bytes([datos[pos + 4], datos[pos + 5]])),
                    u32::from(u16::from_le_bytes([datos[pos + 6], datos[pos + 7]])),
                );
                let local = datos[pos + 8];
                pos += 9;
                if local & 0x80 != 0 {
                    pos += 3 * (1usize << ((local & 7) + 1));
                }
                if local & 0x40 != 0 {
                    return Err("abstención de motor: GIF entrelazado fuera de perfil".into());
                }
                let minimo = *datos
                    .get(pos)
                    .ok_or("abstención de motor: GIF sin código LZW")?;
                pos += 1;
                let mut comprimido = Vec::new();
                loop {
                    let n = *datos
                        .get(pos)
                        .ok_or("abstención de motor: bloques GIF truncados")?
                        as usize;
                    pos += 1;
                    if n == 0 {
                        break;
                    }
                    if pos + n > datos.len() {
                        return Err("abstención de motor: bloque GIF fuera del archivo".into());
                    }
                    comprimido.extend_from_slice(&datos[pos..pos + n]);
                    pos += n;
                }
                if (iw, ih) != (ancho, alto) {
                    return Err("abstención de motor: cuadro GIF con geometría distinta de la cabecera".into());
                }
                cuadros.push(deshacer_lzw_gif(
                    &comprimido,
                    minimo,
                    ancho as usize * alto as usize,
                )?);
                retardos.push(retardo);
            }
            otro => {
                return Err(format!(
                    "abstención de motor: marca GIF {otro:#04x} desconocida"
                )
                .into());
            }
        }
    }
    if cuadros.is_empty() {
        return Err("abstención de motor: GIF sin cuadros".into());
    }
    Ok(GifLeido {
        ancho,
        alto,
        retardos_cs: retardos,
        cuadros,
    })
}

#[cfg(test)]
mod tests_gif {
    use super::*;
    #[test]
    fn gif_ida_y_vuelta_exacto_con_ruido() {
        // Ruido determinista: fuerza diccionario LZW ancho.
        let (w, h, n) = (64u32, 48u32, 6usize);
        let cuadros: Vec<Vec<u8>> = (0..n)
            .map(|f| {
                (0..(w * h * 3) as usize)
                    .map(|i| ((i.wrapping_mul(37) + f * 91) % 256) as u8)
                    .collect()
            })
            .collect();
        let mut buf = Vec::new();
        escribir_gif(&mut buf, &cuadros, w, h, 4).unwrap();
        let leido = leer_gif(&buf).unwrap();
        assert_eq!((leido.ancho, leido.alto), (w, h));
        assert_eq!(leido.retardos_cs, vec![4; n]);
        for (indices, rgb) in leido.cuadros.iter().zip(&cuadros) {
            let esperado: Vec<u8> = rgb
                .chunks_exact(3)
                .map(|c| ((c[0] >> 5) << 5) | ((c[1] >> 5) << 2) | (c[2] >> 6))
                .collect();
            assert_eq!(*indices, esperado);
        }
        // Truncado se abstiene, no pánico.
        assert!(leer_gif(&buf[..buf.len() / 2]).is_err());
    }
}
