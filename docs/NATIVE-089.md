# Native Consolidation — 0.8.9

Migration of the 0.8.8 executable workflow to `douno-studio` (Rust). Existing Studio schema 1 is read directly. Python/Tkinter is not used by this executable. Older Python research and the 0.8.8 implementation are kept as historical references, not launch requirements. The previous 14 crates remain in the cumulative workspace; they are not yet all integrated into this application's rendering path.

## Execution

- Windows 11: install Rust MSVC and Visual Studio C++ Build Tools for compilation. Install FFmpeg/ffprobe/ffplay with libx264 and drawtext support on PATH. Run `BUILD-STUDIO.cmd`, then `START-STUDIO.cmd`. No Python, webview, local server or models required.
- CLI only: `cargo build --release -p douno-studio` (without desktop feature).
- GUI: `cargo build --release -p douno-studio --features desktop` and run `target/release/douno-studio gui`. The optional eframe 0.31.1 renderer uses Glow/OpenGL; requires a usable graphics driver, not necessarily a discrete GPU.
- Open `demo/production.studio.json`. Use Generate review, playback (external FFplay), and publish the approved revision to a new MP4 path. Drag media into the window or enter one path per line. Inspector edits require Apply. Save creates a new revision instead of overwriting.

## CLI

```
douno-studio check demo/production.studio.json
douno-studio render demo/production.studio.json review.mp4 cache review.json
douno-studio publish demo/production.studio.json review.mp4 review.json master.mp4
douno-studio plan new.studio.json music.wav cine "Opening title" clip1.mp4 clip2.mp4
douno-studio batch jobs.json job-journal
```

Use `-` for no music. The GUI automatically protects complete clips with audio when planning; CLI `plan` currently does not automatically protect audio, but editable JSON supports the `dialogue` flag. In the GUI an existing source music can be changed by re-planning; editing music independently is a follow-up. Job manifests are arrays of objects with `project`, `out`, `cache`, optional `budget_mib`. Paths relative to the working directory for jobs; paths inside a Studio project are relative to that project. Output and report names must not exist. NTFS and other filesystems supporting hard links are required for atomic no-overwrite publication. No automatic network actions.

## Native ownership and resource policy

- Typed project, source identity verification, checked frame intervals, transactional lock preservation, editorial scheduling using normalized RMS/accents and reading budget `max(2.6, 0.7 + chars/18)` seconds, initial 3.2 s title preference. A short source can require manual review. This is not semantic narration or a BPM detector.
- Video/audio cache keys separate; a title edit invalidates only the affected video. Provider version and source hashes are included. Revalidate hashes before publication. Single writer per cache/journal, one media job at a time, two encoder threads, bounded analysis windows, logs read from temporary files. Cache limit 2 GiB default (not a total disk quota). Temporary assembly files, provider memory, and OS resource consumption are additional. Cache is not automatically evicted. A killed process can leave lock or temp directories; remove locks only after checking no live writer. Cancellation kills the direct FFmpeg subprocess; hashing and file copying are cooperative only at stage boundaries.
- Job receipts independently committed without overwriting, previous success verified by output SHA256 before resume. Failed jobs continue; if a process dies after publishing MP4 but before receipt publication, manual reconciliation/new output is required, not automatic overwrite. This is a durable sequential job queue, not a general parallel DAG scheduler yet.
- Native graphical window (optional), worker via Rust thread/message channel, history snapshots (50 on normal edits), timeline and editable title treatments. Playback still reviews a pre-rendered MP4 via FFplay; a still thumbnail is decoded for the inspector. No real-time native transport yet.
- Codec, SDR grading filters, text rasterization and audio restoration currently use FFmpeg. Five basic SDR looks and three title templates; no full HDR, multi-track Rust compositor, VFR-exact preview, neural models, or GPU residency in the new desktop path yet. Previous engines preserved. FFmpeg stream-copy concat and CFR conversion as in 0.8.8, not exact source PTS. Declared HDR/wide-gamut sources rejected. Unknown color metadata treated as ordinary SDR: review before use. Sound target -16 LUFS measured after final AAC; outside_target explicitly reported, not rejected.

## Validation

The local environment has FFmpeg but no Rust/Cargo toolchain or network access from its terminal. GitHub branch `development/0.8.9` stages the complete new executable's source and a real end-to-end test, plus previous staged labs. It does not contain the complete cumulative workspace yet. CI tests on Windows and Ubuntu include a 3-shot synthetic assembly, dialogue cleaning, title-edit cache separation, approved master SHA256 identity, lock invariants and batch resume. GUI compilation is a separate build step; it is not a physical UI interaction test. No performance claims before actual measurement.
