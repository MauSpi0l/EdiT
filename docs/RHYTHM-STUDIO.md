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

## R2 · Rhythm Director, five cooperating Rust planners

`rhythm::director::review` shares the verified 48 kHz PCM with R1 via `review_with_pcm`. No additional decoder, external model or paid service. The proposal includes the revision, document digest, exact PCM digest and descriptor/feedback request digest. All edits remain proposals.

| Planner | Implemented | Explicit limit |
|---|---|---|
| Musical structure | Stereo spectral band distribution and log RMS per approximately one-second block; novelty peak selection with minimum spacing; repeated section family clustering; 3/4 attack-group phase contrast with abstention | Anonymous A/B/A families, not reliable verse/chorus labels; no chroma/key or full-song meter/beat tracking; 30-second E31 window |
| Semantic shot matching | Global dynamic programming over verified source intervals, supplied motion/energy scores and explicit tags; adjacent reuse penalty; protected or infeasible segments unassigned | No pixel/semantic feature extraction, visual embeddings or unique-source constraint yet; no automatic journal placement |
| Adaptive speed | Rate knots centered on an observed confident pulse; tempo and energy-based rate within 0.75–1.45x; sample-domain integration, neutral fallback if insufficient duration | No actual temporal resampling, optical flow, or pitch preservation; audio-bearing assets cannot request a ramp |
| Motion | Candidate scale pulse and title-opacity envelopes at selected beats/group transitions, bounded by next cut and protected region | No application to a real title/graphics track or compositor parity yet |
| Creative learning | Contextual accept/reject counts (energy class and transition style), Beta prior, bounded ranking preference for hard cut vs baseline | Explicit local examples only; not neural training; no implicit data collection or automatic permanent profile |

Command:
```
douno-studio rhythm-direct JOURNAL CACHE START END REQUEST_JSON NEW_REPORT [MIX_JSON]
```
Start/end are frames, end exclusive. Request JSON shape:
```json
{"protected":[],"shots":[],"desired_tags":[],"feedback":[]}
```
A shot has asset_id (registered media SHA), source_start_sample, source_end_sample, motion and energy in [0,1], tags (strings), allow_visual_retime (boolean; only for silent visual assets). A feedback entry has energetic (boolean), style (Cut, Dissolve, Wipe or Push), accepted (boolean). Source samples use the existing 48 kHz coordinate system. Dialogue and locked timeline regions are protected automatically. Explicit exclusions may be added. Empty shot list allows structure and rhythm review without selecting footage. Output is a new JSON report, not a journal action, and does not change originals. Caller must validate actual media identity, handles, timeline adjacency and audio links before any commit. Candidate must be re-evaluated if journal or mix changes.

Seven R2 tests added: section recurrence, speed bounds, contextual feedback, protected assignment, stereo texture, 4-beat phase, meter abstention. Run `cargo test --locked -p douno-studio --lib rhythm::director` plus `cargo test --locked -p douno-studio --lib rhythm::adaptive`. No Rust compiler was available in the authoring runtime. These are tests added, not results certified. Exact-SHA CI, real audio corpus and native UI integration remain acceptance gates.

## R3 · Actual edits and native controls

The new native mixer section **Montaje musical** offers Enérgico, Equilibrado and Narrativo. Clicking a preset analyzes the current verified mix and commits real hard cuts to existing image clips in a single journal event (up to 32 cuts in a 30-second selection). Locked material, dialogue tracks and provided transcript ranges are protected. No subtitle is required. No transition, title or visual effect is applied automatically. Undo/redo uses the existing native journal. Existing Detectar golpes remains analysis-only. This does not yet assign shots from the bin.

The Edit inspector **Velocidad del clip** offers 0.75x, 1.25x, 1.50x and an optional optical interpolation toggle; diagrams illustrate the constant speed and animate on hover. They are not rendered video previews or variable speed ramp presets. Clicking a speed creates a managed retimed derivative, registers it and replaces the selected clip with `ReplaceWithDerivative` in one atomic journal operation. Clip timeline duration remains unchanged; originals are not overwritten. Rust plans using the rational 48k sample clock, validates source identity/handles and checks output duration/streams and source hashes. Existing FFmpeg provider performs `minterpolate` (motion-compensated bidirectional estimation) or `fps` resampling and `atempo` pitch-preserving stretch. A 60-fps lossless H.264 YUV420p SDR derivative is created in the journal's retimed directory. Bounded audio end padding compensates filter latency; output count must match or no edit is committed. Derived files can remain after an aborted edit or undo to preserve retry/history. This is a provider-backed implementation, not a native Rust optical-flow or WSOLA certification.

