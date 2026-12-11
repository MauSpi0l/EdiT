# R13 — Unified native device ownership (input 1/3)

Base: R12 exact head 4eeda3c50836772f99d4c4579e27c1e3d2e9a955. R12 native CI 48825332488 passed (32 base + 24 corruption cases, max FP32 error 1.67489e-05, zero PQ10 delta on WARP). R12 Professional CI was still running when this branch was created; no promotion implied. R13 is a draft, opt-in feature, not a replacement of the production timeline.

## Ownership and execution
- NativeSourceSession extracted from R12: same code for standalone native reference and actual HDR presenter. It receives an injected ID3D11Device and IMFDXGIDeviceManager, never creates a device. It validates profile, geometry, planar format, color, exact independent PTS and COM device identity.
- Presenter --unified WIDTH HEIGHT creates one hardware D3D11 device with BGRA and VIDEO_SUPPORT, its context, DXGI swapchain, one MF runtime and one DXGI device manager. Context COM identity is checked, multithread protection enabled. No external shared handles or cross-adapter transfers.
- Two source slots maximum. Each owns an MF reader, source and plan file share-denial locks, verified request plan and planar processing bridge. Rust host additionally holds VerifiedMediaLease across plan/index preparation, presentation and receipt publication.
- PlaneBridge no longer owns a ResidentGpu. It writes FP32 tiles into a caller-owned shared resident compositor and output slot. The original R12 executable uses that same contract. Single source per output frame; no multitrack blend yet. Native dimensions must equal presentation geometry. The same output slot texture is consumed by existing SHOW path; one planar GPU copy + one final swapchain copy on SHOW, no full pixel pipe. 32-byte per-frame diagnostic counter readback remains.
- Source sample retained until composition fence and audit finish; allocation COM identities are retained until source closes to account distinct observed arrays without pointer reuse. Closing source releases reader/bridge/locks and invalidates all resident ready identities. Native request IDs strictly increasing, plan step strictly ordered. Invalid packets/PTS/device/pressure fail closed and terminate child. Host cancellation or 90s overall deadline kills the child. No silent fallback or claim of realtime playback.

## Memory accounting
Logical owner reservation cap 768 MiB, not a physical VRAM limit. Fixed reservation: all resident PQ10 slots, 2 swapchain buffers, two FP32 tile scratch buffers and constants. Existing resident output slot cap remains 64 MiB. Each source initially reserves conservative 17 padded-like visible planar frames plus 4 MiB scratch (NV12 rounded conservatively to 2 B/pixel; P010 3 B/pixel). After decode, account actual padded width/height/array size and unique observed decoder texture identities (max 64), shader-readable planar copy, tile scratch and audit; retain the larger of preflight or observed reservation. Reject over-budget without publishing frame. DXGI sampled local usage must not exceed reported budget when query available; driver allocations may occur before first sample, so not a hard GPU allocator limit. No measured RAM/VRAM result. A reservation includes conservative logical bytes, not allocation residency. On WARP only owner contract is tested; software source admission prohibited.

## Protocol
Little-endian header tag[4], payload length u32, request id u64. Private pipe only; opt-in presenter.
NSET: source slot u32, depth u32, UTF-8 source length u32, source bytes, plan path bytes. NACK + id.
NGET: source slot u32, next step u32, resident slot u32. NRDY + id + PTS i64 + logical reserved bytes u64 + opens u64 + eight u32 YUV counters. No pixels.
SHOW: existing resident slot u32, DONE + id after DXGI Present S_OK. Physical display not certified.
NCLS: source slot u32, NEND + id. All ready outputs invalidated.
Existing GBEG/TILE/LAYR/SOLI/TEND/GEND and PQ10 routes remain unchanged for default launch.

## Host
From repository root, use trusted local files and Windows HDR display:
cargo run --locked -p douno-linear-render --example native_ingest_r12 -- C:\path\edit-hdr-presenter.exe C:\fixtures\sample.mp4 SHA256 C:\fixtures\new-plan.txt --unified 0 1 2
Add --show for actual presentation acknowledgments. Even without --show, current presenter negotiates an active HDR output and opens a window. No reference/adaptive mode mixed into this path. Rust client supports one opened source for now; two native slots are groundwork, not qualified concurrent composition. Host verifies PTS, counters, one persistent open, memory and ACK identity. No pixel bytes over private pipe.

## CI and limits
Unified Native Device R13 compiles actual presenter, WARP self-test verifies budget transaction, release, context identity and invalidated output rejection, Rust host packet/receipt tests run Linux and Windows. R12 native CI reruns full prior synthetic color reference to prevent regression. No physical hardware decode/swapchain execution in hosted CI. Input 2: actual timeline routing, editorial linear tiles per source (not pre-mastered PQ10), geometry, alpha and layer ordering, source/revision/generation identity. Input 3: concurrency, memory adaptation, device recovery and physical benchmark. physical=NOT_MEASURED.
