# Local MCP — R5
The server runs locally over newline-delimited JSON-RPC 2.0 (MCP protocol 2025-11-25). It does not open a network listener, require an AI API, or execute arbitrary shell commands.

## Start
- `douno-studio mcp-stdio`: pure native computations only.
- `douno-studio mcp-stdio JOURNAL`: bind one existing Studio v2 journal; allow status and non-mutating previews.
- `douno-studio mcp-stdio JOURNAL --allow-edits`: explicitly delegate edits for that journal to the local client. This is not a per-edit human approval dialog. Do not enable this mode for untrusted clients.

Example client configuration (adapt executable and journal paths; client-specific configuration may vary):
```json
{"mcpServers":{"douno":{"command":"C:/Studio/douno-studio.exe","args":["mcp-stdio","C:/Projects/demo/journal"]}}}
```

## Compact protocol
1. Initialize, send notifications/initialized, then tools/list.
2. Call discover_compact with {} (or one ID). Retain the returned digest. Later send {"known":"<digest>"} to avoid repeated catalog transmission.
3. Call negotiate_compact with digest and ids to check actual executable CPU capabilities. This is not GPU certification.
4. Call execute_compact with digest, calls (up to 32 [operation ID, arguments] pairs), optional inputs (shared named arguments) and optional select (call indices). A reference {"$arg":"name"} uses a shared argument; {"$ref":[0,"/3"]} consumes a previous successful call's result. Empty pointer selects the entire result. Forward references and failed dependencies are rejected. Independent calls continue.
5. Read results as [id,ok,value] rows. map indexes unique rows in the unfiltered response. With select, selected contains [call_index,result_row]. executed counts actual computation attempts; reused counts within-batch duplicates; session_hits counts cached successful computations. No project mutation occurs in these tools.
6. The in-process FIFO memoization is capped at 128 entries and 1 MiB of serialized keys/results; this is not a process RSS limit. Cache is discarded when the server exits. It does not cache journal state, failures or mutations.

## Project control
project_status exposes a compact timeline and revision; project_preview accepts the native commands::Request contract and runs the existing journal validation. In write mode only, project_commit consumes the last preview_token for the exact previewed request. The native journal handles revision, linked items, locks, immutable event receipts and atomic publication. Lock/unlock, undo and redo are intentionally excluded from MCP v1; the operator can perform them locally. No arbitrary paths are accepted in RPC calls. A preview token proves request identity, not human approval. Journal binding assumes trusted local filesystem access.

## Scope
Executable pure operations: byte SHA-256, QT score, interpolation, visual comparison, editorial proposals, premultiplied source-over, CFR30 sample conversion, inverse geometry and segment distance. The descriptive mathematical registry includes additional operations not exposed to MCP. Rhythm analysis runs locally in Studio; no large audio payload over MCP. Proposals are not automatically translated into all project edits or effects. No physical GPU, third-party client, full MCP specification, real token reduction, VFR transport or cross-process cache certification is claimed. Byte metrics are not model tokens.

## Acceptance
cargo test --workspace --locked
cargo test --locked -p douno-studio --test production mcp_stdio_real_session -- --nocapture
cargo test --locked -p douno-studio --test production mcp_scoped_journal_roundtrip -- --ignored --nocapture
The second test exercises the actual process and session cache. The third requires FFmpeg and ffprobe and verifies read-only preview, opt-in commit, receipt equivalence and stale request rejection.
