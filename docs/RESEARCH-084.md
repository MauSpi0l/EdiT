# 0.8.4 research and architecture decisions

Public technical references studied for capability and methods (no source or assets copied):
- R01 https://github.com/HuiZeng/Image-Adaptive-3DLUT — learned content-dependent LUTs; our current deterministic LUT is a sampled editable correction, not this neural method.
- R02 https://github.com/ImCharlesY/AdaInt — adaptive sampling intervals; future nonuniform LUT research, current CUBE regular grid.
- R03 https://github.com/SamsungLabs/adaptive-color-grading — region/tonescale partitioning; our current candidate classifier uses luminance statistics, avoids claiming semantic environment.
- R04 https://github.com/darktable-org/dtdocs — histogram exposure, chromatic adaptation and masks; use neutral evidence rather than assuming gray world everywhere.
- R05 https://github.com/AcademySoftwareFoundation/OpenColorIO — separate working and display transforms; future explicit scene-linear HDR graph.
- R06 https://github.com/haasn/libplacebo — HDR tone/gamut mapping and histogram measurements; external reference, not linked.
- R07 https://github.com/google-ai-edge/mediapipe (AutoFlip) — subject selection and camera path planning; our cover crop uses user/tracker coordinates only.
- R08 https://github.com/opencv/opencv — sparse pyramidal optical flow reference; current consensus tracker is translational ZNCC, not full Lucas-Kanade flow.
- R09 https://github.com/RustAudio/cpal — native audio I/O provider. Version pinned 0.15.3; actual compilation and device operation not established here.

## Acceptance gates
Adaptive: luminance percentiles, clipping ratio, neutral agreement by luminance band; reject weak WB evidence and preserve low-key. Generate LUT from same layer operator; test tetrahedral approximation on dense samples with Delta E and RGB error before calibration claim. No learned dataset or full scene segmentation.
Retime: source = start + integral(rate over timeline-frame) × sample-rate/FPS. Extrema checked at keys, endpoints and zero crossings. Negative rate permitted if source range valid. Source audio unsupported. Old timeline validates original nominal clip range; shortening source bounds via speed alone may require adjusting source clip first.
Proof: compose identical dimensions before output encoding; area reduce in linear light. The approximate proxy route remains. A separate display transform and calibrated output path are necessary for display equivalence. Current full-frame source decoders retain one frame each; GPU source textures, GOP conformance and memory improvements remain open.
GPU: resident blend + simple pointwise global operations. Full-resident transforms, graphs, neighborhood filters and decode/presentation remain unimplemented. Need device test, operation-level parity and performance/memory telemetry.
HDR: absolute PQ shoulder uses Y=0.2627R+0.678G+0.0593B; above knee maps to k+(p−k)(Y−k)/(p−k+Y−k); scale constrained by max channel. Native math sampled to CUBE, external zscale/tonemap/HEVC. This is an artistic constrained tone curve, not a standardized BT.2390 or BT.2446 implementation. Reference white configurable; no reconstruction of SDR highlights. Single-source only; mixed HDR/SDR timeline, HLG output, HDR display calibration remain pending. Metadata/frame count tests do not establish colorimetric fidelity.
Native transport: audio output with bounded callback queue and shared export graph, approximate audio-clock frame presentation. Requires device testing and buffer drain/seek synchronization; visual PPM protocol is not a native viewer. Optional provider retained so CPU-only builds can run.

## Validation protocol
`probe-084.json` reflects independent Python/FFmpeg tests only. `validate_084.py` executes the compiled binary and should be run on Windows first. GPU and native audio hardware tests are separate. No Cargo.lock until compilation. Do not represent a written implementation as a certified working binary.
