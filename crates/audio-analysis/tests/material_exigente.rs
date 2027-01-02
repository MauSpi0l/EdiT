//! Material de prueba exigente generado localmente (tercera ola): ruido
//! rosa/marrón, hum con deriva de frecuencia, clicks densos, diálogo
//! sintético con pausas irregulares y niveles variables, y música con
//! cambios de tempo. Cada prueba mide contra la referencia limpia
//! conocida y declara dónde la capacidad aguanta y dónde se abstiene o
//! degrada; los números se imprimen con `--nocapture`.
use douno_audio_analysis::cleanup::{declick, dehum, Declick, Dehum};
use douno_audio_analysis::dialogue::{restore, Settings};

const SR: f64 = 48_000.;

/// RNG determinista (LCG) en [-1, 1).
struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        self.0 as f64 / u32::MAX as f64 * 2. - 1.
    }
}

/// Ruido rosa (filtro de Paul Kellet) + marrón (integración con fuga),
/// normalizado a la RMS pedida. Es el ruido de sala/ventilación real,
/// no el hiss blanco de las pruebas anteriores.
fn ruido_rosa_marron(n: usize, seed: u32, rms: f64) -> Vec<f64> {
    let mut rng = Rng(seed.max(1));
    let (mut b0, mut b1, mut b2, mut brown) = (0., 0., 0., 0.);
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let w = rng.next();
        b0 = 0.99765 * b0 + w * 0.0990460;
        b1 = 0.96300 * b1 + w * 0.2965164;
        b2 = 0.57000 * b2 + w * 1.0526913;
        let pink = b0 + b1 + b2 + w * 0.1848;
        brown = (brown + 0.02 * w) / 1.02;
        out.push(pink * 0.35 + brown * 3.5);
    }
    let cur = (out.iter().map(|v| v * v).sum::<f64>() / n as f64).sqrt();
    out.iter().map(|v| v * rms / cur).collect()
}

/// Diálogo sintético: frases armónicas con envolvente, pausas
/// irregulares (0,13–1,7 s) y niveles por frase de −26 a −6 dBFS aprox.
/// Devuelve (limpio estéreo, tramos de frase en muestras).
fn dialogo_irregular(seconds: usize) -> (Vec<[f32; 2]>, Vec<(usize, usize)>) {
    let n = seconds * 48000;
    let mut clean = vec![[0f32; 2]; n];
    // (inicio_s, duración_s, amplitud, f0)
    let frases = [
        (0.21, 1.13, 0.30, 132.),
        (1.47, 0.62, 0.05, 171.),
        (3.79, 1.84, 0.42, 118.),
        (5.76, 0.37, 0.09, 196.),
        (6.31, 1.41, 0.22, 145.),
        (9.02, 0.88, 0.035, 158.),
    ];
    let mut tramos = Vec::new();
    for &(start, dur, amp, f0) in &frases {
        if start + dur > seconds as f64 {
            continue;
        }
        let (a, b) = ((start * SR) as usize, ((start + dur) * SR) as usize);
        tramos.push((a, b));
        for i in a..b {
            let t = i as f64 / SR;
            let lt = (i - a) as f64 / (b - a) as f64;
            // Envolvente con ataque/caída y temblor silábico ~4,3 Hz.
            let env = (lt * 9.).min(1.) * ((1. - lt) * 7.).min(1.)
                * (0.72 + 0.28 * (2. * std::f64::consts::PI * 4.3 * t).sin());
            let vibrato = 1. + 0.006 * (2. * std::f64::consts::PI * 5.1 * t).sin();
            let v: f64 = (1..=14)
                .map(|k| {
                    amp / (k as f64).powf(1.15)
                        * (2. * std::f64::consts::PI * f0 * vibrato * k as f64 * t
                            + 0.3 * k as f64)
                            .sin()
                })
                .sum();
            // Sibilante breve al final de cada frase.
            let sib = if lt > 0.93 {
                amp * 0.5 * (2. * std::f64::consts::PI * 7200. * t).sin()
            } else {
                0.
            };
            let s = (v * env + sib * env) as f32;
            clean[i] = [s, s * 0.94];
        }
    }
    (clean, tramos)
}

fn snr_db(clean: &[[f32; 2]], x: &[[f32; 2]], tramos: Option<&[(usize, usize)]>) -> f64 {
    let (mut signal, mut error) = (0f64, 0f64);
    let mut add = |i: usize| {
        for ch in 0..2 {
            signal += (clean[i][ch] as f64).powi(2);
            error += ((x[i][ch] - clean[i][ch]) as f64).powi(2);
        }
    };
    match tramos {
        Some(ts) => {
            for &(a, b) in ts {
                for i in a..b.min(clean.len()) {
                    add(i);
                }
            }
        }
        None => {
            for i in 0..clean.len() {
                add(i);
            }
        }
    }
    10. * (signal / error.max(1e-18)).log10()
}

