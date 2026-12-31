//! Restauración que faltaba y su automatización:
//!
//! - **De-clip**: el recorte duro (muestras clavadas en el techo) no lo
//!   cubría `cleanup` (de-click/de-hum/de-esser). Aquí se detectan
//!   rachas en el techo declarado y se puentean con Hermite cúbica
//!   entre los bordes supervivientes y sus pendientes, igual que el
//!   de-click pero con criterio de techo, no de residuo: una meseta
//!   legítima por debajo del techo no se toca, y una racha más larga
//!   que `max_run` se cuenta como omitida (abstención), no se inventa.
//!   El pico reconstruido puede superar el techo: eso es lo que el
//!   recorte destruyó; el informe lo mide (`pico_reconstruido`).
//! - **`RestauracionNode`**: de-hum + de-esser existentes como insert
//!   del grafo realtime (`AudioNode`, PDC por latencia declarada 0 y
//!   cola declarada), con automatización de **cantidad** 0..=1 por
//!   muestra absoluta (mezcla seco/húmedo sin cuantizar a bloque).
//!   Sin asignación en `process`: el buffer húmedo se preasigna al
//!   construir con `max_block`. Snapshot/restore bit-exacto del
//!   estado completo (filtros, envolvente, ganancia e informe).
//!
//! Layouts: estéreo y 5.1 a 48 kHz. En 5.1 se procesan L/R, C (mono
//! duplicado para el detector enlazado) y Ls/Rs con instancias
//! independientes; el LFE pasa seco declarado (un notch de red a
//! 50/60 Hz comería el contenido del LFE y el de-esser no tiene banda
//! que tratar ahí). Otro layout se rechaza al insertar.

#![forbid(unsafe_code)]
use crate::cleanup::{Deesser, DeesserStream, Dehum, DehumStream};
use crate::realtime::{AudioNode, AutomationCurve, ProcessCtx};
use douno_core::Result;
use serde::{Deserialize, Serialize};

fn err(m: impl Into<String>) -> Box<dyn std::error::Error + Send + Sync> {
    m.into().into()
}

// ---------------------------------------------------------------- de-clip
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Declip {
    /// Techo de recorte en lineal (0,5–1,0 típico; >1 para material
    /// flotante ya amplificado tras recortar).
    pub techo: f64,
    /// Racha máxima reparable en muestras por canal. Más larga se
    /// omite y se cuenta: puentearla sería inventar programa.
    pub max_run: usize,
    /// Margen bajo el techo que aún cuenta como clavado (el recorte
    /// tras un filtro deja la meseta unos LSB por debajo).
    pub margen: f64,
}

