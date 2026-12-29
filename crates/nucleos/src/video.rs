//! Núcleo 1 — video: remuestreo bicúbico, convolución separable, DCT 8×8 y
//! flujo óptico clásico (Lucas-Kanade denso, Horn-Schunck).
//!
//! Todo opera sobre planos FP32 de un canal; el color viaja canal a canal o
//! por [`crate::color`]. Bordes por clamp (replicación), declarado en cada
//! función: ningún píxel se inventa fuera del plano.

/// Plano FP32 de un canal, row-major.
#[derive(Clone, Debug, PartialEq)]
pub struct Plano {
    pub ancho: usize,
    pub alto: usize,
    pub datos: Vec<f32>,
}

impl Plano {
    pub fn nuevo(ancho: usize, alto: usize, datos: Vec<f32>) -> Option<Self> {
        (ancho > 0 && alto > 0 && datos.len() == ancho * alto).then_some(Self {
            ancho,
            alto,
            datos,
        })
    }
    pub fn ceros(ancho: usize, alto: usize) -> Self {
        Self {
            ancho,
            alto,
            datos: vec![0.0; ancho * alto],
        }
    }
    #[inline]
    pub fn en(&self, x: usize, y: usize) -> f32 {
        self.datos[y * self.ancho + x]
    }
    /// Muestra con clamp de coordenadas a los bordes.
    #[inline]
    fn clamp(&self, x: i64, y: i64) -> f32 {
        let cx = x.clamp(0, self.ancho as i64 - 1) as usize;
        let cy = y.clamp(0, self.alto as i64 - 1) as usize;
        self.en(cx, cy)
    }
}

/// Núcleo cúbico de Catmull-Rom (a = -0.5): interpola, C1, soporte 2.
fn catmull_rom(t: f32) -> f32 {
    let t = t.abs();
    if t < 1.0 {
        1.5 * t * t * t - 2.5 * t * t + 1.0
    } else if t < 2.0 {
        -0.5 * t * t * t + 2.5 * t * t - 4.0 * t + 2.0
    } else {
        0.0
    }
}

/// Muestra bicúbica en coordenadas continuas de píxel (centros en enteros).
pub fn muestra_bicubica(p: &Plano, x: f32, y: f32) -> f32 {
    let (x0, y0) = (x.floor() as i64, y.floor() as i64);
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let mut suma = 0.0f32;
    for j in -1..=2i64 {
        let wy = catmull_rom(fy - j as f32);
        let mut fila = 0.0f32;
        for i in -1..=2i64 {
            fila += catmull_rom(fx - i as f32) * p.clamp(x0 + i, y0 + j);
        }
        suma += wy * fila;
    }
    suma
}

/// Redimensiona con bicúbica; mapeo de centros alineados (align_corners=false).
pub fn redimensionar_bicubica(p: &Plano, ancho: usize, alto: usize) -> Plano {
    let mut out = Plano::ceros(ancho, alto);
    let (sx, sy) = (p.ancho as f32 / ancho as f32, p.alto as f32 / alto as f32);
    for y in 0..alto {
        for x in 0..ancho {
            out.datos[y * ancho + x] =
                muestra_bicubica(p, (x as f32 + 0.5) * sx - 0.5, (y as f32 + 0.5) * sy - 0.5);
        }
    }
    out
}

/// Convolución separable: núcleo horizontal `kx` y vertical `ky`, centrados
/// (longitud impar), bordes clamp. Coste O(n·(|kx|+|ky|)) frente a
/// O(n·|kx|·|ky|) de la convolución 2D directa del mismo núcleo separable.
pub fn convolucion_separable(p: &Plano, kx: &[f32], ky: &[f32]) -> Plano {
    assert!(kx.len() % 2 == 1 && ky.len() % 2 == 1, "núcleos impares");
    let (rx, ry) = ((kx.len() / 2) as i64, (ky.len() / 2) as i64);
    let mut tmp = Plano::ceros(p.ancho, p.alto);
    for y in 0..p.alto {
        for x in 0..p.ancho {
            tmp.datos[y * p.ancho + x] = kx
                .iter()
                .enumerate()
                .map(|(i, &k)| k * p.clamp(x as i64 + i as i64 - rx, y as i64))
                .sum();
        }
    }
    let mut out = Plano::ceros(p.ancho, p.alto);
    for y in 0..p.alto {
        for x in 0..p.ancho {
            out.datos[y * p.ancho + x] = ky
                .iter()
                .enumerate()
                .map(|(j, &k)| k * tmp.clamp(x as i64, y as i64 + j as i64 - ry))
                .sum();
        }
    }
    out
}

