# CE2.2 — Advanced Primary Engineering
Stacked on CE2.1 exact candidate 8b3491eca8dbcd6f148f11175181da0837403bea.
Opt-in CPU reference only, no legacy project or Studio change. No production, HDR appearance or comparative certification asserted.

## Semantics
- PreparedPrimaries uses CE2.1 ScenePixel and FilmCraft gamut matrices. Working gamut is checked at apply. No output clip or gamut compression. Nonfinite output fails explicitly.
- LGGO is a new signed power law with a smooth lift weight; not a Resolve emulation. Linear or CE2.1 signed sRGB grading coordinates. Gamma is reciprocal exponent.
- Full Bradford/CAT16 one-step chromatic adaptation in XYZ; explicit source and target white. CCT xy uses Kang 2002 approximation, 1667–25000 K; tint is local CIE 1960 uv normal displacement. D65 is explicit, not identical to 6500 K Planckian. No illuminant estimation.
- Contrast slope, pivot, toe/shoulder are continuous rational responses. Luminance mode adds neutral-axis delta, retaining RGB differences, not guaranteed perceptual hue. Soft clip is explicit rational compression, not legal output mapping.
- Exposure windows in stops relative to 18% gray; shadows, highlights, plateau with smooth transitions. Blacks/shadows/mids/highlights/whites and log wheels are constructed from these controls, not fixed proprietary definitions. Multiple ordered operations in a Control share original input influence and strength. Windowed operations mix in scene RGB; perceptual hue guarantees apply to full-strength Oklab chroma operation only.
- Oklab chroma scales use Rec709 D65 conversion, signed cube roots, preserve Oklab hue algebraically (not a complete extreme HDR appearance model). ColorBoost weights relative chroma. No gamut mapping.
- TonalDetail uses alpha-weighted integral-image box reference with signed asinh detail, exact geometry and radius validation. O(W*H) but O(W*H) scratch, luminance weights prepared once per frame; 8K scratch ~0.53 GB plus output. Not edge-aware, GPU or real-time certified.
- Tests cover neutral identity, FP64 scalar LGGO/contrast, adaptation white/inverse, continuous monotonic responses, zone/macro selection, partial neutral identity, Oklab hue and detail. CAT round-trip and Oklab tests are invariants, not independent all-domain oracles.
## References
https://github.com/colour-science/colour/blob/develop/colour/adaptation/datasets/cat.py
https://www.colour-science.org/api/0.3.1/html/_modules/colour/temperature/cct.html
https://bottosson.github.io/posts/oklab/
## Gate
Run cargo test -p douno-color and workspace CI on exact SHA; upstream CE2.1 and C1–C6 qualification precedes main. Studio graph, serialized project opt-in, compositor/GPU routing, physically measured performance and independently validated HDR perceptual behavior remain open.
