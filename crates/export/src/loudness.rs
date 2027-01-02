//! Loudness propio de la ruta nativa: medición integrada estilo
//! ITU-R BS.1770 (ponderación K, bloques de 400 ms con salto de
//! 100 ms, gating absoluto −70 LUFS y relativo −10 LU) y true-peak
//! por sobremuestreo 4× (interpolador de cuatro fases del Anexo 2),
//! más normalización a objetivo LUFS con techo true-peak mediante
//! una sola ganancia lineal (la regla única de
//! `douno_core::normalization`, la misma del medidor de estudio).
//!
//! Por qué vive aquí y no se reusa `douno-studio::audio_loudness`:
//! el runtime de estudio depende de export, no al revés; la ruta
//! nativa no puede depender del estudio sin ciclo. Los coeficientes
//! son las constantes matemáticas publicadas de BS.1770 a 48 kHz
//! (las mismas que usa el medidor de estudio, estado inicial cero),
//! así ambas mediciones coinciden sobre el mismo material estéreo.
//! Sin IA: aritmética determinista, sin procesos externos.
//!
//! Abstenciones declaradas, nunca corrección a medias:
//! - material en silencio, bajo el gate absoluto o más corto que un
//!   bloque completo de 400 ms: no hay loudness integrada que
//!   normalizar;
//! - objetivo/techo/déficit fuera de rango;
//! - el techo true-peak impide alcanzar el objetivo y el déficit
//!   supera el máximo declarado en `ObjetivoLoudness`: no se limita,
//!   no se comprime, no se finge el objetivo.
//!
//! Si el déficit cabe en lo declarado, se aplica la ganancia que
//! manda el techo y el déficit queda en el informe.

use douno_core::{Result, normalization::normalization_gain};
use douno_media_io::native::Pcm;

/// Salto entre bloques: 100 ms a 48 kHz.
const SALTO: usize = 4800;
/// Bloque de medición: 400 ms = 4 saltos.
const SALTOS_POR_BLOQUE: usize = 4;

// Ponderación K a 48 kHz (BS.1770, Anexo 1): etapa shelf y etapa
// RLB (pasa-altos), coeficientes [b0, b1, b2, a1, a2] publicados.
const SHELF: [f64; 5] = [
    1.53512485958697,
    -2.69169618940638,
    1.19839281085285,
    -1.69065929318241,
    0.73248077421585,
];
const RLB: [f64; 5] = [1.0, -2.0, 1.0, -1.99004745483398, 0.99007225036621];

// Interpolador true-peak de cuatro fases y 12 coeficientes por fase
// (BS.1770, Anexo 2): sobremuestreo 4× sin salir de f64.
const TP_COEFF: [[f64; 12]; 4] = [
    [
        0.001708984375,
        0.010986328125,
        -0.0196533203125,
        0.033203125,
        -0.0594482421875,
        0.1373291015625,
        0.97216796875,
        -0.102294921875,
        0.047607421875,
        -0.026611328125,
        0.014892578125,
        -0.00830078125,
    ],
    [
        -0.0291748046875,
        0.029296875,
        -0.0517578125,
        0.089111328125,
        -0.16650390625,
        0.465087890625,
        0.77978515625,
        -0.2003173828125,
        0.1015625,
        -0.0582275390625,
        0.0330810546875,
        -0.0189208984375,
    ],
    [
        -0.0189208984375,
        0.0330810546875,
        -0.0582275390625,
        0.1015625,
        -0.2003173828125,
        0.77978515625,
        0.465087890625,
        -0.16650390625,
        0.089111328125,
        -0.0517578125,
        0.029296875,
        -0.0291748046875,
    ],
    [
        -0.00830078125,
        0.014892578125,
        -0.026611328125,
        0.047607421875,
        -0.102294921875,
        0.97216796875,
        0.1373291015625,
        -0.0594482421875,
        0.033203125,
        -0.0196533203125,
        0.010986328125,
        0.001708984375,
    ],
];

#[derive(Clone, Copy, Default)]
struct Biquad {
    z: [f64; 2],
}

impl Biquad {
    fn paso(&mut self, x: f64, c: [f64; 5]) -> f64 {
        let y = c[0] * x + self.z[0];
        self.z = [c[1] * x - c[3] * y + self.z[1], c[2] * x - c[4] * y];
        y
    }
}