/// DCT-II ortonormal 8×8 (la de JPEG sin cuantizar): energía preservada.
pub fn dct_ii_8x8(bloque: &[f32; 64]) -> [f32; 64] {
    dct_8x8(bloque, false)
}

/// DCT-III ortonormal 8×8, inversa exacta de [`dct_ii_8x8`].
pub fn idct_iii_8x8(coef: &[f32; 64]) -> [f32; 64] {
    dct_8x8(coef, true)
}

fn dct_8x8(entrada: &[f32; 64], inversa: bool) -> [f32; 64] {
    // Matriz ortonormal M[k][n] = α(k)·cos(π(2n+1)k/16); DCT = M·X·Mᵀ,
    // inversa = Mᵀ·X·M. Separable: filas y columnas.
    let mut m = [[0f32; 8]; 8];
    for (k, fila) in m.iter_mut().enumerate() {
        let alfa = if k == 0 {
            (1.0f32 / 8.0).sqrt()
        } else {
            (2.0f32 / 8.0).sqrt()
        };
        for (n, v) in fila.iter_mut().enumerate() {
            *v = alfa * (std::f32::consts::PI * (2 * n + 1) as f32 * k as f32 / 16.0).cos();
        }
    }
    let aplicar = |x: &[f32; 64], transpuesta: bool| -> [f32; 64] {
        let mut tmp = [0f32; 64];
        for y in 0..8 {
            for k in 0..8 {
                tmp[y * 8 + k] = (0..8)
                    .map(|n| {
                        let coef = if transpuesta { m[n][k] } else { m[k][n] };
                        coef * x[y * 8 + n]
                    })
                    .sum();
            }
        }
        let mut out = [0f32; 64];
        for x in 0..8 {
            for k in 0..8 {
                out[k * 8 + x] = (0..8)
                    .map(|n| {
                        let coef = if transpuesta { m[n][k] } else { m[k][n] };
                        coef * tmp[n * 8 + x]
                    })
                    .sum();
            }
        }
        out
    };
    aplicar(entrada, inversa)
}

/// Vector de movimiento en píxeles por cuadro, con confianza 0..=1 derivada
/// del menor autovalor del tensor de estructura (apertura: si la ventana no
/// tiene textura en dos direcciones, la confianza cae y se declara).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VectorMovimiento {
    pub dx: f32,
    pub dy: f32,
    pub confianza: f32,
}

/// Lucas-Kanade denso: un vector por píxel, ventana cuadrada de radio
/// `radio`, sumas de ventana por tabla de área sumada (O(1) por píxel tras
/// O(n) de preparación, independiente del radio). Gradientes por diferencias
/// centrales sobre `previo`, derivada temporal `actual - previo`.
pub fn lucas_kanade(previo: &Plano, actual: &Plano, radio: usize) -> Vec<VectorMovimiento> {
    assert_eq!((previo.ancho, previo.alto), (actual.ancho, actual.alto));
    let (w, h) = (previo.ancho, previo.alto);
    // Productos por píxel: Ix², IxIy, Iy², IxIt, IyIt.
    let mut prod = vec![[0f64; 5]; w * h];
    for y in 0..h {
        for x in 0..w {
            let ix =
                (previo.clamp(x as i64 + 1, y as i64) - previo.clamp(x as i64 - 1, y as i64)) * 0.5;
            let iy =
                (previo.clamp(x as i64, y as i64 + 1) - previo.clamp(x as i64, y as i64 - 1)) * 0.5;
            let it = actual.en(x, y) - previo.en(x, y);
            let (ix, iy, it) = (ix as f64, iy as f64, it as f64);
            prod[y * w + x] = [ix * ix, ix * iy, iy * iy, ix * it, iy * it];
        }
    }
    // Tablas de área sumada con borde cero: sat[(y+1)*(w+1)+(x+1)].
    let mut sat = vec![[0f64; 5]; (w + 1) * (h + 1)];
    for y in 0..h {
        let mut fila = [0f64; 5];
        for x in 0..w {
            for c in 0..5 {
                fila[c] += prod[y * w + x][c];
                sat[(y + 1) * (w + 1) + x + 1][c] = sat[y * (w + 1) + x + 1][c] + fila[c];
            }
        }
    }
    let suma_ventana = |x: usize, y: usize| -> [f64; 5] {
        let x0 = x.saturating_sub(radio);
        let y0 = y.saturating_sub(radio);
        let x1 = (x + radio + 1).min(w);
        let y1 = (y + radio + 1).min(h);
        let mut s = [0f64; 5];
        for c in 0..5 {
            s[c] =
                sat[y1 * (w + 1) + x1][c] - sat[y0 * (w + 1) + x1][c] - sat[y1 * (w + 1) + x0][c]
                    + sat[y0 * (w + 1) + x0][c];
        }
        s
    };
    (0..w * h)
        .map(|i| {
            let [sxx, sxy, syy, sxt, syt] = suma_ventana(i % w, i / w);
            let det = sxx * syy - sxy * sxy;
            let traza = sxx + syy;
            // λmin = (traza - sqrt(traza² - 4det)) / 2.
            let disc = (traza * traza - 4.0 * det).max(0.0).sqrt();
            let lambda_min = 0.5 * (traza - disc);
            let confianza = (lambda_min / (lambda_min + 1e-4)) as f32;
            if det.abs() < 1e-12 {
                return VectorMovimiento {
                    dx: 0.0,
                    dy: 0.0,
                    confianza: 0.0,
                };
            }
            // A·v = -b con A = [[sxx,sxy],[sxy,syy]], b = [sxt,syt].
            let dx = (-sxt * syy + syt * sxy) / det;
            let dy = (-sxx * syt + sxy * sxt) / det;
            VectorMovimiento {
                dx: dx as f32,
                dy: dy as f32,
                confianza,
            }
        })
        .collect()
}

