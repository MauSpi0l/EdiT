# Experimental convergence — progressive timing, placement and execution

## Branch policy
This draft extends the Rhythm Studio candidate (#139), which already stacks on product recovery (#138) and unified Studio (#137). No changes to main or those existing branches. Do not merge individual members of the #121–135 chain again. Keep MOT17 experiments #82–84, #100, #119 out of product promotion until separately qualified. Reuse the controls recovered from #103; do not reapply the full branch.

## EXP-T1: shared progressive timing (first implementation)
- The existing rational editorial clock maps absolute frame boundaries to 48 kHz samples. SpeedRamp integrates piecewise-linear rates (0.5x–2x, 2–64 knots, at most 30 seconds) on those sample boundaries with an exact rational accumulator. At final coverage the fractional sample is rounded upward once. Interior phase remains rational.
- Rhythm Director uses this map for source-coverage proposals rather than rounded independent sections. The existing presentation index can query the same map. No timeline write, new dependency, decoder, or audio processing is introduced.
- Three Rust unit tests added (acceleration/deceleration, fractional coverage at NTSC rate, presentation sampling and rejection). Independent Python Fraction oracle matched 10,000 generated segment cases including increasing/decreasing rates and monotonicity. Rust toolchain was unavailable locally; actual compilation and unit test execution are not yet evidenced.
- Next: validate real source handles and optical-flow admission, use the map in the existing native sampler while maintaining one source identity. Variable-speed audio requires pitch-preserving DSP and exact PCM output; it is not implemented here. Do not treat coverage ceiling values as exact interior phase.

## EXP-P2: placement branch (planned; no code in this increment)
Recover existing three-point, targeted insertion/overwrite/reject (#132) and linked/magnetic policies (#133–134), plus Rhythm Director shot assignments. Route proposals through existing editor validator and common V2 journal, with revision, source/mix identity, locked clips, required margins, collisions, dialogue and transition overlap checked; preview, confirm, undo atomically. Include exact source handle and protected-interval fixtures. No duplicate placement engine and no auto-commit without review.

## EXP-A3: progressive execution branch (planned; no performance claim)
Build on #50–52, #66–67, #117 and #128–131: existing persistent media index, qualified hardware decode with CPU fallback, bounded A/V scheduler, resident compositor/dirty tiles and adaptive scopes. Add measured execution budget tiers: conservative CPU, resident cache, qualified GPU and adaptive prefetch with hysteresis. Use existing scheduler and one color authority; apply no quality reduction to final export. Compare serial reference vs candidate RGB/PCM, P50/P95/P99 per task, peak RAM/VRAM, failed frames, underruns and seek recovery; include 1080p and UHD with real hardware separately. Do not merge rejected tracking experiments for speculative gains.

## Release gate
Replay same revision/project in Windows, physical device/audio/GPU acceptance, exact SHA CI, import/cut/preview/export/undo, verify source and output, compare against baseline. Keep experiments in draft until gates pass. Color CE2/C6 remains shared; no new color engine. Compilation or synthetic parity is not physical performance qualification. Dates are goals, not release commitments.
