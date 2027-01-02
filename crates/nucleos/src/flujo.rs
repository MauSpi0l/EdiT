//! Flujo óptico piramidal (Lucas-Kanade grueso→fino con warping) y
//! segmentación temporal exacta por programación dinámica.
//!
//! El LK plano de [`crate::video`] captura desplazamientos ≲ radio de
//! ventana; la pirámide lo extiende a desplazamientos grandes (cámara,
//! morphing, estabilización) reutilizando ese mismo núcleo por nivel.

use crate::video::{Plano, VectorMovimiento, lucas_kanade};

fn reducir(p: &Plano) -> Plano {
    // Prefiltro gaussiano separable [1,4,6,4,1]/16 antes de diezmar:
    // sin él, la energía sobre Nyquist del nivel grueso se aliasa y el
    // LK grueso persigue fases falsas.
    let borroso = {
        let k = [1.0f32, 4.0, 6.0, 4.0, 1.0];
        let muestra = |x: i64, y: i64| {
            p.en(
                x.clamp(0, p.ancho as i64 - 1) as usize,
                y.clamp(0, p.alto as i64 - 1) as usize,
            )
        };
        let mut tmp = Plano::ceros(p.ancho, p.alto);
        for y in 0..p.alto {
            for x in 0..p.ancho {
                tmp.datos[y * p.ancho + x] = (0..5)
                    .map(|i| k[i] * muestra(x as i64 + i as i64 - 2, y as i64))
                    .sum::<f32>()
                    / 16.0;
            }
        }
        let mut salida = Plano::ceros(p.ancho, p.alto);
        for y in 0..p.alto {
            for x in 0..p.ancho {
                salida.datos[y * p.ancho + x] = (0..5)
                    .map(|i| {
                        k[i] * tmp.en(
                            x,
                            (y as i64 + i as i64 - 2).clamp(0, p.alto as i64 - 1) as usize,
                        )
                    })
                    .sum::<f32>()
                    / 16.0;
            }
        }
        salida
    };
    let p = &borroso;
    let (w, h) = ((p.ancho / 2).max(1), (p.alto / 2).max(1));
    let mut datos = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let (x0, y0) = (2 * x, 2 * y);
            let x1 = (x0 + 1).min(p.ancho - 1);
            let y1 = (y0 + 1).min(p.alto - 1);
            datos[y * w + x] = 0.25 * (p.en(x0, y0) + p.en(x1, y0) + p.en(x0, y1) + p.en(x1, y1));
        }
    }
    Plano {
        ancho: w,
        alto: h,
        datos,
    }
}

