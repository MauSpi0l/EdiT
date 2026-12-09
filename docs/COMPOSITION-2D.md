# Composition 2D — acceptance scope
One native, deterministic descriptor reused by reference description and montage. No external model or new dependency. RGB code values are not linear radiometric luminance. Input is a normalized analysis grid (currently 32x18 CFR30 in montage); orientation is grid-space, not physical camera angle. The existing spatial descriptor remains compatible for consumers.

## Measures
- 27-bin RGB palette and 16-bin luma distribution, mean, standard deviation and saturation.
- Contrast/gradient weighted 3x3 attention distribution, centroid and rule-of-thirds distance only when evidence exists.
- Quiet-zone fractions (low gradient and low color deviation); not verified negative space, text safety or gaze.
- Gradient orientation histogram and edge density; no horizon or vanishing-point claim.
- Horizontal/vertical mirror similarity; not a universal aesthetic score.
- Up to eight connected contrast regions with normalized boxes, area and strength; not semantic object segmentation.
- Per-shot temporal sampling (up to 12 frames), decomposed distance and cut-boundary contrast matching; weights are editorial heuristics, not learned or human-validated.

## Research
OpenCV imgproc structural analysis, histograms and derivative filters: https://legacy-docs.opencv.org/4.x/d7/da8/tutorial_table_of_content_imgproc.html
Hou and Zhang, Spectral Residual saliency: https://doi.org/10.1109/CVPR.2007.383267 — alternative frequency-domain method, not implemented; current native contrast/gradient method avoids extra FFT.
Saliency evaluation metrics: https://arxiv.org/abs/1604.03605 — informs future real-image evaluation, not a benchmark result.

## Gates
Synthetic flat, palette, layout, region bounds and normalization tests; real-media reference montage regression; deterministic reports; profiling and external annotated corpus remain required. No claim of complete real-world aesthetic understanding. Appearance learning is a separate stage and is not modified here.

## Frame inspection
`douno-studio aesthetic-composition SOURCE FRAME` emits the descriptor and up to eight contrast regions at a 192px analysis side, source-raster aspect, CFR30 frame selection. Rejects non-square pixels, display rotation and out-of-range frames. The reference montage continues to use its bounded 32x18 grid. Real-media acceptance checks known black/white frames, boundary continuity and invalid frame rejection. Additional synthetic tests check directional texture, symmetry and quiet zones.

## R3 geometry and Studio
Bounded gradient-directed Hough voting: 36 normal directions, 257 rho bins, at most 12 supported lines. Convergence is a candidate only when three nonparallel direction families agree within a residual bound. It is not a calibrated vanishing point, horizon or camera pose. Three local RGB contrast scales use integral-image means and connected components, retaining up to eight contrast regions per scale ranked by area times strength. The hierarchy is visual evidence, not editorial object identity. Detailed analysis is on demand; the low-resolution montage descriptor stays unchanged to avoid per-frame Hough overhead.
 
Studio Composition workspace uses the original native reference compositor (not proxies) at the playhead. The journal revision and document digest guard the read-only result. Scale selection draws the attention grid, line evidence, and region boxes. It does not apply edits.
 
## External benchmark gate
Use a locally authorized, manually annotated test corpus with normalized contrast-region boxes and exact SHA256 per video; no automatic downloads. DUTS (https://saliencydetection.net/duts/) is a candidate saliency corpus, but verify image rights and mask-to-box annotation semantics first. Do not claim its scores without running it. Run:
`python crates/studio-runtime/tests/composition_benchmark.py PATH_TO_EXE manifest.json report.json`
The manifest schema is documented in the script. Reports separate global and multiscale precision/recall at IoU 0.5, best IoU, failures, median and p95 wall time. Ground truth is contrast regions rather than semantic objects. The runner does not define a passing threshold or measure RSS; calibrate an agreed held-out corpus and performance budget before the 100% gate. No appearance or tracking code changed in R3.

## R4 — From geometric evidence to visual interpretation
A frame can be technically similar to another without serving the same story. Separate observations (color distribution, contrast, edges, spatial position) from interpretation (what the viewer should notice) and from actions (move, mask, crop, cut, place text). Current native descriptors provide evidence, not an aesthetic verdict. A quiet region is only a text-placement candidate; contrast, legibility, subject protection and platform safe areas must be evaluated independently.
 
Hierarchy fuses overlapping global/multiscale contrast proposals (IoU >= 0.55), uses strength times square root of area with a small multi-scale support bonus, and normalizes up to eight region weights. Relations include normalized center displacement, separation and overlap. Attention entropy is defined only when global contrast evidence exists. Quiet rectangle proposals are built from contiguous low-contrast, low-attention cells on the 3x3 grid; they can be coarse and are not guaranteed safe. CLI and Studio inspector expose these fields; Studio draws region ranks and quiet rectangles for the global scale. The montage scorer still consumes the earlier fast descriptor, not the detailed hierarchy.
 
## Technology selection
OpenCV 4.5+ Apache-2.0 (https://opencv.org/license/): suitable for optional optimized pyramidal optical flow, feature extraction and saliency. No binding added yet. LightGlue (https://github.com/cvg/LightGlue) with DISK is a candidate for geometric re-association; confirm licenses of every model and runtime, do not silently substitute restrictive SuperPoint. CoTracker3 (https://github.com/facebookresearch/co-tracker) has noncommercial terms for most code; do not ship without appropriate rights. These models are not installed, executed or claimed as native features. Native integral-image multiscale evidence remains the lightweight default.
 
## Remaining gate
External annotated test corpus, human editorial validation, memory and end-to-end timing; latest exact-head CI. R4 does not establish semantic object identity, true depth, gaze, text safety, or universal aesthetics. Keep the agreed 15-item scope and count implementation separately from passing evidence.
