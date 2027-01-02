# FilmCraft geometry adaptation
Source: https://github.com/storytold/filmcraft/blob/9e131cf131a3878d73ef3a853f2ff788e5f2a9c3/crates/project/src/mask.rs
Adapted quarter-circle constant, smooth vertex convention and four-vertex ellipse construction under MIT. See LICENSE-MIT. No assets, trademark, compositor or runtime copied. The new normalized BezierMask adapter samples eight points per segment, rejects malformed/self-intersecting key polygons, and reuses existing Roto and mask-layers package. No guarantee of adaptive flattening tolerance or intermediate keyframe topology yet.

R8 also adapts segment-distance and hard-mask one-pixel linear signed-distance falloff from [render/src/mask.rs](https://github.com/storytold/filmcraft/blob/9e131cf131a3878d73ef3a853f2ff788e5f2a9c3/crates/render/src/mask.rs), under MIT. The native compositor uses actual displayed raster dimensions (including zoom) for hard Roto masks. Existing nonzero normalized feather behavior is unchanged. This changes hard-mask edge coverage intentionally; no GPU parity, multi-mask blend modes, adaptive flattening or scanline implementation copied. No new runtime dependency.

R9 adapts Wang chord-count bound from project/src/mask.rs, same pinned commit and MIT notice. Shared maximum per segment across keyframes, actual displayed pixel size including scale, 0.5px requested tolerance in connector, strict 128-point rejection. Original fixed-sample API retained. No guarantee against intermediate topology crossing; no GPU implementation copied.

R11 adapts the small D65 gamut-matrix product and inverse from [crates/color/src/spaces.rs](https://github.com/storytold/filmcraft/blob/9e131cf131a3878d73ef3a853f2ff788e5f2a9c3/crates/color/src/spaces.rs), same pinned MIT/Apache notices; uses existing native Rec.709/Rec.2020/P3-D65 matrices and transfer decoders. Explicit PQ absolute-linear normalized to 10,000 nits and HLG scene-relative domains, no OOTF/display transform claim or gamut clipping. Used by optional managed matte CLI; HDR compositor still rejects raster masks pending physical color/alpha parity.

## Códecs y contenedores de cámara (2026-12-28)

`douno-media-io` depende de los crates `craft-media`, `craft-video` y
`craft-audio` de https://github.com/storytold/craft-libs (los códecs
que FilmCraft usa), pin `cdc0c31a0585ae0f2d9fe5b9409499134720c44f`,
licencia MIT OR Apache-2.0 (ver `LICENSE-MIT`, `LICENSE-APACHE` y
`NOTICE-craft-libs`; marca ArtCraft excluida, no se usa). Sin
symphonia (MPL-2.0): feature `decode-native` solamente. Adoptados
tras conformidad medida contra FFmpeg: H.264/HEVC bit-exactos
8/10-bit 4:2:0 y 4:2:2, ProRes ±1 LSB, AAC-LC, MKV/MXF.
Desde 2026-12-28 también los encoders de entrega: features
`h264-encode` (craft-video) y `aac-encode` (craft-audio) más el
muxer ISO-BMFF de craft-media, medidos contra libx264/FFmpeg
(PSNR/SSIM/SNR, GOP, VFR, HDR SEI, roundtrip bit-exacto) antes
de entrar como preset `mp4_distribucion` y formato de «Entregar
todo»; números y límites en `crates/media-io/src/distribucion.rs`.
