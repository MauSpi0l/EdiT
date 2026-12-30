# Cobertura máxima EdiT — 2026-12-30

Sin reconstruir, duplicar motores ni eliminar capacidades. IR tipada
compartida (`ir_unificado`) como conector; degradación solo en
preview/tiempo, nunca calidad final silenciosa.

| Área | Estado en código | Frontera honesta |
|---|---|---|
| Adaptativo CPU/GPU, SIMD SSE/AVX2/AVX-512/NEON, x86_64/ARM64 | `performance::adaptativo` detección runtime + presupuestos | Metal/DX12/Vulkan físicos NOT_MEASURED |
| RAM 2–32 GB, 16 GB profesional | niveles con caché/arena/tile/proxy/preview; tests | certificación en equipos reales pendiente |
| Edición/color/VFX/Motion/web-3D/audio/UX | módulos existentes conectados por IR/DAG/RenderPlan | AAF/XML/EDL fidelidad parcial declarada; fluidos/volumétrico parcial |
| Multiobjetivo tiempo/memoria/energía | frente Pareto bajo presupuesto, final_escala=1 | modelo determinista, no medición energética física |
| Certificación | suite + fuzz/property/diferencial existentes | Windows/macOS/GPU/HDR físicos NOT_MEASURED |

Parche CI autodiagnóstico: preparado, NO subido por decisión de Mau.
