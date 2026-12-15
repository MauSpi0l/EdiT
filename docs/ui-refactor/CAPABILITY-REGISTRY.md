# Capability registry — editorial functions
Source: user-provided 80-function subsystem map and subsequent 44-point specification (2026-12-12).
Use two distinct namespaces until an explicit crosswalk is supplied. The 80-map includes cross-list membership 60 (Color/View), 68 (Audio/Job); item 71 is not shown. Do not invent a name or completed status for unprovided items. The 44-list text identifies A01–A09 and several aliases; do not assume other details.
## Desktop recovery

See the [separate 53-entry desktop review](../unificacion/ESTUDIO-53.md) for the user workflow, native editor entry points, test commands and limits. IDs in that list do not reassign the names below.

## Subsystems from the 80-map
| Subsystem | Original numbers | Kind |
|---|---|---|
| Timeline model/primitives | 1–18,20,27–29 | Command |
| Magnetic layout policies | 30–33 | Command |
| Containers | 21–23,25,26 | Command + clip type |
| Parameters/keyframes | 36–42,48 | Effect |
| Compositor/effect chain | 43,47,49–53,62,63 | Effect |
| Background analysis | 24,44–46,54,55,68,73–77 | Job |
| Color | 56–61 | Effect + service |
| Audio | 64–70 | Service + effect |
| Media/output | 78–80 | Service |
| Derived views | 19,34,35,60,72 | View |
## 44-list aliases and architecture
A01 Slide, not Slip. 34/43 tracking one motor; 35/44 stabilization one motor; 12–14 share base; 19–22 magnetic timeline policy, not alternate project. Five subsystems: parameter model; compositor/effects; cached analysis jobs; nested/container sources with own clocks; derived views. Services are cross-cutting runtime infrastructure, not new editor state. Command/Effect/Job/View registrations declare requirements, authority, dependencies, readiness. User module toggles must not modify underlying data; executable universal registry/module switching not implemented in this intervention.
## Current nine functions
| Stable ID | Function | Type | Requirements | Candidate |
|---|---|---|---|---|
| ADV01 | Slide | Command | handles, neighbors, clip/media, linked group, locks | gap-aware existing Slide + numeric intersection |
| ADV02 | Ripple Delete | Command | range, selected/sync tracks, source/linked bounds | global Assembly or scoped RippleRange |
| ADV03 | Close Gaps | Command | common occupied union or single video track; locks | common gaps + CompactTrack |
| ADV04 | Edit Point Trimming | View + command | ordered edges, selected track/frame/kind | edge navigation and numeric planner |
| ADV05 | Numeric Trim | Resolver + command | rational FPS, bounds, handles | signed frames, absolute NDF, duration, applied delta |
| ADV06 | Move between tracks | Command | matching role, destination, policy, sync | shared splice geometry; video group only |
| ADV07 | Track Locking | Command/validator | track identity, journal | persistent per-track lock checked centrally |
| ADV08 | Solo | View/service | audio mix or video SDR monitor | audio isolation; one video track in SDR Fast; export ignores desktop solo |
| ADV09 | Track Select | View + command | direction, cursor, optional track | pure selection, highlight, batch move/lift |
All nine have candidate code, not nine production certifications. No GPU or new library required for geometry. Track locking is persisted in reserved journal settings; undo/redo includes lock transitions. No schema fork.
## Scope and restrictions
- Scoped RippleRange keeps global duration, leaves tail gap, splits selected video and independent dialogue (effectless only), follows video-owned A/V/graphics; explicit selected dialogue without linked owner rejects. Global Assembly retains legacy restrictions, including graphics/audio crossing. Sync lock state is panel-level, not yet a single editor-wide state.
- Common gaps include all occupied intervals by default; full-span music loop may be explicitly ignored and adjusted by legacy global Assembly. Per-track compaction packs from zero, follows linked groups, keeps global duration. User warned about relative sync; locks block atomically. 
- Slide now absorbs adjacent gaps, trims contiguous neighbors with existing commands. Numeric bounds use integer sample boundaries and intersect local handles, duration, neighbor geometry. Final validator rejects fractional sample phase mismatch, locked groups, incompatible effects/titles and global ripple crossing. No silent auto-clamp of cross-track conflicts. NDF at nominal FPS, drop-frame rejected. Selected edge is via panel navigation, not yet direct multi-edge click/drag.
- MoveVideoPolicy shares open_or_clear with Splice, retains same video ID and group; Insert/Overwrite only across distinct tracks, origin lift, origin excluded from sync shift. Existing reject supports same track. Destination dialogue conflicts reject; no automatic lane reassignment or source-ripple policy yet.
- Track locks compare before/after tracks, effects, title composition and relative video order. Locks distinct from clip lock and sync lock. Global color/settings changes not clip mutations; separate policy needed for those. Existing playback unaffected. Undo/redo replay previous states.
- Solo audio rule solo overrides mute when solo set active, otherwise mute. Desktop WAV/mixed video export clears solo flags on copied mix; mute persists. Explicit CLI mix/profile semantics retained. Video Solo isolates one track using verified prepared project, suppresses overlays, SDR Fast only, no export or HDR A/V; no new journal command. Solo toggles can rebuild preview once; not continuous HDR.
- Track Select uses exact half-open criteria; selected IDs clear on document change. Batch deduplicates linked video/dialogue, skips title only when owner already selected, independently edits title/imported effectless audio via existing commands; max 64 commands. Full-span music explicitly excluded by user or rejected. No new multi-drag.
## Validation
Exact-head CI required. Tests: numeric NDF, bounds, gaps, lock rollback including linked audio, scoped ripple and replay, move policy, selection boundaries, audio audibility, real-media solo restoration. Existing editorial CI runs commands incl ignored media fixtures. No new dependency or local Rust build claim. Parent #132 UI quality success; other gates still require checking. Prior retiming, temporal keyframe split, full source monitor, independent graphics, HDR/optical/EBU backlog remains recorded; do not divert from editorial tools.


## Organization and magnetic policies (ADV10–22)
| ID | Function | Candidate coverage |
|---|---|---|
| ADV10 | Nested sequences | Catalog foundation only; no renderable nested source |
| ADV11 | Compound clips | Pending true container, inverse and compositing |
| ADV12 | Multicam | Integer event capture, atomic program cuts and angle replacement; fixed original audio |
| ADV13 | Synchronization | Existing FFT analyzer reused, cached multi-anchor drift/ambiguity, embedded TC including DF, reviewed alignment |
| ADV14 | 64 cameras | Logical event model 64, 4/9/16 selector pages; actual simultaneous decode and proxy grid pending |
| ADV15 | Subclips | Named flattened parent ranges, use via placement, full-parent handles |
| ADV16 | Duplicate sequence | Deep structure, IDs remapped, shared media, activation and undo |
| ADV17 | Swap/Shuffle | Permutation of clip+following gap units, deterministic seed, bounded smart score |
| ADV18 | Stacking | Move to next upper track or create track; reject collision |
| ADV19 | Magnetic timeline | Primary track policy, insert default, ripple trim/delete, derived gap view; not independent timeline |
| ADV20 | Connected clip | DAG of video anchors, move propagation, direct split reanchor, reject ambiguity |
| ADV21 | Primary storyline | Named primary, cumulative read-only units, not recursive/sole duration authority |
| ADV22 | Position tool | Alt during drag on primary: atomic absolute overwrite, source gap |

See ORGANIZATION-STRUCTURE.md.
