# Rhythm Studio R0 — laboratorio local de montaje musical

Base: PR #138 R3.1, e6e22ce4aa37967e55be8b69e3116bc563a50e4e. Candidato separado; no cambiar main ni promover sin validación. No hay dependencias nuevas ni servicios pagados.

## Uso
Servir el directorio frontend/luma mediante un servidor estático local existente (no publicar ni subir medios). Abrir /rhythm-studio/index.html. Elegir audio y hasta 64 vídeos/fotos compatibles con el navegador, seleccionar densidad y transiciones, generar, reproducir y revisar cada segmento, guardar propuesta JSON. La salida no es un documento de montaje EdiT ni un render MP4. Los vídeos se reutilizan desde su comienzo; no hay selección de toma por contenido ni compensación de velocidad.

El estimador experimental usa bloques de 20 ms, energía y diferencias de muestras por canal, cambio positivo logarítmico y umbral local mediana/MAD. Los ataques candidatos NO constituyen un beat grid robusto ni una detección de compases; el tempo se aproxima por intervalos plausibles. Se proponen grupos de cuatro ataques, no frases musicales semánticas. Transiciones y duraciones se derivan del pulso y energía; el visor es una aproximación Canvas al tiempo del audio, no render determinista. No hay evidencia de GPU física ni reproducción sin pérdida. La decodificación Web Audio ocurre en memoria; se limita entrada a 100 MB y análisis a 10 minutos, pero falta limitar memoria antes de decodificar y mover análisis a worker.

## Pruebas
Desde raíz: node --test frontend/luma/rhythm-studio/rhythm.test.mjs
Prueba inicial ejecutada sobre funciones aisladas en JS: 15 impulsos a 120 BPM, 9 segmentos, silencio sin ataques; los casos adicionales del archivo requieren ejecución independiente. Falta prueba navegador y dispositivos físicos.

## Ruta de integración (no duplicar E31–E40)
- R1: adaptar el flujo espectral estéreo y reloj racional de los motores existentes de Studio al contrato de propuesta, detectar tempo variable con confianza, cuantización y anclas de usuario; implementar mapa de compás y sección cuando haya evidencia. Corpus anotado con sincopación, cambios de BPM, voz, ruido, silencio y distintos géneros.
- R2: workspace Ritmo del escritorio Rust con bandeja, waveform, mapa musical, densidad, transiciones con previsualización, bloqueo de clips, selector de fragmentos y controles por sección. Un único journal V2; revisión previa y una transacción reversible. Proteger diálogo y audio vinculado; comprobar handles, colisiones, límites y revisión obsoleta.
- R3: usar compositor de transiciones existente y keyframes, aplicar duración en unidades de pulso, limitar por handles y proteger original. Adaptador a composiciones HTML/Chromium inspirado en HyperFrames (Apache-2.0), sin importar código sin auditoría de licencias. Comparar preview y render con reloj exacto. Preservar HDR nativo.
- R4: exportación y pruebas E2E Windows, Iris Xe, audio físico, rendimiento, métricas F1 de beat/downbeat con tolerancia declarada, error temporal, coherencia de transiciones, tiempo y acciones de usuario; corpus independiente y comparación reproducible. No declarar superioridad antes de medir.

Referencia conceptual: https://github.com/heygen-com/hyperframes — composiciones programables, animación direccionable por tiempo, preview y render. Este R0 no integra su código.

## R1 · Native adaptive intelligence

Rust module `crates/studio-runtime/src/rhythm_adaptive.rs`, exposed through `rhythm::adaptive`. Reuses E31 stereo FFT spectral flux, verified mix cache and rational editorial clock. Local consensus evaluates directly observed period, missed beat and subdivision hypotheses; support score is a heuristic, not calibrated probability. Windows before/after the event identify candidate tempo changes, which may precede/follow the actual musical boundary. Every fourth accepted attack in a regular group is only a group candidate, not a downbeat or semantic phrase. Accent is spectral-flux contrast, not measured RMS or emotion.

Read-only command:
```
douno-studio rhythm-review JOURNAL CACHE START END PROTECTED_JSON NEW_REPORT [MIX_JSON]
```
START/END are absolute frames (end exclusive), with the existing E31 30-second analysis limit. PROTECTED_JSON is a JSON array of half-open absolute frame intervals, e.g. [[90,150],[240,280]]. Use [] only when there are no additional protected regions. Locked clips/tracks are automatically guarded; caller must supply dialogue/subtitle and other creative exclusions. Default options are 2 attacks per cut, min confidence 0.65, min accent 0.35, min separation 6 frames and at most 16 transition frames. Reports include journal revision, document digest, rational rate, events and proposed cuts with sample boundaries. A report does not alter the journal, does not render, does not bind the full external mix identity, and cannot be applied without rechecking revision, mix, source handles, dialogue, adjacency, linked audio and transition overlap with the existing native validator.

Native transition suggestions reuse Dissolve, Wipe and Push specs. The selection is a deterministic heuristic; no claim of aesthetic optimality. Both adjacent segment lengths and protected intervals constrain duration. Hard cap 64 cuts, with explicit truncation.

Tests added: regular 120 BPM, silence/sparse attacks, tempo change, protected intervals/NTSC, invalid/cancelled input, actual stereo FFT to proposal, missing pulse. Run:
```
cargo test --locked -p douno-studio --lib rhythm::adaptive
```
Rust toolchain unavailable in this authoring environment; tests are added, not locally executed. Require CI for exact candidate SHA and annotated musical corpus before promotion. Next: expose proposal review in existing native Studio workspace; merge dialogue guards with actual transcript, add long-track streaming analysis with overlap, section segmentation and confidence calibration, apply validated edit/bridge transactions atomically, and compare against manual reference.