fn rms(x: &[[f32; 2]], a: usize, b: usize) -> f64 {
    let seg = &x[a..b];
    (seg.iter().flat_map(|f| f.iter()).map(|v| (*v as f64).powi(2)).sum::<f64>()
        / (seg.len() * 2) as f64)
        .sqrt()
}

fn a_bytes(x: &[[f32; 2]]) -> Vec<u8> {
    x.iter().flat_map(|f| f.iter().flat_map(|v| v.to_le_bytes())).collect()
}
fn de_bytes(b: &[u8]) -> Vec<[f32; 2]> {
    b.chunks_exact(8)
        .map(|c| {
            [
                f32::from_le_bytes(c[..4].try_into().unwrap()),
                f32::from_le_bytes(c[4..].try_into().unwrap()),
            ]
        })
        .collect()
}

#[test]
fn rosa_marron_dialogo_irregular_restauracion_espectral() {
    let seconds = 11;
    let (clean, tramos) = dialogo_irregular(seconds);
    let n = clean.len();
    let ruido = ruido_rosa_marron(n, 4242, 0.028);
    let mut damaged = clean.clone();
    for (i, f) in damaged.iter_mut().enumerate() {
        f[0] += ruido[i] as f32;
        f[1] += (ruido[i] * 0.9) as f32;
    }
    // Perfil: 2 s del mismo ruido (otra semilla, misma estadística).
    let perfil_ruido = ruido_rosa_marron(2 * 48000, 777, 0.028);
    let perfil: Vec<[f32; 2]> =
        perfil_ruido.iter().map(|v| [*v as f32, (*v * 0.9) as f32]).collect();
    let antes = snr_db(&clean, &damaged, Some(&tramos));
    let antes_total = snr_db(&clean, &damaged, None);
    let mut out = Vec::new();
    restore(
        &a_bytes(&damaged)[..],
        &a_bytes(&perfil)[..],
        &mut out,
        std::io::sink(),
        Settings { reduction_db: 12., echo: None },
        &|| false,
    )
    .unwrap();
    let restored = de_bytes(&out);
    assert_eq!(restored.len(), n);
    let despues = snr_db(&clean, &restored, Some(&tramos));
    let despues_total = snr_db(&clean, &restored, None);
    // Ruido residual en la pausa larga (2,2–3,7 s): cuánto baja el suelo.
    let suelo_antes = rms(&damaged, 105_600, 177_600);
    let suelo_despues = rms(&restored, 105_600, 177_600);
    eprintln!(
        "ROSA/MARRÓN diálogo irregular: SNR frases {antes:.2} -> {despues:.2} dB; total {antes_total:.2} -> {despues_total:.2} dB; suelo pausa {:.1} -> {:.1} dBFS",
        20. * suelo_antes.log10(),
        20. * suelo_despues.log10()
    );
    assert!(despues > antes + 2., "SNR frases {antes:.2} -> {despues:.2}");
    assert!(suelo_despues < suelo_antes * 0.5, "suelo {suelo_antes} -> {suelo_despues}");
}

#[test]
fn hum_con_deriva_rechazo_medido() {
    // Hum de generador/red inestable: fundamental deriva 50 -> 49,2 ->
    // 50,8 Hz en 6 s, 4 armónicos con amplitudes decrecientes, sobre
    // un tono de programa a 55 Hz y 220 Hz que no debe desaparecer.
    let n = 6 * 48000;
    let mut phase = 0f64;
    let mut x: Vec<[f32; 2]> = Vec::with_capacity(n);
    let mut hum_solo: Vec<[f32; 2]> = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f64 / SR;
        let f0 = 50. + 0.8 * (2. * std::f64::consts::PI * t / 6. - std::f64::consts::FRAC_PI_2).sin();
        phase += 2. * std::f64::consts::PI * f0 / SR;
        let hum: f64 = (1..=4).map(|k| 0.05 / k as f64 * (phase * k as f64).sin()).sum();
        let programa = 0.10 * (2. * std::f64::consts::PI * 220. * t).sin()
            + 0.04 * (2. * std::f64::consts::PI * 55. * t).sin();
        x.push([(hum + programa) as f32; 2]);
        hum_solo.push([hum as f32; 2]);
    }
    let mut y = x.clone();
    dehum(&mut y, &Dehum::default()).unwrap();
    // Rechazo: RMS residual atribuible al hum (y - programa ideal no es
    // separable tras el notch; se mide el hum solo pasado por dehum).
    let mut hum_y = hum_solo.clone();
    dehum(&mut hum_y, &Dehum::default()).unwrap();
    let a = 48000; // tras el transitorio del notch
    let rechazo = 20. * (rms(&hum_solo, a, n) / rms(&hum_y, a, n)).log10();
    // Daño al programa: tono 220 Hz solo.
    let tono: Vec<[f32; 2]> = (0..n)
        .map(|i| [(0.10 * (2. * std::f64::consts::PI * 220. * i as f64 / SR).sin()) as f32; 2])
        .collect();
    let mut tono_y = tono.clone();
    dehum(&mut tono_y, &Dehum::default()).unwrap();
    let dano_220 = 20. * (rms(&tono_y, a, n) / rms(&tono, a, n)).log10();
    eprintln!(
        "HUM DERIVA ±0,8 Hz: rechazo {rechazo:.1} dB (banda ±1,6 %; antes 7,3); programa 220 Hz {dano_220:.2} dB"
    );
    assert!(rechazo > 15., "rechazo con deriva {rechazo:.1} dB (antes 7,3 con notch único)");
    assert!(dano_220 > -0.6, "daño 220 Hz {dano_220:.2} dB");
}

