# Professional development baseline: PR-003
The root source is the cumulative PR-003 import. Its version string is 0.9.3, not a new release. PUBLICATION-MANIFEST.json covers the exact source imported from the supplied cumulative archive. Historic binaries and archive-of-archives are not duplicated in Git. Earlier branches are preserved.

## Gates and branch model
- integration/pr003: reviewed import candidate; CI must complete before merge.
- feature/pr004-commands: transactional edits against schema 2, staged after baseline.
- feature/pr005-sequence: full sequence compositor, preserving compatibility path.
- feature/pr006-timeline: editor controls connected to domain commands.
- feature/pr007-gpu and feature/pr008-hdr: independently reproduced fixes, no silent fallback in strict mode.
- main: stable distribution; do not auto-merge.

## PR-004 acceptance
Reuse core/project_v2.rs, time.rs and existing session/timeline logic. Implement one atomic transaction boundary with expected revision, idempotency, affected interval, linked A/V and title constraints, persistent journal, undo/redo and reopen. Start with a real Move or Split operation, reject conflicts before writing, demonstrate a real UI/CLI path. Since PR-003's compatibility projection rejects changed v2, explicitly reject unsupported render until PR-005 rather than discarding edits. Avoid duplicate mutable model.

## PR-005 acceptance
Two simultaneous video layers, dialogue/music and a graphic spanning two cuts; one project snapshot for preview and delivery. Keep the six R2 E2E cases. Preserve exact frame/sample counts, cache invalidation, alpha, source bounds and original media.

## Definition of done
Code/lockfile/source receipt correspond to the same commit. Domain and relevant integration tests pass. Windows desktop builds with a verifiable artifact. Physical hardware results are separate. Performance measured p50/p95, not anecdotal. Record unsupported features in docs/CAPABILITIES.md and update only with evidence.
