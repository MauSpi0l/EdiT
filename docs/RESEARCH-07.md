# Research 0.7 — 2026-12-07

R07-01: compositing equations and alpha conventions — W3C Compositing and Blending Level 1, https://www.w3.org/TR/compositing-1/ . Standard source-over, separate blend function, unassociated color blend, premultiplied composition. Our choice is linear Rec.709 light, not necessarily same blending space as a CSS renderer. Independent implementation and fixture.

R07-02: FFmpeg frame presentation timestamp and filtering semantics — https://ffmpeg.org/doxygen/trunk/structAVFrame.html ; https://ffmpeg.org/ffmpeg-filters.html ; https://ffmpeg.org/ffmpeg.html . `showinfo` and passthrough output used to cross-check decode PTS and preserve order; PTS and timebase are not average FPS. Decode and encoder remain replaceable external providers.

R07-03: GPU resources — https://docs.rs/wgpu/latest/wgpu/struct.Texture.html ; https://docs.rs/wgpu/latest/wgpu/struct.PipelineCache.html . Research reference only, no wgpu dependency added. Persistent allocations reduce setup costs in principle; laboratory measures only wall time and parity on one constant fixture when executed. Production texture-pool throughput is unverified.

R07-04: numerical experiments — `scripts/probe_07.py`; separate Python equations and external media contract validation. Rust tests include alpha, mask, keyframe, blur and queue replacement. `scripts/validate_07.py` is the compiled integration gate (not executed in authoring environment).
