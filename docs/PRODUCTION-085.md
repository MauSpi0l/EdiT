# 0.8.5 — Production architecture and consolidation exit criteria

The production manifest links scene and shot IDs to existing video clip IDs; approval is metadata only. An assembly index orders independent sequence projects and calculates contiguous sample positions at 48 kHz. The original single-timeline 30-minute limit remains. No automatic stitching, finishing, DCP, camera RAW, distributed render, or asset database is claimed.

## Motion Graphics
- New `douno-motion-graphics` crate. Up to 256 layers, 4096 strictly ordered keys per animated property, 16 shutter subsamples and four spatial subsamples. Four shapes: rounded rectangle, ellipse, line with round caps, even-odd polygon. Solid/linear gradient colors are **linear Rec.709**, not hex/sRGB. Shapes use canvas-height units centered at (0,0), x right and y down. Duration is timeline frames, end exclusive at each temporal sample; keyframes are local to the layer. Cubic Bezier control values are limited to [0,1], so overshooting curves are not yet available.
- Motion is placed after the existing color/effects stack and before output transfer encoding; this is intentional for graphic brand colors. Motion is evaluated at identical global coordinates in full-canvas/tile/reference-proof render. Reduced preview differs in sampling; Proof uses final dimensions. Temporal sampling affects graphic layers only, not video motion blur. Region rejection, transform precomputation and no-change delta accumulation avoid unnecessary operations. No external vector assets, new fonts, or new third-party library.
- Legacy studio-render rejects motion-containing styles rather than silently ignoring them. Use linear-render, linear-frame, proof-frame, linear-play or motion-frame. Native transport uses the common compositor.
- Typography shaping, strokes/curved paths, parent transforms, nested comps, SVG import, particles, 3D and GPU rasterization remain future work. Worst-case motion cost can be high. No real-time claim.

## Consolidation changes
- Chromatic Graph prunes disconnected nodes backward from its declared output before per-pixel evaluation. All graph nodes remain validated.
- Native transport emits control events after releasing the audio queue mutex and draws its initial paused frame. CPAL device tests pending.
- Existing 0.8.4 HDR single-source conform, adaptive master, compressed proxies, GOP seek, tracking, retime, GPU resident mix/vignette/exposure, and proof preserved. Not yet full GPU residency, scene-referred HDR, multichannel native transport, flow interpolation or unified HDR preview/export. No silent fallback from HDR to SDR.

## Exit gates before declaring engine stable
1. Cargo test/build across Windows and Linux, including all optional features and CI integration. Fix every blocker rather than starting indefinite feature phases. Obtain a lockfile from Cargo.
2. CPU/GPU parity: all supported operations, real hardware and fallback, memory ceilings, deterministic tiles; report actual transfers. Unsupported operators continue on CPU.
3. Precision Proof vs pre-encode export, multiple source frame rates, orientations, aspect ratios, scales and tile sizes. Compare tolerance per channel and perceptual metrics, separately from codec distortion.
4. Scene-referred HDR: explicit source transforms, floating unclipped working gamut, HDR output and SDR proof from same scene, verify metadata and calibrated displays. Until passed, HDR timeline remains unsupported.
5. Native transport: physically measured A/V skew, seek/underrun behavior, devices with different formats, pause and long runs. Validate 24/25/30/60fps.
6. Cinema workflow: sequence index, versioned assets, relink and shot QC; validate reel assembly, timecode, 10-bit, EXR/DPX and interchange before advertising feature-film delivery.
7. Motion graphics: tile/preview parity and benchmark simple vs dense scenes, typographic shaping and vector path support. Then build Studio UI over verified commands.

## Profiles (target, not presets of implemented capabilities)
- Creator: short SDR, automatic music, simplified controls; low-memory CPU.
- Studio: professional 1080p/4K, graphics, color graph, editing; optional GPU.
- Cinema: reel/sequence workflow, color-managed wide-gamut EXR, offline high quality, delivery/QC, interchange. Future gated capability, not certified DCI mastering.

## Verified compilation milestone
GitHub Actions run 47861129991 completed successfully on Windows and Ubuntu for the isolated motion crate, including release compilation. Full workspace and device acceptance remain outstanding.
