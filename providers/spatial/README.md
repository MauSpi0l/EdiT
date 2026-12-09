# Spatial provider cut 1
OpenCV is an explicit optional provider, installed in CI or isolated local Python environment, not a required production dependency. Use the exact requirements file. The native engine remains the fallback and owner of appearance, consensus, journal and render decisions. The provider accepts bounded P6 proof pixels from the existing native proof command, runs Canny/contour proposals and pyramidal Lucas-Kanade with forward/backward checks, returns evidence only. The supplied raster coordinates must be mapped to source space before using them as manual corrections; no automatic mask application.
 
```
python -m venv .venv-spatial
.venv-spatial\Scripts\python.exe -m pip install -r providers/spatial/requirements-opencv.txt
.venv-spatial\Scripts\python.exe providers/spatial/opencv_provider.py self-test
.venv-spatial\Scripts\python.exe providers/spatial/opencv_provider.py composition --a proof.ppm --output contours.json
.venv-spatial\Scripts\python.exe providers/spatial/opencv_provider.py track --a before.ppm --b after.ppm --points points.json --output observations.json
```
points.json is a JSON array of 1–8 pixel-coordinate pairs. OpenCV wheel license/third-party notices and redistribution audit required before any bundling. CI installs pinned wheels only; no automatic model download at launch.
 
## Admission decisions (2026-12-08)
- OpenCV: actual isolated executable provider; exact pinned CI install.
- LightGlue + DISK: upstream `cvg/LightGlue@5a650c444718caffc2669dc0094cde908f42dd73`, Apache-2.0 for LightGlue and DISK; admit only a CPU/ONNX or isolated GPU provider with exact weights hash, memory and real matching benchmark. No package installed yet.
- SuperPoint original: restrictive terms; no redistribution or installation into product without commercial rights. Do not substitute secretly.
- CoTracker3: noncommercial restrictions; not admitted. TAPIR/TAPNext candidate `google-deepmind/tapnet@ceedd60bb9f6c9f7c74796e4445aff6c6ddf7c9b`, Apache-2.0 for main code and linked checkpoints; verify specific dependency and benchmark licensing before install. 
- FilmCraft `storytold/filmcraft@9e131cf131a3878d73ef3a853f2ff788e5f2a9c3`: inspected project/src/mask.rs, render/src/mask.rs and engine/src/masks.rs. MIT/Apache code, separate asset restrictions. Candidate port: Bézier masks and signed-distance antialiasing, per-effect keyframes, journaled commands. Current normalized polygon implementation already provides feathering; do not copy a second compositor. No upstream code copied here. Any future port must record original path, commit, license and retain notices.
 
No more than two optional provider evaluations per stage. Each must own a specific operation, demonstrate an advantage against native on shared fixtures, stay removable and have a documented package/weights footprint. No model downloads in native build.
