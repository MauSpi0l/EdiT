# E17.4 — Shopvac-perfect

Linux, Rust 1.85.0 debug, 2026-12-12. Local combined tree of #99
(`5db9969`) and #100 (`b974365`), with the CLI help conflict reconciled
and the PFM unit correction in this change. No hardware timing claim.

The [2014 dataset specification](https://vision.middlebury.edu/stereo/data/scenes2014/)
defines the floating-point samples as disparities in pixels. Multiplying by
0.003922 before resizing left zero eligible samples. Read the sign for byte
order, flip the rows and scale horizontally once for the resized raster.

Both the direct files and the official Shopvac-perfect ZIP were exercised
independently. Both yielded 780 attempts, 661 finite references, 611 in the
1–96 px search range, 98 accepted with reference, 0.812821 px mean absolute
error and 5/98 above 2 px. Coverage was 16.04% of eligible samples. These
are diagnostic figures for this scene only. No production promotion.

Observed reference SHA-256 for disp0.pfm
`4d6cbffbf98b892d5c8f2220ed8a51f3bab8b8e779992942ffb5360603799654`.

Reproduce from the workspace root with the dependencies in editorial-e16.yml
using `cargo +1.85.0 build --locked --release -p douno-studio` then
`python scripts/e17_real_acceptance.py`. The receipt records the source
and observed hashes. If neither source works, the job must fail.
