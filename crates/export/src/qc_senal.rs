//! QC de señal sobre lo producido (apartado 14): negros,
//! congelados, clipping de imagen y de sonido, silencio, DC,
//! discontinuidades y sincronía A/V, medidos en flujo sobre el
//! máster Y4M+WAV del que deriva cada preset (declarado en el
//! informe: no es re-decodificación del comprimido, cuyo QC de
//! contenedor/bitrate vive en `entrega_preset`).
//!
//! Todo defecto es un rango medido con su umbral declarado;
//! nada se infiere: un corte editorial aparece como evento de
//! discontinuidad visual, no como defecto, porque cortar es
//! intención; defecto es negro/congelado/clipping/silencio/DC/
//! salto de audio/desfase A/V fuera de umbral.

use serde::Serialize;

/// Umbrales declarados del QC de señal. Cambiarlos es cambiar
/// el contrato: quedan escritos en cada informe.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct UmbralesQcSenal {
    /// Luma media (0..=255) bajo la que un cuadro es negro.
    pub negro_luma_media: f64,
    /// Cuadros negros seguidos que ya son defecto (un fundido
    /// corto a negro puede ser intención; se registra igual).
    pub negro_min_cuadros: u64,
    /// Diferencia media de luma entre cuadros bajo la que el
    /// cuadro cuenta como congelado (0 = idéntico).
    pub congelado_dif_media: f64,
    pub congelado_min_cuadros: u64,
    /// Fracción de píxeles con Y<=16 o Y>=235 (rango limitado
    /// aplastado) que ya es clipping de imagen.
    pub clipping_imagen_frac: f64,
    /// Cuadros seguidos con clipping que ya son defecto (un
    /// fundido de entrada de 1 cuadro es intención, no defecto).
    pub clipping_imagen_min_cuadros: u64,
    /// Muestras seguidas a fondo de escala que son clipping.
    pub clipping_audio_min_muestras: u64,
    /// RMS (0..=1) bajo el que una ventana de 100 ms es silencio.
    pub silencio_rms: f64,
    pub silencio_min_ms: u64,
    /// |media| del PCM (0..=1) sobre la que hay DC.
    pub dc_max: f64,
    /// Salto entre muestras consecutivas (0..=1) que es
    /// discontinuidad de audio (click), por canal.
    pub salto_audio: f64,
    /// Diferencia media de luma que marca evento de corte.
    pub corte_dif_media: f64,
    /// Desfase duración vídeo vs audio tolerado, ms.
    pub sync_max_ms: f64,
}

impl Default for UmbralesQcSenal {
    fn default() -> Self {
        Self {
            negro_luma_media: 20.0,
            negro_min_cuadros: 3,
            congelado_dif_media: 0.01,
            congelado_min_cuadros: 15,
            clipping_imagen_frac: 0.20,
            clipping_imagen_min_cuadros: 3,
            clipping_audio_min_muestras: 3,
            silencio_rms: 0.001,
            silencio_min_ms: 500,
            dc_max: 0.01,
            salto_audio: 0.5,
            corte_dif_media: 25.0,
            sync_max_ms: 40.0,
        }
    }
}

/// Rango medido [inicio, fin) en cuadros o muestras según `tipo`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HallazgoQc {
    pub tipo: &'static str,
    pub inicio: u64,
    pub fin: u64,
    pub detalle: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InformeQcSenal {
    /// Sobre qué se midió, sin fingir otra cosa.
    pub base: &'static str,
    pub umbrales: UmbralesQcSenal,
    pub cuadros: u64,
    pub muestras: u64,
    pub canales: u16,
    /// Duración vídeo (cuadros/fps) y audio (muestras/48k), s.
    pub duracion_video_s: f64,
    pub duracion_audio_s: f64,
    /// audio - vídeo, ms (positivo: el audio dura más).
    pub desfase_av_ms: f64,
    pub luma_media_min: f64,
    pub luma_media_max: f64,
    /// Peor fracción de píxeles aplastados en un cuadro.
    pub clipping_imagen_frac_max: f64,
    pub clipping_audio_muestras: u64,
    pub dc: f64,
    pub rms_audio: f64,
    /// Eventos de corte (discontinuidad visual), no defectos.
    pub cortes: Vec<u64>,
    /// Defectos fuera de umbral, con rango.
    pub defectos: Vec<HallazgoQc>,
}

