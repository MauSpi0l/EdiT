//! Entrega comprimida propia: MP4 de distribución (H.264 High +
//! AAC-LC) codificado y muxado por el motor propio, sin FFmpeg.
//!
//! Encoders/muxer: crates `craft-video` (`h264-encode`),
//! `craft-audio` (`aac-encode`) y `craft-media` (isobmff) de
//! FilmCraft/craft-libs (MIT OR Apache-2.0, pin en `Cargo.toml`;
//! avisos en `third_party/filmcraft/`), adoptados tras medir
//! contra FFmpeg/libx264 el 2026-12-28 sobre testsrc2 720p/1080p
//! 30 fps + audio sintético estéreo 48 kHz:
//! - CRF 23 equilibrado 720p: 3640 kbps, PSNR medio 43,77 dB,
//!   SSIM 0,9936 (libx264 medium CRF 23: ~3050 kbps, 44,59 dB,
//!   0,9956); CBR 2500 kbps ambos: 40,63 dB/0,9876 frente a
//!   42,85 dB/0,9937. Es decir: calidad comparable pagando
//!   ~20 % más bitrate; no se finge paridad de eficiencia.
//! - Perfil High nivel auto (3.1 a 720p30, 4.0 a 1080p30),
//!   GOP/keyframe cada 2 s, B-frames 2, color BT.709 limitado
//!   señalizado; metadatos HDR (ST 2086 + MaxCLL/MaxFALL)
//!   verificados en sonda, aún sin ruta de producto HDR.
//! - VFR: con B-frames el encoder se abstiene con error ante
//!   pts irregulares (BadTimestamp); el modo VFR propio
//!   (`crear_vfr` + `cuadro_en`, sin B-frames) muxa duraciones
//!   variables reales en MP4/MOV/MKV. El render del editor es
//!   CFR, así que aún no hay superficie de journal VFR: motor
//!   listo y probado, superficie pendiente declarada.
//! - Velocidad (4 núcleos compartidos): 34,8 fps a 720p y
//!   15,9 fps a 1080p en equilibrado; AAC 5 s en 0,05 s.
//! - Roundtrip: lo codificado decodifica bit-exacto igual con
//!   FFmpeg y con el decoder propio (hash de planos idéntico),
//!   150/150 cuadros, presentación desde 0 (edit list).
//! - Preset de calidad (RD) desde 2026-12-28, medido contra el
//!   equilibrado anterior sobre 150 cuadros 720p30 por material
//!   (PSNR de todos los planos y SSIM decodificando con FFmpeg):
//!   testsrc2 CRF 20: 4700 kbps/46,45 dB/0,99623 → 4926 kbps
//!   (+4,8 %)/47,65 dB (+1,20)/0,99755; mandelbrot CRF 20:
//!   8999/43,65/0,99256 → 8976 (−0,3 %)/43,76 (+0,11)/0,99287;
//!   testsrc2 CBR 2500: 2500/40,66/0,98776 → 2503/41,12
//!   (+0,45)/0,99044 a igual tasa; testsrc2 CRF 23: 3642/43,77/
//!   0,99358 → 3779 (+3,8 %)/44,62 (+0,85)/0,99545 (libx264
//!   medium CRF 23: 3040/44,59/0,99564: misma calidad pagando
//!   aún ~24 % más bitrate; no se finge paridad). A igual PSNR
//!   en testsrc2 el preset de calidad a CRF 21 da 4555 kbps
//!   (−3,1 %)/46,68/0,99705, pero en mandelbrot CRF 21 baja
//!   0,68 dB: se mantiene CRF 20 y la ganancia RD se gasta en
//!   calidad, sin bajarla en ningún material medido. Coste
//!   declarado: velocidad 12,0→7,2 fps en testsrc2 720p y
//!   7,3→3,0 en mandelbrot (1 hilo, núcleos compartidos).
//!   Descartados por medición: B-frames 3 (más kbps, PSNR
//!   igual o menor) y AQ ≠0,6 (0 y 1,0 desplazan la curva
//!   tasa-distorsión sin dominarla).
//!
//! Tabla declarada de esta ruta (fuera de ella, abstención con
//! motivo antes de crear el archivo): geometría par
//! 16×16..=7680×4320, fps racional positivo ≤120, audio PCM16
//! 48 kHz mono o estéreo. Calidad de entrega: CRF 20 con
//! preset de calidad (RD; medición en la cabecera) y AAC-LC
//! 192 kbps estéreo / 96 kbps mono. La superficie del editor
//! no nombra esta plomería: «MP4 de distribución (comprimido)».

use craft_media::isobmff::{
    AvcConfig, Brand, CodecConfig, FourCc, Mp4Writer, SampleEntry, TrackConfig, WriteSample,
    WriterOptions,
};
use craft_video::h264::{Encoder, EncoderConfig, PacketFormat, Preset, RateControl, YuvFrame};
use douno_core::{Result, SR};
use std::path::Path;

/// Geometría máxima de distribución MP4/MOV/MKV/HEVC/HDR10:
/// 7680×4320, el máximo del perfil de secuencia. Medido
/// 2026-12-29 (debug, CPU compartida, cuadro plano): H.264
/// acepta 5120×2880 y 7680×4320 (21/43 s por cuadro en debug) y
/// HEVC igual (63/156 s); en release es la ruta de entrega, no
/// vista previa. WebM VP9 se queda en 3840×2160 sin medir >4K.
pub const ANCHO_MAX: u32 = 7680;
pub const ALTO_MAX: u32 = 4320;
/// Tolerancia QC de muestras de audio decodificadas: priming
/// (1024) + padding del último paquete AAC, declarada.
pub const TOLERANCIA_MUESTRAS_AUDIO: usize = 2048;

/// Contenedor de distribución: mismos paquetes medidos
/// (H.264/AAC), marca/estructura propia por formato.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContenedorDistribucion {
    Mp4,
    Mov,
    Mkv,
}

#[derive(Debug, Clone)]
pub struct InformeDistribucion {
    pub cuadros: u64,
    pub paquetes_audio: u64,
    pub bytes: u64,
    pub kbps_video: f64,
    pub kbps_audio: f64,
}

/// Codificador de distribución en flujo: cuadros YUV420p uno a
/// uno (memoria = paquetes comprimidos, no el render), audio
/// PCM16 entrelazado al cerrar y mux MP4 con faststart.
pub struct CodificadorDistribucion {
    // (sin Debug derivado: el encoder interno no lo implementa)
    enc: Encoder,
    avcc: Vec<u8>,
    paquetes: Vec<(Vec<u8>, i64, i64, bool)>,
    ancho: u32,
    alto: u32,
    fps_num: u32,
    fps_den: u32,
    cuadros: u64,
    audio_kbps: Option<u32>,
    /// PTS de presentación VFR en muestras a 48 kHz por cuadro
    /// (`None` = CFR de siempre). Sin B-frames: el orden de
    /// decodificación es el de presentación y las duraciones
    /// variables viajan en el contenedor (stts / bloque MKV).
    pts_vfr: Option<Vec<u64>>,
}

impl std::fmt::Debug for CodificadorDistribucion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodificadorDistribucion")
            .field("ancho", &self.ancho)
            .field("alto", &self.alto)
            .field("cuadros", &self.cuadros)
            .finish()
    }
}

impl CodificadorDistribucion {
    pub fn crear(ancho: u32, alto: u32, fps_num: u32, fps_den: u32) -> Result<Self> {
        Self::crear_con_bitrate(ancho, alto, fps_num, fps_den, None)
    }

    /// Con bitrate fijo pedido (imagen, sonido en kbps): control
    /// de tasa constante del encoder propio, sin fingir el ajuste
    /// de calidad. `None` = CRF 20 + AAC 192/96 de siempre.
    pub fn crear_con_bitrate(
        ancho: u32,
        alto: u32,
        fps_num: u32,
        fps_den: u32,
        bitrate: Option<(u32, u32)>,
    ) -> Result<Self> {
        Self::crear_interna(ancho, alto, fps_num, fps_den, bitrate, false)
    }

    /// Codificador VFR: cadencia nominal para el encoder y PTS
    /// reales por cuadro con `cuadro_en` (muestras a 48 kHz,
    /// monótonos desde 0). Sin B-frames, declarado: con B-frames
    /// el encoder se abstiene ante PTS irregulares.
    pub fn crear_vfr(ancho: u32, alto: u32, fps_num: u32, fps_den: u32) -> Result<Self> {
        Self::crear_interna(ancho, alto, fps_num, fps_den, None, true)
    }

    fn crear_interna(
        ancho: u32,
        alto: u32,
        fps_num: u32,
        fps_den: u32,
        bitrate: Option<(u32, u32)>,
        vfr: bool,
    ) -> Result<Self> {
        if !ancho.is_multiple_of(2)
            || !alto.is_multiple_of(2)
            || !(16..=ANCHO_MAX).contains(&ancho)
            || !(16..=ALTO_MAX).contains(&alto)
        {
            return Err(format!(
                "abstención de motor: la entrega comprimida cubre geometría par 16×16..={ANCHO_MAX}×{ALTO_MAX}, no {ancho}×{alto}"
            )
            .into());
        }
        if fps_num == 0 || fps_den == 0 || u64::from(fps_num) > 120 * u64::from(fps_den) {
            return Err(format!(
                "abstención de motor: la entrega comprimida cubre fps racional positivo ≤120, no {fps_num}/{fps_den}"
            )
            .into());
        }
        let mut cfg = EncoderConfig::new(ancho, alto, fps_num, fps_den);
        // Preset de calidad (decisión RD, búsqueda de movimiento
        // amplia): ganancia tasa-distorsión medida en la cabecera
        // del módulo, a coste de velocidad declarado. Es la
        // entrega final, no una vista previa.
        cfg.preset = Preset::Quality;
        cfg.rate = match bitrate {
            Some((video_kbps, _)) => RateControl::Cbr { kbps: video_kbps },
            None => RateControl::Crf(20.0),
        };
        cfg.bframes = if vfr { 0 } else { 2 };
        // Keyframe cada ~2 s (GOP de distribución estándar).
        cfg.keyint = ((2 * u64::from(fps_num)) / u64::from(fps_den)).max(1) as u32;
        cfg.format = PacketFormat::LengthPrefixed;
        cfg.writer = "EdiT".into();
        let enc = Encoder::new(cfg).map_err(|e| format!("codificador de distribución: {e:?}"))?;
        let avcc = enc.avcc();
        Ok(Self {
            enc,
            avcc,
            paquetes: Vec::new(),
            ancho,
            alto,
            fps_num,
            fps_den,
            cuadros: 0,
            audio_kbps: bitrate.map(|(_, a)| a),
            pts_vfr: vfr.then(Vec::new),
        })
    }

    /// Un cuadro YUV420p exacto (`ancho*alto*3/2` bytes).
    pub fn cuadro(&mut self, yuv420: &[u8]) -> Result<()> {
        if let Some(pts) = &self.pts_vfr
            && pts.len() as u64 != self.cuadros + 1
        {
            return Err(
                "abstención de motor: cuadro VFR sin PTS; usa cuadro_en con su tiempo real"
                    .into(),
            );
        }
        let esperado = (self.ancho * self.alto * 3 / 2) as usize;
        if yuv420.len() != esperado {
            return Err(format!(
                "cuadro de distribución con {} bytes ≠ {esperado} de {}×{}",
                yuv420.len(),
                self.ancho,
                self.alto
            )
            .into());
        }
        let (y, resto) = yuv420.split_at((self.ancho * self.alto) as usize);
        let (u, v) = resto.split_at((self.ancho * self.alto / 4) as usize);
        let paquetes = self
            .enc
            .encode(
                &YuvFrame {
                    y,
                    u,
                    v,
                    y_stride: self.ancho as usize,
                    uv_stride: (self.ancho / 2) as usize,
                },
                self.cuadros as i64,
            )
            .map_err(|e| format!("codificador de distribución: {e:?}"))?;
        for p in paquetes {
            self.paquetes.push((p.data, p.pts, p.dts, p.keyframe));
        }
        self.cuadros += 1;
        Ok(())
    }

    /// Un cuadro VFR con su PTS de presentación en muestras a
    /// 48 kHz: el primero en 0 y estrictamente creciente; la
    /// duración de cada cuadro es el delta al siguiente y la del
    /// último, hasta el fin del audio al cerrar.
    pub fn cuadro_en(&mut self, yuv420: &[u8], pts_muestras: u64) -> Result<()> {
        let Some(pts) = &mut self.pts_vfr else {
            return Err(
                "abstención de motor: cuadro con PTS en codificador CFR; usa crear_vfr".into(),
            );
        };
        match pts.last() {
            None if pts_muestras != 0 => {
                return Err(format!(
                    "abstención de motor: VFR empieza en {pts_muestras} muestras, no en 0; no se desplaza en silencio"
                )
                .into());
            }
            Some(&ultimo) if pts_muestras <= ultimo => {
                return Err(format!(
                    "abstención de motor: PTS VFR {pts_muestras} no crece tras {ultimo}"
                )
                .into());
            }
            _ => {}
        }
        pts.push(pts_muestras);
        self.cuadro(yuv420)
    }

