# BY MAUCHRYS 0.8.3 — Precision integration

This release starts from the verified 0.8.1 archive; no separate 0.8.2 archive was available. It incorporates selected 0.8.2 priorities and the 0.8.3 request. No prior file paths removed. Rust/Cargo unavailable; all Rust code and tests are pending compilation. Do not distribute as production-ready.

## One-click enhancement
`enhance-project` samples three positions in each unlocked video clip using exact presentation timestamp lookup, at a 160-pixel maximum side. Opaque pixels only. Median luminance and 95th percentile guard exposure (maximum +/-0.75 EV). Candidate neutral pixels must occupy >=8% of samples; RGB gains bounded 0.85..1.18. This is a robust SDR heuristic, not a scene/environment or illuminant classifier. A supplied reference clip changes the target median; that clip is not modified. Scene changes within a clip can require manual corrections. The operator is inserted as an editable color layer before existing per-clip color layers, and can be exported as an encoded Rec.709 CUBE LUT using a reported estimate. Reapplying replaces the named adaptive layer. Source files and project commands are not changed.

`enhance-render` produces an editable style sidecar and a video using the current tiled renderer. The sidecar is retained if rendering fails. The final mix uses dynamic loudness normalization, not measured two-pass normalization; do not use it for delivery requiring independently certified LUFS. `master-audio` is a standalone two-pass operation: high-pass filtering and adaptive spectral attenuation; measurements passed to the normalization provider; post-output measurement and acceptance (1 LU / 0.2 dBTP tolerance), 48 kHz PCM24 WAV. No source separation, dereverberation, or recovery of clipped speech. Do not apply to music unless intended. Existing video-audio VAD policy is conservative and does not distinguish all sources. Cleanup is applied only to selected original video audio, never the master music; final loudness applies to the mix. Short/silent input may be rejected. External filters require compatible FFmpeg.

## Chromatic Graph
Slot 0 = source. Each Grade node accepts an earlier slot and applies the same color-layer operator (including masks, qualifiers, strength keyframes). Mix nodes combine two earlier slots with a constant weight and optional spatial mask. Output slot explicitly selected. Max 64 nodes; forward references/cycles invalid. Branches are parallel in dependency topology, not simultaneous GPU execution. Per-clip graph runs after group and clip stacks; global graph runs after global stack and before grain. Graph evaluates a bounded stack per pixel, no per-pixel heap allocation. Graph is JSON-editable, not a GUI. The former 36 looks and 16 independent layers are retained.

## Optical and tracking
Exposure-dependent grain uses deterministic normalized coordinates and frame/seed; amplitude peaks at midtones (sqrt(4Y(1-Y))). Existing bloom, halation and detail remain approximations; no calibrated film stock or optical PSF. Preview radii for blur and spatial effects scale relative to output width; integer rounding, downsampling, grain and one-pixel sharpen prevent exact equivalence. Export retains original resolution.

`track-mask` uses a user-specified normalized source point. Reduced luma frames every two timeline frames, ZNCC search +/-10 px with 11x11 template; rejects textureless patches, score <0.8, separated-peak margin <0.04 and forward/backward error >1 px. A failed track stops and holds last accepted center. Up to 4096 keys, linear interpolation. Applies to clip transparency or a selected existing color layer (`--color-layer` zero-based). No rotation, deformation, occlusion recovery, segmentation, optical flow or semantic tracking. Mask is editable; inspect report. Confidence thresholds are heuristic, not calibrated probabilities.

## GPU and memory
Optional wgpu 0.19.4 retained. A tile's accumulated premultiplied RGBA stays in device buffers across layer dispatches: upload background once, upload one CPU-prepared source per layer, copy output to accumulator on device, readback once. Initialization includes 2-layer mixed-mode parity test. Auto fallback replays the complete failed tile from CPU, explicit GPU fails. Color, transformation, mask, optical and spatial operations remain CPU; no zero-copy decoder or GPU-native render graph yet. Initial auto selection still uses prior single-operation benchmark; no validated speed gain. Frame data is shared across simultaneous tiled inputs with identical asset ID + ordinal; hidden opacity-zero clips are excluded before decode. Budget estimate remains conservative; distinct original frames, codec allocations and full packed output remain in RAM. No hard RSS guarantee. No new dependencies.

## GOP / transport
Frame key flags stored with PTS index. Preview uses nearest preceding key ordinal with absolute timestamp seek, verifies actual first PTS against index and every subsequent PTS/geometry, restarts from origin on failure. For final export, full sequential decoding remains default to avoid open-GOP reconstruction discrepancies. Key flags are not proof of independent random access. VFR mapping remains rational. Existing compressed proxies compatible (key flags optional in old index). Interactive headless visual transport has bounded control queue and play/pause/seek/step, PPM frame files, monotonic wall clock. It is not a native audio device, has no frame dropping/audio synchronization, and cannot interrupt blocking decode; one frame may finish after a command. Existing continuous audiovisual pipe retained.

## HDR
PQ EOTF/OETF research in f64, chart of reference luminance, calibration report against measured luminance samples from an external meter. No display calibration without instrument, no ICC/gamut verification, no HDR export. An independent zscale conform attempt on a synthetic file failed (provider reported no colorspace conversion path; test input metadata incomplete). No HDR conform command shipped; existing strict SDR rejection remains. HLG research from previous version retained. Do not interpret 10-bit SDR as HDR.

## Acceptance / next work
- Compile CPU and optional GPU; execute all unit/integration tests. Resolve dependencies/lockfile before distribution.
- Verify graph against serialized reference, GPU parity over real tile sizes, seek parity against open GOP/VFR/HEVC fixtures, preview vs downsampled master, color chart Delta E, audio duration and intelligibility. Compare on low RAM Windows machines.
- Add calibrated source separation/dereverberation optional local provider (models not bundled), physical HDR processing/calibration, GPU-resident grade/transforms/effects and decoder surfaces, native audio clock + cancellation, robust tracking, real multicam, speed ramp and reframe tools. No claim these are complete.

## Research (internal identifiers, no third-party source code imported)
R083-A: ITU-R BS.1770-5, loudness and true peak — https://www.itu.int/rec/R-REC-BS.1770-5-202311-I/en
R083-B: FFmpeg filter documentation, loudnorm/afftdn/highpass — https://ffmpeg.org/ffmpeg-filters.html
R083-C: ITU-R BT.2100-3, HDR transfer and reference display — https://www.itu.int/rec/R-REC-BT.2100-3-202502-I/en
R083-D: FFmpeg input seeking, copyts — https://ffmpeg.org/ffmpeg.html
R083-E: wgpu pinned version — https://docs.rs/crate/wgpu/0.19.4
R083-F: Region matching and ZNCC limitations — https://pmc.ncbi.nlm.nih.gov/articles/PMC3324861/
R083-G: Current competitive speech restoration and source separation features — https://helpx.adobe.com/premiere/desktop/add-audio-effects/adjust-volume-and-levels/enhance-audio-overview.html