impl InformeQcSenal {
    pub fn pasa(&self) -> bool {
        self.defectos.is_empty()
    }
    pub fn resumen(&self) -> String {
        if self.defectos.is_empty() {
            format!(
                "QC señal: sin defectos ({} cuadros, desfase A/V {:.1} ms, {} cortes)",
                self.cuadros,
                self.desfase_av_ms,
                self.cortes.len()
            )
        } else {
            let lista: Vec<String> = self
                .defectos
                .iter()
                .map(|d| format!("{}[{}..{}) {}", d.tipo, d.inicio, d.fin, d.detalle))
                .collect();
            format!(
                "QC señal: {} defectos: {}",
                self.defectos.len(),
                lista.join("; ")
            )
        }
    }
    pub fn a_json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
    }
}

/// Analizador en flujo: cuadros YUV420 (solo se lee el plano Y,
/// `ancho*alto` bytes al inicio) y PCM i16 entrelazado. Memoria
/// O(cuadro): guarda el plano Y anterior, nada más.
pub struct AnalizadorQcSenal {
    umbrales: UmbralesQcSenal,
    ancho: usize,
    alto: usize,
    fps_num: u32,
    fps_den: u32,
    canales: u16,
    cuadros: u64,
    y_previo: Vec<u8>,
    negro_desde: Option<u64>,
    congelado_desde: Option<u64>,
    luma_min: f64,
    luma_max: f64,
    clipping_frac_max: f64,
    clipping_desde: Option<u64>,
    cortes: Vec<u64>,
    defectos: Vec<HallazgoQc>,
    // audio
    muestras: u64,
    suma: i64,
    suma_cuadrados: f64,
    clipping_audio: u64,
    clip_racha: u64,
    clip_desde: u64,
    previas: Vec<i16>,
    saltos: Vec<HallazgoQc>,
    ventana_suma_cuadrados: f64,
    ventana_muestras: u64,
    silencio_desde: Option<u64>,
}

const VENTANA_SILENCIO: u64 = 4_800; // 100 ms a 48 kHz

impl AnalizadorQcSenal {
    pub fn nuevo(
        ancho: usize,
        alto: usize,
        fps_num: u32,
        fps_den: u32,
        canales: u16,
        umbrales: UmbralesQcSenal,
    ) -> Self {
        Self {
            umbrales,
            ancho,
            alto,
            fps_num: fps_num.max(1),
            fps_den: fps_den.max(1),
            canales: canales.max(1),
            cuadros: 0,
            y_previo: Vec::new(),
            negro_desde: None,
            congelado_desde: None,
            luma_min: f64::INFINITY,
            luma_max: 0.0,
            clipping_frac_max: 0.0,
            clipping_desde: None,
            cortes: Vec::new(),
            defectos: Vec::new(),
            muestras: 0,
            suma: 0,
            suma_cuadrados: 0.0,
            clipping_audio: 0,
            clip_racha: 0,
            clip_desde: 0,
            previas: Vec::new(),
            saltos: Vec::new(),
            ventana_suma_cuadrados: 0.0,
            ventana_muestras: 0,
            silencio_desde: None,
        }
    }

    fn cerrar_racha(
        defectos: &mut Vec<HallazgoQc>,
        desde: &mut Option<u64>,
        fin: u64,
        minimo: u64,
        tipo: &'static str,
        detalle: String,
    ) {
        if let Some(inicio) = desde.take() {
            if fin - inicio >= minimo {
                defectos.push(HallazgoQc {
                    tipo,
                    inicio,
                    fin,
                    detalle,
                });
            }
        }
    }