/// Horn-Schunck: flujo denso regularizado por suavidad global. `alfa` pesa
/// la suavidad frente al término de datos; `iteraciones` Gauss-Seidel con
/// promedio de vecinos (núcleo [1/6, 1/3] clásico). Confianza = magnitud del
/// gradiente normalizada: donde no hay textura, el flujo es interpolado y
/// la confianza lo declara baja.
pub fn horn_schunck(
    previo: &Plano,
    actual: &Plano,
    alfa: f32,
    iteraciones: usize,
) -> Vec<VectorMovimiento> {
    assert_eq!((previo.ancho, previo.alto), (actual.ancho, actual.alto));
    let (w, h) = (previo.ancho, previo.alto);
    let (mut ix, mut iy, mut it) = (vec![0f32; w * h], vec![0f32; w * h], vec![0f32; w * h]);
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            ix[i] =
                (previo.clamp(x as i64 + 1, y as i64) - previo.clamp(x as i64 - 1, y as i64)) * 0.5;
            iy[i] =
                (previo.clamp(x as i64, y as i64 + 1) - previo.clamp(x as i64, y as i64 - 1)) * 0.5;
            it[i] = actual.datos[i] - previo.datos[i];
        }
    }
    let (mut u, mut v) = (vec![0f32; w * h], vec![0f32; w * h]);
    let promedio = |f: &[f32], x: usize, y: usize| -> f32 {
        let e = |dx: i64, dy: i64| {
            let cx = (x as i64 + dx).clamp(0, w as i64 - 1) as usize;
            let cy = (y as i64 + dy).clamp(0, h as i64 - 1) as usize;
            f[cy * w + cx]
        };
        (e(-1, 0) + e(1, 0) + e(0, -1) + e(0, 1)) / 6.0
            + (e(-1, -1) + e(1, -1) + e(-1, 1) + e(1, 1)) / 12.0
    };
    for _ in 0..iteraciones {
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let (ub, vb) = (promedio(&u, x, y), promedio(&v, x, y));
                let comun = (ix[i] * ub + iy[i] * vb + it[i])
                    / (alfa * alfa + ix[i] * ix[i] + iy[i] * iy[i]);
                u[i] = ub - ix[i] * comun;
                v[i] = vb - iy[i] * comun;
            }
        }
    }
    (0..w * h)
        .map(|i| {
            let g = (ix[i] * ix[i] + iy[i] * iy[i]).sqrt();
            VectorMovimiento {
                dx: u[i],
                dy: v[i],
                confianza: g / (g + 0.05),
            }
        })
        .collect()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn plano_fn(w: usize, h: usize, f: impl Fn(usize, usize) -> f32) -> Plano {
        Plano::nuevo(w, h, (0..w * h).map(|i| f(i % w, i / w)).collect()).unwrap()
    }

    #[test]
    fn bicubica_interpola_y_reproduce_lineal() {
        // Catmull-Rom reproduce polinomios hasta grado 1 exactamente.
        let p = plano_fn(16, 16, |x, y| 0.3 * x as f32 + 0.7 * y as f32 + 1.0);
        for (x, y) in [(3.0, 4.0), (5.25, 7.5), (10.8, 2.1)] {
            let esperado = 0.3 * x + 0.7 * y + 1.0;
            assert!((muestra_bicubica(&p, x, y) - esperado).abs() < 1e-5);
        }
        let constante = redimensionar_bicubica(&plano_fn(4, 4, |_, _| 2.5), 9, 7);
        assert!(constante.datos.iter().all(|&v| (v - 2.5).abs() < 1e-5));
    }

    #[test]
    fn separable_iguala_directa_2d() {
        let p = plano_fn(12, 10, |x, y| ((x * 7 + y * 13) % 17) as f32 / 16.0);
        let kx = [0.25, 0.5, 0.25];
        let ky = [0.1, 0.8, 0.1];
        let sep = convolucion_separable(&p, &kx, &ky);
        for y in 0..10 {
            for x in 0..12 {
                let mut directo = 0.0;
                for (j, &kyj) in ky.iter().enumerate() {
                    for (i, &kxi) in kx.iter().enumerate() {
                        directo +=
                            kxi * kyj * p.clamp(x as i64 + i as i64 - 1, y as i64 + j as i64 - 1);
                    }
                }
                assert!((sep.en(x, y) - directo).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn dct_constante_e_ida_y_vuelta() {
        let constante = [3.0f32; 64];
        let c = dct_ii_8x8(&constante);
        // Solo DC: α(0)²·64·3 = 24. Energía: 64·9 = 576 = 24².
        assert!((c[0] - 24.0).abs() < 1e-4);
        assert!(c[1..].iter().all(|&v| v.abs() < 1e-4));
        let bloque: [f32; 64] = std::array::from_fn(|i| ((i * 37) % 23) as f32 - 11.0);
        let vuelta = idct_iii_8x8(&dct_ii_8x8(&bloque));
        assert!(
            vuelta
                .iter()
                .zip(&bloque)
                .all(|(a, b)| (a - b).abs() < 1e-4)
        );
        let energia = |b: &[f32; 64]| b.iter().map(|v| v * v).sum::<f32>();
        assert!((energia(&bloque) - energia(&dct_ii_8x8(&bloque))).abs() < 1e-3);
    }

    /// Textura determinista desplazada (dx, dy) por muestreo bicúbico.
    fn par_desplazado(dx: f32, dy: f32) -> (Plano, Plano) {
        let base = plano_fn(64, 48, |x, y| {
            let (x, y) = (x as f32, y as f32);
            0.5 + 0.3 * (x * 0.35).sin() * (y * 0.29).cos() + 0.2 * ((x + y) * 0.17).sin()
        });
        let mut actual = Plano::ceros(64, 48);
        for y in 0..48 {
            for x in 0..64 {
                actual.datos[y * 64 + x] = muestra_bicubica(&base, x as f32 - dx, y as f32 - dy);
            }
        }
        (base, actual)
    }

    #[test]
    fn lucas_kanade_recupera_desplazamiento() {
        let (previo, actual) = par_desplazado(1.5, -0.5);
        let flujo = lucas_kanade(&previo, &actual, 4);
        let centro: Vec<_> = flujo
            .iter()
            .enumerate()
            .filter(|(i, _)| (16..48).contains(&(i % 64)) && (12..36).contains(&(i / 64)))
            .map(|(_, v)| *v)
            .collect();
        let media = |f: fn(&VectorMovimiento) -> f32| {
            centro.iter().map(f).sum::<f32>() / centro.len() as f32
        };
        assert!(
            (media(|v| v.dx) - 1.5).abs() < 0.15,
            "dx={}",
            media(|v| v.dx)
        );
        assert!(
            (media(|v| v.dy) + 0.5).abs() < 0.15,
            "dy={}",
            media(|v| v.dy)
        );
        assert!(media(|v| v.confianza) > 0.5);
        // Plano uniforme: sin textura, confianza cero declarada.
        let plano = plano_fn(16, 16, |_, _| 0.5);
        assert!(
            lucas_kanade(&plano, &plano, 3)
                .iter()
                .all(|v| v.confianza == 0.0)
        );
    }

    #[test]
    fn horn_schunck_recupera_desplazamiento() {
        let (previo, actual) = par_desplazado(1.0, 0.5);
        let flujo = horn_schunck(&previo, &actual, 0.5, 200);
        let centro: Vec<_> = flujo
            .iter()
            .enumerate()
            .filter(|(i, _)| (20..44).contains(&(i % 64)) && (16..32).contains(&(i / 64)))
            .map(|(_, v)| *v)
            .collect();
        let dx = centro.iter().map(|v| v.dx).sum::<f32>() / centro.len() as f32;
        let dy = centro.iter().map(|v| v.dy).sum::<f32>() / centro.len() as f32;
        assert!((dx - 1.0).abs() < 0.25, "dx={dx}");
        assert!((dy - 0.5).abs() < 0.25, "dy={dy}");
    }
}
