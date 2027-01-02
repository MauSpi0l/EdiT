# Consolidación 2026-12-30 noche (sobre snapshot 36c7653)

Base: PR #141 HEAD `36c7653` = snapshot auditado; local `fc73633`.
Sin videos/material/canción, sin fusionar a main, Rust 1.95.0.

## Consistente y ejecutado (consumidor real, no repetir base)
- GrafoUnificado+RenderPlan+compositor: hash de grafo en identidad del plan; ColaTransversal admite audio/color/VFX/render en export nativo y preview scrub, cancelación generacional, backpressure RAM/VRAM, sensor físico/Roofline/Pareto/SIMD medido en recibo.
- Audio: BusGraph/Restauracion/TruePeak/Reverb en render nativo de secuencia (audición/exportación), PDC con flush, prefijo desde 0 = continuidad DSP. 5.1 real en mix de secuencia (`master_layout:"5.1"`): buses dialogue→centro, music/effects→L/R+surrounds -6 dB+LFE 120 Hz, inserts 5.1 (restauración pares+LFE seco, reverb frente/surrounds, true-peak enlazado), automatización por muestra, QC por canal/LUFS/true-peak en el informe, WAV extensible 5.1(side) y MP4 AAC 5.1 verificados por ffprobe. Premix/master de proyecto retirado de FFmpeg al BusGraph nativo (restauración@dialogue, true-peak@master -1,5 dBTP, reverb/sends/faders del usuario, ducking sidechain nativo, fade de música, loudnorm lineal -16 LUFS medido por QC); FFmpeg solo decodificación respaldo explícito declarado.
- Color: PipelineColor en journal y como etapa final del render de cuadros de secuencia (preview/proof/entrega SDR y entrega nativa, mismo motor que el inspector): reducción temporal+bilateral con estado secuencial declarado (salto = reinicio nombrado en el informe), FP16 real/FP32, trim HDR→SDR, scopes y ΔE2000 medidos en la salida, ACES/OCIO por etapa; informe en el recibo de entrega. Banco `banco-hdr`: patrones PQ/HLG 10-bit + trim/scopes/ΔE reproducibles y harness de certificación física (sin display/colorímetro: NOT_MEASURED).
- Timeline: RamaMontaje/HistorialTimeline en documento/journal, undo/redo exacto, sin timeline paralelo.
- Superficie: controles nativos Luma/DOUNO sin JSON manual (EDL/gen-audio/web-relieve/paleta), Gaussian Splatting clase journal `splats` renderizado por cuadro con cámara interpolada inicial→final y orden por profundidad (alfa medida, sin hornear a un ángulo), plugin WASM clase journal `plugin_wasm` ejecutado en revisión y entrega (aislado, fuel acotado, bandas RGB8, trap = abstención con cuadro intacto), PlanarWarp nodal+grafo.
- Formatos: alfa ProRes 4444 preservado, índice VFR PTS racionales journalable, FCPXML escritor/lector acotado con inventario (`sequence-fcpxml`, `fcpxml-inspect`), AAF inventario CFB (`aaf-inventario`), alcance AEP/FFX/BLEND declarado.
- FFmpeg opcional en instalador (ambos o ninguno); rutas nativas conservadas, respaldo explícito.

## Parcial / inconsistente si se afirma cerrado
- Admisión transversal por entrega, no por tile/cuadro; SIMD reportado no cambia kernels de píxel; VRAM solo si llamador declara GPU.
- Pipeline/plugin WASM son etapas finales SDR: la entrega HDR PQ con ellos journalados se abstiene nombrándolo (trim→SDR y contrato RGB8 no se aplican ni se descartan sobre el máster PQ); splats en HDR conservan escena horneada al ángulo inicial, declarado. Profundidad de splats estimada, dorso no inventado.
- 5.1: monitor A/V, scrub, análisis/audición DSP y limpieza aprobada por streaming siguen estéreo (abstención nombrada ante mix 5.1, no reinterpretación); la exportación/QC 5.1 es la ruta cerrada. Premix de transporte/preview (linear-render) sigue FFmpeg explícito; decodificación/limpieza por plano (`cached_shot`) sigue respaldo FFmpeg declarado.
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

