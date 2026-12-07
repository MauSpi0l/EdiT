# Public technical research — 0.8.5

Sources are reference projects and candidate replaceable adapters, not incorporated code. Licenses and model weights must be reviewed separately before any reuse or redistribution.

| Reference | Problem | Development decision |
|---|---|---|
| https://github.com/motion-canvas/motion-canvas | Time-addressable vector scenes, audio synchronization | Use independent scalar curves and timeline frames, then template orchestration. |
| https://github.com/linebender/vello | GPU-centric 2D vector rasterization | Evaluate as optional backend against own CPU reference; not installed. |
| https://github.com/rive-app/rive-runtime | Interactive graphics and animation runtime | Study state machines and reusable animation; no runtime imported. |
| https://github.com/linebender/resvg | Static SVG parsing and rasterization | Candidate bounded SVG import adapter, with text shaping and file-access policy. |
| https://github.com/AcademySoftwareFoundation/OpenTimelineIO | Editorial interchange | Map sequence/clip/time metadata, preserve native project as authoritative. |
| https://github.com/AcademySoftwareFoundation/OpenColorIO | Production color management | Candidate display/input transform adapter and parity reference. |
| https://github.com/AcademySoftwareFoundation/openexr | High precision VFX frame storage | Candidate adapter for linear floating HDR and multi-channel passes. |
| https://github.com/AcademySoftwareFoundation/OpenImageIO | Image IO, DPX/EXR and RAW workflows | Candidate optional image decoder/encoder for film sources. |
| https://github.com/PixarAnimationStudios/OpenUSD | Scene interchange with time-sampled data | Optional 3D production bridge later. |
| https://github.com/AcademySoftwareFoundation/MaterialX | Exchangeable materials/shading graphs | Candidate future physically based VFX, not required for 2D editing. |
| https://github.com/AcademySoftwareFoundation/OpenRV | Playback and review | Study review/QC, caching and frame playback. |

Use public specs/math and benchmark observable outputs. Retain dependency notices when applicable. Prefer small optional providers, no mandatory neural model or bulky DCC install; use full production pipeline only when needed. The current contribution is an independent 2D motion engine, not a claim of equivalent capabilities to these projects.
