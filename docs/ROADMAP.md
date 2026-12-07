# Implementation sequence and exit gates

0.1: historical experimental domain + planner + CLI and reference render. Gate: Cargo tests/build on 3 OS, end-to-end fixture + malformed input tests; no claim passed here.
0.2.0: independent baseline (native FFT, WAV/Y4M, CPU render, native fixture, optional compressed media; compilation gate pending).
0.2.x: production timeline and event journal; ripple/roll/slip/slide, razor, locks, nested tracks, markers, persistent undo/redo, project migrations. Gate: property tests (no overlaps on same lane, stable IDs, exact duration, crash/replay equality).
0.3: media service and playback engine; frame cache, proxies, VFR/audio sync, async cancellation, hardware detection. Gate: documented machine latency, memory and drift; 1080p realtime and 4K proxy targets.
0.4: AutoCut 2: variable tempo, meter, phrase, scene/motion via block matching, voice VAD with spectral features, pause-safe transitions, dynamic ducking, constrained replans, shortages. Gate: annotated ±30ms metrics + voice/cut and repeat determinism; locked edits unchanged.
0.5: color pipeline: GPU compositor, transforms, wheels/curves, scopes, LUT and reference match, grading graph. Gate: color chart and HDR/SDR tests, preview/export parity.
0.6: effects library: 10 transitions (crossfade, dips, zoom, whip, glitch, slide, push, cube, flash opt-in, luma wipe), blur/glow/aberration/VHS/grain/vignette/shake, procedural text, audio FX/SFX, masks/key, 3D/2.5D, stabilizer, speed ramp/frame blending, OFL fonts as separately licensed resources. Gate: deterministic shader tests and license inventory; flash safety, transition handle rules, sound headroom.
0.7: professional manual and automation features: multicam, mixer EQ/reduction/ducking/LUFS, subtitles and keyframe curves, reframe, export profiles, JSON-RPC/MCP and optional ONNX/plugin boundary. Gate: interoperability and long projects, export A/V sync, permissions.
0.8: UI pro only after stable contracts: timeline, viewer, bins, color/audio pages, keyboard, docking, design; gate: task-completion tests, 60fps responsiveness and accessibility.
0.9–1.0: release QA, installers, signed updates, crash recovery, documentation, codec/license review; no parity claim without feature-level acceptance tests.

Risks: Windows GPU import, decoder licensing/patents, FFmpeg process scaling, variable tempo, speech vs ambient, HDR metadata, resource budgets, native shader compatibility, cross-platform media codecs, file corruption. Mitigation: interfaces and golden fixtures, profiling before optimization, audio-first clock, explicit capability detection, durable project schema, no asset bundling without provenance. Feature parity with mature commercial NLEs is a multi-phase goal, not a current capability.

## 0.3.0 strategy update
Functional hybrid path first, independent alternatives in parallel. After compilation and baseline verification: 0.4 persistent edit journal, cache/proxy and native frame-provider contract; 0.5 rhythmic analysis and SFX/transition planning; 0.6 linear color pipeline; 0.7 GPU graph, effects; 0.8 performance tuning; 0.9 studio integration; 1.0 validated release. Each delivery is a full source snapshot. Do not treat independence as a percentage of dependencies.

## 0.4.0 delivery update
Persistent journal and preview/proxy prototype are written. Remaining media work: checkpoints, index persistence, compressed proxy variants, VFR timestamp maps, cancellation/async scheduling, device playback, hardware decode, waveform LOD and long-project benchmarks. Advance 0.5 rhythmic analysis, SFX and transitions only with these limitations visible.
