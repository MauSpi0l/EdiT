# Paquete A — Rendimiento + Color (2026-12-30)

Base local: `938fbc2` (cierre-141). El head de PR #141 citado en el
encargo (`2d4fe07`) no existe como objeto en este clon; el trabajo se
hizo en worktree propio `EdiT-paqueteA-rend-color`, rama
`feat/paquete-a-rendimiento-color-20261230`, sin subir a GitHub y sin
videos/material/canción. Rust 1.95.0, máximo 2 cargo en la VM.

## Qué se implementó (sin duplicar lo existente)

Ya existían: DAG incremental, `mapa_paralelo` con work stealing,
AVX2 escalar/producto punto, caché por contenido de un nivel, arena,
planificador CPU/GPU con Roofline/EWMA, VRAM LRU+tiles con recibo
`NOT_MEASURED`, ACES AP0/AP1 RRT/ODT, PQ/HLG, LUT tetraédrica y dos
copias de ΔE2000 en `linear-render`. Encima de eso:

### Rendimiento (`douno-performance`)
- `ejecutor`: planificación por dependencias HLFET (niveles, rango
  ascendente, camino crítico, cota inferior, list-scheduling),
  pool persistente asíncrono (`enviar`/`poll`/`esperar`/`cancelar`,
  pánico = error nombrado), ejecución paralela de grafos respetando
  dependencias, pool de búferes `f32` zero-copy con presupuesto duro
  y contadores, percentiles p50/p95/p99 y veredicto 4K60.
- `memoria`: caché multinivel L1/L2 en bytes con promoción/degradación
  LRU y contadores por nivel; memoria GPU adaptativa (OOM recorta ya,
  presión con histéresis de 3, recuperación +2 puntos tras 120
  fotogramas sanos, suelo 40 %/techo 95 %) alimentando `plan_tiles`.
- `ir` (ampliación Mau): IR del proyecto con optimización de
  redundantes (identidades, normalización afín, composición de
  matrices, CSE estructural, muertos), fusión de kernels puntuales,
  shaders WGSL especializados con constantes horneadas y clave de
  especialización, planificación predictiva con costo EWMA por clase
  y precarga especulativa de fotogramas con cancelación de obsoletos.
- `telemetria`: FPS/latencia p95, ancho de banda, RSS/CPU del proceso;
  GPU y consumo solo si hay medición/sensor, si no `NOT_MEASURED`.
  Banco reproducible: semilla xorshift64*, checksum FNV-1a de salida.
- `examples/banco_4k60.rs`: banco ejecutable reproducible.

### SIMD (`douno-nucleos::ejecucion`)
- Matriz 3×3 + ganancia + desplazamiento fusionados sobre planos
  R/G/B in-place (zero-copy), AVX2+FMA 8 px/iteración, referencia
  escalar y reparto paralelo por tiras. `Matriz3x3` gana
  transpuesta/determinante/inversa con abstención si singular.

### Color (`douno-color::ciencia`)
- Álgebra f64 sobre la única implementación de matrices del crate
  (`npm`/`mul`/`inverse`), primarios→XYZ, conversión entre primarios
  con adaptación Bradford entre blancos, CIE Lab D65/D50, ΔE76 y
  ΔE2000 validado con pares Sharma/Wu/Dalal. Las dos copias de
  ΔE2000 de `linear-render` ahora delegan aquí.
- PQ/HLG completos: señal↔nits, escena↔señal, gamma de sistema HLG
  y OOTF BT.2100.
- OCIO (subconjunto declarado): parser de `config.ocio` (roles,
  espacios con alias/familia/`isdata`, pantallas/vistas) y evaluador
  de `Matrix/Exponent/CDL/File(.cube vía resolutor)/Group/
  ColorSpaceTransform`. Fuera de frontera (anclas YAML,
  `LookTransform`, `direction: inverse`, inversa no declarada) =
  error nombrado, nunca sustitución silenciosa. No es libOCIO ni
  certificación OCIO; ACES verdadero sigue en `aces`.
- LUT 3D tetraédrica por lote en paralelo con ruta rápida
  (escala precalculada; difiere de `sample` ≤ último ulp).

## Banco 4K60 medido (esta VM, no hardware de Mau)

AMD EPYC, AVX2+FMA, 4 núcleos visibles con 1,5 CPU compartidas y
otros agentes compilando: los p99 llevan ruido de contención.
3840×2160 = 8 294 400 px, 30 repeticiones (+3 calentamiento),
semilla fija, release. Plazo 16,667 ms.

| Escenario | p50 ms | p95 ms | p99 ms | FPS p95 | 4K60 p95 |
|---|---|---|---|---|---|
| Matriz planos escalar 1 hilo | 5,640 | 33,329 | 34,818 | 30,0 | no (ruido) |
| Matriz planos SIMD 1 hilo | 4,550 | 5,140 | 31,185 | 194,5 | **sí** |
| Matriz planos SIMD 4 hilos | 3,757 | 4,818 | 6,117 | 207,6 | **sí (p99 también)** |
| LUT 33³ tetraédrica 4 hilos | 322,785 | 565,264 | 565,264 | 1,8 | **no: ~19× sobre plazo** |

- Checksums reproducibles: escalar `09dacfe193cba049`, SIMD
  `ff26617e8426e940` (difiere por orden FMA, declarado), LUT
  `6232e7a382f26071`.
- Pool de búferes en el banco: 3 asignaciones, 294 reutilizaciones,
  0 descartes, 99 532 800 B retenidos (3 planos 4K FP32).
- IR de ejemplo: 5→4 nodos, 1 identidad eliminada, 3 kernels,
  1 pasada ahorrada; shader especializado 898 B, clave
  `852dcf47ca3ac648`; plan predictivo 4,000 ms = cota.
- Telemetría del banco: 90 fotogramas, p95 CPU 8,053 ms, ancho de
  banda p95 24,72 GB/s, RSS ~103 MB.

Lectura honesta: la cadena puntual fusionada (matriz+ganancia+
desplazamiento) cabe en 4K60 en CPU incluso en esta VM compartida;
la LUT tetraédrica 33³ a 4K en CPU no cabe ni de lejos aquí — su
ruta es el kernel GPU residente (shader especializado generado,
ejecución `NOT_MEASURED` sin GPU física) o LUT menor/proxy, nunca
bajar calidad en silencio.

## Tests dirigidos

- `douno-performance`: 27 + 5 (vram) pasados.
- `douno-color`: 85 + 8 pasados (incluye ciencia/OCIO/ΔE y lote LUT).
- `douno-nucleos`: 41 pasados (SIMD planos, inversa de matriz).
- `douno-linear-render` filtro `delta_e`: 2 pasados (delegación).
- Clippy: sin warnings nuevos en los módulos del paquete (quedan
  los preexistentes de `planificador`/`lib.rs`/`color`).

## Frontera NOT_MEASURED / no certificado

- GPU física: ejecución del shader WGSL, VRAM real, tiempos GPU y
  consumo en vatios: `NOT_MEASURED` en este entorno.
- 4K60 en la máquina de Mau (Windows/GPU real): no medido; el banco
  es reproducible allí con el mismo comando y semilla.
- OCIO: subconjunto declarado arriba; configs ACES completas de
  producción (looks, builtin transforms, inversa automática) quedan
  fuera y se rechazan con error nombrado.
- La suite completa del workspace no se corrió en este paquete
  (solo dirigidos); la integración debe correrla.
