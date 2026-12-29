# FilmCraft foundations R1

> **Nota de obsolescencia (2026-12-28):** este documento describe la arquitectura dual Rust 1.85/1.95. Desde la migración a Rust 1.95.0 + edition 2024 hay un solo toolchain para todo el workspace; lo aquí descrito sobre convivencia/separación de toolchains ya no aplica. Se conserva como registro histórico. Ver docs/CORRIENTES.md.

Base EdiT: 52d9d1e8ea52a957a1e66a46f8d24bf3ebcca71b (PR018 evidence closure). Independent of in-progress PR019; do not merge until exact-head Windows/Linux CI and review, then reconcile with PR019 before production use.

## Provenance
- FilmCraft f48aad3fa0dbcf6eb4c7a78ceb76128d814a74cc, crates/color/src/lib.rs, blob e3ca8935f9b8c7972c9a4fde575e76b7a069eb43: YCbCr, PQ/HLG and HSL kernels, MIT.
- craft-libs 3509e578ce1c5aa2e133346212502dadf204711b, crates/time/src/lib.rs, blob c7776db055468d8cb2d17a40ebc29fdd545f34d5: SMPTE drop-frame arithmetic, adapted to existing Rate and strict errors, MIT.
- Same craft-libs pin, crates/sniff/src/detect.rs and kind.rs, blobs 793041a1632f09a8ed1954d897f5fad2e9ba2173 and da35efaa9efd918b6623a24e4f0d9c6d2b079021: format signature preflight, MIT. Replaced newer Rust syntax and slice API with Rust 1.85 equivalents. All upstream notices retained in source.
- No new Cargo dependency, no Cargo.lock change, no automatic backend switch.

## Integration scope
Existing douno-core, douno-color and douno-media-io public module surfaces expose these candidates. They are not wired into the production journal, preview, export or provider selection yet. Sniff identifies signatures only; no codec or demuxer implementation. HDR functions distinguish absolute PQ nits and scene-relative HLG; no OOTF, display calibration, HDR output or gamut certification. Timecode display supports signed frame counts and rejects illegal labels; no project timebase migration.

## Acceptance
CI compiles the three existing crates with pinned Rust 1.85 and locked dependencies, runs all their tests and the workspace library check. Test known drop-frame boundaries, signed extreme roundtrips, malformed labels, YCbCr 8/10/12/16-bit levels, HDR transfer and HSL roundtrips, signature and truncated inputs. This is candidate qualification only. No measured performance superiority.

## Subsequent integration order
1. PR019: preserve A/V parity, resource bounds and journal revision identity.
2. Timeline: bridge exact absolute frame/sample boundaries to journal; timecode display; trim, ripple/roll/slip/slide and linked A/V operations; nested/multicam after transactional acceptance.
3. Containers/codecs: examine craft-media bitstream/ISO BMFF then Matroska; bounded parser and exact sample table, DTS/PTS, keyframe seek; craft-video ProRes/H264 and craft-audio PCM/AAC opt-in providers. Review MSRV, licenses, patent obligations, allocations and fuzzing. Keep FFmpeg fallback until independently verified.
4. Retime: exact mappings and audio policy; frame blending, optical flow, pitch preservation.
5. Playback/proxy/cache: source identity and revision keyed; no quality loss or silent substitution; compare cold/warm p50/p95, memory and physical A/V.
6. Compositor/color: explicit source metadata, gamut matrices, alpha convention, premultiplied linear compositor; HDR PQ and HLG OOTF/display output with white units adapted to EdiT's 10000-nit internal convention. Compare independently measured color patches and roundtrips, then verify real media.
