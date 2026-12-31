# Cobertura máxima EdiT — 2026-12-30

Sin reconstruir, duplicar motores ni eliminar capacidades. IR tipada
compartida (`ir_unificado`) como conector; degradación solo en
preview/tiempo, nunca calidad final silenciosa.

| Área | Estado en código | Frontera honesta |
|---|---|---|
| Adaptativo CPU/GPU, SIMD SSE/AVX2/AVX-512/NEON, x86_64/ARM64 | `performance::adaptativo` detección runtime + presupuestos; `performance::fisico` reincorporado (regresión 0e411eb) unificado: memoria libre FFI con histéresis, kernels SIMD ejecutados bit-exactos y ruta por p95 medido, cola transversal color/VFX/audio/render sobre `ColaAcotada` | Metal/DX12/Vulkan/NEON físicos NOT_MEASURED; FFI Windows/macOS tras cfg sin compilar aquí (solo target Linux); sin cablear a superficie |
| RAM 2–32 GB, 16 GB profesional | niveles con caché/arena/tile/proxy/preview; tests | certificación en equipos reales pendiente |
| Edición/color/VFX/Motion/web-3D/audio/UX | módulos existentes conectados por IR/DAG/RenderPlan | AAF/XML/EDL fidelidad parcial declarada; fluidos/volumétrico parcial |
| Multiobjetivo tiempo/memoria/energía | frente Pareto bajo presupuesto, final_escala=1; dominancia medida única `adaptativo::pareto_medido`, `fisico::pareto_fisico` delega con latencias p50/p95/p99 y energía RAPL si legible | RAPL NOT_MEASURED en esta VM (powercap vacío); el Pareto de modelo sigue determinista |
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

## Consolidación de superficie (paquete B, 2026-12-30)

Parciales conocidos cerrados cableando lo existente, sin reconstruir
ni duplicar motores:

| Parcial | Cierre | Evidencia | Frontera que queda |
|---|---|---|---|
| EDL sin cablear a journal/UI | `edl_import` + CLI `edl-request`: petición revisable del journal (impacto, commit, deshacer exacto), informe de fidelidad, disolución conservada como transición, pérdidas solo con aceptación explícita | tests `edl_import::` (geometría inversa del exportador propio, wipe nombrado, reel/tasa abstienen) | dialectos Premiere/DaVinci/Avid reales NOT_MEASURED; AAF/FCPXML import siguen sin existir; >64 operaciones por transacción se abstiene nombrado |
| Expresiones sin cablear a .aep/UI | panel ya tenía expresión/enlace; .aep ahora clasifica cada expresión contra el motor propio y nombra el motivo concreto (subconjunto/semántica/referencias/desactivada) en el inventario | test `tests_expresiones_ae` | semántica AE completa (vectores, thisComp) no ejecutada a ciegas; valor guardado conservado |
| Paleta/búsqueda no pintada ni accionable | `paleta` unifica sesión + panel real + gen-audio/EdiT Voice + importar EDL con el ranking determinista existente; cada resultado lleva siguiente paso y abstención nombrada; CLI `paleta` | tests `paleta::` (voz/EDL desde Luma, experto revelado, ajeno nombrado) | pintado en GUI física NOT_MEASURED; la superficie consume `buscar_paleta` tal cual |
| Gen-audio/EdiT Voice sin superficie | `superficie_gen_audio` + CLI `gen-audio`: banda sonora por escenas, Foley y narración por formantes a WAV nuevo con recibo y semilla; filas en catálogo del panel, dominio Sonido de DOUNO y paleta Luma/DOUNO | tests `superficie_gen_audio::` (determinismo bit a bit, neuronal abstiene nombrada, cotas) | voz neuronal sin pesos autorizados (abstención nombrada); entrada al journal por la vía existente de registro de material |

Auditoría de módulos 2026-12-30 (regresión `fisico`, inventario de huérfanos con test que falla si un `.rs` no se declara, desconectadas/redundantes/parciales): `docs/AUDITORIA-MODULOS-2026-12-30.md`.
