# 0.9.3 — Time 2 acceptance candidate

This release continues the existing 15-crate Rust workspace. No Python runtime is required. No new external models, fonts, executable assets or private media are distributed.

## Integrated changes
- Shared `audio_mix`: the exact pre-encoding stereo 48 kHz f32 PCM master is produced for both the final AAC encoder and native playback. Shot audio is content-addressed separately from the image. A title or color correction cannot invalidate the audio cache. Normalization remains FFmpeg two-pass. Temporary full PCM files are on disk, not in RAM; the 30-minute sequence bound limits a single stereo PCM file to 691.2 MB. Multiple files and cache are additional.
- Optional native CPAL 0.15.3 playback: an asynchronous worker prepares the PCM master, feeds a bounded 16384-frame stereo ring (128 KiB payload) and uses the audio-device callback timestamp to estimate audible position. Play/pause and seek re-anchor the sample clock, flush the application queue, and retain the premix while the project is unchanged. Old hardware buffers cannot be recalled; actual latency/drift/underruns require physical validation. Device must offer stereo 48 kHz f32. No mandatory GPU. Playback does not prerender video. A new project or render releases the session. Worker cancellation is cooperative; decode and source hashing may block briefly.
- Adaptive Master: use the existing photometric engine (up to nine source samples), not a new algorithm. Studio creates durable sidecars per unlocked shot and a new editable project JSON. LUTs are alternatives to the stored correction, not double-applied. Existing look and typography are appended only at render time. Existing LUT references are resolved. Preserves locked shots. No semantic recognition of scenes/skin.
- Existing time remapping may be used on video-only shots (clip ID 1); retain-dialogue shots reject retiming rather than desynchronize. Video-only timeline duration stays unchanged.
- Existing HDR conform command exposed in Studio CLI: explicit SDR/BT2020 PQ/HLG input metadata, 10-bit output; this is single-source conform/delivery, NOT scene-referred HDR timeline, not recovery of clipped SDR data.
- Avoid copying whole global Style including motion geometry each frame in tiled compositor. GPU completed operations are represented as skip flags; CPU fallback retains the original order.
- Previous 0.9.2 persistent preview and tagged fixture fixes retained. Production tests include native proof/cache, motion/DSP, failure isolation, persistent preview and shared audio/adaptive pipeline. Optional feature compile and CPAL clock reset test are in CI; physical playback and shader parity are separate.

## Commands
`cargo build --release -p douno-studio --features desktop,native-audio` (add `gpu` if desired).
`douno-studio adaptive project.studio.json adaptive-dir 0.65`
`douno-studio premix project.studio.json master.raw cache`
`douno-studio hdr-conform input.mp4 examples/hdr-delivery.json output.mp4`
The `adaptive` directory contains `production.studio.json`, per-shot style, report and CUBE. Keep directory intact. Preview and export share original media; fast preview is approximate, Proof uses final spatial dimensions before downsample. The sample clock is an estimate, not a physical sync certification.

## Open acceptance gates
Full workspace Rust/CI on new revision; actual desktop launch on Windows; native audio hardware latency, seek and underrun tests; GPU compile and physical CPU/GPU parity; scene-referred HDR timeline & display; neural restoration/stem models and blind dereverberation; full multipista Studio UI; memory/performance benchmarks. These remain explicit blockers to declaring Time 2 fully closed. Do not infer hardware validation from a successful compile.

References: CPAL output callback timestamps https://docs.rs/cpal/0.15.3/cpal/struct.OutputStreamTimestamp.html ; FFmpeg filter contracts https://ffmpeg.org/ffmpeg-filters.html . Existing dependencies retained and CPAL added to Studio feature as the same version already used in linear-render.

## R2 hardening
- Decoder raw-output pipe closes before the subprocess is reaped; logger channel bounded to 32 events and shutdown never unconditionally joins a live logger. Intended to prevent teardown hangs, especially with Windows launcher shims; root cause of the long-running CI is not yet confirmed. Blocking read remains a limitation.
- Cache writes are staged atomically and managed entries may be evicted oldest-access-first when budget is reached. Unrecognized files are never evicted. The current video is linked/copied to the private assembly directory before audio writes can evict it. Cache budget is logical cache bytes, not total physical scratch usage; filesystem hard links may retain disk blocks until assembly ends.