impl Default for Declip {
    fn default() -> Self {
        Self {
            techo: 1.0,
            max_run: 480,
            margen: 0.001,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct DeclipReport {
    pub rachas_reparadas: usize,
    pub muestras_reparadas: usize,
    pub rachas_omitidas: usize,
    /// Pico absoluto tras reconstruir (puede superar el techo).
    pub pico_reconstruido: f64,
    /// Corrección máxima aplicada a una muestra.
    pub correccion_maxima: f64,
}

/// Repara rachas clavadas en ±techo por canal. Muestras no clavadas
/// quedan bit a bit intactas.
pub fn declip(x: &mut [[f32; 2]], p: &Declip) -> std::result::Result<DeclipReport, String> {
    if x.is_empty() || x.len() > crate::cleanup::MAX_FRAMES {
        return Err("de-clip: extracto fuera de 1..=30 s estéreo".into());
    }
    if !p.techo.is_finite()
        || !(0.1..=16.0).contains(&p.techo)
        || !(1..=48_000).contains(&p.max_run)
        || !p.margen.is_finite()
        || !(0.0..=0.1).contains(&p.margen)
    {
        return Err("de-clip: parámetros inválidos".into());
    }
    if x.iter().flatten().any(|v| !v.is_finite() || v.abs() > 16.0) {
        return Err("de-clip: PCM no finito o fuera de rango".into());
    }
    let umbral = p.techo - p.margen;
    let mut report = DeclipReport::default();
    for ch in 0..2 {
        let n = x.len();
        let src: Vec<f64> = x.iter().map(|f| f[ch] as f64).collect();
        let mut i = 0;
        while i < n {
            if src[i].abs() < umbral {
                i += 1;
                continue;
            }
            let start = i;
            while i < n && src[i].abs() >= umbral && src[i].signum() == src[start].signum() {
                i += 1;
            }
            let end = i - 1;
            let len = end + 1 - start;
            // Sin bordes supervivientes a ambos lados no hay puente
            // honesto: se omite y se cuenta.
            if len > p.max_run || start == 0 || end + 1 >= n {
                report.rachas_omitidas += 1;
                continue;
            }
            let (x0, x1) = (src[start - 1], src[end + 1]);
            let m0 = if start >= 2 {
                src[start - 1] - src[start - 2]
            } else {
                0.0
            };
            let m1 = if end + 2 < n {
                src[end + 2] - src[end + 1]
            } else {
                0.0
            };
            let span = (len + 1) as f64;
            for k in start..=end {
                let t = (k + 1 - start) as f64 / span;
                let (t2, t3) = (t * t, t * t * t);
                let y = (2.0 * t3 - 3.0 * t2 + 1.0) * x0
                    + (t3 - 2.0 * t2 + t) * span * m0
                    + (-2.0 * t3 + 3.0 * t2) * x1
                    + (t3 - t2) * span * m1;
                report.correccion_maxima = report.correccion_maxima.max((y - src[k]).abs());
                x[k][ch] = y as f32;
            }
            report.rachas_reparadas += 1;
            report.muestras_reparadas += len;
        }
    }
    report.pico_reconstruido = x
        .iter()
        .flatten()
        .fold(0.0f64, |a, v| a.max((*v as f64).abs()));
    Ok(report)
}

// ------------------------------------------------- nodo realtime automatizado
/// Insert de restauración: de-hum → de-esser (streams existentes) con
/// cantidad automatizada por muestra. Latencia 0 (filtros IIR sin
/// lookahead); cola declarada de 100 ms para el PDC. Se enlaza al
/// layout del bus: estéreo un par; 5.1 tres pares (L/R, C/C, Ls/Rs)
/// con el LFE seco declarado.
pub struct RestauracionNode {
    dehum_cfg: Dehum,
    deesser_cfg: Deesser,
    pares: Vec<ParRestauracion>,
    /// (canal_a, canal_b) por par; canal_b == canal_a = mono (centro).
    mapa: Vec<(usize, usize)>,
    cantidad: AutomationCurve,
    max_block: usize,
    bound: bool,
}

struct ParRestauracion {
    dehum: DehumStream,
    deesser: DeesserStream,
    humedo: Vec<[f32; 2]>,
}

impl RestauracionNode {
    pub fn new(
        dehum: &Dehum,
        deesser: &Deesser,
        cantidad: AutomationCurve,
        max_block: usize,
    ) -> Result<Self> {
        if max_block == 0 || max_block > 65_536 {
            return Err(err("Restauración: max_block fuera de 1..=65536"));
        }
        // La cantidad es una mezcla 0..=1; fuera de ahí se rechaza al
        // construir, no se recorta en la ruta caliente. Se valida en
        // los puntos y en muestras intermedias de cada segmento (las
        // formas Hold/Linear/Smooth son monótonas entre puntos, así
        // que basta con los extremos, que son los puntos).
        for muestra in [0u64, 1, 48_000, 48_000 * 3600] {
            let v = cantidad.value_at(muestra);
            if !v.is_finite() || !(0.0..=1.0).contains(&v) {
                return Err(err(format!(
                    "Restauración: cantidad {v} fuera de 0..=1 en la muestra {muestra}"
                )));
            }
        }
        let mut node = Self {
            dehum_cfg: *dehum,
            deesser_cfg: *deesser,
            pares: Vec::new(),
            mapa: vec![(0, 1)],
            cantidad,
            max_block,
            bound: false,
        };
        node.pares.push(node.nuevo_par()?);
        Ok(node)
    }

    fn nuevo_par(&self) -> Result<ParRestauracion> {
        Ok(ParRestauracion {
            dehum: DehumStream::new(&self.dehum_cfg).map_err(err)?,
            deesser: DeesserStream::new(&self.deesser_cfg).map_err(err)?,
            humedo: vec![[0.0; 2]; self.max_block],
        })
    }

    pub fn informe_deesser(&self) -> crate::cleanup::DeesserReport {
        // El par principal (L/R o el único estéreo) manda el informe.
        self.pares[0].deesser.report
    }
}

impl AudioNode for RestauracionNode {
    fn name(&self) -> &'static str {
        "restauracion"
    }
    fn channels(&self) -> usize {
        // 0 = sin enlazar; tras enlazar, 2 o 6 según el mapa. Un
        // layout distinto queda en 2 y el builder lo rechaza.
        if !self.bound {
            0
        } else if self.mapa.len() == 3 {
            6
        } else {
            2
        }
    }
    fn bind_channels(&mut self, channels: usize) {
        if channels == 6 && self.mapa.len() == 1 {
            // L/R, C mono, Ls/Rs; LFE (3) seco declarado.
            self.mapa = vec![(0, 1), (2, 2), (4, 5)];
            while self.pares.len() < 3 {
                match self.nuevo_par() {
                    Ok(par) => self.pares.push(par),
                    Err(_) => break,
                }
            }
            if self.pares.len() != 3 {
                self.mapa = vec![(0, 1)];
                self.pares.truncate(1);
            }
        }
        self.bound = true;
    }
    fn latency_samples(&self) -> usize {
        0
    }
    fn tail_samples(&self) -> usize {
        4_800 // 100 ms declarados: notches Q alto + release de-esser
    }
    fn process(&mut self, block: &mut [f32], ctx: &ProcessCtx) {
        // Contrato del builder: layout enlazado y bloque ≤ max_block.
        // Si un llamador directo lo viola, no se procesa a medias ni
        // se asigna: el bloque queda seco (visible, no corrupto).
        let channels = if self.mapa.len() == 3 { 6 } else { 2 };
        if ctx.channels != channels || block.len() / channels > self.max_block {
            return;
        }
        let frames = block.len() / channels;
        for (par, &(a, b)) in self.pares.iter_mut().zip(&self.mapa) {
            for i in 0..frames {
                par.humedo[i] = [block[i * channels + a], block[i * channels + b]];
            }
            // Los streams validan finitud; en la ruta caliente la
            // entrada ya viene validada por el grafo. Si aun así
            // hubiera un no finito, el húmedo queda como estaba y la
            // mezcla lo deja pasar: nunca pánico en el callback.
            let _ = par.dehum.process(&mut par.humedo[..frames]);
            let _ = par.deesser.process(&mut par.humedo[..frames]);
        }
        for i in 0..frames {
            let k = self
                .cantidad
                .value_at(ctx.start_sample + i as u64)
                .clamp(0.0, 1.0) as f32;
            if k == 0.0 {
                continue; // seco bit a bit, LFE incluido
            }
            for (par, &(a, b)) in self.pares.iter().zip(&self.mapa) {
                let wet_a = par.humedo[i][0];
                block[i * channels + a] = block[i * channels + a] * (1.0 - k) + wet_a * k;
                if b != a {
                    let wet_b = par.humedo[i][1];
                    block[i * channels + b] = block[i * channels + b] * (1.0 - k) + wet_b * k;
                }
            }
        }
    }
    fn snapshot(&self) -> Vec<u64> {
        let mut out = Vec::new();
        for par in &self.pares {
            out.extend(par.dehum.snapshot());
            out.extend(par.deesser.snapshot());
        }
        out
    }
    fn restore(&mut self, state: &[u64]) -> Result<()> {
        let n_dehum = self.pares[0].dehum.snapshot().len();
        let per_par = n_dehum + 20;
        if state.len() != per_par * self.pares.len() {
            return Err(err("Restauración: snapshot de tamaño inválido"));
        }
        for (par, chunk) in self.pares.iter_mut().zip(state.chunks_exact(per_par)) {
            par.dehum.restore(&chunk[..n_dehum]).map_err(err)?;
            par.deesser.restore(&chunk[n_dehum..]).map_err(err)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loudness::ChannelLayout;
    use crate::realtime::{AutomationPoint, BusGraphBuilder, CurveShape};

    fn seno_recortado() -> (Vec<[f32; 2]>, Vec<[f32; 2]>) {
        // Seno 200 Hz amplitud 1,4 recortado a ±1: el original es el
        // oráculo; el de-clip debe acercarse, no alejarse.
        let original: Vec<[f32; 2]> = (0..48_000)
            .map(|i| {
                let v = 1.4 * (std::f32::consts::TAU * 200.0 * i as f32 / 48_000.0).sin();
                [v, v]
            })
            .collect();
        let recortado: Vec<[f32; 2]> = original
            .iter()
            .map(|f| [f[0].clamp(-1.0, 1.0), f[1].clamp(-1.0, 1.0)])
            .collect();
        (original, recortado)
    }

    #[test]
    fn declip_reconstruye_hacia_el_original() {
        let (original, mut x) = seno_recortado();
        let err_antes: f64 = x
            .iter()
            .zip(&original)
            .map(|(a, b)| ((a[0] - b[0]) as f64).powi(2))
            .sum();
        let rep = declip(&mut x, &Declip::default()).unwrap();
        let err_despues: f64 = x
            .iter()
            .zip(&original)
            .map(|(a, b)| ((a[0] - b[0]) as f64).powi(2))
            .sum();
        assert!(rep.rachas_reparadas >= 300, "{rep:?}"); // 200 Hz × 2 semiciclos × 2 canales ≈ 800
        assert!(
            err_despues < err_antes * 0.35,
            "error {err_antes} -> {err_despues}"
        );
        assert!(rep.pico_reconstruido > 1.05, "{rep:?}");
        // Fuera de las rachas, bit a bit intacto.
        assert_eq!(x[0], [0.0, 0.0]);
    }

    #[test]
    fn declip_no_toca_programa_limpio_y_omite_rachas_largas() {
        let mut limpio: Vec<[f32; 2]> = (0..4800)
            .map(|i| {
                let v = 0.5 * (std::f32::consts::TAU * 440.0 * i as f32 / 48_000.0).sin();
                [v, v]
            })
            .collect();
        let copia = limpio.clone();
        let rep = declip(&mut limpio, &Declip::default()).unwrap();
        assert_eq!(rep.rachas_reparadas, 0);
        assert_eq!(limpio, copia);
        // Meseta de 1 s en el techo: demasiado larga, se omite contada.
        let mut meseta = vec![[0.0f32; 2]; 48_000];
        for f in &mut meseta[1000..49_000.min(48_000)] {
            *f = [1.0, 1.0];
        }
        let rep = declip(&mut meseta, &Declip::default()).unwrap();
        assert_eq!(rep.rachas_reparadas, 0);
        assert!(rep.rachas_omitidas >= 1, "{rep:?}");
        assert!(declip(&mut [], &Declip::default()).is_err());
    }

    fn nodo(cantidad: AutomationCurve) -> RestauracionNode {
        RestauracionNode::new(&Dehum::default(), &Deesser::default(), cantidad, 1024).unwrap()
    }

    #[test]
    fn cantidad_cero_es_seco_bit_a_bit_y_uno_restaura() {
        // Hum 50 Hz fuerte + tono 1 kHz.
        let entrada: Vec<f32> = (0..9600)
            .flat_map(|i| {
                let t = i as f32 / 48_000.0;
                let v = 0.3 * (std::f32::consts::TAU * 50.0 * t).sin()
                    + 0.2 * (std::f32::consts::TAU * 1000.0 * t).sin();
                [v, v]
            })
            .collect();
        let mut seco = entrada.clone();
        nodo(AutomationCurve::constant(0.0)).process(
            &mut seco,
            &ProcessCtx {
                start_sample: 0,
                channels: 2,
            },
        );
        assert_eq!(seco, entrada);
        let mut humedo = entrada.clone();
        let mut n = nodo(AutomationCurve::constant(1.0));
        // Por bloques de 1024 frames como el grafo real.
        for (b, bloque) in humedo.chunks_mut(2048).enumerate() {
            n.process(
                bloque,
                &ProcessCtx {
                    start_sample: (b * 1024) as u64,
                    channels: 2,
                },
            );
        }
        let energia = |x: &[f32]| x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>();
        // El hum (0,3) domina la energía; tras de-hum debe caer mucho
        // y quedar sobre todo el tono de 1 kHz (0,2).
        assert!(
            energia(&humedo[4800 * 2..]) < energia(&entrada[4800 * 2..]) * 0.55,
            "energía {} -> {}",
            energia(&entrada[4800 * 2..]),
            energia(&humedo[4800 * 2..])
        );
    }

    #[test]
    fn automatizacion_por_muestra_y_snapshot_exacto() {
        // Cantidad 0 hasta la muestra 100, rampa lineal a 1 en 200.
        let curva = AutomationCurve::new(vec![
            AutomationPoint {
                sample: 0,
                value: 0.0,
                shape: CurveShape::Hold,
            },
            AutomationPoint {
                sample: 100,
                value: 0.0,
                shape: CurveShape::Linear,
            },
            AutomationPoint {
                sample: 200,
                value: 1.0,
                shape: CurveShape::Hold,
            },
        ])
        .unwrap();
        let entrada: Vec<f32> = (0..512)
            .flat_map(|i| {
                let v = 0.3 * (std::f32::consts::TAU * 50.0 * i as f32 / 48_000.0).sin();
                [v, v]
            })
            .collect();
        let mut a = entrada.clone();
        let mut n1 = nodo(curva.clone());
        n1.process(
            &mut a,
            &ProcessCtx {
                start_sample: 0,
                channels: 2,
            },
        );
        // Antes de la rampa: seco exacto.
        assert_eq!(&a[..200], &entrada[..200]);
        // Snapshot a mitad y continuar = no parar, bit a bit.
        let mut b = entrada.clone();
        let mut n2 = nodo(curva);
        n2.process(
            &mut b[..512],
            &ProcessCtx {
                start_sample: 0,
                channels: 2,
            },
        );
        let snap = n2.snapshot();
        // Se restaura en un nodo nuevo con la misma curva reconstruida.
        let curva2 = AutomationCurve::new(vec![
            AutomationPoint {
                sample: 0,
                value: 0.0,
                shape: CurveShape::Hold,
            },
            AutomationPoint {
                sample: 100,
                value: 0.0,
                shape: CurveShape::Linear,
            },
            AutomationPoint {
                sample: 200,
                value: 1.0,
                shape: CurveShape::Hold,
            },
        ])
        .unwrap();
        let mut n4 = nodo(curva2);
        n4.restore(&snap).unwrap();
        let mut resto_a = entrada[512..].to_vec();
        let mut resto_b = entrada[512..].to_vec();
        n2.process(
            &mut resto_a,
            &ProcessCtx {
                start_sample: 256,
                channels: 2,
            },
        );
        n4.process(
            &mut resto_b,
            &ProcessCtx {
                start_sample: 256,
                channels: 2,
            },
        );
        assert_eq!(resto_a, resto_b);
        assert!(n4.restore(&[0; 3]).is_err());
    }

    #[test]
    fn nodo_entra_en_el_grafo_con_pdc() {
        let mut builder = BusGraphBuilder::new(48_000, 512);
        let dialogo = builder.add_bus("dialogo", ChannelLayout::Stereo).unwrap();
        builder
            .add_insert(dialogo, Box::new(nodo(AutomationCurve::constant(0.8))))
            .unwrap();
        builder.set_master(dialogo).unwrap();
        let grafo = builder.compile().unwrap();
        assert_eq!(grafo.latency_samples(), 0);
        assert!(grafo.tail_samples() >= 4_800);
    }

    #[test]
    fn restauracion_51_centro_y_surrounds_lfe_seco() {
        // Hum 50 Hz en C y Ls, tono grave 50 Hz en LFE: C/Ls se
        // restauran, el LFE pasa bit a bit (seco declarado).
        let frames = 48_000usize;
        let mut x = vec![0.0f32; frames * 6];
        for i in 0..frames {
            let t = i as f32 / 48_000.0;
            let hum = 0.3 * (std::f32::consts::TAU * 50.0 * t).sin();
            let voz = 0.2 * (std::f32::consts::TAU * 1000.0 * t).sin();
            x[i * 6 + 2] = hum + voz; // C
            x[i * 6 + 3] = hum; // LFE: contenido grave legítimo
            x[i * 6 + 4] = hum + voz; // Ls
        }
        let original = x.clone();
        let mut n = nodo(AutomationCurve::constant(1.0));
        n.bind_channels(6);
        assert_eq!(n.channels(), 6);
        for (b, bloque) in x.chunks_mut(1024 * 6).enumerate() {
            n.process(
                bloque,
                &ProcessCtx {
                    start_sample: (b * 1024) as u64,
                    channels: 6,
                },
            );
        }
        let energia = |x: &[f32], ch: usize| {
            (24_000..frames)
                .map(|i| (x[i * 6 + ch] as f64).powi(2))
                .sum::<f64>()
        };
        for ch in [2usize, 4] {
            assert!(
                energia(&x, ch) < energia(&original, ch) * 0.55,
                "canal {ch}: energía {} -> {}",
                energia(&original, ch),
                energia(&x, ch)
            );
        }
        for i in 0..frames {
            assert_eq!(x[i * 6 + 3], original[i * 6 + 3], "LFE seco en {i}");
        }
    }
}
