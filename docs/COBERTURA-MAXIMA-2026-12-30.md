# Cobertura máxima EdiT — 2026-12-30

Sin reconstruir, duplicar motores ni eliminar capacidades. IR tipada
compartida (`ir_unificado`) como conector; degradación solo en
preview/tiempo, nunca calidad final silenciosa.

| Área | Estado en código | Frontera honesta |
|---|---|---|
| Adaptativo CPU/GPU, SIMD SSE/AVX2/AVX-512/NEON, x86_64/ARM64 | `performance::adaptativo` detección runtime + presupuestos; `performance::fisico` memoria libre real con histéresis, kernels SIMD ejecutados y medidos (ruta elegida por p95 medido), cola transversal color/VFX/audio/render con aging | Metal/DX12/Vulkan físicos NOT_MEASURED (código macOS/Metal real tras cfg, sin compilar aquí: solo target Linux instalado) |
| RAM 2–32 GB, 16 GB profesional | niveles con caché/arena/tile/proxy/preview; tests | certificación en equipos reales pendiente |
| Edición/color/VFX/Motion/web-3D/audio/UX | módulos existentes conectados por IR/DAG/RenderPlan | AAF/XML/EDL fidelidad parcial declarada; fluidos/volumétrico parcial |
| Multiobjetivo tiempo/memoria/energía | frente Pareto bajo presupuesto, final_escala=1; `fisico::pareto_fisico` con latencias medidas p50/p95/p99 y energía RAPL si legible | RAPL NOT_MEASURED en esta VM (powercap vacío); el Pareto de `adaptativo` sigue siendo modelo determinista |
| Certificación | suite + fuzz/property/diferencial existentes | Windows/macOS/GPU/HDR físicos NOT_MEASURED |

Parche CI autodiagnóstico: preparado, NO subido por decisión de Mau.

## Profundización por apartados (2026-12-30 tarde)

Cada apartado auditado contra lo existente; solo brechas reales cerradas,
sin duplicar motores. Cableado a superficie (Luma/DOUNO) pendiente donde
se indica: capacidad de crate medida ≠ sentida en escritorio.

| Apartado | Brecha cerrada | Evidencia | Frontera |
|---|---|---|---|
| Edición/montaje | Importador EDL CMX3600 (no existía lector; solo export) con informe de fidelidad explícito | drop-frame exacto, 3000 mutaciones sin pánico, propiedad 200 EDL | dialectos Premiere/DaVinci/Avid reales NOT_MEASURED; sin cablear a journal/UI; AAF/FCPXML import siguen sin existir |
| Color | Scopes pro (waveform/parade/vectorscope f32, objetivos barras, línea piel) + reducción de ruido temporal/bilateral en luz lineal | barras exactas analíticas; PSNR +5.9/+7.6/+12.9 dB medidos | material real NOT_MEASURED; sin compensación de movimiento; no es BM3D/IA |
| VFX/Motion | Motor de expresiones + grafo de propiedades (ciclos nombrados) y DOF lente delgada con CoC | oscila determinista bit a bit; CoC/hiperfocal analíticos | expresiones sin cablear a .aep/UI; DOF gather sin sangrado primer plano; 4K NOT_MEASURED |
| Audio | Limitador true-peak oversampling 4× + reverb algorítmica RT60 derivado | peor caso −3.01 dBFS→−0.0000 dBTP; RT60 medido ±5 %; 0 asignaciones callback | dispositivo físico y post-codec NOT_MEASURED; reverb no es convolución/IR real |
| Web-3D | — (auditado: sin Gaussian Splatting/fotogrametría/SDF-ARAP/profundidad monocular en studio-runtime) | grep sin resultados reales | frente siguiente completo |
| UX/extensibilidad | Búsqueda universal/paleta determinista explicable + verificación/recuperación de integridad de proyecto sin lock | ranking/acentos/abstenciones; recuperación prefijo válido byte-idéntica, undo exacto | superficie no pinta paleta ni diálogo aún; accesibilidad física NOT_MEASURED |
| Telemetría/planificador | Memoria libre en tiempo real (Linux MemAvailable+cgroup medido; Windows GlobalMemoryStatusEx y macOS host_statistics64 FFI tras cfg), presión con histéresis y presupuesto dinámico, Apple Silicon/Metal tras cfg, kernels escalar/SSE/AVX2/AVX-512 bit-exactos medidos en AMD EPYC 9D25 (AVX-512 p50 0.057/p95 0.068 ms por 1M f32 release, ruta elegida por medición), cola transversal con prioridades/deadlines/backpressure/aging, Pareto físico con RAPL o NOT_MEASURED | macOS/Windows/Metal/NEON y RAPL NOT_MEASURED aquí; sin cablear a superficie Luma/DOUNO; p99 contaminado por contención de la VM |
