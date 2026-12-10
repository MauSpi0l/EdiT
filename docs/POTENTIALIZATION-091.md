# Stage 2 of 3 — Native potentialization 0.9.1 (development)

This release starts stage 2 without declaring stage 1 complete. The 0.9.0 whole-workspace CI failed on four ambiguous `..=>` tokens in the historical performance crate. They have been corrected. The first 0.9.1 CI reached compilation of the Studio crate and failed on E0515 (borrow of closure parameter in automation). This correction is included in the final snapshot; the new CI is tracked in VALIDATION-091.json.

## Product paths, not isolated labs
- Native/PTS mode: Studio's existing title controls generate local glyph outline layers using ttf-parser, then pass them to the same Rust motion/compositing engine as ordinary shapes, chromatic stacks and VFX. Rise, Slide and Center are editable templates. Outline curves use bounded subdivision (12 quadratic, 16 cubic segments), not exact analytic rasterization. Layout uses horizontal advances, not professional shaping, kerning or bidirectional layout. Font must support the requested glyphs; no font file shipped. A title has a minimum reading interval, and the background plate and glyphs share entry/exit animation. The native proof button renders one selected frame at delivery resolution, then reduces for display. It does not require rendering the whole video, but is not realtime scrubbing or a calibrated HDR display. Compatible mode retains drawtext.
- Audio: `room_tone` is a path to a user-selected 0.25–10 second noise-only recording, preferably recorded with the same device and settings. `noise_db` ranges 0–24. If clean_dialogue and dialogue are enabled and room_tone is provided, the two stereo channels are decoded at 48 kHz, the historical Rust STFT restore kernel runs on each, and samples are recombined with exact count checks. The final highpass/EQ/compression and LUFS stage still use the FFmpeg provider. No room tone means the existing spectral provider. No automatic assumption that room tone contains noise only; it must be selected by the operator. This is not semantic speech separation or blind dereverberation. Disk temporaries are scoped to the job. Cancellation checks occur during native audio reads and recombination.
- Automation: existing list of jobs stays valid; object with `nodes` defines a DAG, up to 1000 nodes. Validate identifiers, unique output paths, references and cycles before execution. Ready nodes run in deterministic order, a failed predecessor blocks descendants, unrelated jobs continue. Existing job receipts, input and output digests remain authoritative. Upstream output SHA-256 values enter the receipt namespace; changed upstream outputs do not silently authorize old downstream deliveries. Output files are never automatically overwritten. Paths in job manifests are relative to the current working directory. Graph execution is sequential for now. No parallel/distributed rendering claimed.

## Connectors
The project schema is backward compatible. Added `room_tone` and `noise_db` have defaults. User selects native or compatible video; compatibility is not silently changed. Render proof and cache remain in the shared runtime; new audio setting affects audio cache keys, not video keys. Style/LUT/font identities remain part of video/review verification. The new direct ttf-parser dependency is a font-outline parser, not a second rendering engine. Native transport, GPU and HDR are retained in the historical workspace but not enabled as verified Studio production paths. The existing SDR restriction is explicit.

## Acceptance
```
cargo test --workspace
cargo test -p douno-studio --test production -- --ignored --nocapture
cargo build --release -p douno-studio --features desktop
```
Tests include previously written production_roundtrip/native_connector_roundtrip plus native_title_and_dsp_roundtrip and dependency_failure_isolation. Optional features must compile and undergo physical-device validation separately. No Python is required at runtime. No local Rust toolchain is installed in the authoring environment; GitHub runs are the source of actual Rust build evidence. Previous 0.8.9 executable passed Windows build/production tests; that does not certify 0.9.1.

## Remaining stage-2 gates
1. Complete full workspace/desktop and new production acceptance; repair any failures.
2. Connect actual native audio clock and continuous preview; measure latency and memory, not just UI compile.
3. GPU/CPU parity in the shared compositor, then controlled cache policy and residency. Complete scene-referred HDR pipeline, not SDR-to-PQ relabeling.
4. Connect optional neuronal voice separation and dereverberation providers with real weights and timing tests; finish tracking and VFX editing controls.
5. Close performance and correctness before stage 3 packaging. No guaranteed frame-rate or resource target is claimed.

Reference: https://docs.rs/ttf-parser/0.25.1/ttf_parser/trait.OutlineBuilder.html
