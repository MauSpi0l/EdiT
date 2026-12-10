# Engineering decisions — 0.3.0

## Purpose
Independence means ownership of behavior, project semantics and choice of implementation. External providers can serve the product; they must not define the edit model. Our internal documentation prioritizes engineering decisions and measured outcomes; no promotional references to unrelated editors. Actual dependencies and applicable notices remain identified in THIRD_PARTY.md. No third-party editor code is included.

| Component | Decision | Why | Replacement / acceptance |
|---|---|---|---|
| Core types 0.1 | Keep | Stable domain and non-destructive commands | Schema migration tests |
| Timeline 0.1/0.2 | Extend | Same operations for manual and automatic work | Atomic batches, locked clips, bounded ranges, track order tests |
| Native FFT 0.2 | Keep | No extra dependency; reusable math | DFT error and click/silence tests; future benchmark vs alternative FFT |
| FFT library 0.1 | Not re-add yet | Same functional role; no measured benefit here | Introduce optional variant only after measured need |
| WAV/Y4M 0.2 | Keep | Uncompressed reference, offline verification | Native roundtrip, truncated input rejection |
| External media 0.1 | Promote to automatic MP4 path | Usable compressed media now; supports ordinary music formats | Backend selection, output frame counts, future hardware providers |
| CPU compositor 0.2 | Extend | Predictable reference with no third-party process | Shared opaque layer schedule, gaps and future pixel comparisons |
| Color 0.1/0.2 | Keep experimental | Independent math; no premature claims | Color-space transform, linear compositor integration, reference charts |
| Motion and acoustic analysis | Keep experimental | Low cost; no models | Annotated motion/voice corpus and precision/recall |
| Rule engine | Keep | Editorial intent belongs to product | Seed reproducibility, locks, constraints, traceability |
| Serialization/config/hash | Retain four pins | Commodity utility, low strategic gain from replacement | Resolved dependency audit and benchmarks |
| UI | Defer | Native render and timeline contracts must stabilize | Interactive latency tests and design implementation |

## Shared semantics (implemented source)
- Output extension chooses the default provider; explicit backend selection remains possible.
- Timeline uses one frame grid, with source time in samples at 48 kHz. Track array order defines opaque video stacking; last video track is highest. Black fills uncovered time. The topmost clip supplies the frame; no transparency yet.
- Native provider accepts only Y4M + PCM16 WAV; separate synchronized files. No original audio track mixing. External provider uses the same video schedule and a separate audio mix for audio tracks and activity-bearing video clips (including visually occluded clips). Music is globally attenuated when original audio is present, not dynamically ducked.
- `RippleTrim` changes the tail and shifts subsequent clips on that track. `Roll` moves a shared edge. `Slip` shifts the source without moving the timeline. `Slide` moves a clip and adjusts two neighboring edges. Every edit is validated; atomic batch either commits all operations or none. No multi-track ripple sync yet.
- `init` creates an empty timeline plus the media pool and music map. `autocut --plan-only true` produces an editable project without rendering. Both currently require a music file, even for manual projects.

## Validation gates
1. Compile and run Rust unit and end-to-end tests on real toolchain. Required before claiming a working release.
2. Reference comparison: exact timeline decisions; frame count, duration and dimensions; image differences measured with tolerances; audio alignment and loudness; performance distributions.
3. Replacement gate: functional parity for declared scope, no regression on locked timeline or format compatibility, documented resource costs, reversible default selection.
4. No fixed percentage of independence claimed. Count replaceable capabilities and validated coverage, not files or dependency count.

## Observed vs proposed
The independent external-layer test passed locally (see layer-probe.json); this does not run Rust. Native renderer, manual commands, backend selection, plan-only and hybrid integration have source and tests but remain uncompiled here. No new registry dependency pins were introduced. No UI or GPU runtime. Do not distribute external binaries without separate license review.