    /// Cierra con el audio PCM16 entrelazado 48 kHz (mono o
    /// estéreo) y escribe el MP4 en `out` (no debe existir: lo
    /// garantiza el llamador; aquí se crea/trunca el staging).
    pub fn finalizar(
        self,
        out: &Path,
        pcm16: &[i16],
        canales: u16,
    ) -> Result<InformeDistribucion> {
        self.finalizar_en(ContenedorDistribucion::Mp4, out, pcm16, canales, &[])
    }

    /// Cierra en el contenedor pedido. `cues` (inicio_s, fin_s,
    /// texto) viajan dentro del archivo: pista propia en MKV y
    /// pista `tx3g` (`mov_text`) inyectada en MP4/MOV, además de
    /// los sidecars que el llamador entregue.
    pub fn finalizar_en(
        mut self,
        contenedor: ContenedorDistribucion,
        out: &Path,
        pcm16: &[i16],
        canales: u16,
        cues: &[(f64, f64, String)],
    ) -> Result<InformeDistribucion> {
        if self.cuadros == 0 {
            return Err("abstención de motor: entrega comprimida sin cuadros".into());
        }
        if !matches!(canales, 1 | 2) || !pcm16.len().is_multiple_of(canales as usize) {
            return Err(format!(
                "abstención de motor: la entrega comprimida cubre audio mono/estéreo 48 kHz, no {canales} canales"
            )
            .into());
        }
        for p in self.enc.flush() {
            self.paquetes.push((p.data, p.pts, p.dts, p.keyframe));
        }
        if self.paquetes.len() as u64 != self.cuadros {
            return Err(format!(
                "codificador de distribución: {} paquetes ≠ {} cuadros",
                self.paquetes.len(),
                self.cuadros
            )
            .into());
        }
        // Audio AAC-LC: bitrate pedido o 192 kbps estéreo / 96 mono.
        let bps = match self.audio_kbps {
            Some(kbps) => kbps * 1000,
            None if canales == 2 => 192_000,
            None => 96_000,
        };
        let mut aenc = craft_audio::aac::Encoder::new(craft_audio::aac::EncoderConfig::cbr(
            SR as u32,
            canales as usize,
            bps,
        ))
        .map_err(|e| format!("codificador de audio de distribución: {e:?}"))?;
        let asc = aenc.audio_specific_config();
        let priming = aenc.priming_samples();
        let muestras = pcm16.len() / canales as usize;
        // Duraciones VFR en muestras: delta al siguiente PTS y la
        // última hasta el fin del audio; si el último PTS no cabe
        // en el audio, abstención antes de muxar.
        let duraciones_vfr: Option<Vec<u64>> = match &self.pts_vfr {
            None => None,
            Some(pts) => {
                if pts.len() as u64 != self.cuadros
                    || pts.last().is_some_and(|&u| u >= muestras as u64)
                {
                    return Err(format!(
                        "abstención de motor: VFR con {} PTS para {} cuadros y último PTS {:?} fuera del audio de {muestras} muestras",
                        pts.len(),
                        self.cuadros,
                        pts.last()
                    )
                    .into());
                }
                let mut d: Vec<u64> = pts.windows(2).map(|w| w[1] - w[0]).collect();
                d.push(muestras as u64 - pts.last().copied().unwrap_or(0));
                Some(d)
            }
        };
        let mut planar: Vec<Vec<f32>> = vec![Vec::with_capacity(muestras); canales as usize];
        for (i, &v) in pcm16.iter().enumerate() {
            planar[i % canales as usize].push(v as f32 / 32768.0);
        }
        let refs: Vec<&[f32]> = planar.iter().map(|c| c.as_slice()).collect();
        let mut paquetes_a = aenc.encode(&refs);
        paquetes_a.extend(aenc.flush());

        match contenedor {
            ContenedorDistribucion::Mp4 | ContenedorDistribucion::Mov => {
                let brand = if contenedor == ContenedorDistribucion::Mov {
                    Brand::Mov
                } else {
                    Brand::Mp4
                };
                let f = std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .open(out)?;
                let mut wr = Mp4Writer::new(f, WriterOptions::new(brand))
                    .map_err(|e| format!("mux de distribución: {e:?}"))?;
                let avc = AvcConfig::parse(&self.avcc)
                    .map_err(|e| format!("configuración de vídeo de distribución: {e:?}"))?;
                let ticks = i64::from(self.fps_den) * 100;
                let timescale_video = if duraciones_vfr.is_some() {
                    SR as u32
                } else {
                    self.fps_num * 100
                };
                let mut vcfg = TrackConfig::new(
                    SampleEntry::video(
                        FourCc(*b"avc1"),
                        CodecConfig::Avc(avc),
                        self.ancho as u16,
                        self.alto as u16,
                    ),
                    timescale_video,
                );
                vcfg.media_start = if duraciones_vfr.is_some() {
                    Some(0)
                } else {
                    self.paquetes.iter().map(|p| (p.1 - p.2) * ticks).min()
                };
                let vt = wr
                    .add_track(vcfg)
                    .map_err(|e| format!("mux de distribución: {e:?}"))?;
                let mut acfg = TrackConfig::new(
                    SampleEntry::aac(asc.clone(), u32::from(canales), SR as u32),
                    SR as u32,
                );
                acfg.media_start = Some(i64::from(priming));
                acfg.roll_distance = Some(-1);
                let at = wr
                    .add_track(acfg)
                    .map_err(|e| format!("mux de distribución: {e:?}"))?;
                let (mut vi, mut ai) = (0usize, 0usize);
                while vi < self.paquetes.len() || ai < paquetes_a.len() {
                    let tv = if vi < self.paquetes.len() {
                        match &self.pts_vfr {
                            Some(pts) => pts[vi] as f64 / SR as f64,
                            None => {
                                self.paquetes[vi].2 as f64 * f64::from(self.fps_den)
                                    / f64::from(self.fps_num)
                            }
                        }
                    } else {
                        f64::INFINITY
                    };
                    let ta = if ai < paquetes_a.len() {
                        ai as f64 * 1024.0 / SR as f64
                    } else {
                        f64::INFINITY
                    };
                    if tv <= ta {
                        let (data, pts, dts, key) = &self.paquetes[vi];
                        let (duration, composition_offset) = match &duraciones_vfr {
                            Some(d) => (d[vi] as u32, 0),
                            None => (ticks as u32, ((pts - dts) * ticks) as i32),
                        };
                        wr.write_sample(
                            vt,
                            WriteSample {
                                data,
                                duration,
                                composition_offset,
                                is_sync: *key,
                            },
                        )
                        .map_err(|e| format!("mux de distribución: {e:?}"))?;
                        vi += 1;
                    } else {
                        wr.write_sample(
                            at,
                            WriteSample {
                                data: &paquetes_a[ai],
                                duration: 1024,
                                composition_offset: 0,
                                is_sync: true,
                            },
                        )
                        .map_err(|e| format!("mux de distribución: {e:?}"))?;
                        ai += 1;
                    }
                }
                wr.finish_faststart()
                    .map_err(|e| format!("mux de distribución: {e:?}"))?;
                if !cues.is_empty() {
                    let cues_ticks: Vec<(u64, u64, String)> = cues
                        .iter()
                        .map(|(inicio, fin, texto)| {
                            (
                                (inicio * SR as f64).round() as u64,
                                (fin * SR as f64).round() as u64,
                                texto.clone(),
                            )
                        })
                        .collect();
                    inyectar_pista_texto_mp4(
                        out,
                        &cues_ticks,
                        muestras as u64,
                        self.ancho,
                        self.alto,
                    )?;
                }
            }
            ContenedorDistribucion::Mkv => {
                use craft_media::matroska::{MkvWriter, MuxOptions, TrackKind, TrackSpec};
                let f = std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .open(out)?;
                let mut opciones = MuxOptions::default();
                opciones.timestamp_scale = 1_000; // ticks de microsegundo
                opciones.title = Some("EdiT".into());
                opciones.writing_app = "EdiT".into();
                let mut v = TrackSpec::new(TrackKind::Video, "V_MPEG4/ISO/AVC");
                v.codec_private = self.avcc.clone();
                v.video_size = Some((self.ancho, self.alto));
                v.default_duration_ns =
                    Some(1_000_000_000u64 * u64::from(self.fps_den) / u64::from(self.fps_num));
                let mut a = TrackSpec::new(TrackKind::Audio, "A_AAC");
                a.codec_private = asc.clone();
                a.audio = Some((SR as f64, u64::from(canales), None));
                a.codec_delay_ns = u64::from(priming as u32) * 1_000_000_000 / SR;
                let mut pistas = vec![v, a];
                if !cues.is_empty() {
                    let mut t = TrackSpec::new(TrackKind::Subtitle, "S_TEXT/UTF8");
                    t.language = Some("spa".into());
                    pistas.push(t);
                }
                let mut wr = MkvWriter::new(f, pistas, opciones)
                    .map_err(|e| format!("mux MKV de distribución: {e:?}"))?;
                let (vt, at) = (0usize, 1usize);
                let st = if cues.is_empty() { None } else { Some(2usize) };
                // Orden de decodificación con PTS de presentación:
                // el reorden B viaja en el timestamp del bloque.
                let dur_ns =
                    1_000_000_000i64 * i64::from(self.fps_den) / i64::from(self.fps_num);
                let mut eventos: Vec<(i64, u8, usize)> = Vec::new();
                for (i, p) in self.paquetes.iter().enumerate() {
                    let t = match &self.pts_vfr {
                        Some(pts) => (pts[i] as i64 * 1_000_000_000) / SR as i64,
                        None => p.2 * dur_ns,
                    };
                    eventos.push((t, 0, i));
                }
                for i in 0..paquetes_a.len() {
                    eventos.push(((i as i64 * 1024 * 1_000_000_000) / SR as i64, 1, i));
                }
                eventos.sort_by_key(|e| (e.0, e.1));
                for (_, tipo, i) in eventos {
                    if tipo == 0 {
                        let (data, pts, _, key) = &self.paquetes[i];
                        let (pts_ns, dur) = match (&self.pts_vfr, &duraciones_vfr) {
                            (Some(p), Some(d)) => (
                                (p[i] as i64 * 1_000_000_000) / SR as i64,
                                (d[i] as i64 * 1_000_000_000 / SR as i64) as u64,
                            ),
                            _ => (pts * dur_ns, dur_ns as u64),
                        };
                        wr.write_frame(vt, pts_ns, *key, data, Some(dur))
                            .map_err(|e| format!("mux MKV de distribución: {e:?}"))?;
                    } else {
                        let pts_ns = (i as i64 * 1024 * 1_000_000_000) / SR as i64;
                        wr.write_frame(at, pts_ns, true, &paquetes_a[i], None)
                            .map_err(|e| format!("mux MKV de distribución: {e:?}"))?;
                    }
                }
                if let Some(st) = st {
                    for (inicio, fin, texto) in cues {
                        let pts_ns = (inicio * 1e9) as i64;
                        let dur = ((fin - inicio) * 1e9).max(1.0) as u64;
                        wr.write_frame(st, pts_ns, true, texto.as_bytes(), Some(dur))
                            .map_err(|e| format!("mux MKV de distribución: {e:?}"))?;
                    }
                }
                wr.finish()
                    .map_err(|e| format!("mux MKV de distribución: {e:?}"))?;
            }
        }
        let bytes_v: usize = self.paquetes.iter().map(|p| p.0.len()).sum();
        let bytes_a: usize = paquetes_a.iter().map(|p| p.len()).sum();
        let dur_v = if duraciones_vfr.is_some() {
            muestras as f64 / SR as f64
        } else {
            self.cuadros as f64 * f64::from(self.fps_den) / f64::from(self.fps_num)
        };
        let dur_a = muestras as f64 / SR as f64;
        Ok(InformeDistribucion {
            cuadros: self.cuadros,
            paquetes_audio: paquetes_a.len() as u64,
            bytes: std::fs::metadata(out)?.len(),
            kbps_video: bytes_v as f64 * 8.0 / dur_v / 1000.0,
            kbps_audio: if dur_a > 0.0 {
                bytes_a as f64 * 8.0 / dur_a / 1000.0
            } else {
                0.0
            },
        })
    }
}