fn muestra_bilineal(p: &Plano, x: f32, y: f32) -> f32 {
    let x = x.clamp(0.0, (p.ancho - 1) as f32);
    let y = y.clamp(0.0, (p.alto - 1) as f32);
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(p.ancho - 1), (y0 + 1).min(p.alto - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    (p.en(x0, y0) * (1.0 - fx) + p.en(x1, y0) * fx) * (1.0 - fy)
        + (p.en(x0, y1) * (1.0 - fx) + p.en(x1, y1) * fx) * fy
}

/// Flujo piramidal denso previo→actual. `niveles` máximo (se detiene si el
/// nivel bajaría de 16 px), `radio` de ventana LK por nivel, `iteraciones`
/// de refinamiento con warping por nivel. Vector por píxel del tamaño
/// original, en píxeles del nivel fino.
pub fn flujo_piramidal(
    previo: &Plano,
    actual: &Plano,
    niveles: usize,
    radio: usize,
    iteraciones: usize,
) -> Vec<VectorMovimiento> {
    assert_eq!((previo.ancho, previo.alto), (actual.ancho, actual.alto));
    let mut pir_prev = vec![previo.clone()];
    let mut pir_act = vec![actual.clone()];
    while pir_prev.len() < niveles.max(1) {
        let ultimo = pir_prev.last().unwrap();
        if ultimo.ancho < 32 || ultimo.alto < 32 {
            break;
        }
        pir_prev.push(reducir(ultimo));
        pir_act.push(reducir(pir_act.last().unwrap()));
    }
    // Flujo del nivel más grueso, propagado y refinado hacia el fino.
    let grueso = pir_prev.len() - 1;
    let (gw, gh) = (pir_prev[grueso].ancho, pir_prev[grueso].alto);
    let mut flujo = vec![(0.0f32, 0.0f32); gw * gh];
    let mut confianza = vec![0.0f32; gw * gh];
    for nivel in (0..=grueso).rev() {
        let (p, a) = (&pir_prev[nivel], &pir_act[nivel]);
        if nivel < grueso {
            // Subir flujo del nivel grueso: ×2 en magnitud, bilineal en espacio.
            let (pw, ph) = (pir_prev[nivel + 1].ancho, pir_prev[nivel + 1].alto);
            let plano_dx = Plano {
                ancho: pw,
                alto: ph,
                datos: flujo.iter().map(|f| f.0).collect(),
            };
            let plano_dy = Plano {
                ancho: pw,
                alto: ph,
                datos: flujo.iter().map(|f| f.1).collect(),
            };
            let plano_cf = Plano {
                ancho: pw,
                alto: ph,
                datos: confianza.clone(),
            };
            let mut nuevo = vec![(0.0f32, 0.0f32); p.ancho * p.alto];
            let mut nueva_cf = vec![0.0f32; p.ancho * p.alto];
            for y in 0..p.alto {
                for x in 0..p.ancho {
                    let (sx, sy) = ((x as f32 + 0.5) * 0.5 - 0.5, (y as f32 + 0.5) * 0.5 - 0.5);
                    nuevo[y * p.ancho + x] = (
                        2.0 * muestra_bilineal(&plano_dx, sx, sy),
                        2.0 * muestra_bilineal(&plano_dy, sx, sy),
                    );
                    nueva_cf[y * p.ancho + x] = muestra_bilineal(&plano_cf, sx, sy);
                }
            }
            flujo = nuevo;
            confianza = nueva_cf;
        }
        for _ in 0..iteraciones.max(1) {
            // Warping: actual deformado por el flujo actual; LK mide el residuo.
            let mut deformado = Plano::ceros(a.ancho, a.alto);
            for y in 0..a.alto {
                for x in 0..a.ancho {
                    let (dx, dy) = flujo[y * a.ancho + x];
                    deformado.datos[y * a.ancho + x] =
                        muestra_bilineal(a, x as f32 + dx, y as f32 + dy);
                }
            }
            let residuo = lucas_kanade(p, &deformado, radio);
            for (i, r) in residuo.iter().enumerate() {
                if r.confianza > 0.0 {
                    flujo[i].0 += r.dx;
                    flujo[i].1 += r.dy;
                    confianza[i] = confianza[i].max(r.confianza);
                }
            }
        }
    }
    flujo
        .into_iter()
        .zip(confianza)
        .map(|((dx, dy), confianza)| VectorMovimiento { dx, dy, confianza })
        .collect()
}

/// Segmentación temporal exacta: parte la serie de rasgos por cuadro en
/// segmentos que minimizan Σ SSE intra-segmento + `penalizacion`·nº segmentos,
/// con longitud mínima `min_len`. DP O(n²·d) con sumas prefijas; óptimo
/// global del objetivo declarado (no heurística voraz). Devuelve los
/// índices de inicio de cada segmento (siempre empieza en 0 si n>0).
/// n acotado a 8192 cuadros por llamada (ventana del llamador).
pub fn segmentar_temporal(rasgos: &[Vec<f32>], penalizacion: f64, min_len: usize) -> Vec<usize> {
    let n = rasgos.len();
    if n == 0 {
        return Vec::new();
    }
    assert!(n <= 8192, "segmentación: ventana > 8192 cuadros");
    let d = rasgos[0].len();
    assert!(rasgos.iter().all(|r| r.len() == d));
    let min_len = min_len.max(1);
    // Prefijos: Σx y Σx² por dimensión.
    let mut pref = vec![vec![0.0f64; d]; n + 1];
    let mut pref2 = vec![0.0f64; n + 1];
    for i in 0..n {
        for k in 0..d {
            pref[i + 1][k] = pref[i][k] + rasgos[i][k] as f64;
        }
        pref2[i + 1] = pref2[i] + rasgos[i].iter().map(|v| (*v as f64).powi(2)).sum::<f64>();
    }
    let coste = |i: usize, j: usize| -> f64 {
        // SSE de [i, j)
        let len = (j - i) as f64;
        let s2 = pref2[j] - pref2[i];
        let media2: f64 = (0..d)
            .map(|k| (pref[j][k] - pref[i][k]).powi(2))
            .sum::<f64>()
            / len;
        (s2 - media2).max(0.0)
    };
    let inf = f64::INFINITY;
    let mut dp = vec![inf; n + 1];
    let mut corte = vec![0usize; n + 1];
    dp[0] = -penalizacion; // el primer segmento no paga extra en la cuenta total
    for j in 1..=n {
        // Último segmento [i, j): respeta min_len salvo que sea el único.
        for i in 0..j {
            if dp[i].is_infinite() {
                continue;
            }
            if j - i < min_len && !(i == 0 && j == n) {
                continue;
            }
            if i > 0 && i < min_len {
                continue;
            }
            let total = dp[i] + coste(i, j) + penalizacion;
            if total < dp[j] {
                dp[j] = total;
                corte[j] = i;
            }
        }
    }
    let mut inicios = Vec::new();
    let mut j = n;
    while j > 0 {
        let i = corte[j];
        inicios.push(i);
        j = i;
    }
    inicios.reverse();
    inicios
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::time::Instant;

    fn textura(w: usize, h: usize) -> Plano {
        // Textura determinista suave (senos cruzados): gradientes en ambas
        // direcciones en todo píxel, sin aliasing brutal al reducir.
        let mut datos = vec![0.0f32; w * h];
        for y in 0..h {
            for x in 0..w {
                // Multioctava como material real: un seno único de alta
                // frecuencia tiene ambigüedad de fase (desplazamiento >
                // medio periodo) que ninguna pirámide puede resolver.
                let (x, y) = (x as f32, y as f32);
                datos[y as usize * w + x as usize] = 0.5
                    + 0.22 * (x * 0.045 + 1.7).sin() * (y * 0.038 + 0.4).cos()
                    + 0.16 * (x * 0.11).sin() * (y * 0.09 + 2.0).cos()
                    + 0.10 * ((x + y) * 0.21).sin()
                    + 0.06 * (x * 0.37).sin() * (y * 0.29).cos();
            }
        }
        Plano {
            ancho: w,
            alto: h,
            datos,
        }
    }

    fn desplazar(p: &Plano, dx: f32, dy: f32) -> Plano {
        let mut datos = vec![0.0f32; p.ancho * p.alto];
        for y in 0..p.alto {
            for x in 0..p.ancho {
                datos[y * p.ancho + x] = muestra_bilineal(p, x as f32 - dx, y as f32 - dy);
            }
        }
        Plano {
            ancho: p.ancho,
            alto: p.alto,
            datos,
        }
    }

    #[test]
    fn piramidal_captura_desplazamiento_grande() {
        let previo = textura(256, 192);
        let actual = desplazar(&previo, 12.0, -7.0);
        let t = Instant::now();
        let flujo = flujo_piramidal(&previo, &actual, 5, 3, 3);
        let ms = t.elapsed().as_secs_f64() * 1e3;
        // Mediana en el interior (bordes con clamp no cuentan).
        let mut dxs: Vec<f32> = Vec::new();
        let mut dys: Vec<f32> = Vec::new();
        for y in 24..168 {
            for x in 24..232 {
                let v = flujo[y * 256 + x];
                dxs.push(v.dx);
                dys.push(v.dy);
            }
        }
        dxs.sort_by(|a, b| a.total_cmp(b));
        dys.sort_by(|a, b| a.total_cmp(b));
        let (mdx, mdy) = (dxs[dxs.len() / 2], dys[dys.len() / 2]);
        // Comparación honesta: LK plano con el mismo radio.
        let plano = lucas_kanade(&previo, &actual, 3);
        let mut pdx: Vec<f32> = Vec::new();
        for y in 24..168 {
            for x in 24..232 {
                pdx.push(plano[y * 256 + x].dx);
            }
        }
        pdx.sort_by(|a, b| a.total_cmp(b));
        let mpdx = pdx[pdx.len() / 2];
        println!(
            "piramidal 256x192: mediana=({mdx:.2},{mdy:.2}) esperado=(12,-7) {ms:.1} ms; LK plano mediana dx={mpdx:.2}"
        );
        assert!((mdx - 12.0).abs() < 1.0, "dx mediano {mdx}");
        assert!((mdy + 7.0).abs() < 1.0, "dy mediano {mdy}");
    }

    #[test]
    fn segmentacion_exacta_recupera_cortes() {
        // Tres regímenes con medias distintas + ruido determinista pequeño.
        let mut rasgos = Vec::new();
        for i in 0..300 {
            let base = if i < 100 {
                [0.0, 1.0]
            } else if i < 210 {
                [2.0, -1.0]
            } else {
                [-1.5, 0.5]
            };
            let ruido = ((i * 2654435761usize) % 100) as f32 / 1000.0 - 0.05;
            rasgos.push(vec![base[0] + ruido, base[1] - ruido]);
        }
        let cortes = segmentar_temporal(&rasgos, 5.0, 10);
        println!("cortes = {cortes:?} (esperado [0,100,210])");
        assert_eq!(cortes.len(), 3);
        assert!((cortes[1] as i64 - 100).abs() <= 2);
        assert!((cortes[2] as i64 - 210).abs() <= 2);
        // Penalización enorme → un solo segmento; serie constante → uno.
        assert_eq!(segmentar_temporal(&rasgos, 1e9, 10), vec![0]);
        let constante = vec![vec![1.0f32]; 50];
        assert_eq!(segmentar_temporal(&constante, 0.1, 5), vec![0]);
        assert!(segmentar_temporal(&[], 1.0, 1).is_empty());
    }
}
