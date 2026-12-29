# R4 source A/V consolidation (PR44)

> **Nota de obsolescencia (2026-12-28):** este documento describe la arquitectura dual Rust 1.85/1.95. Desde la migración a Rust 1.95.0 + edition 2024 hay un solo toolchain para todo el workspace; lo aquí descrito sobre convivencia/separación de toolchains ya no aplica. Se conserva como registro histórico. Ver docs/CORRIENTES.md.

## Prior evidence
Run 48675522831: root Windows/Linux passed; standalone Rust 1.95 provider built on both; Linux media test failed at frame conversion because container and decoder both reported unspecified color fields. Linux root totals 103 passed (51 color,22 core,5 clock,23 media I/O,2 preview). No claim of integral runtime qualification.
## R4 changes
- BT.709 metadata is accepted if each of the three fields has at least one explicit matching declaration and no conflicting known declaration. Unknown on both carriers fails closed. Test fixture now writes explicit x264 VUI and independently checks ffprobe. Generated fixture nclx is explicitly set to BT.709 after the oracle confirms source intent; no modification of user media.
- craft_channel::paired joins video and audio transport from the same file; independent PTS index, explicit zero origins and 48 kHz, exact integer sample boundaries, same source hash at entry and exit. Serial and scoped parallel modes share the same output contract. Neither side publishes until both succeed.
- Preview::paired then uses existing full color bridge, premultiplied compositor and stereo adaptation; final source check before publication. Existing AudioQueue guards stale epoch at consumer boundary.
- End-to-end tests use generated H264/ALAC MP4, compare 8 frames + 16000 PCM samples at 24 fps bit for bit between serial/parallel, and exercise the compositor and epoch guard. These are source previews only, not timeline project playback or export.
## Compatibility
Rust 1.85 and 1.95 are independent executables; neither shares Rust ABI or in-memory structs. Fixed little-endian IPC with magic/version, explicit lengths, rational timebase and source verification. Color engine is compiled directly into 1.85. Provider is local and requires separate distribution with executable and license notices. Root Cargo.lock unchanged. Registry transitive lock generated in CI; not yet committed. 
## Boundaries
No persistent decoder, GPU color path, verified OS file lease, timeline DSP integration, production mux or PR019 integration; per-request subprocesses still run and independent probing plus hashing may dominate latency. Parallel source preview is not PR019. No promotion before exact-head evidence. Generated media is not independent real-world corpus; Windows provider only compile certified in R3.
