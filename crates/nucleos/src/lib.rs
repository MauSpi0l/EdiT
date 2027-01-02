//! Núcleos matemáticos compartidos de EdiT: una sola implementación de cada
//! primitiva, consumida por todos los crates en vez de reimplementada en cada
//! uno. Determinista y sin IA: mismas entradas → mismas salidas, bit a bit en
//! la ruta escalar (la ruta SIMD puede diferir en el último ulp por orden de
//! suma, y lo declara).
//!
//! Módulos (numeración de la doctrina de corrientes):
//! 1. [`video`] — bicúbica Catmull-Rom, convolución separable, DCT-II/III
//!    ortonormal 8×8, Lucas-Kanade (tablas de área sumada), Horn-Schunck.
//! 2. [`audio`] — FFT Cooley-Tukey radix-2, STFT/ISTFT Hann, FIR, biquad
//!    IIR (RBJ), Wiener, convolución particionada uniforme, phase vocoder.
//! 3. [`color`] — Porter-Duff premultiplicado FP32, matriz 3×3, LUT
//!    tetraédrica, OKLab, PQ (ST 2084) y HLG (BT.2100).
//! 5. [`inteligencia`] — Bellman/Viterbi, correlación cruzada normalizada
//!    con refinamiento submuestra, flujo espectral/transitorios, Kalman de
//!    velocidad constante. Sin modelos: DP y estadística clásica.
//! 6. [`sincronizacion`] — reloj racional exacto, mapa τ(t) por tramos,
//!    remuestreo polifásico racional p/q.
//!
//! Información compartida sin redundancia: [`cache`] guarda vectores de
//! movimiento y representaciones espectrales bajo clave por digest de
//! contenido (SHA-256 de los datos y parámetros), así dos consumidores del
//! mismo par de cuadros o del mismo audio comparten un solo cálculo.
//!
//! Arquitectura unificada: [`dag`] (incremental, dependencias explícitas,
//! invalidación selectiva, reutilización de intermedios), [`movimiento`]
//! (un campo para tracking/estabilización/interpolación/rotoscopia/
//! codificación), [`planificacion`] (Roofline CPU/GPU y arena de memoria
//! preasignada) y [`metricas`] (latencia/memoria/throughput/calidad/
//! cobertura reproducibles). El DSP añade STFT multirresolución, WSOLA
//! junto al phase vocoder, estimación adaptativa de ruido y latencia
//! declarada; la inteligencia, frente de Pareto multiobjetivo y
//! preferencias locales por conteo con decaimiento, sin IA.
//!
//! Paquete B (composición+audio): [`geometria`] cuaterniones y álgebra
//! proyectiva (DLT), [`flujo`] LK piramidal con warping y segmentación
//! temporal exacta por DP, [`particulas_pbr`] partículas deterministas
//! SoA y BRDF GGX con prueba furnace, [`grafo_opt`] optimización de
//! grafos (muertos/CSE/identidades/cadenas fusionables) y [`audio_rt`]
//! SPSC sin bloqueos, convolución particionada streaming sin
//! asignaciones, FIR con estado y multicanal sample-accurate.
//!
//! Grafo creativo multidimensional: [`grafo_creativo`] acopla
//! dominios (frecuencia→tipografía/partículas, montaje→música,
//! fonemas→labial, física 3D→Foley, color→textura acústica,
//! tracking→máscara/luz/espacialización) con curvas, detección de
//! ciclos con camino, orden topológico estable, sensibilidad
//! analítica encadenada y evaluación determinista; su catálogo
//! declara el espacio Luma/DOUNO de cada acoplamiento.
//!
//! IR creativa unificada: [`ir_creativa`] grafos cooperativos por
//! dominio con puertos tipados, canal paralelo lineal/no lineal
//! complementario fuera del grafo y diario reversible.
//!
//! VFX nodal tipado, tracking por correlación con consenso de
//! flujo e inpainting difusivo reversible: [`vfx_nodal`].
//! Foto→geometría y Gaussian Splatting: [`foto3d`] silueta/profundidad
//! por gradientes, malla extruida editable y splats con covarianza,
//! proyección pinhole y render ordenado por profundidad, todo reversible.
//!
//! Ejecución estilo Halide: [`ejecucion`] separa algoritmo de schedule —
//! tiling, fusión de operaciones puntuales en una pasada, pool propio con
//! work stealing sobre `std::thread`, y SIMD AVX2 tras `cfg` con detección
//! en runtime y fallback escalar medido.
//!
//! Llamadores reales conectados hoy:
//! - `douno-audio-analysis`: su FFT privada se sustituyó por [`audio::Fft`]
//!   (re-export; la usan análisis, diálogo, separación y sync por correlación).
//! - `douno-color` (`advanced`): PQ/HLG, matrices XYZ y muestreo tetraédrico
//!   de LUT delegan en [`color`].
//! - `douno-motion-analysis`: `flujo_entre_cuadros` usa Lucas-Kanade con la
//!   caché compartida de movimiento.
//!   Documentados como siguientes llamadores (aún con implementación propia
//!   especializada, no duplicada a ciegas): `douno-core::tau` (τ editorial con
//!   cotas de presupuesto sobre [`sincronizacion::Tau`]), el Kalman de
//!   trayectoria de `douno-linear-render::prediccion` (2D con aceleración y
//!   abstención sobre [`inteligencia::KalmanVelocidadConstante`]), el Viterbi
//!   de `studio-runtime::rhythm_director` y la correlación FFT de
//!   `audio-analysis::sync` (ventanas acotadas y normalización local propias).

pub mod audio;
pub mod audio_rt;
pub mod cache;
pub mod color;
pub mod dag;
pub mod ejecucion;
pub mod flujo;
pub mod foto3d;
pub mod geometria;
pub mod grafo_creativo;
pub mod grafo_opt;
pub mod inteligencia;
pub mod ir_creativa;
pub mod metricas;
pub mod movimiento;
pub mod particulas_pbr;
pub mod planificacion;
pub mod sincronizacion;
pub mod video;
pub mod vfx_nodal;