Admission is deliberately limited to explicitly tagged progressive SDR Rec.709 limited range 8-bit 4:2:0, square pixels, even dimensions up to 1080p, one video and at most one mono/stereo audio stream, 30-second clip maximum, sufficient verified source handles (including 250 ms for motion estimation). No implicit HDR conversion or unqualified effect replacement. Source trimming is via the provider timestamps; exact source-frame correspondence, long/VFR content, quality, pitch accuracy and interactive performance need independent tests. Constant speed only; variable speed ramps and native GPU interpolation are separate unresolved work.

Test `retime_edit::tests::exact_budget` is added; a full fixture test must exercise provider availability, pixel/PTS/PCM output, transaction, undo/redo and blocked source/effect cases. Verify desktop compilation, actual click path, playback/export and quality at exact candidate SHA before promotion. No CLI is required for the user-facing editing controls.

### Provider smoke test, 2026-12-15
Executed on a local FFmpeg installation with synthetic 160x96 30-fps video and a 440-Hz mono tone, 1.25x speed, 2-second output. Initial interpolation produced 120 frames but reported 95200 video ticks at 48 kHz. Explicit output CFR 60 fixes video duration to 96000 ticks, 120 frames, start PTS 0; audio duration was 96000 samples at 48 kHz. A separate FFT measurement on the stretched tone measured 440 Hz. This checks the provider filter chain, not Rust compilation, native GUI, journal replacement, real footage, GPU or perceptual quality.

## R4 · LUMA native workstation and result-first editing

The Rust desktop is the product UI. Existing egui theme/shell/components, persisted six-workspace layouts and the single journal remain the authority. New `ui/luma.rs` joins the shell/component facade, catalog tiles and edit decision strip. No browser or HTML is required by these controls; the R0 HTML laboratory remains in the repository as a prototype, not a product dependency.

- After direct rhythm cutting or constant-speed replacement, Studio installs the committed View, switches to Edit/Program, moves the playhead to the edited range and requests actual timeline pixels. The revision/digest-bound strip asks Sí, conservar / No, deshacer. Keep becomes available when a Program picture has arrived; reject is available even if the render fails, provided the revision has not changed and no worker is busy. Undo uses the native journal; unrelated later revisions invalidate the strip rather than undoing the wrong operation. This is a real edit followed by review, not a speculative storyboard. The user can play or seek using the existing transport. The prompt is not persisted after restart.
- Native catalogs: 30 transition kinds and 38 clip-effect kinds, taken directly from the existing compositor menus. No new effect implementation or third-party pack is claimed. Hover provides contextual text and a bounded 64x36 animated synthetic sample rendered through the same Rust pixel routines for eligible effects. Temporal/analysis-dependent effects explicitly require actual clips; they are not misrepresented by a synthetic animation. Reduced-motion preference freezes hover animation.
- New left-hand Effects tab in Studio. Select an unlocked video, choose a searchable effect, inspect and adjust its draft in the existing Motion inspector. For modified effect stacks, saving via the main inspector is guarded by the exact displayed draft Edit, matching frame and no pending render. Existing SetMotion command commits only after explicit apply; the new guard is UI-level, not an API restriction.
- Transition inspector replaces the type dropdown with direct searchable buttons, hover explanations and sample previews. Controls remain contextual for native Spec requirements. The transition draft runs through the existing verified snapshot/compositor preview pipeline without changing the journal. Real clip preview supports a scrub control and sequential looping picture frames; it is not guaranteed realtime and has no preview audio. Pause and approve only after the exact current draft frame rendered successfully. Original handles/adjacency/overlap validation remains mandatory. Cancel restores saved settings.
- Titles remain optional. Other legacy dropdowns/sections remain; the entire Studio UI has not been redesigned or fully migrated to a separate LUMA crate. Further work: true drag/drop tile cards and favorites, native timeline previews and audio-synchronized draft playback, variable speed ramp editor, effect-stack parity across preview/export/HDR, visual accessibility and Windows performance.

Added native catalog-count regression; existing CI and actual Windows compile/GUI tests remain required. Do not merge until Rust compilation and product acceptance are observed on the exact revision.
