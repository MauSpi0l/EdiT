# Studio design contract — BY MAUCHRYS

Product signature: small lowercase wordmark, prominent authorship; no logos or visual patterns lifted from other editors. Build the visual language after stable editor and render contracts, not as an independent prototype that owns editing state.

## Art direction
Dark neutral graphite workspace (#101114), panel surfaces #181A1F and #20232A, primary text #F1F0ED, muted text #A1A4AA, accent muted lavender #A6A0F4; semantic colors limited to signals and diagnostics. Compact but breathable typography; native platform sans first (no font binary bundled), tabular timecode. Strong hierarchy, subtle elevation, restrained motion, no excessive glass or ornamental borders. Viewer is the visual center, timeline is the editing center, color scopes are instruments, not decorations. Panel sizes and densities configurable. UI chrome must not tint the perceived image: neutral-gray grading surround.

## First-class workspaces
- Edit: library, source/program viewer, timeline, inspector, audio meters.
- Rhythm: waveform, beat grid, section annotations, confidence, protected voice zones, regeneration preview and locks.
- Color: node stack, reference compare, RGB parade/waveform/vectorscope, wheel and curve tools; neutral surround.
- Audio: gain, buses, meters, EQ and ducking controls.
- Deliver: export profile, validation, queue and resource estimates.

## Engineering constraints
UI consumes immutable editor snapshots and submits typed commands. No business logic in widgets; renderer output is shared between preview and export. Separate frame cadence and UI cadence; asynchronous cancellable decode. Prefer native platform APIs or narrow adapters; evaluate GPU and windowing options only with benchmarks. No browser runtime, Electron, web server, external theme, or UI framework is a committed dependency. Cross-platform access requires some OS abstraction; don't force three separate render engines. UI targets 60 fps, respects reduced motion, keyboard navigation and DPI scaling. No claim of a functioning UI in this version.
