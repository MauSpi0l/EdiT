# LUMA · BY MAUCHRYS — 0.3.0
One product, one repository. The accepted Rust workspace stays in `crates/`. This directory contains the existing browser UI, not a second engine rewrite or a new desktop app.

- `glass-suite/` — cinematic landing, deferred WebGL2 and fallback. No decorative GPU canvas in Studio.
- `studio/` — professional NLE shell, project model, Canvas2D timeline, inspector, editing/history.
- `multimedia/` — browser media provider (HTMLMediaElement, Web Audio), optional FFmpeg preview conversion.
- `dist/` — byte-identical standalone HTML from the 0.3.0 release, no npm or server required.
- `tests/` — regression tests; `build.py --check` verifies reproducibility.

Open `dist/LUMA-Landing.html` or `dist/LUMA-Studio.html` in Chrome/Edge. Keep the siblings together. Edit source modules rather than generated bundles, then run `python frontend/luma/build.py`. For source-mode navigation use a static local server rooted at this directory. No Rust bridge yet: native journal V2 and browser schema 1 are distinct, do not treat JSON as interchangeable. Browser media is session-local and relinking is explicit. No media export in the browser, no physical A/V sync guarantee, no general multi-layer compositor. Current accepted native program is still available separately via PR-011 G CI.

No new Cargo/npm dependencies. FFmpeg is external and not redistributed. Original stills and particle assets are kept. Do not commit user media. The native engine and accepted Rust tests are unchanged. PR-012 A is repository consolidation, not Tauri integration.