    /// Un cuadro YUV420 completo (Y+U+V) o solo el plano Y.
    pub fn cuadro_yuv420(&mut self, frame: &[u8]) {
        let n = self.ancho * self.alto;
        if n == 0 || frame.len() < n {
            return;
        }
        let y = &frame[..n];
        let idx = self.cuadros;
        let (mut suma, mut aplastados) = (0u64, 0u64);
        for &v in y {
            suma += u64::from(v);
            if v <= 16 || v >= 235 {
                aplastados += 1;
            }
        }
        let media = suma as f64 / n as f64;
        self.luma_min = self.luma_min.min(media);
        self.luma_max = self.luma_max.max(media);
        let frac = aplastados as f64 / n as f64;
        self.clipping_frac_max = self.clipping_frac_max.max(frac);

        if media <= self.umbrales.negro_luma_media {
            self.negro_desde.get_or_insert(idx);
        } else {
            let d = format!("luma media <= {:.0}", self.umbrales.negro_luma_media);
            Self::cerrar_racha(
                &mut self.defectos,
                &mut self.negro_desde,
                idx,
                self.umbrales.negro_min_cuadros,
                "negro",
                d,
            );
        }
        if frac > self.umbrales.clipping_imagen_frac {
            self.clipping_desde.get_or_insert(idx);
        } else {
            let d = format!(
                ">{:.0}% píxeles Y<=16 o Y>=235",
                self.umbrales.clipping_imagen_frac * 100.0
            );
            Self::cerrar_racha(
                &mut self.defectos,
                &mut self.clipping_desde,
                idx,
                self.umbrales.clipping_imagen_min_cuadros,
                "clipping_imagen",
                d,
            );
        }
        if self.y_previo.len() == n {
            let dif: u64 = y
                .iter()
                .zip(&self.y_previo)
                .map(|(a, b)| u64::from(a.abs_diff(*b)))
                .sum();
            let dif_media = dif as f64 / n as f64;
            if dif_media >= self.umbrales.corte_dif_media {
                self.cortes.push(idx);
            }
            if dif_media <= self.umbrales.congelado_dif_media {
                // La racha empieza en el cuadro anterior al primero
                // idéntico: el congelado incluye el original.
                self.congelado_desde.get_or_insert(idx - 1);
            } else {
                let d = format!(
                    "dif. media de luma <= {} entre cuadros",
                    self.umbrales.congelado_dif_media
                );
                Self::cerrar_racha(
                    &mut self.defectos,
                    &mut self.congelado_desde,
                    idx,
                    self.umbrales.congelado_min_cuadros,
                    "congelado",
                    d,
                );
            }
        }
        self.y_previo.clear();
        self.y_previo.extend_from_slice(y);
        self.cuadros += 1;
    }

    /// PCM i16 entrelazado por canales.
    pub fn audio_pcm(&mut self, pcm: &[i16]) {
        let canales = usize::from(self.canales);
        if self.previas.len() != canales {
            self.previas = vec![0; canales];
        }
        for (i, &s) in pcm.iter().enumerate() {
            let canal = i % canales;
            let muestra = self.muestras + (i / canales) as u64;
            self.suma += i64::from(s);
            let norm = f64::from(s) / 32768.0;
            self.suma_cuadrados += norm * norm;
            if canal == 0 {
                self.ventana_suma_cuadrados += norm * norm;
                self.ventana_muestras += 1;
                if self.ventana_muestras >= VENTANA_SILENCIO {
                    let rms = (self.ventana_suma_cuadrados / self.ventana_muestras as f64).sqrt();
                    let inicio_ventana = muestra + 1 - VENTANA_SILENCIO;
                    if rms < self.umbrales.silencio_rms {
                        self.silencio_desde.get_or_insert(inicio_ventana);
                    } else {
                        let minimo = self.umbrales.silencio_min_ms * 48;
                        let d =
                            format!("RMS < {} en ventanas de 100 ms", self.umbrales.silencio_rms);
                        Self::cerrar_racha(
                            &mut self.defectos,
                            &mut self.silencio_desde,
                            inicio_ventana,
                            minimo,
                            "silencio",
                            d,
                        );
                    }
                    self.ventana_suma_cuadrados = 0.0;
                    self.ventana_muestras = 0;
                }
            }
            if s >= 32767 || s <= -32768 {
                self.clipping_audio += 1;
                if canal == 0 {
                    if self.clip_racha == 0 {
                        self.clip_desde = muestra;
                    }
                    self.clip_racha += 1;
                }
            } else if canal == 0 && self.clip_racha > 0 {
                if self.clip_racha >= self.umbrales.clipping_audio_min_muestras {
                    self.defectos.push(HallazgoQc {
                        tipo: "clipping_audio",
                        inicio: self.clip_desde,
                        fin: self.clip_desde + self.clip_racha,
                        detalle: "muestras a fondo de escala".into(),
                    });
                }
                self.clip_racha = 0;
            }
            // Salto solo con muestra previa real del mismo canal.
            if muestra > 0 {
                let salto = (f64::from(s) - f64::from(self.previas[canal])).abs() / 32768.0;
                if salto > self.umbrales.salto_audio && self.saltos.len() < 64 {
                    self.saltos.push(HallazgoQc {
                        tipo: "discontinuidad_audio",
                        inicio: muestra,
                        fin: muestra + 1,
                        detalle: format!("salto {salto:.2} en canal {canal}"),
                    });
                }
            }
            self.previas[canal] = s;
        }
        self.muestras += (pcm.len() / canales) as u64;
    }

