# EdiT Voice · backend Kokoro (au.voice / edit_voice)

Kokoro-82M int8, pesos **Apache-2.0**, ~116 MB
(`kokoro-v1.0.int8.onnx` 92.361.271 B + `voices-v1.0.bin`
28.214.398 B). Los pesos **no viajan en el repo** ni se suben:
son un componente opcional instalable aparte, con manifiesto
verificable en `manifiesto.json` (tamaño + SHA-256 por archivo,
espejo de `MANIFIESTO_KOKORO` en Rust).

## Instalar el modelo

Deja los dos archivos en una de estas rutas (en este orden de
descubrimiento del backend):

1. `$EDIT_KOKORO_DIR` / `$EDIT_VOICE_DIR`
2. `assets/kokoro/` junto al ejecutable o al directorio de trabajo
   (es donde lo deja `scripts/Install-Studio.ps1 -KokoroRoot …`,
   verificando el manifiesto antes de copiar)
3. Datos de usuario sin admin: `%LOCALAPPDATA%\BY-MAUCHRYS\kokoro`,
   `~/Library/Application Support/EdiT/kokoro`,
   `$XDG_DATA_HOME/edit/kokoro` o `~/.local/share/edit/kokoro`

Antes de ejecutar, el backend verifica tamaño y SHA-256 en
streaming: un archivo del manifiesto que no coincide **no se
ejecuta** (fallback declarado con motivo); un `.onnx` fuera del
manifiesto se usa solo declarándolo no verificado en el recibo.

Dependencias Python del puente: `kokoro-onnx` (MIT),
`onnxruntime`, `soundfile`, `numpy`. Python a usar:
`$EDIT_KOKORO_PYTHON` o `python3`. Script alternativo:
`$EDIT_KOKORO_SCRIPT`. Timeout del puente:
`$EDIT_KOKORO_TIMEOUT_S` (def. 120 s).

## G2P: español propio, sin espeak-ng

En español mexicano es-MX (no peninsular) fonemiza el G2P
propio de EdiT en Rust (`crates/gen-audio/src/g2p_kokoro.rs`:
seseo, yeísmo, ɛ->e, t dental sin tʰ, tj diptongo, β/ð/ɣ,
acento léxico, números a palabras; θ/ʎ solo si el perfil pide
acento peninsular). R/rr mexicana pesada y poderosa por
defecto (`peso_rr=2` -> rɾ en Rosa/perro/corre/tierra, la ɾ
simple de pero/caro intacta; abierto 0=ɾ, 1=r, 3=rɾɾ),
modismos mexas con prosodia propia (qué onda/órale/ándale/no
manches/qué chido/va que va/tantito/ahorita, defecto sí) y
emociones centradas (16 modos sobre cualquier voz: estilo
<=0.10, velocidad/tono/pausas suaves, silencios dramáticos;
intensidad abierta escala). El puente recibe `--fonemas` más
`--pausa-frase/--pausa-clausula/--peso-rr` declarados:
**espeak-ng (GPL) no se carga ni se empaqueta**. Para otros
idiomas espeak-ng actúa como herramienta separada del usuario,
declarada en el recibo (`g2p: espeak-ng-separado`).

## Inferencia: puente de proceso, brecha nombrada

No hay crate ONNX en el árbol offline (ort/tract no están en el
registro local y ort descarga binarios al compilar), así que la
inferencia corre como proceso local documentado
(`sintetizar.py`, kokoro-onnx MIT + onnxruntime) con recibo
JSON, timeout y degradación declarada. El runtime ONNX nativo
en Rust es la brecha abierta: ver `docs/KOKORO-RUNTIME.md`.

## Sin modelo

Nada se rechaza: `au.voice` journala el perfil igual y la
síntesis cae al **fallback por formantes declarado** en el
recibo (`backend: "fallback_formantes"`, motivo nombrado), con
la F0/velocidad/emoción/semitonos del perfil. Nunca suena otra
voz en silencio ni se finge Kokoro.

## Voz abierta mexicana: catálogo 57, R/rr pesada, modismos, emociones centradas

Catálogo de 57 perfiles EdiT medidos (LUMA/DOUNO/EdiT, ver
`project_catalog` → `voces`): 20 originales, graves/agudas
naturales (de semitonos base y medidas por mezcla: DOUNO
Ónix/Trueno/Roble, LUMA Alba/Sol/Perla/Violeta/Cielo…), 16 de
la fase de emociones (Luna/Miel/Alicia/Lirio/París/Asha/Nila/
Xiao/Yi, Adán/Eric/Daniel/Fábula/Omega/Psi/Paulista) y las
frescas mexicanas LUMA Citlali (175.8 Hz)/Xóchitl (169.0),
DOUNO Rodrigo (131.9)/Cuauhtémoc (118.2), con F0 medido en la
frase de muestra de cada tanda. Es un punto de partida: se
acepta cualquier `catalogo_id` (también inventado), cualquier
mezcla de las 54 voces Kokoro o nombres libres con pesos,
emoción centrada o libre, intensidad, peso_rr, modismos_mex,
pausas, acento en texto libre, velocidad/semitonos (acotados
con ajuste declarado) y campos extra, que se conservan en el
perfil journalado (`voz|tgt|*`, undo exacto). Ningún tipo de
voz se rechaza.
