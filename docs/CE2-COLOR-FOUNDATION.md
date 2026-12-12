# CE2 Input 1 — Color Foundation & Precision
Candidate based on exact C6 integration 6eb3af60d170d1c8908d48c5a01a2f3f4d6a529c. C1–C6 certification remains a prerequisite to main. This opt-in Rust API does not change old project serialization, existing renderer, GPU shaders or delivery. No claim of physical playback or competitor superiority.

## Contracts
- Signal::prepare_scene admits explicit camera log, linear 709 and legacy scene 709. It rejects display sRGB/PQ and HLG until an explicit appearance/scene contract exists. Uses existing range, YUV, gamut and FilmCraft analytic log functions; no decode LUT edge saturation, tone mapping or input gamut compression in this route. Straight alpha until explicit premultiplication; scene units are relative.
- SceneGrade is prepared per gamut. Exposure, gain, offset, pivoted contrast and saturation remain open-domain; per-channel curves choose linear, hold or reject extrapolation. Signed sRGB is an editing coordinate, not a perceptual appearance model. FilmCraft GradeSpace SDR is reused in its original domain and its transfer extended outside. No implicit clipping. Deliberate Hold can lose information and must be chosen explicitly.
- srgb_delivery is a minimal explicit boundary (reject or hard clip); it is not a tone/gamut mapper. Professional perceptual and HDR output policies remain separate follow-up work.
- Scalar FP64 oracle independently checks grade arithmetic, signed coordinates, S-Log3 and published Rec709 to Rec2020 matrix values. It is not yet a complete independent oracle for all camera curves.
- Existing ProGrade/Look/GradeSpace/Sandwich and legacy programs are untouched. Studio graph, CPU/GPU renderer, full perceptual corrections and project-level opt-in need integration and qualification before this can be described as a production path.
## References
- https://docs.acescentral.com/rgc/specification/
- https://docs.acescentral.com/encodings/acescg/
- https://github.com/AcademySoftwareFoundation/OpenColorIO/blob/main/include/OpenColorIO/OpenColorTransforms.h
## Acceptance
Run cargo test -p douno-color; workspace CI and C6 upstream gating. Do not merge unqualified. No benchmark results asserted.