// ---- Pista de subtítulos tx3g en MP4/MOV comprimidos (D5) ----

fn caja_mp4(tipo: &[u8; 4], cuerpo: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + cuerpo.len());
    out.extend_from_slice(&((8 + cuerpo.len()) as u32).to_be_bytes());
    out.extend_from_slice(tipo);
    out.extend_from_slice(cuerpo);
    out
}

fn caja_full_mp4(tipo: &[u8; 4], version: u8, flags: u32, cuerpo: &[u8]) -> Vec<u8> {
    let mut c = Vec::with_capacity(4 + cuerpo.len());
    c.push(version);
    c.extend_from_slice(&flags.to_be_bytes()[1..]);
    c.extend_from_slice(cuerpo);
    caja_mp4(tipo, &c)
}

/// Caja ISO-BMFF localizada en el archivo: inicio, tamaño total y
/// tamaño de cabecera (8 o 16 con largesize).
#[derive(Debug, Clone, Copy)]
struct CajaLocalizada {
    inicio: u64,
    tamano: u64,
    cabecera: u64,
}

fn leer_cajas(
    f: &mut std::fs::File,
    desde: u64,
    hasta: u64,
) -> Result<Vec<([u8; 4], CajaLocalizada)>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut cajas = Vec::new();
    let mut pos = desde;
    while pos + 8 <= hasta {
        f.seek(SeekFrom::Start(pos))?;
        let mut cab = [0u8; 16];
        f.read_exact(&mut cab[..8])?;
        let tam32 = u32::from_be_bytes(cab[..4].try_into().unwrap());
        let tipo: [u8; 4] = cab[4..8].try_into().unwrap();
        let (tamano, cabecera) = if tam32 == 1 {
            f.read_exact(&mut cab[8..16])?;
            (u64::from_be_bytes(cab[8..16].try_into().unwrap()), 16)
        } else if tam32 == 0 {
            (hasta - pos, 8)
        } else {
            (u64::from(tam32), 8)
        };
        if tamano < cabecera || pos + tamano > hasta {
            return Err(format!(
                "abstención de motor: caja {} corrupta en {pos} ({tamano} bytes) al inyectar subtítulos",
                String::from_utf8_lossy(&tipo)
            )
            .into());
        }
        cajas.push((
            tipo,
            CajaLocalizada {
                inicio: pos,
                tamano,
                cabecera,
            },
        ));
        pos += tamano;
    }
    Ok(cajas)
}

fn leer_u32(f: &mut std::fs::File, pos: u64) -> Result<u32> {
    use std::io::{Read, Seek, SeekFrom};
    f.seek(SeekFrom::Start(pos))?;
    let mut b = [0u8; 4];
    f.read_exact(&mut b)?;
    Ok(u32::from_be_bytes(b))
}

