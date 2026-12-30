//! Ejecución estilo Halide: el algoritmo declara qué calcula; el schedule
//! decide cómo — tiling, fusión de operaciones puntuales en una pasada,
//! work stealing propio sobre `std::thread` y SIMD AVX2 tras `cfg` con
//! detección en runtime y fallback escalar. Sin dependencias: el pool es
//! de la casa y el resultado es determinista (orden por índice, no por
//! orden de terminación).

use crate::color::Matriz3x3;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Baldosa rectangular de un plano (unidad de tiling y de reparto).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Baldosa {
    pub x: usize,
    pub y: usize,
    pub ancho: usize,
    pub alto: usize,
}

/// Parte `ancho×alto` en baldosas de hasta `tw×th` (bordes recortados).
pub fn baldosas(ancho: usize, alto: usize, tw: usize, th: usize) -> Vec<Baldosa> {
    assert!(tw >= 1 && th >= 1);
    let mut out = Vec::new();
    let mut y = 0;
    while y < alto {
        let mut x = 0;
        while x < ancho {
            out.push(Baldosa {
                x,
                y,
                ancho: tw.min(ancho - x),
                alto: th.min(alto - y),
            });
            x += tw;
        }
        y += th;
    }
    out
}

/// Operación puntual sobre RGBA premultiplicado FP32 (4 canales por píxel).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OpPuntual {
    Ganancia([f32; 4]),
    Desplazamiento([f32; 4]),
    /// Gamma sobre RGB (alfa intacta); base negativa se conserva con signo.
    Gamma(f32),
    Matriz(Matriz3x3),
    /// Mezcla hacia un color constante: `x·(1−t) + c·t`.
    Mezcla {
        color: [f32; 4],
        t: f32,
    },
}

impl OpPuntual {
    #[inline]
    pub fn aplicar(&self, px: [f32; 4]) -> [f32; 4] {
        match *self {
            OpPuntual::Ganancia(g) => std::array::from_fn(|i| px[i] * g[i]),
            OpPuntual::Desplazamiento(d) => std::array::from_fn(|i| px[i] + d[i]),
            OpPuntual::Gamma(gamma) => {
                let inv = 1.0 / gamma;
                let f = |v: f32| v.signum() * v.abs().powf(inv);
                [f(px[0]), f(px[1]), f(px[2]), px[3]]
            }
            OpPuntual::Matriz(m) => {
                let rgb = m.aplicar([px[0], px[1], px[2]]);
                [rgb[0], rgb[1], rgb[2], px[3]]
            }
            OpPuntual::Mezcla { color, t } => {
                std::array::from_fn(|i| px[i] * (1.0 - t) + color[i] * t)
            }
        }
    }
}

/// Fusión Halide: aplica la cadena completa de operaciones puntuales en
/// UNA pasada sobre el buffer RGBA entrelazado, sin buffers intermedios ni
/// relecturas. El resultado es idéntico al de aplicar cada op en su pasada.
pub fn fusionar_puntual(rgba: &mut [f32], ops: &[OpPuntual]) {
    assert!(rgba.len().is_multiple_of(4));
    for px in rgba.chunks_exact_mut(4) {
        let mut v = [px[0], px[1], px[2], px[3]];
        for op in ops {
            v = op.aplicar(v);
        }
        px.copy_from_slice(&v);
    }
}

