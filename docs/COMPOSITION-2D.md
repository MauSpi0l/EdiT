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