/// Energía de bloque → LUFS (el −0,691 alinea el tono de 997 Hz:
/// un seno estéreo de amplitud A lee 20·log10(A) LUFS).
fn lu(energia: f64) -> f64 {
    -0.691 + 10.0 * energia.max(1e-30).log10()
}

/// True-peak por sobremuestreo 4× sobre la historia circular.
struct PicoVerdadero {
    historia: [[f64; 2]; 12],
    pos: usize,
    pico: f64,
}

impl PicoVerdadero {
    fn nuevo() -> Self {
        Self {
            historia: [[0.0; 2]; 12],
            pos: 0,
            pico: 0.0,
        }
    }
    fn paso(&mut self, p: [f64; 2]) {
        self.pico = self.pico.max(p[0].abs()).max(p[1].abs());
        self.historia[self.pos] = p;
        self.pos = (self.pos + 1) % 12;
        for fase in &TP_COEFF {
            let mut salida = [0.0f64; 2];
            for (k, v) in fase.iter().enumerate() {
                let f = self.historia[(self.pos + k) % 12];
                salida[0] += v * f[0];
                salida[1] += v * f[1];
            }
            self.pico = self.pico.max(salida[0].abs()).max(salida[1].abs());
        }
    }
}

/// Medición BS.1770 de un PCM16 mono/estéreo a 48 kHz. `None` en
/// loudness = ningún bloque superó el gate absoluto (silencio o
/// material bajo −70 LUFS) o no hay bloque completo de 400 ms;
/// `None` en picos = silencio exacto.
#[derive(Debug, Clone, PartialEq)]
pub struct MedicionLoudness {
    pub integrada_lufs: Option<f64>,
    pub true_peak_dbtp: Option<f64>,
    pub pico_muestra_dbfs: Option<f64>,
    pub bloques_completos: usize,
    pub bloques_gate_absoluto: usize,
    pub bloques_gate_relativo: usize,
    pub gate_relativo_lufs: Option<f64>,
    /// Muestras por canal medidas (recorte/relleno ya aplicados).
    pub muestras: usize,
    pub canales: u16,
}

/// Mide las primeras `muestras` muestras por canal de `pcm`
/// (rellenando con silencio si la fuente es más corta, igual que
/// escribe el sidecar WAV). Mono pesa como un canal BS.1770
/// (10·log10(2) LU por debajo del mismo seno en estéreo dual).
pub fn medir_loudness(pcm: &Pcm, muestras: usize) -> MedicionLoudness {
    // 1/2 canales históricos; 6 = 5.1 BS.1770 (L R C peso 1,
    // Ls/Rs peso 1.41, LFE excluido de la suma K). Otro conteo se
    // mide como estéreo declarado por `canales` del informe.
    let canales = match pcm.channels { 1 => 1, 6 => 6, _ => 2 };
    let pesos: [f64; 6] = if canales == 6 {
        [1.0, 1.0, 1.0, 0.0, 1.41, 1.41]
    } else {
        [1.0; 6]
    };
    let mut filtros = [[Biquad::default(); 2]; 6];
    let mut saltos: Vec<f64> = Vec::with_capacity(muestras / SALTO);
    let mut segmento = 0.0f64;
    let mut pico = PicoVerdadero::nuevo();
    let mut pico_muestra = 0.0f64;
    for i in 0..muestras {
        let mut cuadro = [0.0f64; 6];
        for (ch, valor) in cuadro.iter_mut().enumerate().take(canales) {
            let crudo = pcm.data.get(i * canales + ch).copied().unwrap_or(0);
            *valor = f64::from(crudo) / 32768.0;
        }
        for v in cuadro.iter().take(canales) {
            pico_muestra = pico_muestra.max(v.abs());
        }
        // True-peak interpolado sobre el par frontal; el pico de
        // muestra de todos los canales acota el resto (declarado).
        pico.paso([cuadro[0], cuadro[1]]);
        for (ch, &v) in cuadro.iter().enumerate().take(canales) {
            if pesos[ch] == 0.0 { continue; }
            let y = filtros[ch][0].paso(v, SHELF);
            let y = filtros[ch][1].paso(y, RLB);
            segmento += pesos[ch] * y * y;
        }
        if (i + 1) % SALTO == 0 {
            saltos.push(segmento / SALTO as f64);
            segmento = 0.0;
        }
    }
    // Vaciar el interpolador para que el pico entre muestras del
    // final también cuente.
    for _ in 0..12 {
        pico.paso([0.0; 2]);
    }
    let bloques: Vec<f64> = saltos
        .windows(SALTOS_POR_BLOQUE)
        .map(|w| w.iter().sum::<f64>() / SALTOS_POR_BLOQUE as f64)
        .collect();
    let absolutos: Vec<f64> = bloques.iter().copied().filter(|e| lu(*e) > -70.0).collect();
    let (integrada, relativos, gate_relativo) = if absolutos.is_empty() {
        (None, 0, None)
    } else {
        let media_absoluta = absolutos.iter().sum::<f64>() / absolutos.len() as f64;
        let umbral = lu(media_absoluta) - 10.0;
        let seleccionados: Vec<f64> = absolutos
            .iter()
            .copied()
            .filter(|e| lu(*e) > umbral)
            .collect();
        let integrada = if seleccionados.is_empty() {
            None
        } else {
            Some(lu(
                seleccionados.iter().sum::<f64>() / seleccionados.len() as f64
            ))
        };
        (integrada, seleccionados.len(), Some(umbral))
    };
    MedicionLoudness {
        integrada_lufs: integrada,
        true_peak_dbtp: (pico.pico.max(pico_muestra) > 0.0).then(|| 20.0 * pico.pico.max(pico_muestra).log10()),
        pico_muestra_dbfs: (pico_muestra > 0.0).then(|| 20.0 * pico_muestra.log10()),
        bloques_completos: bloques.len(),
        bloques_gate_absoluto: absolutos.len(),
        bloques_gate_relativo: relativos,
        gate_relativo_lufs: gate_relativo,
        muestras,
        canales: canales as u16,
    }
}

