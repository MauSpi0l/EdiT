# LUMA pipeline ledger — PR-012 F R2 candidate
This ledger records concatenation, nested work, ownership, invalidation and acceptance. Do not count a candidate as accepted until both exact CI workflows pass. Preserve source bytes; never silently switch reference proof/export to a lossy proxy.

## Call chain (native session)
1. Browser session app.js -> authenticated POST /rpc -> luma_session.rs -> commands::render_snapshot / status (journal V2 replay).
2. Video: luma_preview::Batch -> verified (full original dependency SHA) -> preview::Session -> sequence::prepare_preview -> linear-render compositor -> media-io provider / FFmpeg -> RGB8 LRU -> LMB1.
3. Audio: luma_av::Audio -> revision-pinned Mix hash -> 32-frame PCM LRU -> sequence_audio::render_cached -> original source alignment/probe -> audio_mix::cached_shot_mode (source cache) / music loop decode -> audio_graph::render_cached or render_dsp_checkpointed -> native DSP state -> PCM slice.
4. Join: RGB8 + interleaved PCM in LAV1 (8 frames max, 1600 samples/frame at 30 fps and 48 kHz) -> Web Audio scheduling + Canvas presentation. At most one lookahead. Client cancellation does not interrupt every native subprocess.
5. Delivery: sequence::render_mixed -> native mixer + compositor -> external FFmpeg mux. Not the monitor or browser schema.

## Resource and invalidation register
| Layer | Limit | Identity / invalidation | Remaining issue |
| --- | --- | --- | --- |
| RGB LRU | 16 frames / 12 MiB | revision + document SHA; source SHA guard, clear on edit/error | full hash repeats, serial RPC |
| PCM LRU | 2 x 32 frames, 819200 bytes | pinned mix SHA, revision, window; source guards, clear on edit/error | cold preparation and DSP prefix cost |
| Source audio disk cache | 256 MiB target | provider/version, source, range, raw/restored | temporary staging can exceed cache budget |
| Mix disk cache | 32 MiB target | contribution signatures | DSP state separate |
| DSP checkpoint store | existing engine rules | prefix signatures, DSP state version | audit total disk budget before scaling |
| Browser transport | 8-frame response + one lookahead | request revision, play epoch | physical device delay unmeasured |
| Compressed proxy | explicit new directory | SHA original + proxy, CFR ordinal count/PTS, geometry, provider version | not attached to compositor yet |
| RGB proxy | media-io/vfr.rs existing provider | source SHA, PTS/index/size | disk cost; evaluate before replacing |

## Professional Studio integration sequence
A. Native journal remains sole authority; browser schema 1 remains separate until a typed projection is verified. Do not run two editable histories simultaneously.
B. Reuse Studio shell and input/Canvas components, introduce a native backend adapter for view, preflight, commit, undo/redo, proof and transport. Unsupported commands disabled explicitly; no implicit browser projection export. Bind media import through the existing luma-audit/import receipt; preserve clip IDs and linked groups.
C. Share transport state and playhead across panels, then add proxy selection only for fast preview. Original is mandatory for proof/export; test frame and audio alignment and source tampering. Preserve separate profiles and stale-revision handling.
D. Add hardware provider behind existing interfaces (Media Foundation/D3D11 or FFmpeg hardware backends); compare CPU/GPU, RAM/VRAM, decode and seek latency, drops, output parity. Native CPAL/SPSC audio clock remains separate from browser path.
E. Physical acceptance: known flash/click fixture, loopback audio and display capture or high-speed camera; measure start, p50/p95 seek and batch, rebuffer duration, frame drops, A/V offset, drift at 1/10 min, cold/warm cache, 1080p and 4K. CI logical tests do not prove physical latency.

## Technology provenance
Internal Rust modules and JS are project code. External FFmpeg/FFprobe executable, browser Web Audio/Canvas, existing CPAL/wgpu/eframe etc. remain providers. No imported upstream code or new dependencies here; FFmpeg build/libx264 and codec obligations need review before redistribution. References: https://gstreamer.freedesktop.org/documentation/application-development/advanced/clocks.html ; https://helpx.adobe.com/premiere/desktop/organize-media/ingest-proxy-workflow/create-proxies.html ; https://www.w3.org/TR/webaudio/ ; https://ffmpeg.org/ffmpeg.html . Keep provider versions and licenses in existing THIRD_PARTY / CI inventory.

F R3 implementation: native `/` serves shared `studio/src/studio.css` plus a small native adapter stylesheet. Reuses the professional panel layout without loading the browser model/history. Source IDs and labels come from journal projection; native commands, frame ruler and inspector share the same state. Remaining: full Canvas timeline adapter, drag/trim preflight, native import/export in shell, full workspace controls, compressed proxy attach. Keep this list distinct from accepted tests.

## F R4 — recorded isolated provider measurement
Local Linux container, FFmpeg software decode, 2 decoder threads, 1-second synthetic 3840x2160 H.264 testsrc2, 30fps. Source encode ultrafast; proxy 960x540 H.264 intra, fast CRF22, all 30 PTS exact, source 1 keyframe, proxy 30. Single run, not representative benchmark. Source 7149085 bytes / decode wall 0.30 s / peak process RSS 115824 KiB. Proxy 409591 bytes / decode wall 0.15 s / peak process RSS 41948 KiB. Proxy encode wall 0.53 s / RSS 311316 KiB. Measured with `/usr/bin/time`; file cache, process startup, codec and encoding settings affect results. No Windows GPU or physical A/V claim. R4 verifies regular-file bounds before hashing and actual all-keyframe proxy structure; reuses verified duration from video batch to remove one redundant whole-source hash pass per A/V request. Still verifies full hashes before/after video and after audio; cold mixer performs additional checks. Do not replace with metadata-only validation without immutable source contract.

## G R1 — compressed proxy attachment
Opt-in `luma-session-proxy JOURNAL ROOT`, where ROOT/<original SHA256>/ contains the verified F proxy receipt and MP4. All original shots require proxies with exact aspect ratio, distinct content hashes and exact CFR ordinal mapping. Session validates the complete set on entry, then checks proxy bytes before/after each batch (including cache hits). Only the transient Fast preview core projection changes asset IDs/path; original journal, audio, reference proof and delivery remain unchanged. Proxy corruption fails closed, no silent fallback. Cover geometry is computed from originals, cached per asset during preparation. Remaining cold costs: original full fingerprint and PTS inspection, proxy startup verification. Next evaluate immutable Windows file handles and native MF/D3D11 adapter. No metadata-only trust.

G R2: proxy bytes also verified after PCM. Studio identifies proxy/original in status, Windows launcher supports -ProxyRoot. Hardware qualification script initializes MFStartup/MFShutdown and a hardware D3D11 device, then requests actual FFmpeg d3d11 surfaces + explicit hwdownload to NV12 and compares framehash rows with software decode. No implicit fallback qualification. MF Source Reader/DXGI manager is NOT connected to compositor yet; use Microsoft's source reader contract next. Physical validation harness generates flash/click MP4 and analyzes supplied captured media via decoded luminance, frame PTS and PCM onset; declared physical input still needs independent capture offset calibration. Capture FPS is not editor FPS. CI does not substitute physical hardware. Cold geometry cache removes duplicate probes per distinct source, no repeated SHA elimination beyond accepted F. Next: verified file-handle leasing, asynchronous PCM preparation and benchmark sustained presentation.
