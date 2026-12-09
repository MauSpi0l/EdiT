# Manual point tracking and mask layers — R1
This is a deliberately manual V1 native-shot tool. It does not advance the ordered automatic appearance/identity gates. No new dependency and no duplicate compositor.
 
## Existing engines reused
- Native source PTS decoder and retime map.
- Existing zero-mean normalized cross correlation `tracking::locate`; independent forward/backward check on each selected point. OpenCV pyramidal LK is a candidate comparison, not integrated: https://docs.opencv.org/4.x/d4/dee/tutorial_optical_flow.html
- Existing polygon roto, feathering and independent layer transform, CPU compositor.
- CapCut reference: https://www.capcut.com/resource/how-to-use-capcut
 
## Command
`douno-studio mask-layers PROJECT SHOT CONFIG_JSON NEW_OUT_DIR`
Example configuration (all coordinates are normalized to the original source, not monitor):
```json
{
  "isolate": false,
  "layers": [
    {
      "track": {
        "keys": [
          {"frame":0,"points":[[0.35,0.4],[0.45,0.6]],"polygon":[[0.25,0.25],[0.55,0.25],[0.55,0.75],[0.25,0.75]]}
        ],
        "feather":0.015
      },
      "scale":1.3,
      "offset":[0.15,0],
      "rotation_deg":0,
      "opacity":1
    }
  ]
}
```
Optional correction keys have the same number of points and polygon vertices. A lost point stops tracking; correct the first failed frame and regenerate. All layers must complete before a project is published. Instead of track, provide `mask` containing native Roto keys (frame, points), feather and invert:false; this is fully manual polygon keyframing without tracking.
 
1–4 overlays, 1–8 points per tracked layer, 3–64 vertices for tracked polygons, 600 frames per shot. Multiple points fit a similarity transform (translation, scale, rotation) in raster coordinates, reject degeneracy, excessive per-frame scale and residual. This is not arbitrary affine/perspective deformation or learned identity. The manual scale (0.25–4× subject to native zoom cap) and rotation use the mask vertex centroid as pivot. Position offset is relative to output dimensions. The original track stays unchanged by default; isolate=true hides the base video on black backing, not an alpha export. No generative fill or removal of the original object from the base. Enlargement is geometric resampling, not super-resolution. Audio is not duplicated or retimed by this tool. Existing animated base geometry, masks and locked clips are rejected. The package includes project.json, layers.style.json, report.json and the exact configuration; use a new output path to revise it.
 
## Integration scope
Per-shot native proof and legacy native export share the layered graph. Clip 1 is the base; IDs 2–5 are explicit masked copies of the same verified source and timing. The V2 journal sequence currently rejects clip-specific effects; no claim of interactive mask authoring or journal-native export yet. Spatial Inspector is read-only and does not create a mask.
 
## Acceptance
Unit tests: translation, similarity and degenerate geometry. Production test: 12-frame textured translation with annotated motion, existing original and outside pixels unchanged, shifted overlay visible and locked edit rejected. Exact-head CI is required; do not infer measured tracking accuracy from authored tests.

## Composition feedback
Complete packages also include before.ppm and after.ppm from the native reference compositor at local frame zero. The report includes both composition descriptors and their decomposed difference using the shared Composition 2D engine. It is diagnostic evidence, not a quality verdict or all-frame acceptance.

## R2 — shared appearance and uncertain tracking
The existing object-region and manual-point trackers now share immutable RGB appearance anchors and gated adaptive updates. Manual tracking uses 11x11 patches, NCC with local and expanded windows, independent backward checks, and at most 12 full-frame recovery attempts per clip. Recovery compares against the last explicit keyframe, requires a unique full-frame match for every selected point, and does not learn from recovered frames. Region tracking tries full-frame recovery immediately after local failure. This is not semantic recognition, optical flow or guaranteed identity across cuts.

Optional `"model":"affine"` inside the track configuration uses at least four noncollinear points and constrained least squares; default `similarity` supports translation and rotation/uniform scale. Affine supports limited anisotropic scaling and shear, rejects reflection, degenerate geometry, excessive deformation and residuals above two analysis pixels. The report includes the transformation matrix, translation, principal scales, estimated rotation, residual covariance, backward error and a heuristic per-axis uncertainty indicator. These are not calibrated probabilities. Polygon self-intersections are rejected for tracked masks.

Explicit correction keys establish fresh anchors; a backward pass can recover verified observations before a correction, but unresolved gaps and forward/backward seam disagreements prevent publishing the edited project. Reports keep later observations even when earlier frames are unresolved. No fabricated interpolated trajectory is applied over a gap. Frame cache is capped at 90 MiB for RGB+gray, excluding decoder and other allocations. No benchmark of physical memory or performance yet.

Research: https://openresearch.surrey.ac.uk/esploro/outputs/journalArticle/Tracking-Learning-Detection/99516025002346 ; https://dspace.cvut.cz/entities/publication/4f34fd8a-dffe-4857-96c2-42ed3d5a8449 ; https://docs.opencv.org/4.x/d4/dee/tutorial_optical_flow.html . Principles only; no third-party code or model installed. Synthetic tests cover affine fit, degenerate geometry, global jump, distractor ambiguity and nonlearning on recovery.

## R3 — robust partial observations
Enumerate at most 255 subsets for up to eight correspondences, fit the existing similarity/affine model, re-score all available observations by <=2 analysis-pixel residual, refit the consensus, reject equal-support conflicting motion. Minimum support is ceil(2N/3), at least two for multi-point similarity and four for affine. A single point remains translation only. Inferred points are explicitly distinguished in observed_points and do not feed subsequent local patch matching or appearance updates; anchor-based global recovery can restore them. Partial support raises heuristic uncertainty. No adaptation on partial or global recovery. NCC tries 7x7, 11x11 and 15x15 patch supports (not an image pyramid or scale-invariant descriptor). Strong ambiguous primary matches cannot be bypassed by alternative patches. Global retries remain bounded to 12 per clip; three patch supports may increase per-attempt cost. No subpixel, homography, probabilistic prediction or calibrated uncertainty yet. Tests include synthetic raw pixel occlusion, outlier rejection and restoration. No claim that real-world occlusions are solved. Benchmark on annotated sequences is still required.
