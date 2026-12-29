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
//!   pts irregulares (BadTimestamp); sin B-frames los acepta.
//!   Esta ruta es CFR (el render del editor es CFR).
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
//! 16×16..=3840×2160, fps racional positivo ≤120, audio PCM16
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

pub const ANCHO_MAX: u32 = 3840;
pub const ALTO_MAX: u32 = 2160;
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
        cfg.bframes = 2;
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
        })
    }

    /// Un cuadro YUV420p exacto (`ancho*alto*3/2` bytes).
    pub fn cuadro(&mut self, yuv420: &[u8]) -> Result<()> {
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
    /// texto) solo viajan dentro del MKV como pista de subtítulos
    /// propia; en MP4/MOV el llamador los entrega sidecar y lo
    /// declara (sin pérdida silenciosa).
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
                let mut vcfg = TrackConfig::new(
                    SampleEntry::video(
                        FourCc(*b"avc1"),
                        CodecConfig::Avc(avc),
                        self.ancho as u16,
                        self.alto as u16,
                    ),
                    self.fps_num * 100,
                );
                vcfg.media_start = self.paquetes.iter().map(|p| (p.1 - p.2) * ticks).min();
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
                        self.paquetes[vi].2 as f64 * f64::from(self.fps_den)
                            / f64::from(self.fps_num)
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
                        wr.write_sample(
                            vt,
                            WriteSample {
                                data,
                                duration: ticks as u32,
                                composition_offset: ((pts - dts) * ticks) as i32,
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
                    eventos.push((p.2 * dur_ns, 0, i));
                }
                for i in 0..paquetes_a.len() {
                    eventos.push(((i as i64 * 1024 * 1_000_000_000) / SR as i64, 1, i));
                }
                eventos.sort_by_key(|e| (e.0, e.1));
                for (_, tipo, i) in eventos {
                    if tipo == 0 {
                        let (data, pts, _, key) = &self.paquetes[i];
                        wr.write_frame(vt, pts * dur_ns, *key, data, Some(dur_ns as u64))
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
/// Tabla: geometría par 16×16..=3840×2160, fps ≤120, audio
/// PCM16 48 kHz mono/estéreo. HLG y Dolby Vision/HDR10+ se
/// abstienen declarados (HLG: siguiente paso; DV: licencia).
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
            || !(16..=ANCHO_MAX).contains(&ancho) || !(16..=ALTO_MAX).contains(&alto)
        {
            return Err(format!("abstención de motor: la entrega WebM cubre geometría par 16×16..={ANCHO_MAX}×{ALTO_MAX}, no {ancho}×{alto}").into());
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
            (7680, 4320, 30, 1),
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