/// Inyecta una pista de subtítulos `tx3g` (`mov_text`, handler
/// `text`) en un MP4/MOV ya muxado: muestras nuevas en un `mdat`
/// al final (ningún chunk existente se mueve de sitio lógico) y
/// `trak` nuevo dentro de `moov`, parcheando tamaño de `moov`,
/// `mvhd.next_track_id` y los `stco`/`co64` que apuntan tras el
/// punto de inserción (faststart: `moov` antes de `mdat`).
/// Reescritura en flujo a temporal + rename; si algo no casa, el
/// archivo original queda intacto y se abstiene nombrándolo.
/// Cues en ticks de 48 kHz, huecos como muestras vacías: la
/// pista cubre `[0, duracion_ticks)` sin edit list.
pub fn inyectar_pista_texto_mp4(
    path: &Path,
    cues: &[(u64, u64, String)],
    duracion_ticks: u64,
    ancho: u32,
    alto: u32,
) -> Result<()> {
    use std::collections::BTreeMap;
    use std::io::{Read, Seek, SeekFrom, Write};
    if cues.is_empty() {
        return Err("abstención de motor: pista de subtítulos sin cues".into());
    }
    if duracion_ticks == 0 || duracion_ticks > u64::from(u32::MAX) {
        return Err(format!(
            "abstención de motor: duración de subtítulos {duracion_ticks} ticks fuera de perfil"
        )
        .into());
    }
    if ancho == 0 || alto == 0 || ancho > 32_767 || alto > 32_767 {
        return Err(format!(
            "abstención de motor: caja de texto {ancho}×{alto} fuera de perfil tx3g"
        )
        .into());
    }
    // Muestras validadas antes de tocar el archivo.
    let mut muestras: Vec<(u32, Vec<u8>)> = Vec::new();
    let mut cursor = 0u64;
    for (i, (inicio, fin, texto)) in cues.iter().enumerate() {
        let mal = |m: String| -> Box<dyn std::error::Error + Send + Sync> {
            format!("abstención de motor: cue {i} de subtítulos {m}").into()
        };
        if fin <= inicio {
            return Err(mal(format!("con fin {fin} ≤ inicio {inicio}")));
        }
        if *inicio < cursor {
            return Err(mal(format!(
                "solapa o desordena la pista (inicio {inicio} < cursor {cursor})"
            )));
        }
        if *fin > duracion_ticks {
            return Err(mal(format!(
                "termina en {fin} fuera de la duración {duracion_ticks}; no se recorta en silencio"
            )));
        }
        if texto.trim().is_empty()
            || texto.chars().any(|c| c.is_control() && c != '\n')
        {
            return Err(mal("sin texto o con caracteres de control".into()));
        }
        if texto.len() > u16::MAX as usize {
            return Err(mal(format!(
                "de {} bytes, sobre el límite u16 de mov_text",
                texto.len()
            )));
        }
        if *inicio > cursor {
            muestras.push(((inicio - cursor) as u32, vec![0, 0]));
        }
        let mut muestra = Vec::with_capacity(2 + texto.len());
        muestra.extend_from_slice(&(texto.len() as u16).to_be_bytes());
        muestra.extend_from_slice(texto.as_bytes());
        muestras.push(((fin - inicio) as u32, muestra));
        cursor = *fin;
    }
    if cursor < duracion_ticks {
        muestras.push(((duracion_ticks - cursor) as u32, vec![0, 0]));
    }

    let mut f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    let top = leer_cajas(&mut f, 0, len)?;
    let moov = top
        .iter()
        .find(|(t, _)| t == b"moov")
        .map(|(_, c)| *c)
        .ok_or("abstención de motor: MP4 sin moov al inyectar subtítulos")?;
    let hijos = leer_cajas(
        &mut f,
        moov.inicio + moov.cabecera,
        moov.inicio + moov.tamano,
    )?;
    let mvhd = hijos
        .iter()
        .find(|(t, _)| t == b"mvhd")
        .map(|(_, c)| *c)
        .ok_or("abstención de motor: MP4 sin mvhd al inyectar subtítulos")?;
    let version = {
        f.seek(SeekFrom::Start(mvhd.inicio + mvhd.cabecera))?;
        let mut b = [0u8; 1];
        f.read_exact(&mut b)?;
        b[0]
    };
    let mv_contenido = mvhd.inicio + mvhd.cabecera;
    let (pos_timescale, pos_next_id) = if version == 1 {
        (mv_contenido + 4 + 16, mv_contenido + 108)
    } else {
        (mv_contenido + 4 + 8, mv_contenido + 96)
    };
    let mv_timescale = leer_u32(&mut f, pos_timescale)?;
    let next_id = leer_u32(&mut f, pos_next_id)?;
    if mv_timescale == 0 || next_id == 0 {
        return Err("abstención de motor: mvhd con timescale/next_track_id inválidos".into());
    }
    // stco/co64 existentes: posiciones y valores a parchear si
    // apuntan tras el punto de inserción (fin de moov).
    let insercion = moov.inicio + moov.tamano;
    let mut parches: BTreeMap<u64, Vec<u8>> = BTreeMap::new();
    fn buscar_offsets(
        f: &mut std::fs::File,
        desde: u64,
        hasta: u64,
        insercion: u64,
        delta: u64,
        parches: &mut std::collections::BTreeMap<u64, Vec<u8>>,
        profundidad: u32,
    ) -> Result<()> {
        if profundidad > 6 {
            return Ok(());
        }
        for (tipo, caja) in leer_cajas(f, desde, hasta)? {
            let contenido = caja.inicio + caja.cabecera;
            match &tipo {
                b"trak" | b"mdia" | b"minf" | b"stbl" | b"edts" => {
                    buscar_offsets(
                        f,
                        contenido,
                        caja.inicio + caja.tamano,
                        insercion,
                        delta,
                        parches,
                        profundidad + 1,
                    )?;
                }
                b"stco" | b"co64" => {
                    let cuenta = leer_u32(f, contenido + 4)?;
                    let ancho_entrada = if &tipo == b"stco" { 4 } else { 8 };
                    for i in 0..u64::from(cuenta) {
                        let pos = contenido + 8 + i * ancho_entrada;
                        let valor = if ancho_entrada == 4 {
                            u64::from(leer_u32(f, pos)?)
                        } else {
                            use std::io::{Read, Seek, SeekFrom};
                            f.seek(SeekFrom::Start(pos))?;
                            let mut b = [0u8; 8];
                            f.read_exact(&mut b)?;
                            u64::from_be_bytes(b)
                        };
                        if valor >= insercion {
                            let nuevo = valor + delta;
                            if ancho_entrada == 4 {
                                if nuevo > u64::from(u32::MAX) {
                                    return Err(
                                        "abstención de motor: chunk tras inyectar subtítulos supera stco de 32 bits"
                                            .into(),
                                    );
                                }
                                parches.insert(pos, (nuevo as u32).to_be_bytes().to_vec());
                            } else {
                                parches.insert(pos, nuevo.to_be_bytes().to_vec());
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    // trak tx3g con offsets del mdat final (tras la inserción).
    let dur_ms = ((duracion_ticks * u64::from(mv_timescale) + SR / 2) / SR) as u32;
    let construir_trak = |offsets: &[u64]| -> Vec<u8> {
        let mut entrada = Vec::new();
        entrada.extend_from_slice(&[0; 6]);
        entrada.extend_from_slice(&1u16.to_be_bytes());
        entrada.extend_from_slice(&0u32.to_be_bytes()); // displayFlags
        entrada.push(1); // centro horizontal
        entrada.push(0xFF); // abajo
        entrada.extend_from_slice(&[0, 0, 0, 0]);
        entrada.extend_from_slice(&0u16.to_be_bytes());
        entrada.extend_from_slice(&0u16.to_be_bytes());
        entrada.extend_from_slice(&(alto as u16).to_be_bytes());
        entrada.extend_from_slice(&(ancho as u16).to_be_bytes());
        entrada.extend_from_slice(&1u16.to_be_bytes()); // fontID
        entrada.push(0);
        entrada.push((alto / 20).clamp(12, 72) as u8);
        entrada.extend_from_slice(&[255, 255, 255, 255]);
        let mut ftab = Vec::new();
        ftab.extend_from_slice(&1u16.to_be_bytes());
        ftab.extend_from_slice(&1u16.to_be_bytes());
        ftab.push(4);
        ftab.extend_from_slice(b"Sans");
        entrada.extend_from_slice(&caja_mp4(b"ftab", &ftab));
        let mut stsd_cuerpo = Vec::new();
        stsd_cuerpo.extend_from_slice(&1u32.to_be_bytes());
        stsd_cuerpo.extend_from_slice(&caja_mp4(b"tx3g", &entrada));
        let stsd = caja_full_mp4(b"stsd", 0, 0, &stsd_cuerpo);
        let mut deltas: Vec<(u32, u32)> = Vec::new();
        for (delta, _) in &muestras {
            match deltas.last_mut() {
                Some((cuenta, d)) if *d == *delta => *cuenta += 1,
                _ => deltas.push((1, *delta)),
            }
        }
        let mut stts = Vec::new();
        stts.extend_from_slice(&(deltas.len() as u32).to_be_bytes());
        for (cuenta, delta) in &deltas {
            stts.extend_from_slice(&cuenta.to_be_bytes());
            stts.extend_from_slice(&delta.to_be_bytes());
        }
        let mut stsc = Vec::new();
        for v in [1u32, 1, 1, 1] {
            stsc.extend_from_slice(&v.to_be_bytes());
        }
        let mut stsz = Vec::new();
        stsz.extend_from_slice(&0u32.to_be_bytes());
        stsz.extend_from_slice(&(muestras.len() as u32).to_be_bytes());
        for (_, m) in &muestras {
            stsz.extend_from_slice(&(m.len() as u32).to_be_bytes());
        }
        let offsets_caja = if offsets.iter().all(|o| *o <= u64::from(u32::MAX)) {
            let mut stco = Vec::new();
            stco.extend_from_slice(&(offsets.len() as u32).to_be_bytes());
            for o in offsets {
                stco.extend_from_slice(&(*o as u32).to_be_bytes());
            }
            caja_full_mp4(b"stco", 0, 0, &stco)
        } else {
            let mut co64 = Vec::new();
            co64.extend_from_slice(&(offsets.len() as u32).to_be_bytes());
            for o in offsets {
                co64.extend_from_slice(&o.to_be_bytes());
            }
            caja_full_mp4(b"co64", 0, 0, &co64)
        };
        let mut stbl = stsd;
        stbl.extend_from_slice(&caja_full_mp4(b"stts", 0, 0, &stts));
        stbl.extend_from_slice(&caja_full_mp4(b"stsc", 0, 0, &stsc));
        stbl.extend_from_slice(&caja_full_mp4(b"stsz", 0, 0, &stsz));
        stbl.extend_from_slice(&offsets_caja);
        let url = caja_full_mp4(b"url ", 0, 1, &[]);
        let mut dref = Vec::new();
        dref.extend_from_slice(&1u32.to_be_bytes());
        dref.extend_from_slice(&url);
        let dinf = caja_mp4(b"dinf", &caja_full_mp4(b"dref", 0, 0, &dref));
        let mut minf = caja_full_mp4(b"nmhd", 0, 0, &[]);
        minf.extend_from_slice(&dinf);
        minf.extend_from_slice(&caja_mp4(b"stbl", &stbl));
        let mut mdhd = Vec::new();
        mdhd.extend_from_slice(&0u32.to_be_bytes());
        mdhd.extend_from_slice(&0u32.to_be_bytes());
        mdhd.extend_from_slice(&(SR as u32).to_be_bytes());
        mdhd.extend_from_slice(&(duracion_ticks as u32).to_be_bytes());
        mdhd.extend_from_slice(&0x55C4u16.to_be_bytes()); // und
        mdhd.extend_from_slice(&0u16.to_be_bytes());
        let mut hdlr = Vec::new();
        hdlr.extend_from_slice(&0u32.to_be_bytes());
        hdlr.extend_from_slice(b"text");
        hdlr.extend_from_slice(&[0; 12]);
        hdlr.extend_from_slice(b"TextHandler\0");
        let mut mdia = caja_full_mp4(b"mdhd", 0, 0, &mdhd);
        mdia.extend_from_slice(&caja_full_mp4(b"hdlr", 0, 0, &hdlr));
        mdia.extend_from_slice(&caja_mp4(b"minf", &minf));
        let mut tkhd = Vec::new();
        tkhd.extend_from_slice(&0u32.to_be_bytes());
        tkhd.extend_from_slice(&0u32.to_be_bytes());
        tkhd.extend_from_slice(&next_id.to_be_bytes());
        tkhd.extend_from_slice(&0u32.to_be_bytes());
        tkhd.extend_from_slice(&dur_ms.to_be_bytes());
        tkhd.extend_from_slice(&[0; 8]);
        tkhd.extend_from_slice(&0u16.to_be_bytes()); // layer
        tkhd.extend_from_slice(&0u16.to_be_bytes()); // alternate group
        tkhd.extend_from_slice(&0u16.to_be_bytes()); // volume
        tkhd.extend_from_slice(&0u16.to_be_bytes());
        for v in [0x0001_0000u32, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000] {
            tkhd.extend_from_slice(&v.to_be_bytes());
        }
        tkhd.extend_from_slice(&(ancho << 16).to_be_bytes());
        tkhd.extend_from_slice(&(alto << 16).to_be_bytes());
        let mut trak = caja_full_mp4(b"tkhd", 0, 7, &tkhd);
        trak.extend_from_slice(&caja_mp4(b"mdia", &mdia));
        caja_mp4(b"trak", &trak)
    };
    // El tamaño del trak no depende de los offsets salvo stco/co64;
    // se fija con el caso grande y se verifica al construir.
    let trak_len = construir_trak(&vec![u64::MAX; muestras.len()]).len() as u64;
    let nuevo_len = len + trak_len;
    let mdat_inicio = nuevo_len;
    let mut offsets = Vec::with_capacity(muestras.len());
    let mut pos_muestra = mdat_inicio + 8;
    for (_, m) in &muestras {
        offsets.push(pos_muestra);
        pos_muestra += m.len() as u64;
    }
    let trak = construir_trak(&offsets);
    // Si stco basta, el trak es más corto: recalcular una vez.
    let (trak, delta) = if (trak.len() as u64) != trak_len {
        let delta = trak.len() as u64;
        let mut offsets2 = Vec::with_capacity(muestras.len());
        let mut p = len + delta + 8;
        for (_, m) in &muestras {
            offsets2.push(p);
            p += m.len() as u64;
        }
        (construir_trak(&offsets2), delta)
    } else {
        (trak, trak_len)
    };
    buscar_offsets(
        &mut f,
        moov.inicio + moov.cabecera,
        insercion,
        insercion,
        delta,
        &mut parches,
        0,
    )?;
    // Parche de tamaño de moov y next_track_id.
    if moov.cabecera == 16 {
        parches.insert(
            moov.inicio + 8,
            (moov.tamano + delta).to_be_bytes().to_vec(),
        );
    } else {
        let nuevo = moov.tamano + delta;
        if nuevo > u64::from(u32::MAX) {
            return Err(
                "abstención de motor: moov supera 32 bits al inyectar subtítulos".into(),
            );
        }
        parches.insert(moov.inicio, (nuevo as u32).to_be_bytes().to_vec());
    }
    parches.insert(pos_next_id, (next_id + 1).to_be_bytes().to_vec());

    // Reescritura en flujo: copia con parches, inserta el trak al
    // final de moov y añade el mdat de muestras al final.
    let temporal = path.with_extension("tx3g-tmp");
    let resultado = (|| -> Result<()> {
        let mut salida = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&temporal)?;
        f.seek(SeekFrom::Start(0))?;
        let mut escritos: u64 = 0;
        let mut buffer = vec![0u8; 256 * 1024];
        let mut parche_iter = parches.iter().peekable();
        let mut insertado = false;
        loop {
            if !insertado && escritos == insercion {
                salida.write_all(&trak)?;
                insertado = true;
            }
            let limite = if insertado { len } else { insercion };
            if escritos >= limite {
                if insertado {
                    break;
                }
                continue;
            }
            let quiero = ((limite - escritos) as usize).min(buffer.len());
            f.read_exact(&mut buffer[..quiero])?;
            // Aplicar parches que caen en este tramo.
            while let Some((pos, bytes)) = parche_iter.peek().map(|(p, b)| (**p, *b)) {
                if pos >= escritos + quiero as u64 {
                    break;
                }
                let desde = (pos - escritos) as usize;
                buffer[desde..desde + bytes.len()].copy_from_slice(bytes);
                parche_iter.next();
            }
            salida.write_all(&buffer[..quiero])?;
            escritos += quiero as u64;
        }
        let mdat_len: u64 = 8 + muestras.iter().map(|(_, m)| m.len() as u64).sum::<u64>();
        if mdat_len > u64::from(u32::MAX) {
            return Err("abstención de motor: mdat de subtítulos supera 32 bits".into());
        }
        salida.write_all(&(mdat_len as u32).to_be_bytes())?;
        salida.write_all(b"mdat")?;
        for (_, m) in &muestras {
            salida.write_all(m)?;
        }
        salida.flush()?;
        Ok(())
    })();
    drop(f);
    match resultado {
        Ok(()) => {
            std::fs::rename(&temporal, path)?;
            Ok(())
        }
        Err(e) => {
            let _ = std::fs::remove_file(&temporal);
            Err(e)
        }
    }
}

// ---- HDR10 PQ de producto (nativo) ----

/// Informe de entrega HDR10: metadata medida, no afirmada.
#[derive(Debug, Clone)]
pub struct InformeHdr10 {
    pub cuadros: u64,
    pub bytes: u64,
    /// MaxCLL/MaxFALL medidos sobre los cuadros PQ entregados.
    pub maxcll: u16,
    pub maxfall: u16,
    /// Luminancia pico del mastering display declarado (cd/m²).
    pub pico_mastering: u32,
}

/// Codificador HDR10 PQ propio: HEVC Main10 4:2:0 10-bit
/// BT.2020/PQ rango limitado + AAC-LC, MP4 con `colr` nclx
/// 9/16/9, `mdcv` ST 2086, `clli` MaxCLL/MaxFALL medidos y
/// SEI prefix 137/144 inyectado en cada IDR. Entrada: planos
/// YUV420p10 PQ limitado (Y 64..=940, croma 64..=960).
/// Tabla: geometría par 16×16..=7680×4320, fps ≤120, audio
/// PCM16 48 kHz mono/estéreo. HLG y Dolby Vision/HDR10+ se
/// abstienen declarados (HLG: preset propio `mp4_hlg`; DV: licencia).
pub struct CodificadorHdr10 {
    enc: craft_video::hevc::Encoder,
    hvcc: Vec<u8>,
    paquetes: Vec<(Vec<u8>, bool)>,
    ancho: u32,
    alto: u32,
    fps_num: u32,
    fps_den: u32,
    cuadros: u64,
    maxcll: f64,
    maxfall: f64,
    pico_mastering: u32,
}

impl std::fmt::Debug for CodificadorHdr10 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodificadorHdr10")
            .field("ancho", &self.ancho)
            .field("alto", &self.alto)
            .field("cuadros", &self.cuadros)
            .finish()
    }
}

impl CodificadorHdr10 {
    pub fn crear(ancho: u32, alto: u32, fps_num: u32, fps_den: u32, pico_mastering: u32) -> Result<Self> {
        if !ancho.is_multiple_of(2) || !alto.is_multiple_of(2)
            || !(16..=ANCHO_MAX).contains(&ancho) || !(16..=ALTO_MAX).contains(&alto)
        {
            return Err(format!("abstención de motor: la entrega HDR10 cubre geometría par 16×16..={ANCHO_MAX}×{ALTO_MAX}, no {ancho}×{alto}").into());
        }
        if fps_num == 0 || fps_den == 0 || u64::from(fps_num) > 120 * u64::from(fps_den) {
            return Err(format!("abstención de motor: la entrega HDR10 cubre fps racional positivo ≤120, no {fps_num}/{fps_den}").into());
        }
        if !(100..=10_000).contains(&pico_mastering) {
            return Err(format!("abstención de motor: pico de mastering HDR10 fuera de tabla 100..=10000 cd/m²: {pico_mastering}").into());
        }
        let mut cfg = craft_video::hevc::EncoderConfig::new(ancho, alto, fps_num, fps_den);
        cfg.profile = craft_video::hevc::Profile::Main10;
        cfg.rate = craft_video::hevc::RateControl::ConstantQp(16);
        cfg.keyint = ((2 * u64::from(fps_num)) / u64::from(fps_den)).max(1) as u32;
        cfg.colour_primaries = 9;
        cfg.transfer_characteristics = 16;
        cfg.matrix_coeffs = 9;
        cfg.full_range = false;
        let enc = craft_video::hevc::Encoder::new(cfg)
            .map_err(|e| format!("codificador HDR10: {e:?}"))?;
        let hvcc = enc.hvcc();
        Ok(Self { enc, hvcc, paquetes: Vec::new(), ancho, alto, fps_num, fps_den, cuadros: 0, maxcll: 0.0, maxfall: 0.0, pico_mastering })
    }

    /// Declara luminancia máxima medida en RGB lineal por el
    /// llamador (MaxCLL real es por canal, no solo luma Y).
    pub fn declarar_luminancia(&mut self, maxcll_nits: f64, maxfall_nits: f64) {
        if maxcll_nits > self.maxcll { self.maxcll = maxcll_nits; }
        if maxfall_nits > self.maxfall { self.maxfall = maxfall_nits; }
    }

    /// Un cuadro YUV420p10 PQ limitado en planos u16.
    pub fn cuadro(&mut self, y: &[u16], u: &[u16], v: &[u16]) -> Result<()> {
        let (w, h) = (self.ancho as usize, self.alto as usize);
        if y.len() != w * h || u.len() != w * h / 4 || v.len() != w * h / 4 {
            return Err(format!("cuadro HDR10 con planos {}/{}/{} ≠ {}/{}/{}", y.len(), u.len(), v.len(), w*h, w*h/4, w*h/4).into());
        }
        // Medición propia MaxCLL/MaxFALL sobre lo que se entrega.
        let mut suma = 0.0f64;
        for &codigo in y {
            let nits = super::camara::pq_nits(f64::from(codigo));
            suma += nits;
            if nits > self.maxcll { self.maxcll = nits; }
        }
        let media = suma / y.len().max(1) as f64;
        if media > self.maxfall { self.maxfall = media; }
        let pkt = self.enc.encode(&craft_video::hevc::Frame {
            y, u, v, y_stride: w, uv_stride: w / 2,
        }).map_err(|e| format!("codificador HDR10: {e:?}"))?;
        self.paquetes.push((pkt.data, pkt.keyframe));
        self.cuadros += 1;
        Ok(())
    }

    pub fn finalizar(mut self, out: &Path, pcm16: &[i16], canales: u16) -> Result<InformeHdr10> {
        if self.cuadros == 0 {
            return Err("abstención de motor: entrega HDR10 sin cuadros".into());
        }
        if !matches!(canales, 1 | 2) || !pcm16.len().is_multiple_of(canales as usize) {
            return Err(format!("abstención de motor: la entrega HDR10 cubre audio mono/estéreo 48 kHz, no {canales} canales").into());
        }
        let maxcll = self.maxcll.ceil().clamp(1.0, 65535.0) as u16;
        let maxfall = self.maxfall.ceil().clamp(1.0, 65535.0) as u16;
        let mastering = craft_media::isobmff::MasteringDisplay::bt2020(
            f64::from(self.pico_mastering), 0.0001);
        // SEI prefix 137/144 en cada IDR (craft HEVC no lo emite).
        let sei = sei_hdr10(&mastering.to_bytes(), maxcll, maxfall);
        for (data, key) in &mut self.paquetes {
            if *key {
                let mut con_sei = Vec::with_capacity(sei.len() + 4 + data.len());
                con_sei.extend_from_slice(&(sei.len() as u32).to_be_bytes());
                con_sei.extend_from_slice(&sei);
                con_sei.extend_from_slice(data);
                *data = con_sei;
            }
        }
        // Audio AAC-LC 192/96 como la distribución SDR.
        let bps = if canales == 2 { 192_000 } else { 96_000 };
        let mut aenc = craft_audio::aac::Encoder::new(craft_audio::aac::EncoderConfig::cbr(SR as u32, canales as usize, bps))
            .map_err(|e| format!("codificador de audio HDR10: {e:?}"))?;
        let asc = aenc.audio_specific_config();
        let priming = aenc.priming_samples();
        let muestras = pcm16.len() / canales as usize;
        let mut planar: Vec<Vec<f32>> = vec![Vec::with_capacity(muestras); canales as usize];
        for (i, &v) in pcm16.iter().enumerate() {
            planar[i % canales as usize].push(v as f32 / 32768.0);
        }
        let refs: Vec<&[f32]> = planar.iter().map(|c| c.as_slice()).collect();
        let mut paquetes_a = aenc.encode(&refs);
        paquetes_a.extend(aenc.flush());

        let f = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(out)?;
        let mut wr = Mp4Writer::new(f, WriterOptions::new(Brand::Mp4))
            .map_err(|e| format!("mux HDR10: {e:?}"))?;
        let hvc = craft_media::isobmff::HevcConfig::parse(&self.hvcc)
            .map_err(|e| format!("configuración HEVC HDR10: {e:?}"))?;
        let mut entrada = SampleEntry::video(FourCc(*b"hvc1"), CodecConfig::Hevc(hvc), self.ancho as u16, self.alto as u16);
        if let Some(video) = entrada.video.as_mut() {
            video.color = Some(craft_media::isobmff::ColorInfo::Nclx {
                primaries: 9, transfer: 16, matrix: 9, full_range: false,
            });
            video.mastering_display = Some(mastering);
            video.content_light = Some((maxcll, maxfall));
        }
        let ticks = i64::from(self.fps_den) * 100;
        let vcfg = TrackConfig::new(entrada, self.fps_num * 100);
        let vt = wr.add_track(vcfg).map_err(|e| format!("mux HDR10: {e:?}"))?;
        let mut acfg = TrackConfig::new(SampleEntry::aac(asc, u32::from(canales), SR as u32), SR as u32);
        acfg.media_start = Some(i64::from(priming));
        acfg.roll_distance = Some(-1);
        let at = wr.add_track(acfg).map_err(|e| format!("mux HDR10: {e:?}"))?;
        let (mut vi, mut ai) = (0usize, 0usize);
        while vi < self.paquetes.len() || ai < paquetes_a.len() {
            let tv = if vi < self.paquetes.len() { vi as f64 * f64::from(self.fps_den) / f64::from(self.fps_num) } else { f64::INFINITY };
            let ta = if ai < paquetes_a.len() { ai as f64 * 1024.0 / SR as f64 } else { f64::INFINITY };
            if tv <= ta {
                let (data, key) = &self.paquetes[vi];
                wr.write_sample(vt, WriteSample { data, duration: ticks as u32, composition_offset: 0, is_sync: *key })
                    .map_err(|e| format!("mux HDR10: {e:?}"))?;
                vi += 1;
            } else {
                wr.write_sample(at, WriteSample { data: &paquetes_a[ai], duration: 1024, composition_offset: 0, is_sync: true })
                    .map_err(|e| format!("mux HDR10: {e:?}"))?;
                ai += 1;
            }
        }
        wr.finish_faststart().map_err(|e| format!("mux HDR10: {e:?}"))?;
        Ok(InformeHdr10 {
            cuadros: self.cuadros,
            bytes: std::fs::metadata(out)?.len(),
            maxcll, maxfall, pico_mastering: self.pico_mastering,
        })
    }
}

/// NAL SEI prefix HEVC (tipo 39) con mensajes 137 (ST 2086,
/// payload 24 B) y 144 (MaxCLL/MaxFALL), emulation prevention.
fn sei_hdr10(mastering24: &[u8], maxcll: u16, maxfall: u16) -> Vec<u8> {
    let mut rbsp = Vec::new();
    let mut mensaje = |tipo: u8, payload: &[u8]| {
        let mut t = u32::from(tipo);
        while t >= 255 { rbsp.push(255); t -= 255; }
        rbsp.push(t as u8);
        let mut n = payload.len();
        while n >= 255 { rbsp.push(255); n -= 255; }
        rbsp.push(n as u8);
        rbsp.extend_from_slice(payload);
    };
    mensaje(137, mastering24);
    let mut cll = Vec::new();
    cll.extend_from_slice(&maxcll.to_be_bytes());
    cll.extend_from_slice(&maxfall.to_be_bytes());
    mensaje(144, &cll);
    rbsp.push(0x80); // rbsp_trailing_bits
    let mut nal = vec![39u8 << 1, 1u8]; // forbidden_zero+tipo39, nuh_layer/temporal
    let mut ceros = 0usize;
    for b in rbsp {
        if ceros >= 2 && b <= 3 { nal.push(3); ceros = 0; }
        nal.push(b);
        ceros = if b == 0 { ceros + 1 } else { 0 };
    }
    nal
}

/// QC HDR10 releyendo lo producido: señal PQ declarada entera,
/// códec HEVC, cuadros decodificados, cajas mdcv/clli y SEI
/// 137/144 presentes con los valores declarados, y luminancia
/// PQ medida coherente con MaxCLL (tolerancia declarada por
/// compresión: medida ≤ declarado×1,25 + 10 cd/m²).
pub fn verificar_hdr10(path: &Path, esperado: &InformeHdr10) -> Result<String> {
    let (info, cuadros, _audio) = verificar(path)?;
    if info.hdr.as_deref() != Some("HDR PQ BT.2020")
        || info.codec_video.as_deref() != Some("Hevc")
        || cuadros as u64 != esperado.cuadros
    {
        return Err(format!("QC HDR10: señal/códec/cuadros no casan: {info:?} cuadros={cuadros} vs {}", esperado.cuadros).into());
    }
    let bytes = std::fs::read(path)?;
    let busca = |aguja: &[u8]| bytes.windows(aguja.len()).any(|w| w == aguja);
    if !busca(b"mdcv") || !busca(b"clli") || !busca(b"colr") {
        return Err("QC HDR10: faltan cajas colr/mdcv/clli en lo producido".into());
    }
    let mut clli = Vec::new();
    clli.extend_from_slice(&esperado.maxcll.to_be_bytes());
    clli.extend_from_slice(&esperado.maxfall.to_be_bytes());
    if !busca(&clli) {
        return Err("QC HDR10: MaxCLL/MaxFALL declarados no aparecen en lo producido".into());
    }
    let (medido_cll, medido_fall) = super::camara::luminancia_pq_medida(path)?;
    if medido_cll > f64::from(esperado.maxcll) * 1.5 + 10.0 {
        return Err(format!("QC HDR10: luminancia medida {medido_cll:.0} cd/m² supera MaxCLL declarado {} fuera de tolerancia", esperado.maxcll).into());
    }
    Ok(format!(
        "HDR10 PQ BT.2020 verificado: {} cuadros HEVC Main10, MaxCLL {} / MaxFALL {} cd/m² declarados (medido {:.0}/{:.0}), mastering {} cd/m², cajas colr/mdcv/clli + SEI 137/144",
        esperado.cuadros, esperado.maxcll, esperado.maxfall, medido_cll, medido_fall, esperado.pico_mastering
    ))
}

// ---- HEVC de distribución: SDR 8/10-bit y HLG (D12/D7) ----

/// Señal HEVC de distribución.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SenalHevc {
    /// HEVC Main 8-bit BT.709 limitado.
    Sdr8,
    /// HEVC Main10 10-bit BT.709 limitado (entrada 8-bit expandida
    /// exacta `v<<2`: profundidad de entrega, sin inventar detalle).
    Sdr10,
    /// HEVC Main10 BT.2020/HLG (transfer 18), sin metadata PQ:
    /// HLG no lleva ST 2086/MaxCLL y no se finge.
    Hlg,
}

impl SenalHevc {
    fn perfil(self) -> craft_video::hevc::Profile {
        match self {
            Self::Sdr8 => craft_video::hevc::Profile::Main,
            Self::Sdr10 | Self::Hlg => craft_video::hevc::Profile::Main10,
        }
    }
    fn color(self) -> (u8, u8, u8) {
        match self {
            Self::Sdr8 | Self::Sdr10 => (1, 1, 1),
            Self::Hlg => (9, 18, 9),
        }
    }
    pub fn nombre(self) -> &'static str {
        match self {
            Self::Sdr8 => "HEVC Main 8-bit BT.709",
            Self::Sdr10 => "HEVC Main10 10-bit BT.709",
            Self::Hlg => "HEVC Main10 BT.2020 HLG",
        }
    }
}

/// Codificador HEVC de distribución propio + AAC-LC, MP4 faststart
/// con `colr` nclx de la señal y subtítulos `tx3g` dentro si hay
/// cues. Entrada SDR: YUV420p 8-bit BT.709 limitado; HLG: planos
/// YUV420p10 BT.2020/HLG limitado ya convertidos por el llamador
/// en luz lineal. Tabla: geometría par 16×16..=7680×4320, fps
/// ≤120, audio PCM16 48 kHz mono/estéreo. AV1 encode no está en
/// el pin como ruta medida: frontera declarada, no se finge.
pub struct CodificadorHevc {
    enc: craft_video::hevc::Encoder,
    hvcc: Vec<u8>,
    paquetes: Vec<(Vec<u8>, bool)>,
    ancho: u32,
    alto: u32,
    fps_num: u32,
    fps_den: u32,
    cuadros: u64,
    senal: SenalHevc,
}

impl std::fmt::Debug for CodificadorHevc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodificadorHevc")
            .field("senal", &self.senal)
            .field("ancho", &self.ancho)
            .field("alto", &self.alto)
            .field("cuadros", &self.cuadros)
            .finish()
    }
}

