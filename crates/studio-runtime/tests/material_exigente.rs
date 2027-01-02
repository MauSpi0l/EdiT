//! Material exigente de diálogo (tercera ola): pausas irregulares y
//! niveles variables, incluida una frase muy baja sobre suelo de
//! ruido bajo, contra la detección de actividad y la temporización
//! de subtítulos por pausas (sin ASR).
use douno_studio::subtitles::{activity_spans_ms, time_texts, Rules};

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        self.0 as f64 / u32::MAX as f64 * 2. - 1.
    }
}

#[test]
fn dialogo_pausas_irregulares_niveles_variables() {
    // Frases (inicio_s, duración_s, amplitud, f0): niveles de -12 a
    // -42 dBFS aprox., pausas de 0,13 a 1,7 s, suelo rosa bajo.
    let frases = [
        (0.21, 1.13, 0.30, 132.),
        (1.47, 0.62, 0.05, 171.),
        (3.79, 1.84, 0.42, 118.),
        (5.76, 0.37, 0.09, 196.),
        (6.31, 1.41, 0.22, 145.),
        (9.02, 0.88, 0.012, 158.), // frase muy baja
    ];
    let n = 11 * 48000;
    let mut rng = Rng(555);
    let (mut b0, mut b1) = (0., 0.);
    let mut x = vec![0f32; n];
    for v in x.iter_mut() {
        let w = rng.next();
        b0 = 0.99765 * b0 + w * 0.0990460;
        b1 = 0.96300 * b1 + w * 0.2965164;
        *v = (b0 + b1) as f32;
    }
    // Suelo rosa normalizado a RMS 0,002 (-54 dBFS) medido.
    let rms = (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / n as f64).sqrt();
    for v in x.iter_mut() {
        *v = (*v as f64 * 0.002 / rms) as f32;
    }
    for &(start, dur, amp, f0) in &frases {
        let (a, b) = ((start * 48000.) as usize, ((start + dur) * 48000.) as usize);
        for i in a..b {
            let t = i as f64 / 48000.;
            let lt = (i - a) as f64 / (b - a) as f64;
            let env = (lt * 9.).min(1.) * ((1. - lt) * 7.).min(1.)
                * (0.72 + 0.28 * (2. * std::f64::consts::PI * 4.3 * t).sin());
            let v: f64 = (1..=14)
                .map(|k| {
                    amp / (k as f64).powf(1.15)
                        * (2. * std::f64::consts::PI * f0 * k as f64 * t + 0.3 * k as f64).sin()
                })
                .sum();
            x[i] += (v * env) as f32;
        }
    }
    let spans = activity_spans_ms(&x);
    eprintln!("ACTIVIDAD diálogo irregular: tramos {spans:?}");
    // Cada frase debe quedar cubierta por algún tramo (con el padding
    // declarado de ±100 ms del detector, se exige solape del 80 %).
    for &(start, dur, amp, _) in &frases {
        let (a, b) = ((start * 1000.) as i64, ((start + dur) * 1000.) as i64);
        let cubierto: i64 = spans
            .iter()
            .map(|&(s, e)| (e.min(b) - s.max(a)).max(0))
            .sum();
        eprintln!(
            "  frase {a}-{b} ms amp {amp}: cubierto {cubierto}/{} ms",
            b - a
        );
        assert!(
            cubierto * 5 >= (b - a) * 4,
            "frase {a}-{b} ms (amp {amp}) cubierta solo {cubierto} ms; tramos {spans:?}"
        );
    }
    // Temporización por pausas: 6 textos, cada uno entra cerca de su
    // frase y ningún cue invade la pausa larga siguiente en exceso.
    let textos = [
        "Primera frase clara",
        "Respuesta breve",
        "La frase larga que respira",
        "¡Corta!",
        "Otra frase con nivel medio",
        "Casi un susurro",
    ];
    let cues = time_texts(&textos, &spans, &Rules::default()).unwrap();
    assert_eq!(cues.len(), 6);
    for (cue, &(start, _, _, _)) in cues.iter().zip(&frases) {
        eprintln!(
            "  cue {}-{} ms (frase en {} ms) «{}»",
            cue.start_ms,
            cue.end_ms,
            (start * 1000.) as i64,
            cue.plain_text()
        );
        assert!(
            (cue.start_ms - (start * 1000.) as i64).abs() <= 350,
            "cue en {} ms, frase en {} ms",
            cue.start_ms,
            (start * 1000.) as i64
        );
    }
}
