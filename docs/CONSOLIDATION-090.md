# Stage 1 of 3 — consolidation (0.9.0)

Goal: compile the entire historical workspace, connect Studio to the existing compositor, validate one production with both providers. Not a claim of completed product. New provider is opt-in: old Studio JSON remains compatible. Select Rust / PTS in inspector, or `video_backend: "native"`. Native uses the original PTS-indexed `douno-linear-render` engine and its CPU tile compositor, not a second render algorithm. Each shot uses local time and clip ID 1. `native_style` references a JSON style (optional). Motion, masks, graph and color can be authored in that style; title text uses the prior validated drawtext path. Style and LUT bytes enter cache and review fingerprints; no proxy use for delivery. Proof is explicitly limited to shots without compatibility title. Native export refuses GPU styles until hardware parity and cache policy are established, refuses retiming/audio in sidecar to avoid silently desynchronizing. Native mode rejects unsupported source color metadata; `assume_sdr` is an explicit override only for known SDR. Legacy path remains available.

## Technology study / contracts
- GStreamer: pads, negotiated caps, streaming push/pull; adopt explicit pixel/sample/time contracts, not whole framework. https://gstreamer.freedesktop.org/documentation/additional/design/negotiation.html
- OpenTimelineIO: data model vs format adapters; Studio schema adapter to core timeline; future OTIO adapter does not own render. https://opentimelineio.readthedocs.io/en/latest/
- OpenColorIO: separable CPU/GPU processors and display transforms; adopt color domain in connectors, no silent SDR treatment. https://opencolorio.readthedocs.io/en/v2.4.0/guides/developing/developing.html
- wgpu: command encoders and resource lifetime; separate compile from hardware parity. https://docs.rs/wgpu/0.19.4/wgpu/

## Acceptance gates
1. Consolidation: whole workspace tests and Windows desktop release, native connector proof and MP4, cache invalidation. CI staged separately. No Python runtime dependency.
2. Potentialization: DSP, optical flow, native audio device clock, typography/vector and HDR integrated through typed connector contracts; runtime graph with bounded queues; GPU/CPU parity on hardware.
3. Production: real Windows UI, end-to-end editing and playback, resource budgets and signed-off quality checks, packaging. No claims until measurements exist.