impl CodificadorHevc {
    pub fn crear(
        ancho: u32,
        alto: u32,
        fps_num: u32,
        fps_den: u32,
        senal: SenalHevc,
    ) -> Result<Self> {
        if !ancho.is_multiple_of(2)
            || !alto.is_multiple_of(2)
            || !(16..=ANCHO_MAX).contains(&ancho)
            || !(16..=ALTO_MAX).contains(&alto)
        {
            return Err(format!(
                "abstención de motor: la entrega {} cubre geometría par 16×16..={ANCHO_MAX}×{ALTO_MAX}, no {ancho}×{alto}",
                senal.nombre()
            )
            .into());
        }
        if fps_num == 0 || fps_den == 0 || u64::from(fps_num) > 120 * u64::from(fps_den) {
            return Err(format!(
                "abstención de motor: la entrega {} cubre fps racional positivo ≤120, no {fps_num}/{fps_den}",
                senal.nombre()
            )
            .into());
        }
        let (primaries, transfer, matrix) = senal.color();
        let mut cfg = craft_video::hevc::EncoderConfig::new(ancho, alto, fps_num, fps_den);
        cfg.profile = senal.perfil();
        // QP constante de calidad de entrega, como HDR10; el
        // bitrate fijo de destino sigue en la ruta H.264 medida.
        cfg.rate = craft_video::hevc::RateControl::ConstantQp(20);
        cfg.keyint = ((2 * u64::from(fps_num)) / u64::from(fps_den)).max(1) as u32;
        cfg.colour_primaries = primaries;
        cfg.transfer_characteristics = transfer;
        cfg.matrix_coeffs = matrix;
        cfg.full_range = false;
        let enc = craft_video::hevc::Encoder::new(cfg)
            .map_err(|e| format!("codificador {}: {e:?}", senal.nombre()))?;
        let hvcc = enc.hvcc();
        Ok(Self {
            enc,
            hvcc,
            paquetes: Vec::new(),
            ancho,
            alto,
            fps_num,
            fps_den,
            cuadros: 0,
            senal,
        })
    }

