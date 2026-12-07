# 0.7 audit and 0.8 engineering disposition

Review: actual 0.7.0 source archive, linear-render and its CLI, color, performance and FFmpeg boundaries. This is a targeted static review, not a security certification or compiled audit.

| Finding | Severity | 0.8 disposition |
|---|---|---|
| Creative grade only global; per-clip only brightness/saturation | High product limitation | Ordered per-clip and timeline-wide adjustment stacks, soft masks, qualifiers, strength and keyframes. |
| Legacy renderer can silently ignore advanced color fields | High correctness | CLI rejects styles containing new color stacks in studio-render/studio-play. Use linear-render/linear-play. |
| RGB range implicit at conversion boundary | Medium correctness | Explicit full RGB output on decode and full RGB input for export; limited Rec.709 YUV output. Independent full/limited gray test. |
| Unnecessary divisions and blending math for normal source-over | Medium performance | Direct premultiplied formula and no-op transparent path. |
| Bilinear resampling at exactly 1:1 even when unnecessary | Medium performance | Exact source sample path at equal geometry and identity transform, no active clip grade/mask. |
| Full per-pixel effects pass even if inactive | Medium performance | Skip when no global point operations are active. |
| Stable sort in tetrahedral interpolation for 3 axes | Low performance | Fixed 3-comparison stable swap network. |
| Backward seeking repeatedly opens decoder from beginning | High latency | Bounded exact preview frame cache with optional reversible byte-run compression; still decode from beginning on misses. |
| Hysteresis not fed by runtime | Medium | Actual successful scrub latency feeds EWMA and consecutive observations; returns an advisory preview size, not automatic resizing. |
| Vignette coordinate asymmetry | Low visual | Pixel-center coordinates. |
| Blur uses output-pixel radius, preview/final can differ | Medium | Open: specify spatial effect reference resolution and resampling behavior before changing legacy styles. |
| High RAM at 4K; application budget not whole-process cap | High performance | Cache only uses estimated spare app-owned budget, disabled during export. Full-frame processing remains; tile-based compositor and codec accounting pending. |
| Unvalidated GPU shader / fallback parity | High verification | Legacy CPU and experimental Vulkan routes retained; native color stack currently CPU-only; no unverified GPU claim. |
| VFR index limit, seeking from origin, external codec blocking | High performance | Kept timestamp verification. Cache mitigates repeat requests only; verified GOP index and cancellable native I/O open. |
| Color HDR, skin/subject segmentation, ICC | High product scope | SDR linear Rec.709 only; warm protection is hue/chroma heuristic, not a skin detector. |
| Missing compilation / release test execution | Critical release gate | Scripts and CI updated, not run. No compiled deliverable claimed. |

Other open issues: FFmpeg conversion/codec buffering and per-frame metadata trust; edit lists/rotation/SAR/field order; asset changes within preview sessions can stale-cache (restart session after replacing media); style is a sidecar, not yet persisted as timeline commands; output codec and formats remain external; no native GUI/interactive A/V transport. All existing paths remain in the cumulative workspace.
