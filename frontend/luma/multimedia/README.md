# Multimedia provider
`browser/media.js` is the original v0.3.0 provider. Uses browser media decoding and Web Audio; eight active decoder slots, 64 session files, 2 GiB per input; bounded waveform analysis (32 MiB and 120 s). Supports browser-dependent codecs. Existing verified fixture types: WebM VP8/Opus, MP4 H.264, WAV PCM. VFR timestamps are approximate, not frame-ordinal proof. No Rust/native DSP in this provider.

`tools/Make-Preview.ps1` uses an already-installed FFmpeg executable to create a new H.264/AAC 720p-class CFR preview. Not a relinkable original-quality proxy mapping, not bundled. Review license of FFmpeg/libx264 build and codec rights for distribution.

Next integration: explicit bridge to Rust, capabilities and source SHA/stream identity, rational timestamps, generation cancellation, native journal adapter, bounded queues, preview/audio providers. Media Foundation/DXVA and WebCodecs/Mediabunny candidates only; no dependency silently added. Do not duplicate DSP, acoustic intelligence, export or checkpoints from accepted Rust.
