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
//!
//! Tabla declarada de esta ruta (fuera de ella, abstención con
//! motivo antes de crear el archivo): geometría par
//! 16×16..=3840×2160, fps racional positivo ≤120, audio PCM16
//! 48 kHz mono o estéreo. Calidad de entrega: CRF 20
//! equilibrado (un paso sobre lo medido a CRF 23) y AAC-LC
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
        cfg.preset = Preset::Balanced;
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
