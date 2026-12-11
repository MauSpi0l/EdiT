# C3 — Creative Color Designer

## Research and product direction
Practitioner discussions: camera response normalization is not shot matching; preserve reference/hero stills and compare angles without hiding tracks; scene/group looks should be independent of individual balance; product/brand colors and viewing conditions are a priority. References:
- https://www.reddit.com/r/colorists/comments/1ukhhzt/im_looking_for_advice_on_shot_matching/
- https://www.reddit.com/r/premiere/comments/1gq9t8o
- https://www.reddit.com/r/colorists/comments/1k9toms
- https://www.reddit.com/r/VideoEditing/comments/1m5yfdy
- https://www.reddit.com/r/premiere/comments/1miqioi
- https://www.reddit.com/r/colorists/comments/1w67g6n/client_ideal_viewing_condition_for_feedback_on/
- https://www.blackmagicdesign.com/products/davinciresolve/color

These are qualitative observations, not a representative survey. Resolve already has group grading and shared nodes. No claim of superiority.

## Implementation
- Six recipes (natural, cinema, editorial, warm, noir, product). Perceptual interface: mix, intensity, depth, warmth, chroma richness, tonal softness, warm-tone protection. Recipe compiles to existing VisualGrade nodes and, for an intermediate mix, two parallel branches with a real Mix node. Both branches, and Mix weight, editable in professional inspector. Existing graph and LUT retained. Existing C1 curves untouched.
- Up to eight protected hues per visual node, soft hue/chroma coverage. Protects that node input against the full node correction; not a calibrated brand color guarantee, no object isolation, no guarantee against earlier/later nodes or output LUT. Hue selection from sRGB picker mapped to linear signal. 
- Portable named client/profile JSON file via UI import/export; validated schema, bounded parameters, no executable code, no new dependencies. No server profile library or custom arbitrary control graph yet.
- Adaptive intensity: evaluate actual base and candidate clip color graph on up to five isolated original-media samples, 192px maximum side. Test 100/75/50/25% relative cap, require <=0.5 percentage-point growth of near-black/white per sampled frame, <=0.15 EV increase of sampled temporal span. No semantic or aesthetic scoring; user may explicitly turn adaptation off. User sees resulting cap. Actual composed A/B and journal confirmation remain mandatory through Studio path. Analysis excludes geometry, effects outside clip color graph, titles and global layers. No guarantee of whole-project quality.
- Original source comparisons: overlapping timeline intervals use same timeline frame, clamped playhead; nonoverlap uses independent midpoint sample. Captured physical synchronization not inferred. Side-by-side original source proofs, RGB parade and exposure statistics. C2 reference balancing remains separate.
- Batch: select 2–8 unlocked video clips with Shift; evaluate one recipe per clip, retain their committed graphs, abort entire draft on rejection or stale revision, preview one composed timeline frame with all proposed grades and commit one journal operation. Each clip receives separate sample-based assessment, not a full composed proof for every clip. No live shared camera group or automatic camera calibration yet.
- Fixed C2 compile errors by exposing existing color transfer API through linear-render. LUMA CI 48864299375 succeeded on 6206dc328d3999295e048a33a312041cf3c885dc. Fixed YAML scalar test filters ending :: and isolated graph helper in JS contract tests. Earlier C2 candidate b2c964a8 failed to compile Studio; not certified.
- Added exact-head tests of creative compilation, parallel blend endpoint and palette protection, profile roundtrip and malformed input, same-source overlapping angle proof, atomic batch commit/undo/redo/export. Test fixture duplicates a verified source; it does NOT prove cross-camera color match. Physical, comparative quality and performance NOT_MEASURED.

## Next
Camera calibration by measured chart patches and conditioned fitting with held-out validation; shared pre-camera/individual-shot/post-look graph; selected corresponding ROI/skin/product comparison; temporal correction without flicker; wide gamut and HDR creative authoring; verified delivery and ICC. Test on actual Sony/ARRI/RED/Canon/phone footage with mixed illuminants and client reference assets; compare against equivalent tasks in Resolve (time, clicks, delta E, temporal variation, gamut/clipping). Do not merge until exact candidate and integration base pass.