#[test]
fn clicks_densos_sobre_dialogo_y_rosa() {
    let seconds = 11;
    let (clean, tramos) = dialogo_irregular(seconds);
    let n = clean.len();
    let ruido = ruido_rosa_marron(n, 99, 0.012);
    let mut damaged = clean.clone();
    for (i, f) in damaged.iter_mut().enumerate() {
        f[0] += ruido[i] as f32;
        f[1] += ruido[i] as f32;
    }
    // Clicks densos: cada 150–900 muestras, ancho 1–3, amplitud
    // 0,25–0,95 con signo y decaimiento; ~1000 clicks en 11 s.
    let mut rng = Rng(31337);
    let mut clicks = 0usize;
    let mut at = 500usize;
    while at + 4 < n {
        let amp = 0.25 + 0.7 * (rng.next() * 0.5 + 0.5);
        let signo = if rng.next() > 0. { 1. } else { -1. };
        let ancho = 1 + ((rng.next() * 0.5 + 0.5) * 3.) as usize;
        for k in 0..ancho {
            let v = (signo * amp * 0.55f64.powi(k as i32)) as f32;
            damaged[at + k][0] += v;
            damaged[at + k][1] += v * 0.8;
        }
        clicks += 1;
        at += 150 + ((rng.next() * 0.5 + 0.5) * 750.) as usize;
    }
    let antes = snr_db(&clean, &damaged, Some(&tramos));
    let mut y = damaged.clone();
    let rep = declick(&mut y, &Declick::default()).unwrap();
    let despues = snr_db(&clean, &y, Some(&tramos));
    eprintln!(
        "CLICKS DENSOS: {clicks} clicks; reparados {} runs/{} muestras, saltados {}; SNR frases {antes:.2} -> {despues:.2} dB",
        rep.repaired_runs, rep.repaired_samples, rep.skipped_runs
    );
    assert!(despues > antes + 3., "SNR {antes:.2} -> {despues:.2}");
    assert!(rep.repaired_runs > clicks / 2, "reparados {} de {clicks}", rep.repaired_runs);
}

#[test]
fn musica_cambio_de_tempo_adaptativo() {
    // Kick+hat sintéticos: 90 BPM 8 s -> rampa a 140 BPM en 8 s ->
    // 140 BPM 8 s. El tracker adaptativo debe seguir la rampa; el
    // global declara un solo BPM (límite conocido, se mide).
    let mut x = vec![0f32; 24 * 48000];
    let mut beats_verdad: Vec<usize> = Vec::new();
    let mut t = 0.25f64;
    while t < 23.5 {
        let bpm = if t < 8. {
            90.
        } else if t < 16. {
            90. + 50. * (t - 8.) / 8.
        } else {
            140.
        };
        beats_verdad.push((t * SR) as usize);
        let at = (t * SR) as usize;
        for j in 0..2400 {
            if at + j < x.len() {
                let lt = j as f64 / SR;
                x[at + j] += (0.85 * (-lt * 55.).exp()
                    * (2. * std::f64::consts::PI * (58. + 70. * (-lt * 90.).exp()) * lt).sin())
                    as f32;
            }
        }
        // Hat a contratiempo.
        let hat = at + (30. / bpm * SR) as usize;
        for j in 0..700 {
            if hat + j < x.len() {
                let lt = j as f64 / SR;
                x[hat + j] += (0.22 * (-lt * 320.).exp()
                    * (2. * std::f64::consts::PI * 8200. * lt).sin()) as f32;
            }
        }
        t += 60. / bpm;
    }
    let (map, trace) = douno_audio_analysis::analyze_with_trace(&x, "tempo".into());
    // Beats detectados cerca de la verdad (±60 ms).
    let cerca = beats_verdad
        .iter()
        .filter(|&&b| {
            map.beats.iter().any(|d| (d.sample as i64 - b as i64).abs() <= 2880)
        })
        .count();
    let bpm_inicio: Vec<f32> = trace.iter().take(4).map(|p| p.bpm).collect();
    let bpm_fin: Vec<f32> = trace.iter().rev().take(4).map(|p| p.bpm).collect();
    eprintln!(
        "TEMPO 90->140: beats {}/{} a ±60 ms; bpm mediano {:?}; traza inicio {bpm_inicio:?} fin {bpm_fin:?}; confianza {:.2}",
        cerca,
        beats_verdad.len(),
        map.bpm,
        map.confidence
    );
    assert!(cerca >= 36, "beats {cerca}/{} (antes 0: fase hat y cadena desde 14 s)", beats_verdad.len());
}