/// Objetivo de normalización declarado por quien entrega.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ObjetivoLoudness {
    /// Loudness integrada objetivo, −70..=0 LUFS.
    pub objetivo_lufs: f64,
    /// Techo true-peak que la ganancia lineal no puede pasar,
    /// −24..=0 dBTP.
    pub techo_dbtp: f64,
    /// Déficit máximo aceptado si el techo manda: si alcanzar el
    /// objetivo exigiría limitar (o aceptar un déficit mayor que
    /// este), la ruta nativa se abstiene en vez de entregar otra
    /// cosa. 0 = objetivo exacto o abstención.
    pub deficit_maximo_lu: f64,
}

impl ObjetivoLoudness {
    pub fn nuevo(objetivo_lufs: f64, techo_dbtp: f64) -> Self {
        Self {
            objetivo_lufs,
            techo_dbtp,
            deficit_maximo_lu: 0.5,
        }
    }
}

/// Lo que la normalización hizo, medido antes y después sobre el
/// PCM16 ya cuantizado (no solo predicho).
#[derive(Debug, Clone, PartialEq)]
pub struct InformeLoudness {
    pub objetivo_lufs: f64,
    pub techo_dbtp: f64,
    pub ganancia_db: f64,
    /// El techo true-peak recortó la ganancia: la integrada final
    /// queda por debajo del objetivo en `deficit_lu`.
    pub limitado_por_techo: bool,
    pub deficit_lu: f64,
    pub antes: MedicionLoudness,
    pub despues: MedicionLoudness,
}

