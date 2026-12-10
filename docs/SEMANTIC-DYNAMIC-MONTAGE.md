# Semantic dynamic montage R2
Local-only orchestration: the existing FFT music map provides beats and recurring energy accents; CYGNUS thumbnails provide luma, motion and 2D contrast/color evidence; the aesthetic policy selects cut spacing, candidate footage and dynamic actions; native retime and the compositor execute chosen curves.
 
## CLI
`douno-studio aesthetic-dynamic NEW_OUTPUT_DIR REFERENCE MUSIC_OR_- PROFILE CONFIG_JSON CLIP...`
Example config:
```json
{"delivery":"tiktok","intensity":0.85,"overrides":[{"shot":0,"frame":15,"action":"freeze"}]}
```
Shot indices are zero-based in the generated montage, frame indices are local CFR30 frames. Supported overrides: hold, freeze, burst. The command produces a new package with project.json, report.json and optional native style sidecars. Move a dynamic anchor by changing the override and regenerating into a new directory. Existing journals are not modified. Use only footage and music you are authorized to edit.
 
Delivery presets are editorial suggestions, not platform limits. Target duration is reported, not forced. Contain preserves the original frame rather than claiming to identify a subject for automatic cropping. Burst cuts prefer different source assets; they do not establish shared object identity or actual camera angle.
 
## Constraints
No audio-bearing candidate clips in this reference-led mode until speech protection is available; no reused source interval; no scene-crossing candidate; bounded 120 seconds per source and ten minutes combined; no fabricated cuts without evidence; no changes to output duration when applying retime. An infeasible montage fails without publishing. The native renderer still requires supported source metadata. Source timing analysis uses CFR30, not native PTS, and does not certify physical AV sync. A saliency proxy does not establish object identity or depth.
 
## Acceptance
Run locked workspace tests and production tests with FFmpeg/ffprobe. The dynamic freeze acceptance compares actual compositor pixel hashes during a freeze and checks that a later frame differs. No physical GPU, platform-specific quality metric, or competitive performance claim is made.
