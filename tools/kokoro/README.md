# EdiT Voice · backend Kokoro (au.voice / edit_voice)

Kokoro-82M int8, pesos **Apache-2.0**, ~116 MB
(`kokoro-v1.0.int8.onnx` + `voices-v1.0.bin`). Los pesos **no
viajan en el repo** ni se suben: se instalan aparte.

## Instalar el modelo

Deja los dos archivos en una de estas rutas (en este orden):

1. `$EDIT_KOKORO_DIR` / `$EDIT_VOICE_DIR`
2. `assets/kokoro/`, `modelo/kokoro/` o `kokoro/modelo/` junto al
   ejecutable o al directorio de trabajo

Dependencias Python del script: `kokoro-onnx` (MIT), `soundfile`,
`numpy`. Python a usar: `$EDIT_KOKORO_PYTHON` o `python3`.
Script alternativo: `$EDIT_KOKORO_SCRIPT`.

## Sin modelo

Nada se rechaza: `au.voice` journala el perfil igual y la
síntesis cae al **fallback por formantes declarado** en el
recibo (`backend: "fallback_formantes"`, motivo nombrado), con
la F0/velocidad/emoción/semitonos del perfil. Nunca suena otra
voz en silencio ni se finge Kokoro.

## Voz abierta

Catálogo de 20 perfiles EdiT medidos (LUMA/DOUNO/EdiT, ver
`project_catalog` → `voces`) como punto de partida. Se acepta
cualquier `catalogo_id` (también inventado), cualquier mezcla
de las 54 voces Kokoro o nombres libres con pesos, emoción y
acento en texto libre, velocidad/semitonos (acotados con ajuste
declarado) y campos extra, que se conservan en el perfil
journalado (`voz|tgt|*`, undo exacto).
