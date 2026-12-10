# Competitive capability baseline — PR-010 R3 candidate
Date: 2026-12-07 (Mexico City). Baseline source a50835ebeceee43449d05507768d0084cb954229; R3 candidate does not yet change the ordinal breadth score. R2 CI at assessment: Windows/Linux domain and optional feature compilation passed, Windows production pending. Scores are engineering assessments of documented scope, not measured speed, market share, percentage of lines, or release readiness. Equal weights; 0 absent, 1 experimental/limited subsystem, 2 integrated with material restrictions, 3 broad documented workflow with gaps, 4 selected professional reference scope. Premiere is normalized to 4 in the selected categories, not asserted flawless. FilmCraft estimates are based on its public README, not independent execution. Use the same rubric at each increment; record evidence and changed scores, never award points solely for lines of code.
 
| Dimension | douno | FilmCraft | Premiere reference | Evidence / gap |
|---|---:|---:|---:|---|
| Timeline and project | 2 | 3 | 4 | PR-005/006: journal, multi-track, advanced trim; V2 limits, no multicam |
| Media formats | 2 | 3 | 4 | PR-009: native Y4M, external FFmpeg for compressed formats; FilmCraft native compressed codecs |
| GPU and playback | 1 | 2 | 4 | PR-007: experimental GPU preview; PR-010 bounded audio; physical GPU/audio not measured |
| Color and HDR | 2 | 3 | 4 | PR-008: PQ composition with external provider; missing scopes/calibration and HLG timeline |
| Audio | 2 | 3 | 4 | PR-010: PCM transport, DSP; no general live buses or V2 audio |
| Effects and motion | 2 | 3 | 4 | Existing native effects/vector/retime, restricted V2 authoring |
| Titles and captions | 2 | 3 | 4 | Vector titles; no documented general caption workflow |
| Export | 2 | 3 | 4 | MP4 and HDR external encoding, exact receipts; broad interchange/export formats absent |
| Interchange | 0 | 3 | 4 | No verified OTIO/AAF/FCPXML workflow |
| Automation and UI | 2 | 3 | 4 | Command journal and headless jobs; desktop limited; no verified unified MCP control |
| Total | 17/40 (42.5%) | 29/40 (72.5%) | 40/40 (100%) | douno 58.6% of FilmCraft score, not measured feature-count parity |
 
Sources: https://github.com/storytold/filmcraft (public README; its own reported breadth ~86% and readiness ~56% use different methodology); https://www.adobe.com/products/premiere/features.html ; https://www.adobe.com/products/premiere/editing-and-trimming.html ; https://helpx.adobe.com/premiere/desktop/whats-new/release-notes.html ; local docs/PR-005.md through PR-010.md. FilmCraft/Premiere are external references; no code imported.
 
## Dependency-count baseline
Inspect all 16 Cargo.toml manifests and Cargo.lock at a50835e. 15 workspace crates, 8 unique direct external crate names (serde, serde_json, sha2, toml, wgpu, cpal, ttf-parser, eframe). Direct unique count: internal 15/23 = 65.2%, external 8/23 = 34.8%. Lockfile: 416 package entries, 15 workspace, 401 with external source (96.4%); includes optional, platform, build and dev dependencies, not actual executable contents. 86 .rs files before R3; R3 adds one, no new dependencies. FFmpeg and optional historical tools are outside Cargo counts. This is not an ownership audit, LOC share or binary composition metric. Historical register claims no copied editor code; not independently proven. Commercial release requires provenance and transitive notices audit, exact feature/platform inventory, external codec patent review and applicable license compliance. Do not misrepresent third-party ownership. MIT OR Apache-2.0 applies to our published code; previously granted rights are retained.

## R4 candidate — 2026-12-07
Parent 030e9df. R2 all four CI jobs successful and merged; R3 pending production at branch creation. New diagnostic SPSC data plane and six tests (five unit + one CLI). No live device or seek integration yet, no benchmark evidence, therefore score remains 17/40 = 42.5% of normalized Premiere scope and 17/29 = 58.6% of estimated FilmCraft score (29/40 = 72.5%). Per-domain scores unchanged. 15 workspace crates / 8 direct external crate names; 401 external lock entries of 416, no changes. R4 adds two Rust files, no third-party implementation imported; ownership/LOC ratio still not independently measured. R2 Windows artifact includes LICENSE-INVENTORY.json; metadata not a linked-binary SBOM or legal certification. R4 next gate: measure identical PCM transfer and CPU costs, validate seek generations and real device behavior before selecting atomic queue in live playback.

## R5 candidate — 2026-12-07
R4 CI passed 4/4, merged in feature integration, Windows artifact 16131736855. Adds seek-generation handshake and CLI diagnostics, not live playback. Keep normalized scores 17/40 (42.5%), 17/29 (58.6% of FilmCraft estimate); no domain score change until end-to-end evidence. 15 internal crates, 8 distinct direct external crates, 401 of 416 lock entries external; no new dependency or third-party implementation. New synthetic queue microbenchmark reports same-thread elapsed nanoseconds including hashing, not device latency or contended throughput. Results must be collected on exact commit, not assumed. R5 source pending CI.