    pub fn cerrar(mut self) -> InformeQcSenal {
        let fin = self.cuadros;
        let u = self.umbrales;
        Self::cerrar_racha(
            &mut self.defectos,
            &mut self.negro_desde,
            fin,
            u.negro_min_cuadros,
            "negro",
            format!("luma media <= {:.0}", u.negro_luma_media),
        );
        Self::cerrar_racha(
            &mut self.defectos,
            &mut self.congelado_desde,
            fin,
            u.congelado_min_cuadros,
            "congelado",
            format!(
                "dif. media de luma <= {} entre cuadros",
                u.congelado_dif_media
            ),
        );
        Self::cerrar_racha(
            &mut self.defectos,
            &mut self.clipping_desde,
            fin,
            u.clipping_imagen_min_cuadros,
            "clipping_imagen",
            format!(
                ">{:.0}% píxeles Y<=16 o Y>=235",
                u.clipping_imagen_frac * 100.0
            ),
        );
        if self.clip_racha >= u.clipping_audio_min_muestras {
            self.defectos.push(HallazgoQc {
                tipo: "clipping_audio",
                inicio: self.clip_desde,
                fin: self.clip_desde + self.clip_racha,
                detalle: "muestras a fondo de escala".into(),
            });
        }
        Self::cerrar_racha(
            &mut self.defectos,
            &mut self.silencio_desde,
            self.muestras,
            u.silencio_min_ms * 48,
            "silencio",
            format!("RMS < {} en ventanas de 100 ms", u.silencio_rms),
        );
        self.defectos.extend(self.saltos.drain(..));
        let total_muestras_canal = self.muestras * u64::from(self.canales);
        let dc = if total_muestras_canal > 0 {
            self.suma as f64 / total_muestras_canal as f64 / 32768.0
        } else {
            0.0
        };
        if dc.abs() > u.dc_max {
            self.defectos.push(HallazgoQc {
                tipo: "dc_audio",
                inicio: 0,
                fin: self.muestras,
                detalle: format!("DC {dc:.4} > {}", u.dc_max),
            });
        }
        let dur_video = self.cuadros as f64 * f64::from(self.fps_den) / f64::from(self.fps_num);
        let dur_audio = self.muestras as f64 / 48_000.0;
        let desfase_ms = (dur_audio - dur_video) * 1000.0;
        if self.cuadros > 0 && self.muestras > 0 && desfase_ms.abs() > u.sync_max_ms {
            self.defectos.push(HallazgoQc {
                tipo: "desfase_av",
                inicio: 0,
                fin: self.cuadros,
                detalle: format!(
                    "audio-vídeo {desfase_ms:.1} ms (tolerado ±{} ms)",
                    u.sync_max_ms
                ),
            });
        }
        self.defectos.sort_by_key(|d| (d.inicio, d.tipo));
        InformeQcSenal {
            base: "master_y4m_wav_del_preset",
            umbrales: u,
            cuadros: self.cuadros,
            muestras: self.muestras,
            canales: self.canales,
            duracion_video_s: dur_video,
            duracion_audio_s: dur_audio,
            desfase_av_ms: desfase_ms,
            luma_media_min: if self.cuadros > 0 { self.luma_min } else { 0.0 },
            luma_media_max: self.luma_max,
            clipping_imagen_frac_max: self.clipping_frac_max,
            clipping_audio_muestras: self.clipping_audio,
            dc,
            rms_audio: if total_muestras_canal > 0 {
                (self.suma_cuadrados / total_muestras_canal as f64).sqrt()
            } else {
                0.0
            },
            cortes: self.cortes,
            defectos: self.defectos,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cuadro(y: u8) -> Vec<u8> {
        let mut f = vec![y; 64 * 36];
        f.extend(vec![128u8; 64 * 36 / 2]);
        f
    }
    fn tono(muestras: usize, amplitud: i16) -> Vec<i16> {
        (0..muestras)
            .flat_map(|i| {
                let v = ((i as f64 * 0.05).sin() * f64::from(amplitud)) as i16;
                [v, v]
            })
            .collect()
    }

    #[test]
    fn limpio_pasa_y_corte_es_evento_no_defecto() {
        let mut a = AnalizadorQcSenal::nuevo(64, 36, 30, 1, 2, UmbralesQcSenal::default());
        for i in 0..60u8 {
            // Movimiento real (luma sube) y corte a mitad.
            a.cuadro_yuv420(&cuadro(if i < 30 { 60 + i } else { 150 + i - 30 }));
        }
        a.audio_pcm(&tono(96_000, 8_000));
        let inf = a.cerrar();
        assert!(inf.pasa(), "{}", inf.resumen());
        assert_eq!(inf.cortes, vec![30]);
        assert!(inf.desfase_av_ms.abs() < 1.0);
    }

    #[test]
    fn defectos_sinteticos_se_nombran_con_rango() {
        let mut a = AnalizadorQcSenal::nuevo(64, 36, 30, 1, 2, UmbralesQcSenal::default());
        for i in 0..90u8 {
            let y = match i {
                0..=9 => 16,        // negro + clipping sombra
                10..=39 => 100,     // congelado 30 cuadros
                _ => 90 + (i - 40), // movimiento
            };
            a.cuadro_yuv420(&cuadro(y));
        }
        // Audio: 1 s silencio, clipping, salto y DC; duración corta
        // (2 s de audio para 3 s de vídeo = desfase).
        let mut pcm = vec![0i16; 48_000 * 2];
        pcm.extend(vec![32767i16; 1_000 * 2]);
        pcm.extend(tono(47_000, 4_000).iter().map(|s| s + 2_000));
        a.audio_pcm(&pcm);
        let inf = a.cerrar();
        let tipos: Vec<&str> = inf.defectos.iter().map(|d| d.tipo).collect();
        for esperado in [
            "negro",
            "congelado",
            "clipping_imagen",
            "silencio",
            "clipping_audio",
            "discontinuidad_audio",
            "dc_audio",
            "desfase_av",
        ] {
            assert!(
                tipos.contains(&esperado),
                "falta {esperado}: {}",
                inf.resumen()
            );
        }
        let negro = inf.defectos.iter().find(|d| d.tipo == "negro").unwrap();
        assert_eq!((negro.inicio, negro.fin), (0, 10));
        let cong = inf.defectos.iter().find(|d| d.tipo == "congelado").unwrap();
        assert_eq!((cong.inicio, cong.fin), (10, 40));
    }

    #[test]
    fn fundido_corto_a_negro_no_es_defecto() {
        let mut a = AnalizadorQcSenal::nuevo(64, 36, 30, 1, 2, UmbralesQcSenal::default());
        for i in 0..30u8 {
            a.cuadro_yuv420(&cuadro(if (14..16).contains(&i) { 16 } else { 80 + i }));
        }
        a.audio_pcm(&tono(48_000, 8_000));
        let inf = a.cerrar();
        assert!(
            !inf.defectos.iter().any(|d| d.tipo == "negro"),
            "{}",
            inf.resumen()
        );
    }
}
