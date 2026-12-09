# FilmCraft geometry adaptation
Source: https://github.com/storytold/filmcraft/blob/9e131cf131a3878d73ef3a853f2ff788e5f2a9c3/crates/project/src/mask.rs
Adapted quarter-circle constant, smooth vertex convention and four-vertex ellipse construction under MIT. See LICENSE-MIT. No assets, trademark, compositor or runtime copied. The new normalized BezierMask adapter samples eight points per segment, rejects malformed/self-intersecting key polygons, and reuses existing Roto and mask-layers package. No guarantee of adaptive flattening tolerance or intermediate keyframe topology yet.
