# Craft full engines R2

> **Nota de obsolescencia (2026-12-28):** este documento describe la arquitectura dual Rust 1.85/1.95. Desde la migración a Rust 1.95.0 + edition 2024 hay un solo toolchain para todo el workspace; lo aquí descrito sobre convivencia/separación de toolchains ya no aplica. Se conserva como registro histórico. Ver docs/CORRIENTES.md.

Based on certified R1 merge 3157f9b3176e3264d1da6486e900798c136036ff. No changes to root Cargo.lock or Rust 1.85 toolchain.

## Color
Complete six source modules from FilmCraft f48aad3fa0dbcf6eb4c7a78ceb76128d814a74cc: mod, grade, log, lut, spaces, transform, including all upstream unit tests. Only namespace rewrites and MIT notices. Existing EdiT grade/renderer untouched. ColorBridge provides explicit source/target spaces, transfer/tone/gamut transforms, batch straight RGB conversion and conversion between Craft HDR units (203 nits) and EdiT absolute units (10000 nits); no implicit alpha conversion. Import of complete color crate is not the same as exposing every grading control in Studio or enabling it in final export. Those require separate journal, cache-key, GPU and real media acceptance.

## Media
The complete Craft interleaver is ported to 1.85 (let-chain rewrite). A separate Cargo workspace, tools/craft-media-bridge, pins craft-libs 3509e578ce1c5aa2e133346212502dadf204711b. Upstream media, video, audio, media-source and time crates are linked directly, including requested container and codec features. Upstream Rust 1.95 remains isolated; no new root lock dependencies. Source pin does not pin all registry transitives: CI generates and uploads separate lockfile, review before distribution. Upstream license files and patent obligations must be reviewed before binary redistribution. No claim of all profile compliance.
 
Commands: inspect-mp4, inspect-mkv, decode-video (bounded packet decode proof), frame-mp4 (strict explicitly tagged BT709 SDR RGBA8 preview), remux-mp4 (strict contiguous A/V, no edit lists/groups/PCM chunking), audio-mono48 (48k mono/stereo only), encode-audio (WAV, FLAC, AAC). EdiT audio_with uses the provider for non-native audio only with DOUNO_MEDIA_PROVIDER=craft and absolute DOUNO_CRAFT_MEDIA; native WAV and default FFmpeg unchanged. preview_rgba8 is a public source-verified adapter, not yet selected by Studio or export. Other declared codecs/container features are linked candidates, not yet exposed as per-format operations. Output size limits and packet count limits are not physical process RAM/time guarantees. No provider is enabled by default.

## Gates
Rust 1.85 Linux/Windows root tests; separate 1.95 provider compile Linux/Windows; Linux generated real fixtures exercise MP4 and MKV inspection, video decode/frame preview, remux, audio encode/decode and EdiT adapter. FFmpeg is fixture/oracle only. Compare packet metadata/payload and PCM with strict tolerances. Further gates: VFR/PTS edit lists, non-709/HDR, independent corpus, seek, A/V sync, crash/cancellation, integration with PR019, GPU/Studio and original export path. Never promote an unqualified route.