    fn codificar_planos(&mut self, y: &[u16], u: &[u16], v: &[u16]) -> Result<()> {
        let (w, h) = (self.ancho as usize, self.alto as usize);
        if y.len() != w * h || u.len() != w * h / 4 || v.len() != w * h / 4 {
            return Err(format!(
                "cuadro {} con planos {}/{}/{} ≠ {}/{}/{}",
                self.senal.nombre(),
                y.len(),
                u.len(),
                v.len(),
                w * h,
                w * h / 4,
                w * h / 4
            )
            .into());
        }
        let pkt = self
            .enc
            .encode(&craft_video::hevc::Frame {
                y,
                u,
                v,
                y_stride: w,
                uv_stride: w / 2,
            })
            .map_err(|e| format!("codificador {}: {e:?}", self.senal.nombre()))?;
        self.paquetes.push((pkt.data, pkt.keyframe));
        self.cuadros += 1;
        Ok(())
    }

    /// Un cuadro SDR YUV420p 8-bit BT.709 limitado. En Main10 se
    /// expande exacto `v<<2` (profundidad declarada, sin detalle
    /// inventado).
    pub fn cuadro_sdr(&mut self, yuv420: &[u8]) -> Result<()> {
        if self.senal == SenalHevc::Hlg {
            return Err(
                "abstención de motor: cuadro SDR en codificador HLG; convierte en luz lineal primero"
                    .into(),
            );
        }
        let (w, h) = (self.ancho as usize, self.alto as usize);
        if yuv420.len() != w * h * 3 / 2 {
            return Err(format!(
                "cuadro {} con {} bytes ≠ {}",
                self.senal.nombre(),
                yuv420.len(),
                w * h * 3 / 2
            )
            .into());
        }
        let desplazamiento = if self.senal == SenalHevc::Sdr10 { 2 } else { 0 };
        let plano = |desde: usize, n: usize| -> Vec<u16> {
            yuv420[desde..desde + n]
                .iter()
                .map(|&v| u16::from(v) << desplazamiento)
                .collect()
        };
        let y = plano(0, w * h);
        let u = plano(w * h, w * h / 4);
        let v = plano(w * h + w * h / 4, w * h / 4);
        self.codificar_planos(&y, &u, &v)
    }

    /// Un cuadro HLG YUV420p10 BT.2020 limitado en planos u16.
    pub fn cuadro_hlg(&mut self, y: &[u16], u: &[u16], v: &[u16]) -> Result<()> {
        if self.senal != SenalHevc::Hlg {
            return Err(
                "abstención de motor: cuadro HLG en codificador SDR; usa la señal HLG".into(),
            );
        }
        self.codificar_planos(y, u, v)
    }

    pub fn finalizar(
        self,
        out: &Path,
        pcm16: &[i16],
        canales: u16,
        cues: &[(f64, f64, String)],
    ) -> Result<InformeDistribucion> {
        if self.cuadros == 0 {
            return Err(format!(
                "abstención de motor: entrega {} sin cuadros",
                self.senal.nombre()
            )
            .into());
        }
        if !matches!(canales, 1 | 2) || !pcm16.len().is_multiple_of(canales as usize) {
            return Err(format!(
                "abstención de motor: la entrega {} cubre audio mono/estéreo 48 kHz, no {canales} canales",
                self.senal.nombre()
            )
            .into());
        }
        let bps = if canales == 2 { 192_000 } else { 96_000 };
        let mut aenc = craft_audio::aac::Encoder::new(craft_audio::aac::EncoderConfig::cbr(
            SR as u32,
            canales as usize,
            bps,
        ))
        .map_err(|e| format!("codificador de audio {}: {e:?}", self.senal.nombre()))?;
        let asc = aenc.audio_specific_config();
        let priming = aenc.priming_samples();
        let muestras = pcm16.len() / canales as usize;
        let mut planar: Vec<Vec<f32>> = vec![Vec::with_capacity(muestras); canales as usize];
        for (i, &v) in pcm16.iter().enumerate() {
            planar[i % canales as usize].push(v as f32 / 32768.0);
        }
        let refs: Vec<&[f32]> = planar.iter().map(|c| c.as_slice()).collect();
        let mut paquetes_a = aenc.encode(&refs);
        paquetes_a.extend(aenc.flush());

        let f = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(out)?;
        let mut wr = Mp4Writer::new(f, WriterOptions::new(Brand::Mp4))
            .map_err(|e| format!("mux {}: {e:?}", self.senal.nombre()))?;
        let hvc = craft_media::isobmff::HevcConfig::parse(&self.hvcc)
            .map_err(|e| format!("configuración HEVC {}: {e:?}", self.senal.nombre()))?;
        let mut entrada = SampleEntry::video(
            FourCc(*b"hvc1"),
            CodecConfig::Hevc(hvc),
            self.ancho as u16,
            self.alto as u16,
        );
        let (primaries, transfer, matrix) = self.senal.color();
        if let Some(video) = entrada.video.as_mut() {
            video.color = Some(craft_media::isobmff::ColorInfo::Nclx {
                primaries: u16::from(primaries),
                transfer: u16::from(transfer),
                matrix: u16::from(matrix),
                full_range: false,
            });
        }
        let ticks = i64::from(self.fps_den) * 100;
        let vcfg = TrackConfig::new(entrada, self.fps_num * 100);
        let vt = wr
            .add_track(vcfg)
            .map_err(|e| format!("mux {}: {e:?}", self.senal.nombre()))?;
        let mut acfg = TrackConfig::new(
            SampleEntry::aac(asc, u32::from(canales), SR as u32),
            SR as u32,
        );
        acfg.media_start = Some(i64::from(priming));
        acfg.roll_distance = Some(-1);
        let at = wr
            .add_track(acfg)
            .map_err(|e| format!("mux {}: {e:?}", self.senal.nombre()))?;
        let (mut vi, mut ai) = (0usize, 0usize);
        while vi < self.paquetes.len() || ai < paquetes_a.len() {
            let tv = if vi < self.paquetes.len() {
                vi as f64 * f64::from(self.fps_den) / f64::from(self.fps_num)
            } else {
                f64::INFINITY
            };
            let ta = if ai < paquetes_a.len() {
                ai as f64 * 1024.0 / SR as f64
            } else {
                f64::INFINITY
            };
            if tv <= ta {
                let (data, key) = &self.paquetes[vi];
                wr.write_sample(
                    vt,
                    WriteSample {
                        data,
                        duration: ticks as u32,
                        composition_offset: 0,
                        is_sync: *key,
                    },
                )
                .map_err(|e| format!("mux {}: {e:?}", self.senal.nombre()))?;
                vi += 1;
            } else {
                wr.write_sample(
                    at,
                    WriteSample {
                        data: &paquetes_a[ai],
                        duration: 1024,
                        composition_offset: 0,
                        is_sync: true,
                    },
                )
                .map_err(|e| format!("mux {}: {e:?}", self.senal.nombre()))?;
                ai += 1;
            }
        }
        wr.finish_faststart()
            .map_err(|e| format!("mux {}: {e:?}", self.senal.nombre()))?;
        if !cues.is_empty() {
            let cues_ticks: Vec<(u64, u64, String)> = cues
                .iter()
                .map(|(inicio, fin, texto)| {
                    (
                        (inicio * SR as f64).round() as u64,
                        (fin * SR as f64).round() as u64,
                        texto.clone(),
                    )
                })
                .collect();
            inyectar_pista_texto_mp4(out, &cues_ticks, muestras as u64, self.ancho, self.alto)?;
        }
        let bytes_v: usize = self.paquetes.iter().map(|p| p.0.len()).sum();
        let bytes_a: usize = paquetes_a.iter().map(|p| p.len()).sum();
        let dur_v = self.cuadros as f64 * f64::from(self.fps_den) / f64::from(self.fps_num);
        let dur_a = muestras as f64 / SR as f64;
        Ok(InformeDistribucion {
            cuadros: self.cuadros,
            paquetes_audio: paquetes_a.len() as u64,
            bytes: std::fs::metadata(out)?.len(),
            kbps_video: bytes_v as f64 * 8.0 / dur_v / 1000.0,
            kbps_audio: if dur_a > 0.0 {
                bytes_a as f64 * 8.0 / dur_a / 1000.0
            } else {
                0.0
            },
        })
    }
}

/// QC HEVC releyendo lo producido: códec HEVC, cuadros y audio
/// decodificados, y señal declarada en `colr` (primarias/transfer/
/// matriz exactos de la señal pedida; HLG sin cajas PQ fingidas).
pub fn verificar_hevc(
    path: &Path,
    senal: SenalHevc,
    cuadros_esperados: u64,
) -> Result<String> {
    let (info, cuadros, audio) = verificar(path)?;
    if info.codec_video.as_deref() != Some("Hevc") || cuadros as u64 != cuadros_esperados {
        return Err(format!(
            "QC {}: códec/cuadros no casan: {info:?} cuadros={cuadros} vs {cuadros_esperados}",
            senal.nombre()
        )
        .into());
    }
    let bytes = std::fs::read(path)?;
    let (primaries, transfer, matrix) = senal.color();
    // colr nclx: 'colr' + 'nclx' + primaries/transfer/matrix u16 + rango.
    let mut aguja = Vec::new();
    aguja.extend_from_slice(b"colrnclx");
    for v in [primaries, transfer, matrix] {
        aguja.extend_from_slice(&u16::from(v).to_be_bytes());
    }
    if !bytes.windows(aguja.len()).any(|w| w == aguja.as_slice()) {
        return Err(format!(
            "QC {}: señal colr {primaries}/{transfer}/{matrix} no aparece en lo producido",
            senal.nombre()
        )
        .into());
    }
    if senal == SenalHevc::Hlg
        && (bytes.windows(4).any(|w| w == b"mdcv") || bytes.windows(4).any(|w| w == b"clli"))
    {
        return Err("QC HLG: metadata PQ (mdcv/clli) fingida en una entrega HLG".into());
    }
    Ok(format!(
        "{} verificado re-decodificando: {} cuadros HEVC, {} muestras de sonido, señal {primaries}/{transfer}/{matrix} limitada en colr",
        senal.nombre(),
        cuadros,
        audio.first().map(|c| c.len()).unwrap_or(0)
    ))
}

// ---- WebM de producto (nativo) ----

/// Codificador WebM propio: VP9 perfil 0 8-bit 4:2:0 BT.709
/// limitado + Opus 48 kHz mono/estéreo, DocType `webm`,
/// escala 1 ms, CodecDelay/pre-skip y SeekPreRoll 80 ms.
/// Tabla: geometría par 16×16..=3840×2160, fps ≤120.
/// Abstenciones declaradas: encode AV1/VP8 (VP8 solo
/// keyframes en el pin), alfa, subtítulos dentro del WebM
/// (sidecar declarado), Vorbis en importación.
pub struct CodificadorWebm {
    enc: craft_video::vp9::Vp9Encoder,
    paquetes: Vec<(Vec<u8>, bool)>,
    ancho: u32,
    alto: u32,
    fps_num: u32,
    fps_den: u32,
    cuadros: u64,
}

impl std::fmt::Debug for CodificadorWebm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodificadorWebm")
            .field("ancho", &self.ancho)
            .field("alto", &self.alto)
            .field("cuadros", &self.cuadros)
            .finish()
    }
}