/// Mapa paralelo con work stealing propio: cada hilo tiene su cola; el
/// trabajo se reparte por bloques al inicio y quien termina roba del
/// frente de la cola ajena más cargada. Resultado en orden de índice:
/// determinista sea cual sea el reparto. `hilos = 0` → paralelismo del SO.
pub fn mapa_paralelo<R, F>(n: usize, hilos: usize, f: F) -> Vec<R>
where
    R: Send,
    F: Fn(usize) -> R + Sync,
{
    let hilos = if hilos == 0 {
        std::thread::available_parallelism()
            .map(|v| v.get())
            .unwrap_or(1)
    } else {
        hilos
    }
    .min(n.max(1));
    if hilos <= 1 || n <= 1 {
        return (0..n).map(&f).collect();
    }
    // Colas por hilo con bloques contiguos (localidad); robo por el frente.
    let colas: Arc<Vec<Mutex<VecDeque<usize>>>> = Arc::new(
        (0..hilos)
            .map(|h| {
                let (desde, hasta) = (n * h / hilos, n * (h + 1) / hilos);
                Mutex::new((desde..hasta).collect())
            })
            .collect(),
    );
    let restantes = Arc::new(AtomicUsize::new(n));
    let resultados: Arc<Mutex<Vec<Option<R>>>> =
        Arc::new(Mutex::new((0..n).map(|_| None).collect()));
    std::thread::scope(|ambito| {
        for propio in 0..hilos {
            let colas = Arc::clone(&colas);
            let restantes = Arc::clone(&restantes);
            let resultados = Arc::clone(&resultados);
            let f = &f;
            ambito.spawn(move || {
                loop {
                    // Propio: por el frente (orden); ajeno: robo por el
                    // fondo, lejos del frente que su dueño consume. Cada
                    // cerrojo se suelta antes de tocar otra cola: retener
                    // el propio mientras se roba bloquea en cruz a dos
                    // hilos que se roban mutuamente.
                    let propia = { colas[propio].lock().unwrap().pop_front() };
                    let tarea = propia.or_else(|| {
                        let victima = (0..colas.len())
                            .filter(|&h| h != propio)
                            .max_by_key(|&h| colas[h].lock().unwrap().len());
                        victima.and_then(|h| colas[h].lock().unwrap().pop_back())
                    });
                    let Some(i) = tarea else {
                        if restantes.load(Ordering::Acquire) == 0 {
                            break;
                        }
                        std::thread::yield_now();
                        continue;
                    };
                    let valor = f(i);
                    resultados.lock().unwrap()[i] = Some(valor);
                    restantes.fetch_sub(1, Ordering::AcqRel);
                }
            });
        }
    });
    let mut resultados = Arc::try_unwrap(resultados)
        .unwrap_or_else(|_| panic!("resultados aún compartidos"))
        .into_inner()
        .unwrap();
    resultados
        .iter_mut()
        .map(|r| r.take().expect("toda tarea produjo resultado"))
        .collect()
}

/// Aplica una cadena puntual fusionada por baldosas en paralelo: tiling +
/// fusión + work stealing en una sola llamada (el schedule completo).
/// `rgba` entrelazado de `ancho×alto` píxeles; cada baldosa es una tarea.
pub fn fusionar_puntual_baldosas(
    rgba: &mut [f32],
    ancho: usize,
    alto: usize,
    ops: &[OpPuntual],
    hilos: usize,
) {
    assert_eq!(rgba.len(), ancho * alto * 4);
    let hilos = if hilos == 0 {
        std::thread::available_parallelism()
            .map(|v| v.get())
            .unwrap_or(1)
    } else {
        hilos
    };
    if hilos <= 1 || alto <= 64 {
        fusionar_puntual(rgba, ops);
        return;
    }
    // Tiras de 64 filas (baldosas de ancho completo) procesadas in-place:
    // cola compartida de rebanadas mutables, cada hilo toma la siguiente
    // al terminar (reparto dinámico sin copias del buffer).
    let tiras: Vec<&mut [f32]> = rgba.chunks_mut(ancho * 64 * 4).collect();
    let cola = Mutex::new(VecDeque::from(tiras));
    std::thread::scope(|ambito| {
        for _ in 0..hilos.min(cola.lock().unwrap().len()) {
            let cola = &cola;
            ambito.spawn(move || {
                loop {
                    let tira = { cola.lock().unwrap().pop_front() };
                    let Some(tira) = tira else { break };
                    fusionar_puntual(tira, ops);
                }
            });
        }
    });
}

/// Multiplica el buffer por un escalar: AVX2 si la CPU lo tiene (detección
/// en runtime tras `cfg`), escalar en caso contrario. Mismo resultado
/// exacto en ambas rutas (multiplicación elemento a elemento).
pub fn escalar_mult(datos: &mut [f32], factor: f32) {
    #[cfg(target_arch = "x86_64")]
    {
        if std::is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 detectado en runtime; la función solo accede a
            // `datos` dentro de sus límites (bloques de 8 + resto escalar).
            unsafe { escalar_mult_avx2(datos, factor) };
            return;
        }
    }
    escalar_mult_escalar(datos, factor);
}

/// Ruta escalar de referencia (fallback y línea base de medición).
pub fn escalar_mult_escalar(datos: &mut [f32], factor: f32) {
    datos.iter_mut().for_each(|v| *v *= factor);
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn escalar_mult_avx2(datos: &mut [f32], factor: f32) {
    use std::arch::x86_64::*;
    // SAFETY: ver llamada; punteros dentro de `datos`.
    unsafe {
        let f = _mm256_set1_ps(factor);
        let (bloques, resto) = datos.split_at_mut(datos.len() / 8 * 8);
        for bloque in bloques.chunks_exact_mut(8) {
            let v = _mm256_loadu_ps(bloque.as_ptr());
            _mm256_storeu_ps(bloque.as_mut_ptr(), _mm256_mul_ps(v, f));
        }
        resto.iter_mut().for_each(|v| *v *= factor);
    }
}

/// Producto punto con AVX2 si está disponible; la suma SIMD reordena
/// sumandos, así que puede diferir del escalar en el último ulp (declarado).
pub fn producto_punto(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    #[cfg(target_arch = "x86_64")]
    {
        if std::is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 detectado; accesos dentro de a/b.
            return unsafe { producto_punto_avx2(a, b) };
        }
    }
    producto_punto_escalar(a, b)
}

