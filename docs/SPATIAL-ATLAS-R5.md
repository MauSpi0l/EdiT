# Spatial Intelligence — cut R5 (2026-12-08)
 
## Operational atlas
Observations are separated from interpretations and editorial actions. The output includes measured data, measured_proxy, partial, insufficient, not_observed or proposal_only. An unknown is never interpreted as absence. The single-frame inspector is a 192-pixel-side RGB code-value analysis, not physical luminance, depth or object identity.
 
| Family | Evidence implemented | Next acceptance and editorial action |
|---|---|---|
| Geometry | Boxes, contrast support moments, elongation, axis, area, circularity when not clipped, Hough lines | Closed contours, vector primitive recognition (circle, ellipse, polygon, rounded rectangle, line and curve); create editable masks only after support validation |
| Organization | Pairwise displacement, overlap, alignment and nearest spacing | Grouping by proximity, common direction, enclosure, similarity; align graphics, preserve intentional grouping |
| Hierarchy | Multi-scale contrast weights and support | Calibrate on annotated attention and explicit user importance; protect principal subject, distinguish secondary vs background |
| Chromatic | RGB bins, hue, saturation, achromatic fraction | Perceptual color-managed distance, dominant palette, warm/cold and complementary relationships; match shots without imposing a grade |
| Tonal | Luma code-value distribution, quantiles, shadows/highlights candidates | Linear light/HDR metadata, local contrast and actual clipping; preserve intentional low/high key |
| Spatial | Box union, border distances, coordinates, relative displacement | Object silhouettes, containment, occlusion and depth evidence; guide safe crop |
| Compositional space | Quiet rectangles, negative-space candidates | Validate legibility, subject exclusion and platform safe areas; place title only after preview |
| Perspective | Dominant lines and candidate convergence | Line families, calibrated plane and homography; no fake 3D |
| Texture | Edge density, gradient direction and strength | Frequency/orientation bands, repetition and scale; match details and detect distracting backgrounds |
| Perception | Attention centroid/entropy, balance | Human gaze corpus and editorial pair rankings; no universal aesthetic score |
| Symmetry | Horizontal and vertical reflection | Rotational symmetry and object-relative reflection, detect deliberate asymmetry |
| Temporal | Previous montage motion, boundaries and composition delta; atlas single frame explicitly unknown | Multi-frame change, motion separation and temporal stability with PTS; detect compositional changes |
| Semantic | Explicitly unknown in the atlas | Prompted instance identity, class and role, not inferred from contrast alone |
| Editorial | Inspect graphic-placement proposals, reference montage descriptor | Per-segment intent and contextual audio energy; constrained actionable edit preview/commit |
| Uncertainty | Evidence state, support pixels, clipped regions, unavailable axis/shape fields | Calibration, out-of-domain detection and uncertainty propagation; reject or request correction |
 
## Scope and cut gates
Previous 15-criterion rubric remains unchanged: 13 code criteria, one exact-head certification and one external annotated benchmark. PR32 certified and merged; its tree is 522cb2170ac2f43b4c521dddd4f7336ad14b8aa3. This new branch has not been certified. On that rubric 14/15 can be credited to the prior integrated tree, not the new branch; 95% means 15/15 on this discrete rubric. The atlas families are an expanded product specification, not proof of 15 completed semantic capabilities.
 
External benchmark: target >=100 distinct authorized annotated frames, >=10 clips, diverse composition/lighting/aspect, held-out split; report precision/recall at IoU 0.5, median/p95, memory and errors, no hidden failures. Proposed thresholds precision >=0.70, recall >=0.70 for contrast region annotations, and p95 <=500 ms for native single-frame descriptor excluding decoding on declared reference hardware; separate end-to-end latency. Require human review of at least 30 reference/candidate pairs for editorial interpretation. These are initial targets to be calibrated before declaring 100%, not measured results.
 
## Sequential release gates (review checkpoints, not automatic promises)
- 2026-12-09: close R5 implementation CI, fix regressions and freeze atlas schema. No more than two provider evaluations (OpenCV and LightGlue+DISK).
- 2026-12-12: authorized annotated corpus, baseline and external provider comparison, measured memory/latency; only close 2D if the gate passes.
- 2026-12-16: Appearance Learning gate: positive/negative evidence, held-out identity tests, calibration, recovery and drift.
- 2026-12-19: Individual tracking gate: partial loss, forward/backward, rotation/scale, subpixel, reappearance and mask continuity.
- 2026-12-23: Multi-object gate: stable IDs, crossings, independent prominence, assignment and occlusion, no false identity swaps.
- 2026-12-27: Reframing gate: keep priority subjects, crop constraints, smooth trajectory and explicit infeasible fallback.
- 2026-12-30: Editorial integration gate: transactional edit, acoustic/contextual energy, native preview/export, real editing time.
- Motion only after these gates. Dates are target review dates; incomplete gates block downstream changes.
 
## Tracking R4
Strict support remains default (ceil 2N/3). Optional adaptive_support permits strict majority for >=5 initial references only after filtering high confidence appearance >=0.90, margin >=0.10 and bidirectional error <=1px; at least 65% of source point extent per sufficiently populated axis; no adaptive support on global recovery. For 8 points this can tolerate 3 losses, not 4. Directional NCC uses previous verified position displacement and axis uncertainty to center an expanded search if the normal low-score search fails. It does not override a strong ambiguous match. Predicted/inferred points remain marked; no memory learning on partial support. Tests are synthetic; no real-world accuracy claim.
 
## Provider discipline
Native CPU remains default. No Python or Torch at startup. OpenCV pinned optional install and executable evidence provider in providers/spatial; its reports cannot mutate a journal. LightGlue+DISK and TAPIR are candidates, not installed. SuperPoint and CoTracker3 restrictive licensing blocks product integration. Maximum two provider evaluations per active stage; reject unbounded dependencies. Benchmark same source frames, hardware and metrics, exact version/hash and license inventory. Promote only if measurable advantage and native fallback, validated evidence contract, bounded resource use. FilmCraft source reviewed at exact commit in provider README; reuse compatible components with attribution when they fit; never transplant entire engine.
