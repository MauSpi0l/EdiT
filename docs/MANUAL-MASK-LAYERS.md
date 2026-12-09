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