## PR-011 A candidate
Base R5 exact 78c12a8, R5 production gate pending. New standalone native sample-range audio graph and concurrent queue benchmark; no production V2/physical integration, so retain ordinal scope score 17/40 (42.5%), 17/29 (58.6% FilmCraft estimate) until acceptance and journal integration. Audio 2/4 remains integrated restricted workflow; new subgroup/clip envelope diagnostic is candidate evidence, not a score increase. No new dependency, 15 internal crates, 8 direct external, 401/416 external lock entries. No third-party source imported in this increment. Neither dependency counts nor benchmark is a LOC ownership or physical performance measure.

## PR-011 B candidate
New audio-only V2 journal adapter, per-track gain/balance/mute/solo, dialogue envelopes, group meters, exact selected range and existing dialogue cache reuse. Candidate audio score remains 2/4 until real-media CI evidence and live/editor integration; total 17/40 (42.5%), 17/29 (58.6% FilmCraft estimate). No dependency changes. 15 workspace crates, 8 external direct names, 401/416 external lock entries; no external implementation imported. Next score gate is verified real journal audio workflow, broader production mastering and user-visible controls, not LOC.

## PR-011 C candidate
A/B passed 4/4 and merged. Optional native mix block cache integrated into graph and journal export. Reuses unchanged exact blocks across revisions/clip gain edits, with checksum and bounded storage. No broader mastering or device capability; maintain audio 2/4, total 17/40 (42.5% Premiere reference), 17/29 (58.6% FilmCraft estimate). No dependency changes: 15 internal, 8 direct external, 401/416 external lock entries. No third-party implementation imported. Cache hit ratios and timings must be measured, not extrapolated from block counts.

## PR-011 D candidate — user-facing mixer and delivery
C R2 accepted 4/4. New actual native graph WAV and SDR MP4 delivery; Studio controls wired to both. Candidate score unchanged 17/40 (42.5%) until exact CI accepts, then evaluate audio and export scope with rubric; no physical preview, persisted automation, LUFS/ducking in graph or broad interchange. 15 internal crates, 8 direct external, 401/416 external lock entries; no new external dependency or source imported. No measured performance claim.

## PR-011 E candidate — actual DSP delivery
Master EQ, compressor, limiter, GUI/profile integration and WAV/MP4 processing are candidate capabilities. Maintain validated baseline 17/40 (42.5%), 17/29 (58.6% FilmCraft estimate) pending D/E gates; proposed audio domain 3/4 if real delivery and controls pass, corresponding 18/40=45% if other scores unchanged. No measured performance or parity claim. 15 internal crates, 8 external direct, 401/416 external lock entries; no new dependency or upstream implementation imported. Stateful DSP disables final mix cache until checkpoint design is accepted.

## PR-011 F candidate
Local spectral analysis, evidence-bounded recommendations, real matched comparison, explicit UI approval and persistent DSP prefix recovery. No additional score until predecessor and candidate CI plus user workflow acceptance. 17/40 accepted baseline at creation, 18/40 conditional DSP goal; 15 internal crates, 8 direct external, 401/416 external lock entries unchanged. No external implementation imported. No quality or speed superiority claim.

## Accepted D R3 / E R2
Both four-job workflows succeeded and PRs #16/#17 merged with trees identical to tested heads. Audio 3/4, total 18/40 (45%), 18/29 (62.1% of estimated FilmCraft index). F4 is not accepted: E0382 in checkpoint integration test on both OS. No score change for F until accepted; no physical or subjective performance evidence.

## PR-011 G candidate
Real audible comparison of actual journal mix, matched RMS and shared peak headroom. No additional ordinal score: audio remains 3/4, total 18/40 (45% reference; 62.1% of FilmCraft estimate) pending broader workflow validation. No new dependency or external source imported. Next scoring gate is integrated synchronized playback and/or broader media or interchange capabilities.

## PR-012 B candidate
Explicit native handoff, audit, actual native journal/WAV/MP4 delivery for a bounded browser sequence, raw dialogue option. Keep accepted index 18/40 (45%) pending CI and integrated workflow acceptance; this is not general interchange with external NLEs. No new runtime dependencies; external FFmpeg retained.

PR-012 C candidate: native journal session with revision-aware preflight/commit, undo/redo, read-only track projection and native frame proof, restricted loopback RPC. Separate native control surface, not general Studio parity or continuous A/V. No score change until accepted and broad workflow evidence.

PR-012 D candidate: persistent native preview worker connected to Studio via bounded contiguous binary frame batches and revision-scoped LRU, video-only monitor playback. No score increase until accepted real A/V workflow; no physical 30 fps proof or audio clock. Existing dependency counts unchanged.

PR-012 E candidate: exact frame/sample A/V batch, native mix and optional DSP checkpoints, Web Audio clock and bounded lookahead. No score change until CI and broader A/V workflow evidence; not physical sync validation.

PR-012 H candidate: native gated stereo loudness metrics and attenuation-only loudness-matched A/B, conservative mono compatibility guard. Audio remains 3/4 until broader workflows validated; no score change or certified standard compliance yet.
