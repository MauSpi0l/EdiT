# 2D architecture closure — R21
Status: CLOSED for architectural development; qualified experimental still-mask profile, not universal production accuracy. Date 2026-12-09.
## Immutable evidence
Benchmark commit 4941a2c202a8c6a3387aed6c7d0c5cf3a3100efb; run 48339116859, job 148428495328, success. Independent audit run 48340088845, job 148431810305, success. 26 cumulative unit tests + 4 independent audit tests. Actual coverage, balanced and positive still CLI smoke succeeded, two accepted masks each, no source edits. Artifact 16302632079, mask-report.json SHA-256 b19a163a9d4c2fc4cdaf4cc033b4074e0176ebdd94574a1ddb5cb2b53a6a7d19; dataset SHA-256 9095a9613c95586f1c7f2a327d454833d16e0f5e17e5f83d35027ffd315b48e2. The evidence report is required for the positive CLI; it is not a bundled weight or a general calibrated probability.
## Frozen decision
72 distinct photos from one dataset: 24 development, 48 evaluation (114 annotated people). Calibration preselected high_geometry, and cached raw recovery tied rather than improved the calibration F1. Frozen variant high_geometry passes every split's coverage/FP gate and aggregate precision/F1 vs R19 balanced. Independent audit agrees. Do not promote raw recovery despite its post-hoc larger recall on evaluation. Keep it as experimental, not default, to avoid holdout-driven selection. No more architecture iterations for this phase.
| Evaluation policy | TP | FP | FN | Precision | Recall | F1 |
|---|---:|---:|---:|---:|---:|---:|
| R19 coverage |106|53|8|66.67%|92.98%|77.66%|
| R19 masked |103|22|11|82.40%|90.35%|86.19%|
| R21 adaptive |104|22|10|82.54%|91.23%|86.67%|
| R20 low geometry |106|24|8|81.54%|92.98%|86.89%|
| R21 qualified high geometry |106|19|8|84.80%|92.98%|88.70%|
| R21 raw recovery (not promoted) |110|22|4|83.33%|96.49%|89.43%|
High geometry strict mask IoU .75: 99 TP,26 FP,15 FN; P79.20%, R86.84%, F1 82.85%. High box coverage 112/114 (98.25%), low 111/114; high raw-mask prompt oracle 113/114 (99.12%), low 112/114. Oracle not an automatic result. Latest unseen 12-photo group: 26/26 TP,6 FP, P81.25%, R100%, F1 89.66%. Historical editorial R17 72% Top1/85% Top8 on dependent 100 variants, not equivalent to mask metrics. Historical input reduction 23.01%, R16 fewer ranking evaluations 35.25%, R19 retry reduction 81.98% in replay. No new whole-pipeline acceleration measured here.
## Release boundaries
Qualified high geometry is explicit class 0 (person), actual still high raster only. Video uses native R17 shared low raster and certified historical coverage/balanced policies; high positive video route not promoted. Low geometry is experimental, not separately qualified by this gate. No universal 90% precision or 100% recall claim. Independent real-video annotations, arbitrary-class and editorial intent performance, fine boundary quality/export alpha, Windows physical performance remain separate validation work. No main merge. Historical code retained, MSER/Guided Filter/cross-prompt mask dedup absent from new active path.
## Continuous evaluation
providers/spatial/closure_audit.py validates count arithmetic, source/annotation SHA-256, split sizes, calibration winner, reported gate, and row totals. Run with --require-promotion; use --baseline only for identical split/image/pixel/annotation identities and frozen model. .github/workflows/spatial-closure-audit.yml independently downloads benchmark artifact, verifies workflow success, checks promotion and can compare a subsequent run to frozen baseline. No automatic retraining or threshold changes. Freeze architecture; open a regression only if evidence or integration requires it.
