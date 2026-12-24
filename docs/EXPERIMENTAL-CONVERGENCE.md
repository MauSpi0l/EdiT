# Experimental convergence — progressive timing, placement and execution

## Branch policy
This draft extends the Rhythm Studio candidate (#139), which already stacks on product recovery (#138) and unified Studio (#137). No changes to main or those existing branches. Do not merge individual members of the #121–135 chain again. Keep MOT17 experiments #82–84, #100, #119 out of product promotion until separately qualified. Reuse the controls recovered from #103; do not reapply the full branch.

## EXP-T1: shared progressive timing (first implementation)
- The existing rational editorial clock maps absolute frame boundaries to 48 kHz samples. SpeedRamp integrates piecewise-linear rates (0.5x–2x, 2–64 knots, at most 30 seconds) on those sample boundaries with an exact rational accumulator. At final coverage the fractional sample is rounded upward once. Interior phase remains rational.
- Rhythm Director uses this map for source-coverage proposals rather than rounded independent sections. The existing presentation index can query the same map. No timeline write, new dependency, decoder, or audio processing is introduced.
- Three Rust unit tests added (acceleration/deceleration, fractional coverage at NTSC rate, presentation sampling and rejection). Independent Python Fraction oracle matched 10,000 generated segment cases including increasing/decreasing rates and monotonicity. Rust toolchain was unavailable locally; actual compilation and unit test execution are not yet evidenced.
- Next: validate real source handles and optical-flow admission, use the map in the existing native sampler while maintaining one source identity. Variable-speed audio requires pitch-preserving DSP and exact PCM output; it is not implemented here. Do not treat coverage ceiling values as exact interior phase.

## EXP-P2: placement (first implementation)
The Rhythm Director can now generate a selected batch of placements on an existing unlocked, non-magnetic video lane, using existing three/four-point resolution and the native reject-on-collision policy. It checks source handles, native sequence duration, target overlaps, protected ranges, dialogue, imported source digests, and exact neutral timing. It reuses the current V2 journal and publishes only after the user approves a digest from a preview of native before/after geometry. Commit recomputes the direction using the same mix, document revision, director request and selection; the journal checks revision again. A batch is one reversible transaction. The original import media is not modified.

The first route is intentionally limited to silent clips at exactly 1x, with no auto-overwrite, ripple, transitions, audio-link changes, magnetic placement, or variable-speed rendering. Rehashing imported files before commit is not a physical exclusive-file lease. This stage provides a native CLI, not GUI controls yet.

Example selection JSON: {"target_track":"V2","segments":[0,2]} (zero-based indices of the current director report, sorted). Only assigned, eligible segments may be selected.

```
douno-studio rhythm-place-preview JOURNAL CACHE START END REQUEST_JSON SELECTION_JSON NEW_REPORT [MIX_JSON]
douno-studio rhythm-place-commit JOURNAL CACHE START END REQUEST_JSON SELECTION_JSON APPROVAL_SHA256 [MIX_JSON]
```

Confirm the approval digest only after reviewing the preview. A stale or different mix, request or revision requires a new review. The existing edit-commit Undo/Redo route applies to the entire batch. Tests added for batch validation, original document immutability, occupied target, protected interval, duplicate selection, non-neutral rates, and inadequate source coverage. No local Rust compiler was available; their execution is pending. A real-media fixture must still prove the complete preview/approval/undo path and detect changed source/mix and dialog protection before promotion.

## Test execution plan until 27 December
- 24 Dec: the experimental-timing-placement workflow triggers on pushes to the experimental branch and PR updates against the rhythm branch. Exact candidate SHA checkout, Rust 1.85 locked tests on Ubuntu and Windows: timebase, Rhythm Director including placement, editorial_tools, and CLI compilation. Windows desktop/GPU/audio feature compile separately. Skips or failures do not certify the candidate.
- 25 Dec: fix any compilation/regression issues, then add and run real-media journal roundtrip (approval digest, stale revision and mix, source rehash, undo/redo, preview/export). Run the existing native media and professional CI checks against the same SHA, not merely historical runs.
- 26 Dec: physical Windows import, monitor, audio and delivery acceptance, including Iris Xe if available; execute serial vs adaptive execution baseline before EXP-A3 tuning. No performance claims before measurement.
- 27 Dec: review results and decide whether candidate can progress. Keep draft if any relevant gate is missing. Dates are goals, not scheduled cloud jobs or automatic promotion.

## EXP-A3: progressive execution branch (planned; no performance claim)
Build on #50–52, #66–67, #117 and #128–131: existing persistent media index, qualified hardware decode with CPU fallback, bounded A/V scheduler, resident compositor/dirty tiles and adaptive scopes. Add measured execution budget tiers: conservative CPU, resident cache, qualified GPU and adaptive prefetch with hysteresis. Use existing scheduler and one color authority; apply no quality reduction to final export. Compare serial reference vs candidate RGB/PCM, P50/P95/P99 per task, peak RAM/VRAM, failed frames, underruns and seek recovery; include 1080p and UHD with real hardware separately. Do not merge rejected tracking experiments for speculative gains.

## Release gate
Replay same revision/project in Windows, physical device/audio/GPU acceptance, exact SHA CI, import/cut/preview/export/undo, verify source and output, compare against baseline. Keep experiments in draft until gates pass. Color CE2/C6 remains shared; no new color engine. Compilation or synthetic parity is not physical performance qualification. Dates are goals, not release commitments.