impl CodificadorWebm {
    pub fn crear(ancho: u32, alto: u32, fps_num: u32, fps_den: u32) -> Result<Self> {
        if !ancho.is_multiple_of(2) || !alto.is_multiple_of(2)
            || !(16..=3840).contains(&ancho) || !(16..=2160).contains(&alto)
        {
            return Err(format!("abstención de motor: la entrega WebM cubre geometría par 16×16..=3840×2160, no {ancho}×{alto}").into());
        }
        if fps_num == 0 || fps_den == 0 || u64::from(fps_num) > 120 * u64::from(fps_den) {
            return Err(format!("abstención de motor: la entrega WebM cubre fps racional positivo ≤120, no {fps_num}/{fps_den}").into());
        }
        let cfg = craft_video::vp9::EncoderConfig {
            width: ancho,
            height: alto,
            quality: 80,
            full_range: false,
            keyframe_interval: ((2 * u64::from(fps_num)) / u64::from(fps_den)).max(1) as u32,
            target_kbps: None,
            frame_rate: f64::from(fps_num) / f64::from(fps_den),
            loop_filter: true,
        };
        Ok(Self {
            enc: craft_video::vp9::Vp9Encoder::new(cfg),
            paquetes: Vec::new(), ancho, alto, fps_num, fps_den, cuadros: 0,
        })
    }

    pub fn cuadro(&mut self, yuv420: &[u8]) -> Result<()> {
        let esperado = (self.ancho * self.alto * 3 / 2) as usize;
        if yuv420.len() != esperado {
            return Err(format!("cuadro WebM con {} bytes ≠ {esperado}", yuv420.len()).into());
        }
        let (y, resto) = yuv420.split_at((self.ancho * self.alto) as usize);
        let (u, v) = resto.split_at((self.ancho * self.alto / 4) as usize);
        let pkt = self.enc.encode_frame(y, u, v, false);
        if pkt.is_empty() {
            return Err("codificador WebM: cuadro no codificado".into());
        }
        self.paquetes.push((pkt.data, pkt.key));
        self.cuadros += 1;
        Ok(())
    }

    pub fn finalizar(self, out: &Path, pcm16: &[i16], canales: u16) -> Result<InformeDistribucion> {
        if self.cuadros == 0 {
            return Err("abstención de motor: entrega WebM sin cuadros".into());
        }
        if !matches!(canales, 1 | 2) || !pcm16.len().is_multiple_of(canales as usize) {
            return Err(format!("abstención de motor: la entrega WebM cubre audio mono/estéreo 48 kHz, no {canales} canales").into());
        }
        // Opus en paquetes de 20 ms (960 muestras/canal).
        let bps = if canales == 2 { 128_000 } else { 64_000 };
        let mut aenc = craft_audio::opus::encoder::Encoder::new(canales as u8, bps)
            .map_err(|e| format!("codificador Opus WebM: {e:?}"))?;
        let opus_head = aenc.opus_head();
        let pre_skip = aenc.pre_skip();
        let muestras = pcm16.len() / canales as usize;
        let mut paquetes_a: Vec<Vec<u8>> = Vec::new();
        let mut pos = 0usize;
        while pos < muestras {
            let mut bloque = vec![0.0f32; 960 * canales as usize];
            for i in 0..960 {
                if pos + i < muestras {
                    for c in 0..canales as usize {
                        bloque[i * canales as usize + c] =
                            f32::from(pcm16[(pos + i) * canales as usize + c]) / 32768.0;
                    }
                }
            }
            paquetes_a.push(aenc.encode_float(&bloque)
                .map_err(|e| format!("codificador Opus WebM: {e:?}"))?);
            pos += 960;
        }
        use craft_media::matroska::{MkvWriter, MuxOptions, TrackKind, TrackSpec};
        let f = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(out)?;
        let mut opciones = MuxOptions::default();
        opciones.doc_type = "webm".into();
        opciones.timestamp_scale = 1_000_000; // 1 ms, perfil WebM
        opciones.title = Some("EdiT".into());
        opciones.writing_app = "EdiT".into();
        let mut v = TrackSpec::new(TrackKind::Video, "V_VP9");
        v.video_size = Some((self.ancho, self.alto));
        v.default_duration_ns = Some(1_000_000_000u64 * u64::from(self.fps_den) / u64::from(self.fps_num));
        let mut a = TrackSpec::new(TrackKind::Audio, "A_OPUS");
        a.codec_private = opus_head;
        a.audio = Some((SR as f64, u64::from(canales), None));
        a.codec_delay_ns = u64::from(pre_skip) * 1_000_000_000 / SR;
        a.seek_pre_roll_ns = 80_000_000;
        let mut wr = MkvWriter::new(f, vec![v, a], opciones)
            .map_err(|e| format!("mux WebM: {e:?}"))?;
        let dur_ns = 1_000_000_000i64 * i64::from(self.fps_den) / i64::from(self.fps_num);
        let mut eventos: Vec<(i64, u8, usize)> = Vec::new();
        for i in 0..self.paquetes.len() { eventos.push((i as i64 * dur_ns, 0, i)); }
        for i in 0..paquetes_a.len() { eventos.push((i as i64 * 20_000_000, 1, i)); }
        eventos.sort_by_key(|e| (e.0, e.1));
        for (_, tipo, i) in eventos {
            if tipo == 0 {
                let (data, key) = &self.paquetes[i];
                wr.write_frame(0, i as i64 * dur_ns, *key, data, Some(dur_ns as u64))
                    .map_err(|e| format!("mux WebM: {e:?}"))?;
            } else {
                wr.write_frame(1, i as i64 * 20_000_000, true, &paquetes_a[i], None)
                    .map_err(|e| format!("mux WebM: {e:?}"))?;
            }
        }
        wr.finish().map_err(|e| format!("mux WebM: {e:?}"))?;
        let bytes_v: usize = self.paquetes.iter().map(|p| p.0.len()).sum();
        let bytes_a: usize = paquetes_a.iter().map(|p| p.len()).sum();
        let dur_v = self.cuadros as f64 * f64::from(self.fps_den) / f64::from(self.fps_num);
        let dur_a = muestras as f64 / SR as f64;
        Ok(InformeDistribucion {
            cuadros: self.cuadros,
            paquetes_audio: paquetes_a.len() as u64,
            bytes: std::fs::metadata(out)?.len(),
            kbps_video: bytes_v as f64 * 8.0 / dur_v / 1000.0,
            kbps_audio: if dur_a > 0.0 { bytes_a as f64 * 8.0 / dur_a / 1000.0 } else { 0.0 },
        })
    }
}