## Consol3 planner (rama consol3/planner)
- Admisión ColaTransversal por tile/cuadro: export admite tiles de color/VFX/render por cuadro (atómico, rollback contado ante backpressure, secuencial declarado si un cuadro no cabe) y preview scrub admite tiles por petición con cancelación generacional latest-wins; recibo con cuadros/tiles admitidos y servidos.
- SIMD que cambia kernels de píxel reales: la ruta elegida por latencia medida (escalar/SSE4.2/AVX2/AVX-512) ejecuta la ganancia diagonal del balance de color por tramo en export, por planos, sin clamp, paridad bit-exacta frente al escalar probada en todas las rutas disponibles.
- VRAM sin declaración manual: adaptador detectado por sysfs DRM (Linux) / Metal (macOS); presupuesto = 75 % de la VRAM leída aplicado a la cola, o abstención NOT_MEASURED con causa. Detectar no certifica: la ruta Roofline GPU sigue apagada hasta el harness.
- Harness `edit-gpu-cert` (crates/linear-render, feature `gpu` para certificar): detecta adaptador físico wgpu, corre grafo residente por bandas con patrón determinista, p50/p95/p99 vs 16.67 ms 4K60, VRAM asignada, paridad CPU, PQ/HLG por grafo y banco CPU; en VM sin GPU física reporta NOT_MEASURED con causa, en hardware real CERTIFICADO/NO_CUMPLE sin cambiar código. Zero-copy D3D11/DXGI: NOT_MEASURED hasta demostrar superficie compartida sin copia.
- RAW cine: runtime opcional de la persona por protocolo propio v1 (helper en proceso aislado contra su SDK instalado; EdiT no copia ni enlaza SDK propietario), handshake de capacidades y validación de cuadro (cotas, tamaño exacto, SHA-256); sin helper, abstención nombrada.

## Consol3 (sobre b14912a, suite 1863/0/84)
- Planner: admisión ColaTransversal por tile/cuadro atómica con rollback/backpressure/cancelación generacional en export+scrub; SIMD escalar/SSE4.2/AVX2/AVX-512 elegido por latencia cambia kernel de ganancia de píxel, paridad bit-exacta; VRAM detectada de adaptador (sysfs DRM/Metal) o NOT_MEASURED, sin declaración manual. Harness `edit-gpu-cert`: adaptador físico wgpu, grafo residente, p50/p95/p99 vs 16.67 ms 4K60, VRAM de búferes, paridad CPU, PQ/HLG, zero-copy solo demostrado; en VM NOT_MEASURED con causa.
- Color/WASM/splats: PipelineColor etapa final en render de secuencia y entrega nativa (preview=export, ΔE2000 en salida); plugin WASM clase journal `plugin_wasm` en revisión y entrega, undo exacto; splats por cuadro con cámara interpolada y alfa medida. Banco `banco-hdr` PQ/HLG 10-bit + harness colorímetro. Entrega HDR PQ con pipeline/plugin SDR: abstención nombrada.
- Audio: 5.1 real en mix/exportación/QC (buses, inserts enlazados, PDC, continuidad bit-exacta, WAV extensible + MP4 AAC 5.1 verificados); premix/master nativo BusGraph sin FFmpeg en mezcla. Monitor/scrub 5.1: abstención nombrada.
- Formatos/patrón RAW: AAF semántica acotada CFB con inventario; FCPXML roundtrip con audio conectado; RAW cine runtime SDK opcional del usuario por marca (adaptadores + helper aislado, sin copiar SDK; foto rawler LGPL aislado); Voice pipeline corpus autorizado/consentido→alineación→pesos INT8/INT4→síntesis medida, neuronal abstiene sin corpus real; instalador pipeline firma listo para claves, falla cerrado sin ellas; checklist `certificacion-formatos` ejecutable.
- CI de b14912a: Ubuntu Locked success, GPU/audio success, Windows Locked y Windows producción cancelled, Color Studio skipped. No verde completo.
- Frontera que exige lo real (ruta lista, no fingida): GPU/zero-copy/4K60/HDR físico, SDK RAW cine + material, corpus voz autorizado, claves firma, Avid/Final Cut físicos, licencias/corpus códecs frontera.
