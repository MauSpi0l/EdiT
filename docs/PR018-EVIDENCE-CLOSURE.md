# PR-018 — Evidence closure
## Decision
Keep R6 production algorithms. Do not promote recent-surface recovery or R7 batching.
Native Windows and Linux tests passed in 48591913231; actual independent R1 qualification failed.
Two repetitions each of dance-twirl, parkour and bmx-trees: 94 recent witness attempts, 0 accepted, 72 embeddings in each route. No measured encoder saving.
## Recorded evidence
- [Full original CI observations](evidence/PR018-surface-r1.json): 48591913231 / job 149314785412.
- [Per-frame stage attribution](evidence/PR018-stage-attribution-r1.json): best box and mask at IoU >= .5, independently at each stage. This is not proof of same-index association.
- BMX label 1: class 0 misses all 12; best unrestricted detection is class 1 (bicycle), IoU .659 to .928. This is a diagnosis, not qualified bicycle segmentation. Existing timeline_track.py supports explicit --class-id 1; no model change needed to test.
- BMX label 2: class 0 hits 11/12, association 10/12, mask 9/12. Observed first-stage failures at frames 6 (detection), 7 (association), 4 (mask generation/publication). A best-mask statistic does not imply identity continuity.
## Follow-up diagnostic, not production promotion
providers/tracking/stage_audit_r8.py replays the same class-specific detector observations and provider masks into partition_parallel/history/baseline; separately measures same-index identity binding, selected geometry candidates prior to balanced semantic verification, accepted/bound mask, published mask, and fixed-ID quality. It opens labels after inference. BMX is a diagnosed sequence, not untouched holdout. Replay timing excludes live neural work and cannot certify end-to-end speed. The workflow stores stage-audit-r8.json as an artifact; first corrected run 48620726644 had passed syntax/Ruff preflight at closure, real evaluation pending.
## Existing and external options
Existing explicit class selection and SANDWICH association profiles are tested first; do not change thresholds or select a production winner from this diagnosed excerpt. If a genuine detection gap remains, YOLOX-Tiny is an upstream alternative with higher cost (https://github.com/Megvii-BaseDetection/YOLOX). If mask propagation remains insufficient, the pinned SAM2 upstream video predictor exposes add_new_points_or_box and propagate_in_video (https://github.com/facebookresearch/sam2/tree/2b90b9f5ceec907a1c18123530e92e794ad901a4). Neither is a new production dependency or certified solution.
## Integration
Only evidence, diagnostic harness and CI triggers enter main. Candidate Rust/Python runtime changes remain isolated in feature/pr018-surface-evidence. Professional CI now triggers on relevant main pushes. No claim of physical GPU performance, alpha qualification or generalization.
