# Musical language and editorial presets

A genre is not a rule. First infer measurable audio features (tempo curve, rhythmic density, accent, regularity, dynamic range, band energy, spectral novelty, phrase length and silence); then choose editable tone. Use metadata/manual genre only as a prior. No lyrics comprehension without optional plugin. Distinguish onset, beat, downbeat, bar, phrase, section. Do not invent a beat grid for ambiguous ambient audio.

| Family | Typical structure (not guaranteed) | Editing prior |
|---|---|---|
| EDM/house/techno | regular meter, bass impact, buildup/drop | cut on phrase/drop, anticipate 1–4 beats |
| Trap/hip-hop | half/double tempo ambiguity, syncopation, vocal | 2–4 beat groups, protect vocal, favor kicks/snare |
| Reggaeton/dembow | syncopation, repetitive rhythmic pattern | accent grid, do not treat all onsets as beats |
| Pop | verse/chorus, hook and phrase changes | pace contrast by section |
| Rock/punk/metal | drums, transients, dense energy | avoid overslicing at drum fills |
| Cinematic/orchestral | rubato, swells, irregular phrase | phrase anchors and slow movement |
| Jazz | swing, rubato, odd meters | subdivision and flexible downbeat grid |
| Ambient/lo-fi | weak transients, variable tempo | silence and texture; confidence fallback |
| Regional mexicano | variable styles, 3/4 or 6/8 and others | meter hypotheses and instrumentation |
| Salsa/cumbia | clave and rhythmic layers | multi-accent cycle, phrase priority |
| Spoken word/podcast | pauses, no stable beat | protect speech; no forced rhythmic montage |
| Experimental | irregular meters, breaks and mixed tempo | manual anchors; no forced BPM |

## Presets (initial TOML)
hype 650 ms minimum, cut every 2 beats, fallback 1.8s; tranquilo 2.2s minimum, 8 beats, fallback 4.5s; cine 1.6s minimum, 4 beats, fallback 3.5s; prueba 900 ms, 4 beats, fallback 3s. Preroll 2/4/4/1 beats reserved. Next add energy-dependent beat subdivision, silence policy, dynamic min/max durations, genre priors, transition and SFX budgets. A drop does not always warrant flash; include photosensitivity limits (default no flashes).

## Evaluation
Synthetic clicks 60/90/120/180 BPM, half/double tempo, tempo ramps, 3/4, 5/4, 6/8, swing, offbeat, silence, low-quality and percussionless. Compare against annotated beat/downbeat sets, precision/recall/F1 at ±30ms plus standard ±70ms; report octave errors separately. Annotated vocal clips with music and noise; boundary recall, false protection and missed speech; never claim word detection from RMS. Motion benchmark camera shake vs object action vs strobe. Human A/B evaluation of pacing, voice preservation, color continuity, cut motivation. Do not optimize only numerical metrics.
