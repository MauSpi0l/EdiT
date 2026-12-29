//! Material de prueba exigente de vídeo (tercera ola): chroma imperfecto
//! (fondo no uniforme con viñeta/gradiente, spill fuerte, ruido de
//! borde) y planos con movimiento/parallax para tracking y
//! estabilización. Todo generado localmente con verdad conocida; los
//! números se imprimen con `--nocapture`.
use douno_linear_render::keying::{matte_mae, spill_excess, KeyMode, Keyer};
use douno_linear_render::stabilize::{
    corrections, estimate_path, jitter_rms, smooth_path, StabilizeParams,
};
use douno_linear_render::tracking::{track_sequence, TrackParams};

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        self.0 as f64 / u32::MAX as f64 * 2. - 1.
    }
}

/// Textura suave determinista (value noise bilineal), como la de las
/// pruebas de máscara trackeada pero parametrizable por escala.
fn textura(x: f64, y: f64, escala: f64, seed: u32) -> f64 {
    let hash = |i: i64, j: i64| -> f64 {
        let mut n = (i as u32).wrapping_mul(0x9e3779b9)
            ^ (j as u32).wrapping_mul(0x85ebca6b)
            ^ seed;
        n = (n ^ (n >> 16)).wrapping_mul(0x7feb352d);
        n = (n ^ (n >> 15)).wrapping_mul(0x846ca68b);
        ((n ^ (n >> 16)) % 251) as f64 / 250.
    };
    let (gx, gy) = (x / escala, y / escala);
    let (i, j) = (gx.floor() as i64, gy.floor() as i64);
    let (fx, fy) = (gx - i as f64, gy - j as f64);
    let top = hash(i, j) * (1. - fx) + hash(i + 1, j) * fx;
    let bottom = hash(i, j + 1) * (1. - fx) + hash(i + 1, j + 1) * fx;
    top * (1. - fy) + bottom * fy
}

#[test]
fn chroma_imperfecto_fondo_no_uniforme_spill_y_ruido() {
    // Pantalla verde realista: gradiente de iluminación 0,45x..1,05x
    // (viñeta + caída lateral), ruido de sensor sigma ~0,012 en lineal,
    // sujeto cálido con borde analítico de 2 px y spill fuerte
    // (+0,28 de verde) en el fleco opaco de 8 px.
    let (w, h) = (96usize, 72usize);
    let fg = [0.62, 0.50, 0.44];
    let screen = [0.02, 0.55, 0.05];
    let bg = [0.45, 0.10, 0.50];
    let mut rng = Rng(20261228);
    let mut observed = Vec::with_capacity(w * h);
    let mut truth = Vec::with_capacity(w * h);
    let mut fringe = Vec::with_capacity(w * h);
    let mut fondo = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let dx = (28. - x as f32).max(x as f32 - 67.);
            let dy = (18. - y as f32).max(y as f32 - 53.);
            let outside = dx.max(dy);
            let a = (0.5 - outside / 2.).clamp(0., 1.);
            // Iluminación no uniforme de la pantalla.
            let shade = 0.45
                + 0.60 * (x as f32 / w as f32) * (1. - (y as f32 / h as f32 - 0.5).abs());
            let mut p: [f32; 3] =
                std::array::from_fn(|i| fg[i] * a + screen[i] * shade * (1. - a));
            if a == 1. && outside > -8. {
                p[1] += 0.28 * (1. + outside / 8.); // spill fuerte
            }
            for v in &mut p {
                *v = (*v as f64 + rng.next() * 0.012).clamp(0., 1.) as f32;
            }
            observed.push(p);
            truth.push(a);
            fringe.push(a == 1. && outside > -8.);
            fondo.push(a == 0.);
        }
    }
    // Keyer por defecto actual (distancia CbCr normalizada por luma,
    // invariante al sombreado) calibrado a la pantalla nominal.
    let k = Keyer {
        mode: KeyMode::Chroma { key: [36, 189, 57] },
        threshold: 180,
        softness: 400,
        unmix: 1000,
        ..Default::default()
    };
    assert!(k.shade_invariant);
    // Regresión: el modo antiguo (CbCr crudo) leía el fondo sombreado
    // como sujeto; un payload aprobado antes del campo conserva ese
    // modo exacto (serde default = false), sin cambio silencioso.
    let antiguo: Keyer = serde_json::from_value(serde_json::json!({
        "mode": {"Chroma": {"key": [36, 189, 57]}},
        "threshold": 50, "softness": 100, "despill": 1000,
        "despill_limit": 0, "unmix": 0, "choke_px": 0,
        "feather_px": 0, "invert": false
    }))
    .unwrap();
    assert!(!antiguo.shade_invariant);
    let sombreado = [screen[0] * 0.45, screen[1] * 0.45, screen[2] * 0.45];
    assert!(antiguo.alpha_of(sombreado) > 0.3, "modo antiguo: {}", antiguo.alpha_of(sombreado));
    assert!(k.alpha_of(sombreado) < 0.05, "invariante: {}", k.alpha_of(sombreado));
    let alpha = k.matte(&observed, w, h).unwrap();
    let mae = matte_mae(&alpha, &truth);
    let alpha_fondo: f64 = alpha
        .iter()
        .zip(&fondo)
        .filter(|(_, f)| **f)
        .map(|(a, _)| *a as f64)
        .sum::<f64>()
        / fondo.iter().filter(|f| **f).count() as f64;
    let keyed = k.apply_frame(&observed, w, h).unwrap();
    let comp_mae: f64 = keyed
        .iter()
        .zip(&truth)
        .map(|(p, a)| {
            (0..3)
                .map(|i| {
                    let got = p.rgb[i] + bg[i] * (1. - p.a);
                    let want = fg[i] * a + bg[i] * (1. - a);
                    (got - want).abs() as f64
                })
                .sum::<f64>()
                / 3.
        })
        .sum::<f64>()
        / keyed.len() as f64;
    let straight: Vec<[f32; 3]> =
        observed.iter().map(|p| k.despilled(*p, k.alpha_of(*p))).collect();
    let spill = spill_excess(&straight, 1, &fringe);
    eprintln!(
        "CHROMA IMPERFECTO: alpha MAE {mae:.4}; alpha medio en fondo {alpha_fondo:.4}; composite MAE {comp_mae:.4}; spill fleco {spill:.4}"
    );
    assert!(alpha_fondo < 0.05, "fondo no uniforme leído como sujeto: {alpha_fondo:.3}");
    assert!(mae < 0.03, "alpha MAE {mae:.4}");
    assert!(spill < 0.02, "spill residual {spill:.4}");
}

