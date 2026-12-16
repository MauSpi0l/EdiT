# Native MF / DXGI R8

Opt-in Windows Rust provider (`douno-media-io/native-mf`). It uses Windows Media Foundation and D3D11 directly, not FFmpeg. The existing locked windows 0.58 API binding is an optional direct dependency. The decoder itself is the operating system's implementation, not an EdiT-owned software codec.

Admission: protected VerifiedMediaLease, single AVC/HEVC track, supported 4:2:0 geometry, compatible SPS, 8-bit NV12 or HEVC Main10 P010. Reject changes of media type, system-memory samples, and invalid sample order. Decoder-owned sample and texture stay alive for the callback; caller must synchronize GPU consumption before returning. No texture pooling beyond MF ownership, no zero-copy compositor integration, no physical hardware acceleration claim merely from a DXGI surface.

Windows compile gate: `cargo +1.85.0 test --locked -p douno-media-io --features native-mf --lib --no-run`.

On physical Windows, set EDIT_MF_AVC and EDIT_MF_HEVC10 to local verified files with at least 30 pictures each, then run:
```powershell
cargo +1.85.0 test --locked -p douno-media-io --features native-mf --lib native_mf_physical_surfaces -- --ignored --nocapture
```
This proves surface delivery only. Physical certification additionally requires hardware decode evidence, exact or tolerance-qualified plane comparison, seek/edit-list correctness, sustained timings, device recovery, compositor handoff and encoding acceptance. FFmpeg remains available for existing product routes.

## Input 6 and the desktop
The separate Sink Writer acceptance test now encodes AVC from NV12 on Windows.
It does not replace the Studio sequence encoder. See [Color and audio acceptance](COLOR-AUDIO-139.md) for the tested desktop path.

```powershell
cargo +1.85.0 test --locked -p douno-media-io --features native-mf --lib native_mf_encode_avc_file -- --ignored --nocapture
```
