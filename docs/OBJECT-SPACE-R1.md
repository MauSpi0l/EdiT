# Object-Space Intelligence R1
## Architecture and source research
- CSRT/CSR-DCF: https://arxiv.org/abs/1611.08461 — adaptive correlation filter with spatial/channel reliability. Existing native normalized correlation tracker remains for point/mask tracking; no OpenCV code copied.
- OpenCV histogram backprojection: https://docs.opencv.org/3.4.11/d6/dc7/group__imgproc__hist.html — motivates positive/negative appearance evidence.
- SAM 2: https://github.com/facebookresearch/sam2 — promptable mask propagation with temporal memory; Apache-2.0 code/checkpoints according to repository. Candidate optional provider, not installed.
- ByteTrack: https://github.com/FoundationVision/ByteTrack — detector association through low-confidence observations; potential multi-object provider, not installed.
- LaSOT: https://vision.cs.stonybrook.edu/~lasot/ — prospective external single-object benchmark; dataset not downloaded or trained on.
 
## Native pipeline
Seed a normalized source bounding box on the first timeline frame. The immutable reference contains an 8x8 RGB grid and 64-bin color histogram; a surrounding-ring histogram is negative evidence. Reject seeds without sufficient foreground/background distinction. Search nearby positions and three relative scales; after loss search the whole reduced frame. Refine up to four spatially separated candidates. Reject inadequate score or ambiguous margin. Update only the adaptive appearance on confident, unambiguous, uninterrupted observations; never change the anchor. No model update on loss or immediate recovery.
 
The compositor PTS decoder and retime mapping supply the frames. Reports include local frame, source sample, source ordinal, bbox, score, margin, state and online update flag. This is per-instance online adaptation, not a neural network or semantic class training. Source-normalized boxes are not masks or depth.
 
## Studio CLI
douno-studio object-track PROJECT SHOT X Y WIDTH HEIGHT NEW_OUT_DIR [--reframe]
 
Seed coordinates are normalized to the original source, not output viewport. Shot index is zero-based. Analysis bounded to 600 timeline frames and a 192px analysis side. Output report.json; optional reframe uses existing framing keys and a new sidecar/project. Reframe requires native backend, uninterrupted accepted observations, compatible existing transform and crop containment at each frame. Original project and styles remain untouched. If tracking is lost or crop unsafe, emit report only. No automatic cross-camera reidentification or occlusion interpolation. Motion blur, fast movements, lighting shifts, textureless and identical objects remain failure modes.
 
## Acceptance
Locked domain tests for training, movement, occlusion recovery and duplicate rejection. Real-media production fixture measures mean IoU against known rectangles, wall clock (includes decoding), tracking coverage, decoder opens and native proof. Target mean IoU >= 0.70 on this synthetic fixture, not a real-world accuracy claim. Future external benchmark: LaSOT success AUC, normalized precision, lost/recovery rate, latency, memory, and crop retention; compare identical input and hardware.

Spatial relation: each accepted observation reports normalized center, box area fraction and displacement from the previous accepted consecutive frame. Displacement is absent after a gap. Boundary evidence penalizes candidate boxes that collapse into an interior patch. These are measured 2D image-plane proxies, not metric depth or physical velocity.
