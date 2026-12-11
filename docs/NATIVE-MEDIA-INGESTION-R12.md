# Native Media Ingestion R12 — input 1/3
Baseline: R11 merge a98751bc734f092d5c1b2fe116c2bb685d958ec3. Experimental diagnostic only; default Studio/FFmpeg and R11 resident routes unchanged.

## Audit and design
- Existing media-io gpu_decode.rs qualifies an FFmpeg D3D11VA copy-back path via SDR RGBA64 comparisons. linear-render/source.rs restricts that route to SDR 8-bit and downloads NV12. Preserve this fallback and existing VerifiedMediaLease, VFR Index, ColorReceipt, HDR and residency contracts.
- Native Windows Source Reader + D3D11 device manager negotiates NV12 for AVC Baseline/Main/High or HEVC Main, P010 for HEVC Main10. No 10-bit AVC, 4:2:2, 4:4:4, interlace, non-square SAR, encrypted content, arbitrary container or larger-than-UHD claim. Unknown profile/interlace rejected; source color values may be absent and are not assumed. MP4 first video only. The probe is not a sandbox for untrusted media; use trusted local fixtures.
- DXVA uses MF_SOURCE_READER_D3D_MANAGER independent of hardware MFT enumeration. Disable Source Reader converters; do not set MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS at the same time. Request explicit output type and reject software/system-memory outputs, non-decoder-bound resources, wrong device, format, dimensions, subresource or unexpected flags. Driver differences can reject otherwise legitimate decoders; record the exact HRESULT and keep production unchanged.
- The helper owns its D3D11 device and reader; it does NOT yet hand surfaces to Studio, does NOT share the presenter device, and does NOT hold decoded samples after their observation. No CPU pixel readback in this diagnostic. It records surface type, physical adapter identifiers, PTS in 100ns, observed color attributes, read call QPC ticks. These are not proof of hardware engine utilization or throughput. Partial JSONL without complete record and successful exit is inadmissible. Call timing includes reader overhead; not display latency. No color conversion, tone mapping or implicit transfer reinterpretation.
- Main10 profile/format negotiation alone cannot demonstrate retained 10-bit pixel information. Input 2 must independently compare native Y/UV code values (P010 high 10 bits), visible aperture and per-frame PTS against FFmpeg CPU reference; check range, matrix, primaries, transfer, chroma siting and HDR metadata. Require exact correspondence to existing VFR index, explicitly handle timestamp origin/100ns rounding, B frames, discontinuities and seeks. Reject unsupported or ambiguous assets. Retain source identity via VerifiedMediaLease; use existing Color Authority, not a parallel color engine. Implement bounded persistent session and explicit failure/fallback semantics before any production opt-in.
- Input 3: exact-head CI on Windows/Linux, independent fixtures (H264 SDR limited/full, HEVC Main8, Main10 SDR, HDR10 PQ and HLG with explicit tags; B-frames/VFR, negative and nonzero PTS, seek, corrupt files, format changes, missing codec/device, cancellation). Physical Windows GPU capture on Iris Xe or other enumerated adapter, record driver, source/binary hashes, ETW Video Decode engine, quality and timing; never use WARP as physical evidence. Consider sharing device/texture lifetime with resident compositor only after decoder contract is established. Keep experimental opt-in until qualification.

## Running diagnostic
Build via native-media-ingestion-r12.yml. Run on trusted Windows hardware:
```powershell
& .\edit-native-ingest.exe .\sdr-h264.mp4 nv12 120 > h264.jsonl
if ($LASTEXITCODE -ne 0) { throw "Native ingest failed" }
& .\edit-native-ingest.exe .\hdr-hevc-main10.mp4 p010 120 > hevc.jsonl
if ($LASTEXITCODE -ne 0) { throw "Native ingest failed" }
```
Use PowerShell 7 for UTF-8 output. Bound the process externally with timeout for physical experiments; sample count is bounded (1–600) but synchronous driver calls are not a wall-clock timeout. The pure --self-test verifies geometry/depth/subresource/profiles without creating a GPU device. Hosted CI compiles helper and runs this test only; physical status remains NOT_MEASURED. HEVC availability depends on OS codec/driver. No promotion on the basis of this probe alone.

## References (behavioral study, no imported code)
- https://learn.microsoft.com/en-us/windows/win32/medfound/supporting-direct3d-11-video-decoding-in-media-foundation
- https://learn.microsoft.com/en-us/windows/win32/medfound/mf-readwrite-enable-hardware-transforms
- https://learn.microsoft.com/en-us/windows/win32/medfound/h-265---hevc-video-decoder
- https://learn.microsoft.com/en-us/windows/win32/api/mfobjects/nn-mfobjects-imfdxgibuffer
- https://learn.microsoft.com/en-us/windows/win32/api/mfreadwrite/nf-mfreadwrite-imfsourcereader-setcurrentposition
- https://github.com/mpv-player/mpv/blob/master/DOCS/man/options.rst (direct decoder sampling vs GPU-to-GPU copy)
- https://ffmpeg.org/ffmpeg-codecs.html (D3D11VA reference/fallback)
