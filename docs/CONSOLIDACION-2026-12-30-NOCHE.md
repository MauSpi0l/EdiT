# Consolidación 2026-12-30 noche (sobre snapshot 36c7653)

Base: PR #141 HEAD `36c7653` = snapshot auditado; local `fc73633`.
Sin videos/material/canción, sin fusionar a main, Rust 1.95.0.

## Consistente y ejecutado (consumidor real, no repetir base)
- GrafoUnificado+RenderPlan+compositor: hash de grafo en identidad del plan; ColaTransversal admite audio/color/VFX/render en export nativo y preview scrub, cancelación generacional, backpressure RAM/VRAM, sensor físico/Roofline/Pareto/SIMD medido en recibo.
- Audio: BusGraph/Restauracion/TruePeak/Reverb en render nativo de secuencia (audición/exportación), PDC con flush, prefijo desde 0 = continuidad DSP, 5.1 manifiesto directo.
- Color: PipelineColor en journal; reducción temporal/bilateral, FP16/FP32, trim HDR→SDR, scopes, ACES/OCIO ΔE2000 en inspector.
- Timeline: RamaMontaje/HistorialTimeline en documento/journal, undo/redo exacto, sin timeline paralelo.
- Superficie: controles nativos Luma/DOUNO sin JSON manual (EDL/gen-audio/web-relieve/paleta), Gaussian Splatting clase journal `splats` a render, WASM acotada en vista nodal, PlanarWarp nodal+grafo.
- Formatos: alfa ProRes 4444 preservado, índice VFR PTS racionales journalable, FCPXML escritor/lector acotado con inventario (`sequence-fcpxml`, `fcpxml-inspect`), AAF inventario CFB (`aaf-inventario`), alcance AEP/FFX/BLEND declarado.
- FFmpeg opcional en instalador (ambos o ninguno); rutas nativas conservadas, respaldo explícito.

## Parcial / inconsistente si se afirma cerrado
- Admisión transversal por entrega, no por tile/cuadro; SIMD reportado no cambia kernels de píxel; VRAM solo si llamador declara GPU.
- Color pipeline en inspector/journal; hook en render de cuadros de secuencia pendiente de su dueño.
- WASM en preview nodal, no journalado/entrega. Splats horneados al ángulo aprobado, profundidad estimada.
- 5.1 solo manifiesto directo; Mix secuencia estéreo. Premix legacy FFmpeg sin inserts.
- AAF semántica Avid y FCPXML en Final Cut sin certificar.

## Bloqueado físico/corpus/claves/derechos (NOT_MEASURED, no éxito)
- GPU física, zero-copy D3D11/DXGI (ningún adaptador lo demostró; copia cobrada en Roofline), fluidez escritorio, 4K60 real, HDR físico, energía RAPL en VM.
- VC-1/DVCPRO HD/DTS/TrueHD/HE-AAC: abstención nombrada por derechos/conformidad/corpus; RAW cine solo SDK autorizado del fabricante.
- EdiT Voice neuronal: sin corpus autorizado ni pesos; formantes + abstención.
- Instalador firmado: sin claves de firma en repo/entorno.
- Color Studio Exact: job skipped en PR #141 por condición de rama del workflow (solo main/integration/color-studio); no ejecutado aquí.
- 17 ignoradas no ejecutables del snapshot anterior: Craft/corpus/GPU/voz/EBU/e234 según requisitos externos.

## Evidencia local
- Suite completa Rust 1.95.0 `--locked -j2`: 1826 pasadas / 0 falladas / 82 ignoradas.
- Ignoradas `--no-fail-fast -- --ignored`: 66 pasadas / 16 no ejecutables por requisitos externos (Craft 6+, corpus, GPU física, voz, EBU); e234 ahora pasa.
- Ratchet Clippy/fmt medido, no aplicado en masa: `cargo fmt --check` 2191 diffs históricos; `cargo clippy --all-targets` 106 warnings / 17 errores deny preexistentes (`approx_constant` en media-io/native.rs). Formatear todo sería reescritura masiva contraria a no repetir/duplicar; queda como ratchet por paquete.
