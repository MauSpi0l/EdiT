# Rust provider evaluation — PR-006 R3 / PR-007 preparation
Date: 2026-12-07. Reviewed upstream public repositories; upstream performance and platform claims are not verified locally. No third-party code was copied, no new dependency added. Existing lockfile and Rust 1.85 baseline preserved.

| Repository | Candidate | Evaluation |
|---|---|---|
| https://github.com/storytold/craft-libs | craft-timeline (exact time, frame server, EDL/FCPXML/OTIO); craft-media/video/audio | Prefer a narrow interoperability or decode adapter, not replacement of the V2 journal. MIT/Apache-2.0 upstream; confirm each selected crate and transitive licenses. Verify MSRV and egui version before adoption. |
| https://github.com/tellers-ai/tellers-timeline | OTIO-based editing schema and linked item policies | Reference for interchange semantics and test cases. License/redistribution terms not established here: no copying until verified. Avoid Python/Dart runtime. |
| https://github.com/alhazen-rs/alhazen-core | UI-independent OS decode and software fallback; documented Windows Media Foundation/D3D11 path | Apache-2.0 upstream; promising optional Windows decoder. Check frame PTS, range, primaries, transfer, orientation, seek and resource lifetime. No NVIDIA requirement. |
| https://github.com/OxideAV/oxideav-workspace | Rust codec/container framework with optional OS bridges | Candidate only, README search evidence; confirm code/license/build before use. |
| https://github.com/singh-ps/rs-wgpu-video-player | Bounded demux/video/audio/output queues | Architectural reference for V2 playback; does not remove FFmpeg. |
| https://github.com/storytold/filmcraft | Native NLE trim, UI/engine separation, codec comparison | Reference behavior and corpus methodology. Do not fork the entire product or copy code without license review. |

## Next concrete code
PR-007: preserve CPU renderer as oracle. Reproduce strict GPU-check failure (R2 Windows log: "Error reflecting bind group 0: Pipeline is invalid"; run 47911442234, job 146949676409). Do not infer the underlying validation error from this secondary panic. Move validation error scopes ahead of shader/pipeline creation and avoid bind-group reflection on an invalid pipeline. Test startup, explicit strict error, CPU auto fallback, GPU/CPU parity across all supported modes, LUT and edge tile sizes. Software adapter results do not certify physical GPU.
PR-008: preserve explicit color metadata; previous HDR error rejected source metadata. Inspect provider output and parsed tags, not relax validation.
PR-009: add optional decoder backend behind existing media interface; no additional required system services. Compare H264, HEVC, VFR, long GOP, rotation, nonzero start, 8/10-bit and audio origin against reference FFmpeg. Require bounded memory, p50/p95 seek and exact PTS; codec licensing/patent obligations distinct from source license. Default remains verified CPU until candidate passes.
PR-010: use independent bounded queues for demux/decode/composition/CPAL. Premix authored sequence, clock from samples delivered, discard stale video requests; do not block device callback.
