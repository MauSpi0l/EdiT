# Paquete C · Estabilidad + HCI + certificación

Crate `douno-estabilidad` (`crates/estabilidad`), sin videos, sin red y sin
hardware inventado. Todo lo medible aquí se mide con material sintético
determinista; lo que exige hardware o libvmaf se abstiene con nombre.

## Qué cubre

- **Property tests** (semilla fija, reproducibles): deshacer/rehacer exactos
  bajo 120 operaciones aleatorias × 40 semillas; virtualización de timeline
  idéntica al barrido ingenuo en 2 000 ventanas; SSIM identidad/simetría/
  rango; OTIO ida y vuelta exacto × 30 semillas; diario transaccional con
  corte en **cada byte**; UI incremental (diff aplicado = destino, mover un
  clip visible cuesta ≤ 2 cambios).
- **Fuzz de formatos**: mutaciones deterministas sobre OTIO y diario
  (4 000 + 4 000 iteraciones): 0 pánicos, errores tipados, límites de
  tamaño (256 MiB), profundidad (32) y clips (2 000 000).
- **Diferencial**: SSIM dos pasadas vs SSIM por flujo en una pasada
  (Δ < 1e-9); viewport con índice binario + máximo prefijo de `fin` vs
  barrido O(n).
- **Regresión visual**: SSIM global y por ventanas 8×8, PSNR y MAE propios,
  con hash de referencia y umbral. **VMAF: `VMAF_NOT_AVAILABLE` /
  NOT_MEASURED** — el ffmpeg del sistema no trae filtro `libvmaf` (solo
  `vmafmotion`); no se inventa el número. Con libvmaf presente la medición
  exige archivos de video y queda fuera del alcance sin-videos.
- **Latencias p50/p95/p99** medidas en release: viewport sobre 8 h,
  operación mover+deshacer, filas UI + diff, SSIM 1080p.
- **Fugas**: asignador contador (`metricas::Contador` como
  `#[global_allocator]`) + RSS de `/proc/self/status`; repetir operaciones
  tras calentar no hace crecer la memoria viva.
- **Recuperación transaccional**: diario WAL con CRC32 propio y commit;
  lo recuperado es siempre un prefijo comprometido, la cola rasgada o
  corrupta se descarta nombrada. Foto atómica temporal + fsync + rename.
- **Resistencia 8 h**: 14 pistas (8 video + 6 audio), 48 806 clips,
  28 800 s exactos, fps {23.976, 25, 29.97, 50, 59.94}, resoluciones de
  720×1280 a 7680×4320, codecs de video y audio mezclados.
- **Virtualización de timeline**: índice por pista con búsqueda binaria y
  máximo prefijo de `fin` (clips largos que solapan aunque el vecino ya
  terminó); O(log n + k), solo se materializa lo visible.
- **UI incremental**: filas visibles + diff por id; la salida es O(k) con
  k = cambios reales, no O(n).
- **OTIO completo**: video + audio + huecos + marcadores + transiciones
  (el OTIO anterior era solo picture-cuts), tiempo exacto con
  `RationalTime` rate 48000 declarado en metadata; ida y vuelta con hash
  de documento idéntico, también sobre el proyecto de 8 h.
- **Plugins extensibles**: manifiesto con versión de API y capacidades,
  registro en tiempo de ejecución sin tocar el núcleo, presupuesto de
  fuel, pánico aislado con `catch_unwind`, ejecución sobre copia
  (fail-closed: si falla, el frame queda intacto), salida determinista.
- **Equivalencia edición/preview/export**: mismo documento (hash) y mismo
  grafo; a igual resolución preview == export bit a bit; preview a ¼ se
  mide contra export reducido con SSIM/MAE, no se asume.

## Ampliación 03:16

- **Aritmética racional exacta** (`racional.rs`): fps 24000/1001 y tiempo
  en ticks sin deriva de float en 8 h; overflow y denominador cero son
  error tipado, nunca wrap. Propiedades de campo con 2 000 casos.
- **Bézier/splines/IK** (`curvas.rs`): Bézier cúbica con derivada, división
  de de Casteljau (las mitades reproducen la curva), longitud de arco,
  Catmull-Rom que pasa por los nudos, easing cubic-bezier monótono, IK
  analítica de dos huesos (incluido objetivo inalcanzable sin NaN) y
  FABRIK con base fija y longitudes conservadas.
- **Event Sourcing con snapshots** (`eventos.rs`): el proyecto es el
  pliegue de sus eventos; snapshot cada N con hash verificado,
  reconstrucción desde snapshot+cola == replay total == estado vivo,
  viaje en el tiempo por seq y snapshot corrupto rechazado nombrado.
- **Plugins WASM aislados** (`wasm_plugin.rs`): intérprete WASM propio
  (subconjunto i32), sin imports —sin acceso al host—, memoria lineal
  acotada a 64 páginas, fuel por instrucción, traps nombrados y datos
  intactos si el plugin falla. Módulo de ejemplo ensamblado a mano que
  invierte bytes; 500 mutaciones de fuzz sin pánico ni cuelgue.
- **Bancos reproducibles** (`bancos.rs`, `estabilidad-cert bancos`):
  semilla fija 20261230, calentamiento, p50/p95/p99 y checksum del
  trabajo; dos ejecuciones dan checksums idénticos.

## Certificación GPU NVIDIA / AMD / Intel: NOT_MEASURED

Sin hardware en este entorno (`/dev/dri` ausente, sin
`CUDA_VISIBLE_DEVICES`): los tres vendors quedan **NOT_MEASURED** con
motivo nombrado. La certificación no se hace desde CI ni desde CPU.
El plan completo (requisitos, pasos y criterios por vendor) vive en
`crates/estabilidad/src/certificacion.rs` y sale en el informe JSON:
identificación de adaptador/driver/API, paridad numérica GPU vs CPU del
grafo residente fusionado (error ≤ 1e-5), latencias p50/p95/p99 por frame
1080p/4K/8K con copias contadas, VRAM pico y degradación declarada,
equivalencia preview GPU vs export CPU, sesión de 8 h sin fugas,
HDR/HLG 10 bits en monitor físico y recuperación tras reset de driver
sin perder el diario. Si el adaptador no cumple: abstención nombrada y
ruta CPU completa con backend oculto.

## Cómo se mide

```sh
cargo test --release -p douno-estabilidad -- --nocapture
cargo run --release -p douno-estabilidad --bin estabilidad-cert
```

El binario imprime el informe completo en JSON (resistencia, latencias,
OTIO, regresión visual, VMAF NOT_MEASURED, equivalencia, fuzz y planes
GPU NOT_MEASURED).
