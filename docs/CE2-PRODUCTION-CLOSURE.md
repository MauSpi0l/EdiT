# CE2 production closure: explicit limits and reproducible qualification
Base CE2.3 5ec518e1d2acc554550899075d2fb4c943aec727 (dedicated math gate passed).
- HDR packed/linear/display paths grade the composed Rec.2020 light with explicit reference-white conversion. PQ is display-referred and HLG OOTF is retained from the existing HDR compositor. Camera RGB Log decode precedes composition through explicit source-hash binding; full-range opaque gbrp10/12/16 or rgb48 only. No inferred camera metadata, native YUV/RAW camera file support, or complete scene-to-display appearance model. Float RGB adapter also accepts extended signal samples. FFmpeg remains the file provider. Native resident HDR sink rejects scene programs to avoid omission.
- GPU mode 8 is unclipped exposure-only. Strict admission for supported stacks; other operations use CPU (Auto) or reject strict GPU. Software Vulkan test uses real dispatch but is not a physical measurement. Physical GPU benchmark requires integrated/discrete adapter, 5 warmup + 60 measured samples, 65536 pixels, CPU oracle, GPU upload/readback included. It measures a kernel, not whole-editor playback.
- Keyframes interpolate positions and Hermite tangents with fixed topology; every resolved frame validates shape. Surface editor exposes grid, axes, values, target, extrapolation and strength with Rust-generated heatmap; 2D bilinear, not full 3D color warper. Effective curve visualization uses same scalar evaluator. 
- Sufficient analytic monotonicity certificate for positive exposure and nondecreasing linked/luma curves, absent protection/surfaces/detail; numerical audit of entire composed pointwise stack on a neutral ramp at one frame/spatial point. Unknown analytic result is not failure. Neither proves arbitrary RGB-path monotonicity or temporal interval.
- Studio HDR proof uses existing native HDR rendering and PQ10 hashes, not physical monitor. If camera interpretation changes, baseline uses neutral grade with proposed interpretation; explicitly disclosed.
## Local physical kernel measurement
```
cargo test --release --locked -p douno-linear-render --features gpu ce2_physical_gpu_bench -- --ignored --nocapture
```
Record adapter/driver, OS, CPU, RAM, power mode, display calibration and exact commit. For real playback, use same media/timeline, codec, resolution, FPS, render depth, display output, transform, hardware decode, cache policy and export settings; at least 5 warmups and 30 matched trials. Record FPS, P99 frame time, dropped frames, A/V skew, export duration and memory. Physical HDR monitor measurements require external instrument. Do not label kernel throughput as playback FPS.
## Independent competitive comparison
```
python tools/craft-media-bridge/ce2_compare.py generate ce2-ramp.rgb32f
python tools/craft-media-bridge/ce2_compare.py compare reference.rgb32f candidate.rgb32f
python tools/craft-media-bridge/ce2_compare.py report manifest.json
```
Reference: independent FP64 transform then quantize to FP32; export each editor to equivalent linear float data without tone/gamut mapping and convert to interleaved little-endian RGB32f. Capture original hashes and matching settings. Require editor names EdiT, Premiere, DaVinci, actual versions, same hardware/source/settings, export SHA256 and 30 timing samples per run. Operator supplied timings are not independently authenticated. Reject unequal contracts; no automatic ranking. No commercial editor or physical monitor available in cloud CI; results remain NOT_MEASURED.
Standards: https://www.itu.int/rec/R-REC-BT.2100/en ; https://www.itu.int/dms_pub/itu-r/opb/rep/R-REP-BT.2408-9-2026-TOC-HTM-E.htm ; https://helpx.adobe.com/premiere/desktop/correct-color/set-up-color-management/how-color-management-works.html
