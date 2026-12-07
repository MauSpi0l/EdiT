# Contributing — BY MAUCHRYS
This is the native Rust workspace. Windows x64 first. No Python runtime or mandatory cloud service. Python scripts in the repository are historical research/CI only.

## Development workflow
Branch from the reviewed integration branch. Make one coherent change per PR; preserve stable IDs and project compatibility. No force pushes, no generated binaries or archived workspaces in source PRs. Do not merge to main until reviewed.

Use Rust 1.85.0 initially (recorded in PR-002/003 evidence), keep Cargo.lock, and test with --locked. The CI verifies domain on Windows/Linux, Windows media acceptance, audio state, native release build and optional feature compilation separately. Changes to dependency versions need a specific justification, licenses and regression evidence.

Every code PR must describe: user-visible outcome, impacted crates, invariants, tests run, limitations, and rollback. GPU compilation does not establish GPU execution; an SDR test does not establish HDR. Report unsupported combinations as errors, never silently reduce mastering quality.

## Immediate work
Read docs/DEVELOPMENT.md, docs/CAPABILITIES.md, and the master reengineering document. PR-004 is transaction bus and journal, PR-005 sequence compositor, PR-006 multipista UI. Do not make new isolated algorithm labs unless required for a targeted, bounded reproduction.