pub fn producto_punto_escalar(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn producto_punto_avx2(a: &[f32], b: &[f32]) -> f32 {
    use std::arch::x86_64::*;
    // SAFETY: ver llamada. FMA puede no estar aunque AVX2 sí: se comprueba.
    unsafe {
        if !std::is_x86_feature_detected!("fma") {
            return producto_punto_escalar(a, b);
        }
        let mut acc = _mm256_setzero_ps();
        let n8 = a.len() / 8 * 8;
        for i in (0..n8).step_by(8) {
            let va = _mm256_loadu_ps(a.as_ptr().add(i));
            let vb = _mm256_loadu_ps(b.as_ptr().add(i));
            acc = _mm256_fmadd_ps(va, vb, acc);
        }
        let mut parcial = [0.0f32; 8];
        _mm256_storeu_ps(parcial.as_mut_ptr(), acc);
        parcial.iter().sum::<f32>() + producto_punto_escalar(&a[n8..], &b[n8..])
    }
}

/// ¿Hay AVX2 en esta CPU? Para declarar la ruta en los informes.
pub fn avx2_disponible() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::is_x86_feature_detected!("avx2")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

/// Matriz 3×3 + ganancia + desplazamiento fusionados sobre planos
/// R/G/B separados, in-place (zero-copy: el grafo residente no copia
/// el fotograma). La ganancia se pliega en las filas de la matriz y
/// el desplazamiento antes del bucle: una sola pasada, 9 FMA/píxel.
/// AVX2+FMA si la CPU los tiene (8 píxeles por iteración), escalar
/// en caso contrario; la ruta SIMD puede diferir en el último ulp
/// por el orden FMA (declarado, como `producto_punto`).
pub fn aplicar_matriz_planos(
    r: &mut [f32],
    g: &mut [f32],
    b: &mut [f32],
    matriz: Matriz3x3,
    ganancia: [f32; 3],
    desplazamiento: [f32; 3],
) {
    assert_eq!(r.len(), g.len());
    assert_eq!(r.len(), b.len());
    let m = matriz.0;
    let filas: [[f32; 4]; 3] = std::array::from_fn(|i| {
        [
            m[i][0] * ganancia[i],
            m[i][1] * ganancia[i],
            m[i][2] * ganancia[i],
            desplazamiento[i] * ganancia[i],
        ]
    });
    #[cfg(target_arch = "x86_64")]
    {
        if std::is_x86_feature_detected!("avx2") && std::is_x86_feature_detected!("fma") {
            // SAFETY: AVX2+FMA detectados; accesos dentro de r/g/b.
            unsafe { aplicar_matriz_planos_avx2(r, g, b, &filas) };
            return;
        }
    }
    aplicar_matriz_planos_escalar(r, g, b, &filas);
}

/// Referencia escalar de [`aplicar_matriz_planos`] (fallback y base
/// de medición); `filas[i] = [m00,m01,m02,desplazamiento]` ya plegados.
pub fn aplicar_matriz_planos_escalar(
    r: &mut [f32],
    g: &mut [f32],
    b: &mut [f32],
    filas: &[[f32; 4]; 3],
) {
    for i in 0..r.len() {
        let (x, y, z) = (r[i], g[i], b[i]);
        r[i] = filas[0][0] * x + filas[0][1] * y + filas[0][2] * z + filas[0][3];
        g[i] = filas[1][0] * x + filas[1][1] * y + filas[1][2] * z + filas[1][3];
        b[i] = filas[2][0] * x + filas[2][1] * y + filas[2][2] * z + filas[2][3];
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn aplicar_matriz_planos_avx2(
    r: &mut [f32],
    g: &mut [f32],
    b: &mut [f32],
    filas: &[[f32; 4]; 3],
) {
    use std::arch::x86_64::*;
    // SAFETY: ver llamada; punteros dentro de r/g/b (bloques de 8 +
    // resto escalar).
    unsafe {
        let coef: [[__m256; 4]; 3] =
            std::array::from_fn(|i| std::array::from_fn(|j| _mm256_set1_ps(filas[i][j])));
        let n8 = r.len() / 8 * 8;
        let mut i = 0;
        while i < n8 {
            let x = _mm256_loadu_ps(r.as_ptr().add(i));
            let y = _mm256_loadu_ps(g.as_ptr().add(i));
            let z = _mm256_loadu_ps(b.as_ptr().add(i));
            let salida: [__m256; 3] = std::array::from_fn(|f| {
                _mm256_fmadd_ps(
                    coef[f][0],
                    x,
                    _mm256_fmadd_ps(coef[f][1], y, _mm256_fmadd_ps(coef[f][2], z, coef[f][3])),
                )
            });
            _mm256_storeu_ps(r.as_mut_ptr().add(i), salida[0]);
            _mm256_storeu_ps(g.as_mut_ptr().add(i), salida[1]);
            _mm256_storeu_ps(b.as_mut_ptr().add(i), salida[2]);
            i += 8;
        }
        if n8 < r.len() {
            aplicar_matriz_planos_escalar(&mut r[n8..], &mut g[n8..], &mut b[n8..], filas);
        }
    }
}

/// [`aplicar_matriz_planos`] repartido en tiras entre hilos (cola
/// compartida de rebanadas mutables, sin copias). `hilos = 0` →
/// paralelismo del SO.
pub fn aplicar_matriz_planos_paralelo(
    r: &mut [f32],
    g: &mut [f32],
    b: &mut [f32],
    matriz: Matriz3x3,
    ganancia: [f32; 3],
    desplazamiento: [f32; 3],
    hilos: usize,
) {
    assert_eq!(r.len(), g.len());
    assert_eq!(r.len(), b.len());
    let hilos = if hilos == 0 {
        std::thread::available_parallelism()
            .map(|v| v.get())
            .unwrap_or(1)
    } else {
        hilos
    };
    // Tiras de ~256 Ki píxeles por plano: suficientes para repartir,
    // grandes para amortizar el cerrojo.
    let tira = 262_144usize;
    if hilos <= 1 || r.len() <= tira {
        aplicar_matriz_planos(r, g, b, matriz, ganancia, desplazamiento);
        return;
    }
    let tiras_r: Vec<&mut [f32]> = r.chunks_mut(tira).collect();
    let tiras_g: Vec<&mut [f32]> = g.chunks_mut(tira).collect();
    let tiras_b: Vec<&mut [f32]> = b.chunks_mut(tira).collect();
    let cola = Mutex::new(VecDeque::from(
        tiras_r
            .into_iter()
            .zip(tiras_g)
            .zip(tiras_b)
            .map(|((r, g), b)| (r, g, b))
            .collect::<Vec<_>>(),
    ));
    std::thread::scope(|ambito| {
        for _ in 0..hilos.min(cola.lock().unwrap().len()) {
            let cola = &cola;
            ambito.spawn(move || {
                loop {
                    let tira = { cola.lock().unwrap().pop_front() };
                    let Some((r, g, b)) = tira else { break };
                    aplicar_matriz_planos(r, g, b, matriz, ganancia, desplazamiento);
                }
            });
        }
    });
}

/// Mide el mínimo de `repeticiones` ejecuciones (el mínimo, no la media:
/// es el coste sin ruido del SO). Devuelve también el último resultado
/// para que el compilador no elimine el trabajo.
pub fn medir<R>(repeticiones: usize, mut f: impl FnMut() -> R) -> (Duration, R) {
    let mut mejor = Duration::MAX;
    let mut resultado = f();
    for _ in 1..repeticiones.max(1) {
        let inicio = Instant::now();
        resultado = f();
        mejor = mejor.min(inicio.elapsed());
    }
    (mejor, resultado)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn baldosas_cubren_sin_solape() {
        let tiles = baldosas(300, 200, 128, 64);
        let area: usize = tiles.iter().map(|b| b.ancho * b.alto).sum();
        assert_eq!(area, 300 * 200);
        assert!(
            tiles
                .iter()
                .all(|b| b.x + b.ancho <= 300 && b.y + b.alto <= 200)
        );
    }

    #[test]
    fn fusion_iguala_multipasada() {
        let ops = [
            OpPuntual::Ganancia([1.2, 0.9, 1.0, 1.0]),
            OpPuntual::Matriz(Matriz3x3([
                [0.9, 0.1, 0.0],
                [0.0, 1.0, 0.1],
                [0.1, 0.0, 0.9],
            ])),
            OpPuntual::Gamma(2.2),
            OpPuntual::Mezcla {
                color: [0.1, 0.1, 0.1, 1.0],
                t: 0.05,
            },
        ];
        let original: Vec<f32> = (0..4000).map(|i| ((i * 37) % 101) as f32 / 100.0).collect();
        let mut fusionado = original.clone();
        fusionar_puntual(&mut fusionado, &ops);
        let mut multipasada = original.clone();
        for op in &ops {
            fusionar_puntual(&mut multipasada, std::slice::from_ref(op));
        }
        assert_eq!(fusionado, multipasada);
        // Con tiling y paralelo: idéntico bit a bit.
        let mut por_baldosas = original;
        fusionar_puntual_baldosas(&mut por_baldosas, 50, 20, &ops, 4);
        assert_eq!(por_baldosas, fusionado);
    }

    #[test]
    fn work_stealing_determinista_y_completo() {
        // Carga desbalanceada: las primeras tareas cuestan mucho más; el
        // robo debe repartir y el orden de salida ser el de índice.
        let n = 256;
        let trabajo = |i: usize| -> u64 {
            let vueltas = if i < 16 { 200_000 } else { 100 };
            let mut acc = i as u64;
            for k in 0..vueltas {
                acc = acc.wrapping_add(k).rotate_left(1);
            }
            acc
        };
        let secuencial: Vec<u64> = (0..n).map(&trabajo).collect();
        assert_eq!(mapa_paralelo(n, 4, trabajo), secuencial);
        assert_eq!(mapa_paralelo(n, 1, trabajo), secuencial);
        assert_eq!(mapa_paralelo(0, 4, trabajo), Vec::<u64>::new());
    }

    #[test]
    fn matriz_planos_simd_y_paralelo_igualan_escalar() {
        let n = 100_003; // no múltiplo de 8 ni de la tira
        let base: Vec<f32> = (0..n)
            .map(|i| ((i * 37) % 101) as f32 / 50.0 - 1.0)
            .collect();
        let matriz = Matriz3x3([[0.9, 0.1, 0.0], [0.0, 1.1, -0.05], [0.02, 0.0, 0.8]]);
        let ganancia = [1.2, 0.9, 1.0];
        let desplazamiento = [0.01, -0.02, 0.0];
        let filas: [[f32; 4]; 3] = std::array::from_fn(|i| {
            [
                matriz.0[i][0] * ganancia[i],
                matriz.0[i][1] * ganancia[i],
                matriz.0[i][2] * ganancia[i],
                desplazamiento[i] * ganancia[i],
            ]
        });
        let (mut r1, mut g1, mut b1) = (base.clone(), base.clone(), base.clone());
        aplicar_matriz_planos_escalar(&mut r1, &mut g1, &mut b1, &filas);
        let (mut r2, mut g2, mut b2) = (base.clone(), base.clone(), base.clone());
        aplicar_matriz_planos(&mut r2, &mut g2, &mut b2, matriz, ganancia, desplazamiento);
        let (mut r3, mut g3, mut b3) = (base.clone(), base.clone(), base);
        aplicar_matriz_planos_paralelo(
            &mut r3,
            &mut g3,
            &mut b3,
            matriz,
            ganancia,
            desplazamiento,
            4,
        );
        for (a, b) in [
            (&r1, &r2),
            (&g1, &g2),
            (&b1, &b2),
            (&r1, &r3),
            (&g1, &g3),
            (&b1, &b3),
        ] {
            let max_err = a
                .iter()
                .zip(b.iter())
                .map(|(x, y)| (x - y).abs())
                .fold(0.0f32, f32::max);
            assert!(max_err < 1e-6, "error máximo {max_err}");
        }
        // Identidad exacta.
        let (mut r, mut g, mut b) = (vec![0.25f32; 16], vec![0.5; 16], vec![0.75; 16]);
        aplicar_matriz_planos(
            &mut r,
            &mut g,
            &mut b,
            Matriz3x3::IDENTIDAD,
            [1.0; 3],
            [0.0; 3],
        );
        assert_eq!(r, vec![0.25; 16]);
    }

    #[test]
    fn simd_iguala_escalar() {
        let original: Vec<f32> = (0..1003).map(|i| i as f32 * 0.001 - 0.5).collect();
        let mut a = original.clone();
        let mut b = original.clone();
        escalar_mult(&mut a, 1.7);
        escalar_mult_escalar(&mut b, 1.7);
        assert_eq!(a, b, "multiplicación elemento a elemento: exacta");
        let punto = producto_punto(&original, &original);
        let referencia = producto_punto_escalar(&original, &original);
        assert!((punto - referencia).abs() / referencia < 1e-5);
    }
}