/// Normaliza `pcm` (recortado/rellenado a `muestras` por canal) al
/// objetivo con una sola ganancia lineal. Devuelve el PCM nuevo con
/// los mismos canales y el informe medido tras cuantizar a PCM16.
/// Abstención con motivo (sin tocar nada) en silencio/sin gate,
/// rangos inválidos o déficit mayor que el declarado.
pub fn normalizar_loudness(
    pcm: &Pcm,
    muestras: usize,
    objetivo: &ObjetivoLoudness,
) -> Result<(Pcm, InformeLoudness)> {
    if !objetivo.deficit_maximo_lu.is_finite() || objetivo.deficit_maximo_lu < 0.0 {
        return Err(format!(
            "abstención de motor: déficit máximo de loudness {} LU fuera de rango (≥ 0 finito)",
            objetivo.deficit_maximo_lu
        )
        .into());
    }
    let antes = medir_loudness(pcm, muestras);
    let (Some(integrada), Some(true_peak)) = (antes.integrada_lufs, antes.true_peak_dbtp) else {
        return Err(format!(
            "abstención de motor: sin loudness integrada que normalizar \
             ({} bloques completos, {} sobre el gate absoluto de −70 LUFS; \
             silencio, material bajo el gate o menos de 400 ms); \
             no se inventa una ganancia",
            antes.bloques_completos, antes.bloques_gate_absoluto
        )
        .into());
    };
    let plan = normalization_gain(
        integrada,
        true_peak,
        objetivo.objetivo_lufs,
        objetivo.techo_dbtp,
    )
    .ok_or_else(|| {
        format!(
            "abstención de motor: objetivo {} LUFS / techo {} dBTP fuera del rango \
             declarado (−70..=0 LUFS, −24..=0 dBTP)",
            objetivo.objetivo_lufs, objetivo.techo_dbtp
        )
    })?;
    let deficit = (objetivo.objetivo_lufs - plan.predicted_lufs).max(0.0);
    if deficit > objetivo.deficit_maximo_lu {
        return Err(format!(
            "abstención de motor: el techo true-peak {} dBTP impide alcanzar \
             {} LUFS con ganancia lineal (integrada {integrada:.2} LUFS, \
             true-peak {true_peak:.2} dBTP; déficit {deficit:.2} LU > \
             máximo declarado {:.2} LU); no se limita ni se comprime a escondidas",
            objetivo.techo_dbtp, objetivo.objetivo_lufs, objetivo.deficit_maximo_lu
        )
        .into());
    }
    let ganancia = 10f64.powf(plan.gain_db / 20.0);
    let canales = antes.canales as usize;
    let mut data = Vec::with_capacity(muestras * canales);
    for i in 0..muestras * canales {
        let crudo = pcm.data.get(i).copied().unwrap_or(0);
        let v = f64::from(crudo) / 32768.0 * ganancia;
        data.push((v * 32767.0).round().clamp(-32768.0, 32767.0) as i16);
    }
    let salida = Pcm {
        channels: antes.canales,
        data,
    };
    let despues = medir_loudness(&salida, muestras);
    Ok((
        salida,
        InformeLoudness {
            objetivo_lufs: objetivo.objetivo_lufs,
            techo_dbtp: objetivo.techo_dbtp,
            ganancia_db: plan.gain_db,
            limitado_por_techo: plan.limited_by_true_peak,
            deficit_lu: deficit,
            antes,
            despues,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Seno estéreo dual de amplitud `amp` (fracción de fondo de
    /// escala) cuantizado a PCM16 como lo vería la ruta nativa.
    fn tono(hz: f64, amp: f64, segundos: f64) -> Pcm {
        let n = (segundos * 48000.0) as usize;
        let mut data = Vec::with_capacity(n * 2);
        for i in 0..n {
            let v = amp * (2.0 * std::f64::consts::PI * hz * i as f64 / 48000.0).sin();
            let s = (v * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
            data.push(s);
            data.push(s);
        }
        Pcm { channels: 2, data }
    }

    #[test]
    fn tono_997_lufs_calculado() {
        // A 997 Hz la ponderación K vale +0,691 dB y cancela el
        // offset: seno estéreo de amplitud A lee 20·log10(A) LUFS.
        for amp in [0.1f64, 0.5, 10f64.powf(-23.0 / 20.0)] {
            let esperado = 20.0 * amp.log10();
            let pcm = tono(997.0, amp, 3.0);
            let m = medir_loudness(&pcm, 144_000);
            let got = m.integrada_lufs.unwrap();
            println!("997 Hz amp {amp}: {got:.3} LUFS (esperado {esperado:.3})");
            assert!((got - esperado).abs() < 0.15, "{got} vs {esperado}");
            assert_eq!(m.bloques_completos, 27);
            assert_eq!(m.bloques_gate_relativo, 27);
            // True-peak del seno = su amplitud.
            assert!((m.true_peak_dbtp.unwrap() - esperado).abs() < 0.15);
        }
        // Mono: un solo canal pesa 10·log10(2) LU menos.
        let mut mono = tono(997.0, 0.1, 3.0);
        mono.channels = 1;
        mono.data = mono.data.iter().step_by(2).copied().collect();
        let m = medir_loudness(&mono, 144_000);
        assert!((m.integrada_lufs.unwrap() + 23.01).abs() < 0.15, "{m:?}");
    }

    #[test]
    fn loudness_51_pesos_bs1770_y_lfe_excluido() {
        // 5.1 con el mismo seno 997 Hz amp 0.1 en L R C Ls Rs y
        // silencio en LFE: suma K = (1+1+1+1.41+1.41)·(0.1²/2)
        // frente a estéreo dual (1+1)·(0.1²/2): +10·log10(5.82/2).
        let n = 144_000usize;
        let mut data = Vec::with_capacity(n * 6);
        for i in 0..n {
            let v = 0.1 * (2.0 * std::f64::consts::PI * 997.0 * i as f64 / 48000.0).sin();
            let s = (v * 32767.0).round() as i16;
            data.extend([s, s, s, 0, s, s]);
        }
        let pcm = Pcm { channels: 6, data };
        let m = medir_loudness(&pcm, n);
        assert_eq!(m.canales, 6);
        let esperado = -20.0 + 10.0 * (5.82f64 / 2.0).log10();
        let got = m.integrada_lufs.unwrap();
        assert!((got - esperado).abs() < 0.15, "5.1 {got} vs {esperado}");
        // LFE a fondo de escala no mueve la integrada (excluido),
        // pero sí el pico de muestra de todos los canales.
        let mut data_lfe = Vec::with_capacity(n * 6);
        for i in 0..n {
            let v = 0.1 * (2.0 * std::f64::consts::PI * 997.0 * i as f64 / 48000.0).sin();
            let s = (v * 32767.0).round() as i16;
            let lfe = if i % 2 == 0 { 30000 } else { -30000 };
            data_lfe.extend([s, s, s, lfe, s, s]);
        }
        let con_lfe = Pcm { channels: 6, data: data_lfe };
        let m2 = medir_loudness(&con_lfe, n);
        assert!((m2.integrada_lufs.unwrap() - got).abs() < 0.05, "LFE excluido de K");
        assert!(m2.pico_muestra_dbfs.unwrap() > -1.0, "pico incluye LFE");
    }

    #[test]
    fn gating_absoluto_y_relativo() {
        // 3 s a −20 LUFS + 3 s a −50 LUFS: el gate relativo (−10 LU
        // bajo la media absoluta) descarta la mitad quieta; la
        // integrada se queda en el nivel fuerte, no en ≈−23.
        let mut pcm = tono(997.0, 0.1, 3.0);
        pcm.data
            .extend(tono(997.0, 10f64.powf(-50.0 / 20.0), 3.0).data);
        let m = medir_loudness(&pcm, 288_000);
        println!("gating: {m:?}");
        assert!((m.integrada_lufs.unwrap() + 20.0).abs() < 0.5, "{m:?}");
        assert!(m.bloques_gate_relativo < m.bloques_gate_absoluto);
        // Bajo el gate absoluto (−80 LUFS) no hay integrada, pero el
        // pico sí se mide.
        let pcm = tono(997.0, 1e-4, 2.0);
        let m = medir_loudness(&pcm, 96_000);
        assert!(m.integrada_lufs.is_none(), "{m:?}");
        // A −80 dBFS el PCM16 tiene ≈3 LSB de amplitud: la
        // cuantización mueve el pico medido unas décimas.
        assert!((m.true_peak_dbtp.unwrap() + 80.0).abs() < 0.6, "{m:?}");
    }

    #[test]
    fn true_peak_entre_muestras() {
        // 12 kHz, amplitud 0,5, fase 45°: las muestras caen en
        // ±0,5·sin(45°) (−9,03 dBFS) y el pico real entre muestras
        // es 0,5 (−6,02 dBTP). Un medidor de pico de muestra pierde
        // 3 dB aquí.
        let n = 48_000usize;
        let mut data = Vec::with_capacity(n * 2);
        for i in 0..n {
            let fade = ((i.min(n - 1 - i)) as f64 / 480.0).min(1.0);
            let v = 0.5
                * fade
                * (2.0 * std::f64::consts::PI * 12000.0 * i as f64 / 48000.0
                    + std::f64::consts::FRAC_PI_4)
                    .sin();
            let s = (v * 32767.0).round() as i16;
            data.push(s);
            data.push(s);
        }
        let pcm = Pcm { channels: 2, data };
        let m = medir_loudness(&pcm, n);
        println!(
            "12 kHz 45°: pico muestra {:?} dBFS, true-peak {:?} dBTP",
            m.pico_muestra_dbfs, m.true_peak_dbtp
        );
        assert!((m.pico_muestra_dbfs.unwrap() + 9.03).abs() < 0.1, "{m:?}");
        assert!((m.true_peak_dbtp.unwrap() + 6.02).abs() < 0.3, "{m:?}");
    }

    #[test]
    fn normalizacion_alcanza_objetivo_sin_pasar_techo() {
        // Tono a −26,02 LUFS → objetivo −16 LUFS, techo −1,5 dBTP:
        // manda el loudness (ganancia +10,02 dB, true-peak final
        // ≈−16 dBTP, muy bajo el techo).
        let pcm = tono(997.0, 0.05, 3.0);
        let objetivo = ObjetivoLoudness::nuevo(-16.0, -1.5);
        let (salida, informe) = normalizar_loudness(&pcm, 144_000, &objetivo).unwrap();
        println!("normalización: {informe:?}");
        assert!(!informe.limitado_por_techo);
        assert_eq!(informe.deficit_lu, 0.0);
        let despues = informe.despues.integrada_lufs.unwrap();
        assert!((despues + 16.0).abs() < 0.5, "después {despues} LUFS");
        assert!(informe.despues.true_peak_dbtp.unwrap() <= -1.5);
        assert_eq!(salida.data.len(), 144_000 * 2);
        // Bajar también es lineal y exacto: −6,02 → −23 LUFS.
        let pcm = tono(997.0, 0.5, 3.0);
        let (_, informe) =
            normalizar_loudness(&pcm, 144_000, &ObjetivoLoudness::nuevo(-23.0, -1.0)).unwrap();
        assert!((informe.despues.integrada_lufs.unwrap() + 23.0).abs() < 0.5);
        assert!(informe.ganancia_db < 0.0);
    }

    #[test]
    fn techo_manda_deficit_declarado_o_abstencion() {
        // Cresta alta: tono quieto (−40 LUFS) + impulso casi a fondo
        // (true-peak ≈−0,9 dBTP). Subir a −16 exigiría limitar.
        let mut pcm = tono(997.0, 0.01, 3.0);
        pcm.data[72_000 * 2] = 29_500;
        pcm.data[72_000 * 2 + 1] = 29_500;
        // Déficit declarado 0,5 LU: abstención nombrando el déficit.
        let err = normalizar_loudness(&pcm, 144_000, &ObjetivoLoudness::nuevo(-16.0, -1.5))
            .err()
            .expect("debía abstenerse");
        println!("abstención por techo: {err}");
        assert!(err.to_string().contains("abstención de motor"), "{err}");
        assert!(err.to_string().contains("déficit"), "{err}");
        // Déficit declarado amplio: aplica lo que el techo permite,
        // lo declara y no pasa el techo.
        let objetivo = ObjetivoLoudness {
            objetivo_lufs: -16.0,
            techo_dbtp: -1.5,
            deficit_maximo_lu: 30.0,
        };
        let (_, informe) = normalizar_loudness(&pcm, 144_000, &objetivo).unwrap();
        println!("limitado por techo: {informe:?}");
        assert!(informe.limitado_por_techo);
        assert!(informe.deficit_lu > 10.0);
        assert!(informe.despues.true_peak_dbtp.unwrap() <= -1.45);
        assert!(
            (informe.despues.integrada_lufs.unwrap()
                - (informe.objetivo_lufs - informe.deficit_lu))
                .abs()
                < 0.5
        );
    }

    #[test]
    fn silencio_y_corto_se_abstienen() {
        let silencio = Pcm {
            channels: 2,
            data: vec![0; 96_000 * 2],
        };
        let m = medir_loudness(&silencio, 96_000);
        assert!(m.integrada_lufs.is_none() && m.true_peak_dbtp.is_none());
        let err = normalizar_loudness(&silencio, 96_000, &ObjetivoLoudness::nuevo(-16.0, -1.5))
            .err()
            .expect("debía abstenerse");
        assert!(err.to_string().contains("abstención de motor"), "{err}");
        // 200 ms de tono fuerte: sin bloque completo no se normaliza.
        let corto = tono(997.0, 0.5, 0.2);
        let err = normalizar_loudness(&corto, 9_600, &ObjetivoLoudness::nuevo(-16.0, -1.5))
            .err()
            .expect("debía abstenerse");
        assert!(err.to_string().contains("400 ms"), "{err}");
        // Rangos inválidos.
        let pcm = tono(997.0, 0.1, 3.0);
        assert!(normalizar_loudness(&pcm, 144_000, &ObjetivoLoudness::nuevo(3.0, -1.5)).is_err());
        assert!(normalizar_loudness(&pcm, 144_000, &ObjetivoLoudness::nuevo(-16.0, 0.5)).is_err());
    }

    /// Paridad contra FFmpeg `ebur128` (su medidor BS.1770) sobre
    /// material sintético con gating: 3 s de mezcla de tonos a nivel
    /// programa + 3 s quietos que el gate relativo debe descartar.
    /// Ignorada porque exige ffmpeg en PATH; ejecutar con
    /// `cargo test -p douno-export paridad_ebur128 -- --ignored --nocapture`.
    #[test]
    #[ignore = "paridad FFmpeg ebur128: ejecutar aparte con --ignored"]
    fn paridad_ebur128_ffmpeg() {
        use std::io::Cursor;
        use std::process::Command;
        let n = 288_000usize; // 6 s
        let mut data = Vec::with_capacity(n * 2);
        for i in 0..n {
            let t = i as f64 / 48000.0;
            let amp = if i < 144_000 { 1.0 } else { 0.01 };
            let v = amp
                * (0.08 * (2.0 * std::f64::consts::PI * 997.0 * t).sin()
                    + 0.04 * (2.0 * std::f64::consts::PI * 251.0 * t).sin()
                    + 0.02 * (2.0 * std::f64::consts::PI * 4000.0 * t).sin());
            let s = (v * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
            data.push(s);
            data.push((v * 0.8 * 32767.0).round().clamp(-32768.0, 32767.0) as i16);
        }
        let pcm = Pcm { channels: 2, data };
        let propio = medir_loudness(&pcm, n);
        let dir = std::env::temp_dir().join(format!("edit-loudness-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("paridad.wav");
        let mut wav = Cursor::new(Vec::new());
        douno_media_io::native::write_wav(&mut wav, &pcm, n).unwrap();
        std::fs::write(&path, wav.into_inner()).unwrap();
        let salida = Command::new("ffmpeg")
            .args(["-nostdin", "-i"])
            .arg(&path)
            .args(["-af", "ebur128=peak=true", "-f", "null", "-"])
            .output()
            .expect("ffmpeg en PATH para la prueba de paridad");
        let stderr = String::from_utf8_lossy(&salida.stderr);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(salida.status.success(), "ffmpeg falló: {stderr}");
        // Resumen final de ebur128: última «I: … LUFS» y última
        // «Peak: … dBFS» (la de true-peak, tras «True peak:»).
        let ultimo = |marca: &str, unidad: &str| -> f64 {
            stderr
                .lines()
                .filter(|l| l.trim_start().starts_with(marca) && l.contains(unidad))
                .last()
                .and_then(|l| {
                    l.split_whitespace()
                        .nth(1)
                        .and_then(|v| v.parse::<f64>().ok())
                })
                .unwrap_or_else(|| panic!("sin {marca} {unidad} en salida ebur128:\n{stderr}"))
        };
        let ffmpeg_i = ultimo("I:", "LUFS");
        let ffmpeg_tp = ultimo("Peak:", "dBFS");
        let propio_i = propio.integrada_lufs.unwrap();
        let propio_tp = propio.true_peak_dbtp.unwrap();
        println!(
            "paridad ebur128: integrada propio {propio_i:.2} LUFS vs ffmpeg {ffmpeg_i:.2} \
             (Δ {:.2} LU); true-peak propio {propio_tp:.2} dBTP vs ffmpeg {ffmpeg_tp:.2} \
             (Δ {:.2} dB)",
            (propio_i - ffmpeg_i).abs(),
            (propio_tp - ffmpeg_tp).abs()
        );
        assert!(
            (propio_i - ffmpeg_i).abs() < 0.5,
            "integrada propio {propio_i} vs ffmpeg {ffmpeg_i}"
        );
        assert!(
            (propio_tp - ffmpeg_tp).abs() < 0.5,
            "true-peak propio {propio_tp} vs ffmpeg {ffmpeg_tp}"
        );
    }
}
