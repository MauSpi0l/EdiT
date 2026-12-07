# BY MAUCHRYS 0.8.7 — Dialogue, Motion & VFX consolidation
## Native DSP
`dsp-raw` uses existing radix-2 FFT, 1024 sample sqrt-Hann, hop 512 (10.67 ms at 48 kHz), explicit 0.25–10 s noise-only profile, Wiener-like spectral gain floor 0–24 dB and smoothing. Overlap-add flush preserves length. Mono float32 little endian; no additional Rust dependency. Working state O(1024) plus optional up-to-24,000-sample echo inverse ring; approximately 40 KiB core FFT/spectral arrays plus at most 94 KiB echo ring, excluding allocator and I/O buffers. Known echo inverse y[n]=x[n]-a*y[n-delay], |a|<=0.8. Not general dereverberation.
## Optional audio worker
Use a separate Python 3.11+ environment with numpy/scipy; FFmpeg/FFprobe installed. `scripts/audio_providers.py`: `dsp`, `rnnoise` (FFmpeg arnndn with a compatible .rnnn model), `deepfilter` (installed deep-filter CLI, explicitly supplied model archive), `wpe` (own regularized delayed prediction inspired by WPE, no nara dependency), `hpss` (harmonic/percussive shared stereo mask), `stems` (Demucs htdemucs, 2/4/6 stems, CPU 1 job, 4 s segment, float WAV, residual). Models and executables not shipped; install compatible local versions following upstream instructions. Models are fingerprinted, not authenticated by hash unless verified against trusted publisher metadata. Never load untrusted PyTorch checkpoints. Local `--model-repo` supplies Demucs model inventory; initial download only with explicit `--allow-model-download`. Demucs/DeepFilterNet/RNNoise adapters have not been tested with model weights. Python worker input capped at 120 s; WPE and HPSS 30 s; model RAM additional. Alignment verifier rejects >1 ms detected shift or insufficient evidence, not a perceptual quality metric. WPE is delayed prediction, not a guarantee of clean voice; choose dialogue segments. No cross-talk speaker separation yet. Source separation reconstruction residual is the original minus sum of stems, not an independent semantic source. Source files preserved. Multi-channel downmix explicit for dialogue. `dialogue_master.py` combines selected optional restoration, optional WPE, existing native voice-master for loudness and dynamics, and final alignment; requires compiled editor; not yet executed end-to-end.

### Example commands (PowerShell)
```
ffmpeg -i dialogue.wav -ac 1 -ar 48000 -f f32le dialogue.raw
ffmpeg -i room-tone.wav -ac 1 -ar 48000 -f f32le room.raw
.\target\release\douno.exe dsp-raw --input dialogue.raw --noise room.raw --noise-db 12 --out clean.raw
ffmpeg -f f32le -ar 48000 -ac 1 -i clean.raw -c:a pcm_f32le clean.wav
python scripts/audio_providers.py wpe dialogue.wav dereverb-bundle
python scripts/audio_providers.py hpss song.wav hpss-bundle
python scripts/audio_providers.py rnnoise dialogue.wav neural-bundle --model model.rnnn --model-sha256 <trusted-sha256>
python scripts/audio_providers.py deepfilter dialogue.wav neural-bundle --exe path/to/deep-filter.exe --model model.tar.gz --model-sha256 <trusted-sha256>
python scripts/audio_providers.py stems song.wav stems-bundle --exe path/to/demucs.exe --model-repo path/to/verified-model-repo --stems 4
python scripts/dialogue_master.py dialogue.wav master-bundle --editor target/release/douno.exe --restoration dsp --noise room-tone.wav --dereverb --profile balanced
```
## Motion/VFX
`Shape::Path` supports multiple contours, even-odd fill, max 4096 points. `scripts/kinetic_type.py` (optional fontTools) converts user-owned font outlines to polygonal contours with three staggered per-glyph templates. It does not implement shaping, kerning, ligatures, advanced script support or adaptive Bézier flattening; user font remains local. Motion uses same compositor and tiles. `vfx::Chroma` uses source linear RGB chromaticity distance and smooth alpha, despill prior to color grade. `vfx::Roto` supports interpolated equal-count polygon vertices, feather/invert. `flow_roto.py` uses optional OpenCV pyramidal Lucas–Kanade, forward/backward check, <=640 px analysis, CFR explicitly conformed source only, starts at frame 0, returns report with `style` subobject to merge into existing style manually. No semantic roto or occlusion recovery. `linear-render` and `linear-frame` support new VFX via examples/vfx-style.json; legacy studio rejects. New code prepared, full Rust integration pending.
```
python scripts/kinetic_type.py --font path/to/font.ttf --text "PRODUCCIÓN" --template rise --out kinetic.json
python scripts/flow_roto.py conformed.mp4 seed.json tracked.json --clip-id 1 --fps 30
```
## GPU / HDR
Resident tetrahedral LUT WGSL mode 7 uses existing source buffer if it fits, explicit domain min/max and Rec.709 transfer. One readback per tile, per-tile LUT upload; CPU fallback if capacity insufficient. Startup parity test when capacity permits. Fixed GPU exposure shortcut: disabled for global graph and vignette to avoid changed operator ordering. GPU physical testing and whole-workspace compilation pending. Transform, mask prep, most graph and spatial processing are CPU. `scripts/hdr_stack.py` mixes up to 4 aligned CFR SDR Rec.709/PQ Rec.2020 sources in linear Rec.2020 absolute nits, 1800 frames <=4K, constant opacity, video-only, output PQ 10 bit, optional first-frame SDR proof derived from same master. Explicit source range/metadata required, no HLG (old single-source conform still available); no spatial graph or HDR timeline integration; no physical calibration or mastering metadata. Preserve original, fail for unsupported input. 4K full-frame NumPy path can use hundreds of MiB, intended for offline processing rather than live preview.
```
python scripts/hdr_stack.py --layer sdr.mp4 1 --layer hdr.mp4 0.5 --out master.mp4 --proof proof.ppm
```
## Research / adoption
RNNoise https://github.com/xiph/rnnoise ; DeepFilterNet https://github.com/Rikorose/DeepFilterNet ; Demucs https://github.com/facebookresearch/demucs ; WPE https://github.com/fgnt/nara_wpe ; FFmpeg https://ffmpeg.org/ffmpeg-filters.html ; OpenCV Lucas–Kanade https://docs.opencv.org/4.x/d4/dee/tutorial_optical_flow.html ; fontTools https://github.com/fonttools/fonttools . No third-party source copied; optional upstream installations have their own code/model/font licenses. References are not claims of achieved model performance.
## Validation
`probe_087.py` actual Python WPE/HPSS/flow/kinetic/HDR, independent DSP equations. `validate_087.py` compiled integration gate; GitHub staged kernels not full workspace. See VALIDATION-087.json and probe-087.json. Existing 0.8.6 tests retained.
