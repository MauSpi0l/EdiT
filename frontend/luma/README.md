# LUMA · BY MAUCHRYS — 0.3.0
One product, one repository. The accepted Rust workspace stays in `crates/`. This directory contains the existing browser UI, not a second engine rewrite or a new desktop app.

- `glass-suite/` — cinematic landing, deferred WebGL2 and fallback. No decorative GPU canvas in Studio.
- `studio/` — professional NLE shell, project model, Canvas2D timeline, inspector, editing/history.
- `multimedia/` — browser media provider (HTMLMediaElement, Web Audio), optional FFmpeg preview conversion.
- `dist/` — byte-identical standalone HTML from the 0.3.0 release, no npm or server required.
- `tests/` — regression tests; `build.py --check` verifies reproducibility.

Open `dist/LUMA-Landing.html` or `dist/LUMA-Studio.html` in Chrome/Edge. Keep the siblings together. Edit source modules rather than generated bundles, then run `python frontend/luma/build.py`. For source-mode navigation use a static local server rooted at this directory. No Rust bridge yet: native journal V2 and browser schema 1 are distinct, do not treat JSON as interchangeable. Browser media is session-local and relinking is explicit. No media export in the browser, no physical A/V sync guarantee, no general multi-layer compositor. Current accepted native program is still available separately via PR-011 G CI.

No new Cargo/npm dependencies. FFmpeg is external and not redistributed. Original stills and particle assets are kept. Do not commit user media. The native engine and accepted Rust tests are unchanged. PR-012 A is repository consolidation, not Tauri integration.

Browser/media acceptance: install developer-only Playwright 1.57.0, Chromium/Chrome and FFmpeg, set CHROMIUM to the executable, then run `python tests/generate_fixtures.py`, `python tests/browser_smoke.py`, `python tests/media_smoke.py`. The synthetic fixtures are generated, not committed. Browser tests use an explicit storage double and compare logical time, not physical device latency. CI runs source/model checks on Windows and Linux and browser/media checks on Linux. Earlier shader/GPU and actual hardware gates remain open.

## Native handoff (PR-012 B candidate)
Download project JSON from Studio, then run `multimedia/tools/Transfer-ToNative.ps1` with the Rust executable, project JSON and new output directory; optional `-Render` creates MP4 through native sequence renderer. No browser server or Tauri yet. See multimedia README for supported geometry and audit constraints. The original web bundles remain unchanged.

## Native journal session (PR-012 C candidate)
Run `multimedia/tools/Start-NativeSession.ps1 -StudioExe <trusted executable> -Journal <native journal directory>` and open the printed http://127.0.0.1 URL including its fragment. The Rust executable serves an embedded, separate Studio native-session workspace with actual journal state, move/trim/split preflight, commit, undo/redo and on-demand native frame proof. It is not yet the full browser timeline or continuous playback. Only one selected journal, one loopback session, a fresh cryptographic token, exact Host/Origin and no arbitrary filesystem/shell RPC. Close from the UI or Ctrl+C; refresh requires reopening the printed URL because the token is removed from the location. Same-user processes are trusted, not a hardened multi-user sandbox. Requests are serial, proof can block other commands, and no upload or file browsing is available. No runtime dependencies added.

C R2 adds new video-track preflight and disarms an in-flight edit preview if inspector controls change. A pinned mix is deliberately not rewritten after journal edits: split/move/trim may require updated envelopes and revision pins. This session does not export with stale controls. Native session JS syntax is now part of frontend CI.

C R3 adds browser-to-real-Rust integration acceptance on Linux, including authentication rejection, preflight without mutation, stale form invalidation, native split/undo, actual red-frame pixel check and screenshot. The developer-only browser job compiles the locked Rust executable. Runtime still has no Python dependency. Windows native HTTP acceptance remains part of production CI.

C R4 explicitly rejects nondecimal Content-Length and flushes the session URL to stdout for the actual browser integration launcher/test. Both Rust and frontend workflows must pass on this exact revision.

C R5: B R3 accepted (7/7, exact merged tree). R4 failed strict unit-variant RPC parsing because Serde ignored extra fields on unit variants; use empty struct variants and assert both View and Close reject extras. Browser failure was Playwright wait_for_function attempting string eval under CSP, not a rejected edit. Use locator assertions without weakening CSP. Re-run both workflows; keep all prior tests.

## D — Persistent native video preview candidate
Native session reuses the existing persistent preview worker with fast 480-side SDR rendering, 1–8 contiguous frames per binary LMB1 response, 16-entry/12 MiB LRU cache, exact journal revision and full dependency hash before/after each batch (including hits). Clears on commit/error/revision change. Cache hits and last decoder-open counter exposed in response. UI plays a batch against a monotonic browser clock at target 30 fps, stops on hidden tab, pause or edits to frame input; no audio, no claim of continuous real-time playback, no overlapping prefetch. In-flight batch may finish after pause; generation discards obsolete display. Serial HTTP remains a constraint. Reference proof remains separate. Existing FFmpeg provider retained; no new runtime dependency. Inspired by https://mpv.io/manual/stable/ (bounded seekable buffering), https://gstreamer.freedesktop.org/documentation/coreelements/queue.html (bounded queues), https://mltframework.org/docs/previewscaling/ (separate preview scaling). No copied code. Full source hashing may dominate latency on large media; next step validated immutable source snapshots, async request cancellation/prefetch and audio master clock. Tests LRU, actual batch cache parity, limit, stale revision, browser video playback.