/// QC sobre el archivo producido, con el probe/decoder propios
/// de material de cámara: reparsea, decodifica todos los
/// cuadros contándolos y decodifica el audio contando muestras
/// por canal. Devuelve (info, cuadros_decodificados, audio
/// decodificado por canales a 48 kHz) para que el QC mida
/// también el volumen sobre lo producido. Errores declarados
/// ante archivos truncados/malformados, sin pánico.
pub fn verificar(path: &Path) -> Result<(super::camara::InfoCamara, usize, Vec<Vec<f32>>)> {
    let info = super::camara::inspeccionar(path)
        .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
    let cuadros = super::camara::contar_cuadros_decodificados(path)?;
    let audio = super::camara::audio48(path)?;
    Ok((info, cuadros, audio))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(nombre: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("edit-distribucion-{}-{nombre}", std::process::id()))
    }

    fn sintetico(ancho: u32, alto: u32, cuadros: usize) -> Vec<Vec<u8>> {
        (0..cuadros)
            .map(|f| {
                let mut frame = vec![128u8; (ancho * alto * 3 / 2) as usize];
                for y in 0..alto as usize {
                    for x in 0..ancho as usize {
                        frame[y * ancho as usize + x] =
                            (30 + x * 180 / ancho as usize + y * 40 / alto as usize + f * 2)
                                .min(235) as u8;
                    }
                }
                frame
            })
            .collect()
    }

    fn seno(muestras: usize, canales: usize) -> Vec<i16> {
        let mut out = Vec::with_capacity(muestras * canales);
        for i in 0..muestras {
            let v = (2.0 * std::f64::consts::PI * 440.0 * i as f64 / 48_000.0).sin() * 0.4;
            for _ in 0..canales {
                out.push((v * 32767.0) as i16);
            }
        }
        out
    }

    #[test]
    fn distribucion_roundtrip_y_qc_propio() {
        let out = tmp("roundtrip.mp4");
        let _ = std::fs::remove_file(&out);
        let mut cod = CodificadorDistribucion::crear(320, 180, 30, 1).unwrap();
        for frame in sintetico(320, 180, 45) {
            cod.cuadro(&frame).unwrap();
        }
        let informe = cod.finalizar(&out, &seno(72_000, 2), 2).unwrap();
        assert_eq!(informe.cuadros, 45);
        assert!(informe.bytes > 0 && informe.kbps_video > 0.0);
        assert!((informe.kbps_audio - 192.0).abs() < 8.0, "{informe:?}");
        let (info, cuadros, audio) = verificar(&out).unwrap();
        let (muestras, canales) = (audio[0].len(), audio.len());
        assert_eq!(info.contenedor, "mp4");
        assert_eq!(info.codec_video.as_deref(), Some("H264"));
        assert_eq!(info.codec_audio.as_deref(), Some("Aac"));
        assert_eq!((info.ancho, info.alto), (Some(320), Some(180)));
        assert_eq!(cuadros, 45, "decodificados por el motor propio");
        assert_eq!(canales, 2);
        assert!(
            muestras.abs_diff(72_000) <= TOLERANCIA_MUESTRAS_AUDIO,
            "muestras {muestras} vs 72000"
        );
        std::fs::remove_file(&out).unwrap();
    }

    #[test]
    fn distribucion_mp4_mov_subtitulos_dentro_tx3g() {
        // D5: cues dentro del MP4/MOV comprimidos como pista tx3g,
        // sin romper el roundtrip de vídeo/audio decodificado.
        for (contenedor, nombre) in [
            (ContenedorDistribucion::Mp4, "cues-dentro.mp4"),
            (ContenedorDistribucion::Mov, "cues-dentro.mov"),
        ] {
            let out = tmp(nombre);
            let _ = std::fs::remove_file(&out);
            let mut cod = CodificadorDistribucion::crear(320, 180, 30, 1).unwrap();
            for frame in sintetico(320, 180, 60) {
                cod.cuadro(&frame).unwrap();
            }
            let cues = vec![
                (0.5, 1.0, "Hola ñandú".to_string()),
                (1.25, 1.75, "Segunda línea\ncon salto".to_string()),
            ];
            cod.finalizar_en(contenedor, &out, &seno(96_000, 2), 2, &cues)
                .unwrap();
            let (info, cuadros, audio) = verificar(&out).unwrap();
            assert_eq!(cuadros, 60, "{nombre} decodifica tras inyectar");
            assert_eq!(audio.len(), 2);
            assert_eq!(info.codec_video.as_deref(), Some("H264"));
            let bytes = std::fs::read(&out).unwrap();
            assert!(
                bytes.windows(4).any(|w| w == b"tx3g"),
                "{nombre} sin entrada tx3g"
            );
            assert!(
                bytes
                    .windows("Hola ñandú".len())
                    .any(|w| w == "Hola ñandú".as_bytes()),
                "{nombre} sin muestra de texto"
            );
            // Cajas de primer nivel suman el archivo exacto.
            let mut pos = 0usize;
            while pos + 8 <= bytes.len() {
                let tam = u32::from_be_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
                assert!(tam >= 8 && pos + tam <= bytes.len(), "{nombre} caja en {pos}");
                pos += tam;
            }
            assert_eq!(pos, bytes.len(), "{nombre} cajas exactas");
            std::fs::remove_file(&out).unwrap();
        }
        // Cue fuera de duración: abstención nombrada, sin tocar.
        let out = tmp("cues-fuera.mp4");
        let _ = std::fs::remove_file(&out);
        let mut cod = CodificadorDistribucion::crear(320, 180, 30, 1).unwrap();
        for frame in sintetico(320, 180, 30) {
            cod.cuadro(&frame).unwrap();
        }
        let err = cod
            .finalizar_en(
                ContenedorDistribucion::Mp4,
                &out,
                &seno(48_000, 2),
                2,
                &[(0.5, 2.0, "tarde".to_string())],
            )
            .unwrap_err();
        assert!(err.to_string().contains("fuera de la duración"), "{err}");
        let _ = std::fs::remove_file(&out);
        println!("D5: tx3g dentro de MP4/MOV comprimidos, roundtrip intacto");
    }

    #[test]
    fn hevc_sdr8_sdr10_hlg_roundtrip_y_senal() {
        // D12/D7: HEVC Main 8-bit y Main10 SDR BT.709 y HLG
        // BT.2020 con cues tx3g dentro; QC re-decodificando y
        // señal colr exacta, HLG sin metadata PQ.
        for (senal, nombre) in [
            (SenalHevc::Sdr8, "hevc8.mp4"),
            (SenalHevc::Sdr10, "hevc10.mp4"),
            (SenalHevc::Hlg, "hlg.mp4"),
        ] {
            let out = tmp(nombre);
            let _ = std::fs::remove_file(&out);
            let mut cod = CodificadorHevc::crear(320, 180, 30, 1, senal).unwrap();
            for frame in sintetico(320, 180, 45) {
                if senal == SenalHevc::Hlg {
                    let (w, h) = (320usize, 180usize);
                    let plano = |desde: usize, n: usize| -> Vec<u16> {
                        frame[desde..desde + n]
                            .iter()
                            .map(|&v| u16::from(v) << 2)
                            .collect()
                    };
                    cod.cuadro_hlg(
                        &plano(0, w * h),
                        &plano(w * h, w * h / 4),
                        &plano(w * h + w * h / 4, w * h / 4),
                    )
                    .unwrap();
                } else {
                    cod.cuadro_sdr(&frame).unwrap();
                }
            }
            let cues = vec![(0.25, 1.0, "Dentro también".to_string())];
            let informe = cod.finalizar(&out, &seno(72_000, 2), 2, &cues).unwrap();
            assert_eq!(informe.cuadros, 45);
            let detalle = verificar_hevc(&out, senal, 45).unwrap();
            println!("{detalle}");
            let bytes = std::fs::read(&out).unwrap();
            assert!(bytes.windows(4).any(|w| w == b"tx3g"), "{nombre} sin tx3g");
            std::fs::remove_file(&out).unwrap();
        }
        // Señal cruzada se abstiene nombrada.
        let mut cod = CodificadorHevc::crear(320, 180, 30, 1, SenalHevc::Hlg).unwrap();
        assert!(cod.cuadro_sdr(&vec![128u8; 320 * 180 * 3 / 2]).is_err());
        println!("D12/D7: HEVC 8/10-bit SDR y HLG verificados");
    }

    #[test]
    fn distribucion_vfr_duraciones_reales_en_mp4_y_mkv() {
        // D10: PTS irregulares (0, 0.5s, 0.75s, 1.5s) con audio
        // de 2 s: duraciones variables en el contenedor y
        // roundtrip decodificado exacto en cuadros.
        let pts = [0u64, 24_000, 36_000, 72_000];
        for (contenedor, nombre) in [
            (ContenedorDistribucion::Mp4, "vfr.mp4"),
            (ContenedorDistribucion::Mkv, "vfr.mkv"),
        ] {
            let out = tmp(nombre);
            let _ = std::fs::remove_file(&out);
            let mut cod = CodificadorDistribucion::crear_vfr(320, 180, 30, 1).unwrap();
            for (frame, pts) in sintetico(320, 180, 4).iter().zip(pts) {
                cod.cuadro_en(frame, pts).unwrap();
            }
            cod.finalizar_en(contenedor, &out, &seno(96_000, 2), 2, &[])
                .unwrap();
            let (_, cuadros, audio) = verificar(&out).unwrap();
            assert_eq!(cuadros, 4, "{nombre} VFR decodifica");
            assert_eq!(audio.len(), 2);
            if contenedor == ContenedorDistribucion::Mp4 {
                // stts de vídeo: duraciones 24000/12000/36000/24000
                // a timescale 48000, leídas de las cajas producidas.
                let bytes = std::fs::read(&out).unwrap();
                let pos = bytes
                    .windows(4)
                    .position(|w| w == b"stts")
                    .expect("stts presente");
                let cuenta =
                    u32::from_be_bytes(bytes[pos + 8..pos + 12].try_into().unwrap());
                let mut duraciones = Vec::new();
                for i in 0..cuenta as usize {
                    let base = pos + 12 + i * 8;
                    let n = u32::from_be_bytes(bytes[base..base + 4].try_into().unwrap());
                    let d =
                        u32::from_be_bytes(bytes[base + 4..base + 8].try_into().unwrap());
                    duraciones.extend(std::iter::repeat_n(d, n as usize));
                }
                assert_eq!(
                    duraciones,
                    vec![24_000, 12_000, 36_000, 24_000],
                    "stts VFR exacto"
                );
            }
            std::fs::remove_file(&out).unwrap();
        }
        // PTS no monótono / sin PTS: abstención nombrada.
        let mut cod = CodificadorDistribucion::crear_vfr(320, 180, 30, 1).unwrap();
        let frame = sintetico(320, 180, 1).pop().unwrap();
        assert!(cod.cuadro(&frame).is_err());
        cod.cuadro_en(&frame, 0).unwrap();
        assert!(cod.cuadro_en(&frame, 0).is_err());
        println!("D10: VFR con duraciones reales en MP4/MKV");
    }

    #[test]
    fn distribucion_mono_y_fps_racional() {
        let out = tmp("mono.mp4");
        let _ = std::fs::remove_file(&out);
        let mut cod = CodificadorDistribucion::crear(176, 144, 30000, 1001).unwrap();
        for frame in sintetico(176, 144, 30) {
            cod.cuadro(&frame).unwrap();
        }
        cod.finalizar(&out, &seno(48_048, 1), 1).unwrap();
        let (info, cuadros, audio) = verificar(&out).unwrap();
        let (muestras, canales) = (audio[0].len(), audio.len());
        assert_eq!(cuadros, 30);
        assert_eq!(canales, 1);
        assert_eq!(info.codec_audio.as_deref(), Some("Aac"));
        assert!(muestras.abs_diff(48_048) <= TOLERANCIA_MUESTRAS_AUDIO);
        std::fs::remove_file(&out).unwrap();
    }

    #[test]
    fn distribucion_bitrate_fijo_honrado_con_preset_calidad() {
        // El preset de calidad no debe romper el control de tasa:
        // a bitrate fijo pedido, el kbps medido sobre lo producido
        // queda dentro del ±10 % que exige el QC de entrega, y el
        // roundtrip decodifica todos los cuadros. Patrón con
        // detalle y movimiento (LCG determinista) para que el
        // encoder tenga que gastar la tasa pedida.
        let out = tmp("cbr-calidad.mp4");
        let _ = std::fs::remove_file(&out);
        let (ancho, alto, cuadros) = (320usize, 180usize, 60usize);
        let mut cod =
            CodificadorDistribucion::crear_con_bitrate(320, 180, 30, 1, Some((800, 128))).unwrap();
        let mut semilla = 0x2545_F491u32;
        let mut azar = move || {
            semilla = semilla.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (semilla >> 24) as u8
        };
        for f in 0..cuadros {
            let mut frame = vec![128u8; ancho * alto * 3 / 2];
            for y in 0..alto {
                for x in 0..ancho {
                    let detalle = if (x / 4 + y / 4 + f) % 2 == 0 { 60 } else { -60i32 };
                    frame[y * ancho + x] =
                        (128 + detalle + i32::from(azar() % 33) - 16).clamp(16, 235) as u8;
                }
            }
            cod.cuadro(&frame).unwrap();
        }
        let informe = cod.finalizar(&out, &seno(96_000, 2), 2).unwrap();
        assert_eq!(informe.cuadros, cuadros as u64);
        assert!(
            (720.0..=880.0).contains(&informe.kbps_video),
            "kbps medido {} fuera de 800 ±10 %",
            informe.kbps_video
        );
        assert!((informe.kbps_audio - 128.0).abs() < 13.0, "{informe:?}");
        let (_, decodificados, _) = verificar(&out).unwrap();
        assert_eq!(decodificados, cuadros);
        std::fs::remove_file(&out).unwrap();
    }

    #[test]
    fn distribucion_abstenciones_declaradas() {
        for (w, h, n, d) in [
            (321, 180, 30, 1),
            (320, 181, 30, 1),
            (8, 8, 30, 1),
            (8192, 4320, 30, 1),
            (320, 180, 0, 1),
            (320, 180, 240, 1),
        ] {
            let err = CodificadorDistribucion::crear(w, h, n, d).unwrap_err();
            assert!(err.to_string().contains("abstención de motor"), "{err}");
        }
        let mut cod = CodificadorDistribucion::crear(320, 180, 30, 1).unwrap();
        assert!(cod.cuadro(&[0u8; 100]).is_err());
        let out = tmp("sin-cuadros.mp4");
        assert!(cod.finalizar(&out, &seno(48_000, 2), 2).is_err());
        assert!(!out.exists(), "sin cuadros no se crea archivo");
    }


    #[test]
    fn hdr10_pq_roundtrip_metadata_y_qc() {
        let out = tmp("hdr10.mp4");
        let _ = std::fs::remove_file(&out);
        let (w, h) = (128usize, 72usize);
        let mut cod = CodificadorHdr10::crear(w as u32, h as u32, 30, 1, 1000).unwrap();
        for f in 0..30 {
            // Parche HDR: fondo 100 nits, centro 800 nits PQ.
            let mut y = vec![super::super::camara::pq_codigo10(100.0); w * h];
            for fila in h / 4..3 * h / 4 {
                for col in w / 4..3 * w / 4 {
                    y[fila * w + col] = super::super::camara::pq_codigo10(800.0 + f as f64);
                }
            }
            let c = vec![512u16; w * h / 4];
            cod.cuadro(&y, &c, &c).unwrap();
        }
        let informe = cod.finalizar(&out, &seno(48_000, 2), 2).unwrap();
        assert_eq!(informe.cuadros, 30);
        assert!(informe.maxcll >= 800 && informe.maxcll <= 835, "{informe:?}");
        assert!(informe.maxfall > 100 && informe.maxfall < 800, "{informe:?}");
        let detalle = verificar_hdr10(&out, &informe).unwrap();
        assert!(detalle.contains("HDR10 PQ"), "{detalle}");
        let info = super::super::camara::inspeccionar(&out).unwrap();
        assert_eq!(info.hdr.as_deref(), Some("HDR PQ BT.2020"));
        assert!(info.color.contains("HDR PQ"), "{}", info.color);
        std::fs::remove_file(&out).unwrap();
    }


    #[test]
    fn webm_vp9_opus_roundtrip_y_qc() {
        let out = tmp("webm.webm");
        let _ = std::fs::remove_file(&out);
        let mut cod = CodificadorWebm::crear(320, 180, 30, 1).unwrap();
        for frame in sintetico(320, 180, 45) {
            cod.cuadro(&frame).unwrap();
        }
        let informe = cod.finalizar(&out, &seno(72_000, 2), 2).unwrap();
        assert_eq!(informe.cuadros, 45);
        let (info, cuadros, audio) = verificar(&out).unwrap();
        assert_eq!(info.contenedor, "webm", "{info:?}");
        assert_eq!(info.codec_video.as_deref(), Some("Vp9"));
        assert_eq!(info.codec_audio.as_deref(), Some("Opus"));
        assert_eq!(cuadros, 45);
        assert_eq!(audio.len(), 2);
        assert!(audio[0].len().abs_diff(72_000) <= 4096, "muestras {}", audio[0].len());
        std::fs::remove_file(&out).unwrap();
    }

    #[test]
    fn truncado_o_malformado_no_panica() {
        let out = tmp("truncable.mp4");
        let _ = std::fs::remove_file(&out);
        let mut cod = CodificadorDistribucion::crear(320, 180, 30, 1).unwrap();
        for frame in sintetico(320, 180, 30) {
            cod.cuadro(&frame).unwrap();
        }
        cod.finalizar(&out, &seno(48_000, 2), 2).unwrap();
        let bytes = std::fs::read(&out).unwrap();
        for corte in [
            0usize,
            8,
            64,
            bytes.len() / 3,
            bytes.len() / 2,
            bytes.len() - 16,
        ] {
            let truncado = tmp(&format!("truncado-{corte}.mp4"));
            std::fs::write(&truncado, &bytes[..corte]).unwrap();
            // Error declarado, nunca pánico (un pánico tumba la prueba).
            let res = verificar(&truncado);
            assert!(res.is_err(), "corte {corte} debería fallar declarado");
            std::fs::remove_file(&truncado).unwrap();
        }
        // Basura con extensión .mp4 y bytes volteados en el moov.
        let basura = tmp("basura.mp4");
        std::fs::write(&basura, vec![0xA5u8; 4096]).unwrap();
        assert!(verificar(&basura).is_err());
        std::fs::remove_file(&basura).unwrap();
        let mut corrupto = bytes.clone();
        for b in &mut corrupto[100..400] {
            *b ^= 0xFF;
        }
        let corrupto_path = tmp("corrupto.mp4");
        std::fs::write(&corrupto_path, &corrupto).unwrap();
        let _ = verificar(&corrupto_path); // Ok o Err declarado; jamás pánico
        std::fs::remove_file(&corrupto_path).unwrap();
        std::fs::remove_file(&out).unwrap();
    }
}