#[test]
fn tracking_parallax_fondo_contra_sujeto() {
    // Sujeto texturizado moviéndose (1,8, -0,7) px/frame sobre fondo
    // texturizado que se mueve en contra (-0,6, 0,3): parallax real.
    // El parche semilla es del sujeto; el fondo dentro del parche se
    // desplaza respecto a él.
    let (w, h, n) = (160usize, 120usize, 28usize);
    let centro = |f: usize| [52. + 1.8 * f as f64, 66. - 0.7 * f as f64];
    let frames: Vec<Vec<u8>> = (0..n)
        .map(|f| {
            let c = centro(f);
            (0..w * h)
                .map(|i| {
                    let (x, y) = ((i % w) as f64, (i / w) as f64);
                    let d = ((x - c[0]).powi(2) + (y - c[1]).powi(2)).sqrt();
                    let v = if d < 17. {
                        // Sujeto: textura fina que viaja con él.
                        40. + 190. * textura(x - c[0] + 200., y - c[1] + 200., 3.5, 7)
                    } else {
                        // Fondo: textura gruesa en contra.
                        30. + 150. * textura(x + 0.6 * f as f64, y - 0.3 * f as f64, 9., 13)
                    };
                    v.clamp(0., 255.) as u8
                })
                .collect()
        })
        .collect();
    let seed = centro(0);
    let steps = track_sequence(&frames, w, h, seed, &TrackParams::default()).unwrap();
    let aceptados = steps.iter().filter(|s| s.accepted).count();
    let rms = (steps
        .iter()
        .filter(|s| s.accepted)
        .map(|s| {
            let c = centro(s.frame);
            (s.x - c[0]).powi(2) + (s.y - c[1]).powi(2)
        })
        .sum::<f64>()
        / aceptados.max(1) as f64)
        .sqrt();
    eprintln!(
        "TRACKING PARALLAX: aceptados {aceptados}/{n}; error RMS {rms:.3} px; score mín {:.3}",
        steps.iter().filter(|s| s.accepted).map(|s| s.score).fold(1., f64::min)
    );
    assert!(aceptados >= n - 2, "aceptados {aceptados}/{n}");
    assert!(rms < 0.6, "RMS {rms:.3} px");
}

