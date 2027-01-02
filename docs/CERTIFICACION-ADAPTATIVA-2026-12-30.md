# Certificación adaptativa EdiT — consolidación C (2026-12-30)

Base `3bc8618` (suite declarada 1705/0/82), rama `consol/certificacion`.
Sin reconstruir ni duplicar motores, sin videos, parche CI sin tocar.
Todo lo de abajo es evidencia de esta máquina o `NOT_MEASURED` nombrado;
nada se certifica desde detección ni desde CI.

## Brechas reales cerradas (auditadas contra lo existente)

| Brecha | Antes | Ahora | Evidencia |
|---|---|---|---|
| Presupuesto por escalones de RAM instalada | `adaptativo::presupuesto(gb)` saltaba de nivel; sin llamadores fuera de tests | `presupuesto_desde_disponible(Option<MiB>, núcleos)`: interpolación continua entre anclas 2..32 GiB **libres**, presión critica/alta/media/baja, caché ≤ mitad de lo libre, `final_escala=1.0` siempre, fuente declarada (`NOT_MEASURED_suelo_conservador_1gib` si no hay sensor) | tests `continuo_responde_a_libre_real_no_a_escalones` + E2E |
| Memoria macOS | `available_mib()` = `None` en macOS; sin total en ningún SO | macOS `vm_stat` (libres+inactivas+especulativas), total Linux `MemTotal` acotado por cgroup / Windows `TotalVisibleMemorySize` / macOS `sysctl hw.memsize`; parsers puros testeados con fixtures | `parsers_memoria_linux_y_macos` (vm_stat fixture = 2500 MiB exactos). Ejecución física en Mac: **NOT_MEASURED** |
| Pareto teórico | frente sobre modelo de coste determinista | `candidato_medido`/`pareto_medido`: p95 de muestras reales, memoria declarada, energía en julios **solo** con vatios de sensor; sin sensor `energia_j=None` y la dominancia decide en tiempo/memoria | `pareto_medido_sin_sensor_no_inventa_energia` (65 W × 10 ms = 0,65 J) |
| Matriz vendor/API incompleta | planes GPU NVIDIA/AMD/Intel sin API ni Apple; motivo afirmaba `/dev/dri` ausente siempre | `matriz_certificacion()` 10 filas Intel/AMD/Apple × CPU/Metal/Vulkan/DX12 con estado DETECTADO/NOT_MEASURED y requisito; plan Apple/Metal en `estabilidad::certificacion` (campo `api`, motivo según entorno real) | `matriz_honesta_y_vendor`, `certificacion_gpu_not_measured_sin_hardware` (4 planes) |
| E2E/fuzz/banco de certificación | bancos y fuzz existían sueltos por crate | `crates/performance/tests/certificacion_adaptativa.rs`: muestra real → anclas 2..32 → candidatos medidos con checksum idéntico entre tiles → Pareto → matriz → JSON ida/vuelta → 3000 mutaciones fuzz sin pánico. Ejemplo `certificacion_adaptativa` con telemetría real y paridad de kernel | ver medición abajo |

## Medición en este entorno (VM compartida, no máquina de certificación)

- CPU AMD EPYC 9D25 (vendor detectado AMD), x86_64 Linux, 4 núcleos,
  SIMD detectado AVX-512; **kernel ejecutado AVX2+FMA** (no hay kernel
  AVX-512 ni NEON propio demostrado: `NOT_MEASURED`).
- RAM total medida 7997 MiB; libre real fluctuante entre corridas
  (1141 MiB al auditar → 2665 → 2185 MiB): el presupuesto continuo
  respondió en vivo (presión alta→media, caché 205→145 MiB, preview
  0,288, proxy sí, `final_escala=1.0`). Esa fluctuación es la prueba de
  que ya no depende de la RAM instalada.
- Paridad kernel 1920×1080 planos FP32: dif. máx. AVX2+FMA vs escalar
  **1,19e-07**; checksum de salida idéntico en las dos corridas y en
  los 9 candidatos tile×hilos: `8b998b967370b0c8` (reproducibilidad).
- p95 por candidato (15 reps): 0,65–2,5 ms en la mayoría, con picos de
  contención de la VM compartida (hasta 58,9 ms en una corrida; el
  ganador Pareto cambió entre corridas: tile512/1hilo → tile256/4hilos).
  Conclusión honesta: los tiempos de esta VM **no** certifican 4K60 ni
  el óptimo por procesador; certifican checksum/paridad y el pipeline.
- Anclas GiB libres → caché MiB/preview/tile: 2→128/0,25/256,
  4→384/0,375/384, 8→1536/0,5/512, 16→6144/1,0/1024,
  32→16384/1,0/2048 (proxy solo <7 GiB libres).

## Matriz honesta (este entorno)

| Objetivo | API | Estado |
|---|---|---|
| CPU AMD x86_64 | CPU | DETECTADO + kernel AVX2+FMA ejecutado con paridad |
| CPU Intel x86_64 | CPU | NOT_MEASURED (vendor presente: AMD) |
| CPU Apple Silicon ARM64/NEON | CPU | NOT_MEASURED |
| GPU NVIDIA / AMD / Intel | Vulkan/DX12 | NOT_MEASURED (sin `/dev/dri`, sin adaptador enumerado) |
| GPU Apple Silicon | Metal | NOT_MEASURED |
| API DX12 / Vulkan / Metal | — | NOT_MEASURED (WARP/CI no certifican hardware) |
| Energía (vatios/julios) | sensor | NOT_MEASURED (sin RAPL/NVML accesible) |
| Equipos reales 2/4/8/16/32 GB | — | NOT_MEASURED (anclas probadas por función, no en hardware) |

## Web-3D / color / VFX / Motion: auditado, sin cierre forzado

No apareció brecha pequeña cerrable sin duplicar: web-3D sigue sin
Gaussian Splatting/fotogrametría/SDF-ARAP/profundidad monocular en
superficie (frente completo, no parche); color/VFX/Motion sin
`TODO`/`unimplemented` reales en los módulos auditados y sus brechas
conocidas son de cableado a superficie (paquete de superficie), no de
certificación. Forzar un cierre aquí habría duplicado trabajo ajeno.

## Frontera que sigue abierta

Kernel AVX-512/NEON demostrado por procesador, planificador
transversal aplicado en color/VFX/audio/render desde superficie,
Pareto con energía de sensor físico, batería en Intel/Apple/Metal/
Vulkan/DX12 físicos, equipos 2–32 GB reales y p95/p99 sin contención.
Comando reproducible:
`cargo run --release -p douno-performance --example certificacion_adaptativa -- 15`