#[test]
fn estabilizacion_parallax_sujeto_independiente() {
    // Cámara con paneo + jitter sobre fondo dominante; un sujeto
    // grande (30 % del frame) se mueve independiente en contra. La
    // estimación global debe seguir al fondo (mayoría robusta), no al
    // sujeto, y el jitter debe caer.
    let (w, h, n) = (192usize, 144usize, 30usize);
    let cam = |f: usize| {
        [
            1.1 * f as f64 + 2.2 * (f as f64 * 1.7).sin(),
            0.4 * f as f64 + 1.8 * (f as f64 * 2.3).cos(),
        ]
    };
    let frames: Vec<Vec<u8>> = (0..n)
        .map(|f| {
            let c = cam(f);
            let sujeto = [60. + 2.6 * f as f64, 100. - 1.2 * f as f64];
            (0..w * h)
                .map(|i| {
                    let (x, y) = ((i % w) as f64, (i / w) as f64);
                    let v = if (x - sujeto[0]).abs() < 34. && (y - sujeto[1]).abs() < 26. {
                        50. + 180. * textura(x - sujeto[0] + 300., y - sujeto[1] + 300., 4., 21)
                    } else {
                        35. + 170. * textura(x + c[0], y + c[1], 6., 5)
                    };
                    v.clamp(0., 255.) as u8
                })
                .collect()
        })
        .collect();
    let params = StabilizeParams::default();
    let path = estimate_path(&frames, w, h, &params).unwrap();
    // Verdad: el contenido del fondo se desplaza -cam(f) respecto al
    // frame 0... el estimador mide desplazamiento de contenido entre
    // frames consecutivos acumulado; comparamos la forma (centrada).
    let verdad: Vec<[f64; 2]> = (0..n).map(|f| [-cam(f)[0] + cam(0)[0], -cam(f)[1] + cam(0)[1]]).collect();
    let err = (path
        .iter()
        .zip(&verdad)
        .map(|(p, v)| (p[0] - v[0]).powi(2) + (p[1] - v[1]).powi(2))
        .sum::<f64>()
        / n as f64)
        .sqrt();
    let smoothed = smooth_path(&path, &params);
    let corr = corrections(&path, &smoothed);
    let (j_antes, j_despues) = (jitter_rms(&path), jitter_rms(&smoothed));
    eprintln!(
        "ESTABILIZACIÓN PARALLAX: error de trayectoria RMS {err:.3} px; jitter {j_antes:.3} -> {j_despues:.3} px/f²; corrección máx {:.2} px",
        corr.iter().map(|c| c[0].hypot(c[1])).fold(0., f64::max)
    );
    assert!(err < 1.0, "trayectoria RMS {err:.3} px (¿siguió al sujeto?)");
    assert!(j_despues < j_antes * 0.4, "jitter {j_antes:.3} -> {j_despues:.3}");
}

#[test]
fn rendimiento_tracking_medido() {
    // Ruta caliente: track_sequence (NCC subpíxel + ida/vuelta por
    // frame) sobre 120 frames 192x144 con parallax. Se imprime el
    // coste por frame; la memoria es O(frame + pasos), sin buffers
    // por candidato que crezcan con la duración.
    let (w, h, n) = (192usize, 144usize, 120usize);
    let centro = |f: usize| [40. + 0.9 * f as f64, 90. - 0.35 * f as f64];
    let frames: Vec<Vec<u8>> = (0..n)
        .map(|f| {
            let c = centro(f);
            (0..w * h)
                .map(|i| {
                    let (x, y) = ((i % w) as f64, (i / w) as f64);
                    let d = ((x - c[0]).powi(2) + (y - c[1]).powi(2)).sqrt();
                    let v = if d < 17. {
                        40. + 190. * textura(x - c[0] + 200., y - c[1] + 200., 3.5, 7)
                    } else {
                        30. + 150. * textura(x + 0.6 * f as f64, y - 0.3 * f as f64, 9., 13)
                    };
                    v.clamp(0., 255.) as u8
                })
                .collect()
        })
        .collect();
    let mut mejor = f64::INFINITY;
    let mut aceptados = 0;
    for _ in 0..3 {
        let t0 = std::time::Instant::now();
        let steps = track_sequence(&frames, w, h, centro(0), &TrackParams::default()).unwrap();
        mejor = mejor.min(t0.elapsed().as_secs_f64() * 1000.);
        aceptados = steps.iter().filter(|s| s.accepted).count();
    }
    eprintln!(
        "RENDIMIENTO TRACKING: {n} frames {w}x{h} en {mejor:.1} ms ({:.2} ms/frame), aceptados {aceptados}/{n}",
        mejor / n as f64
    );
    assert!(aceptados >= n - 2);
}
