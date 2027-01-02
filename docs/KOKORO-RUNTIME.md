# Kokoro runtime y empaquetado (fase 3, 2027-01-01)

Estado medido del backend de voz `au.voice`/`edit_voice` sobre
Kokoro-82M int8 (pesos Apache-2.0). Lo que suena, lo que se
verifica y lo que falta, sin humo.

## Qué hay

- **Descubrimiento** (`crates/gen-audio/src/kokoro.rs`,
  `localizar_modelo`), en orden: `EDIT_KOKORO_DIR` /
  `EDIT_VOICE_DIR`; `assets/kokoro` (y `modelo/kokoro`,
  `kokoro/modelo`, `kokoro`) junto al ejecutable o al directorio
  de trabajo, subiendo hasta 6 niveles; datos de usuario sin
  admin (`%LOCALAPPDATA%\BY-MAUCHRYS\kokoro`,
  `~/Library/Application Support/EdiT/kokoro`,
  `$XDG_DATA_HOME/edit/kokoro`, `~/.local/share/edit/kokoro`).
- **Verificación**: manifiesto empaquetado
  `tools/kokoro/manifiesto.json`, espejo de `MANIFIESTO_KOKORO`
  en Rust (test de consistencia). Archivos medidos sobre la
  instalación real: `kokoro-v1.0.int8.onnx` 92.361.271 B
  sha256 `6e742170…f6406cb`, `voices-v1.0.bin` 28.214.398 B
  sha256 `bca610b8…f1fbf7d`. El backend verifica tamaño y
  SHA-256 en streaming (SHA-256 propio incremental, sin cargar
  92 MB en memoria) antes de ejecutar: nombre del manifiesto
  con hash distinto no se ejecuta y el fallback lo nombra; un
  `.onnx` fuera del manifiesto se usa solo declarándolo no
  verificado en el recibo (`modelo.verificado_manifiesto`).
- **Instalador**: `scripts/Install-Studio.ps1 -KokoroRoot <dir>`
  copia el componente opcional a `assets\kokoro` solo tras
  verificar tamaño+SHA-256 contra el manifiesto, y deja
  `tools\kokoro\{sintetizar.py,manifiesto.json,README.md}` junto
  al ejecutable (donde el backend busca el script). Sin
  `-KokoroRoot` la instalación es la de siempre y la voz cae al
  fallback declarado. Brecha de empaquetado: el artefacto CI
  debe incluir `tools/kokoro/` en el bundle para que esa copia
  exista (workflow fuera de este frente; sin él, `-KokoroRoot`
  falla nombrado en vez de instalar a medias).
- **G2P español mexicano propio** (`crates/gen-audio/src/g2p_kokoro.rs`):
  texto → fonemas IPA del vocabulario Kokoro es-MX (no
  peninsular): seseo, yeísmo, ɛ->e, t dental sin tʰ, tj
  diptongo, aproximantes β/ð/ɣ, diptongos j/w, acento léxico ˈ
  y números a palabras; θ/ʎ solo si el perfil pide acento
  peninsular. R/rr pesada y poderosa por defecto
  (`peso_rr=2` -> rɾ; la r sola dura igual que ɾ en Kokoro,
  medido en el catálogo externo, rɾ suma ~54 ms/vibrante; la ɾ
  de pero/caro no se toca; abierto 0/1/3+), modismos mexas
  con prosodia propia y capa `corregir_mx` sobre fonemas. El
  puente recibe `--fonemas` + pausas/peso declarados y
  **espeak-ng (GPL) no se carga**. Otros idiomas: espeak-ng
  como herramienta separada declarada, nunca empaquetada.
  Límites honestos del G2P: nombres extranjeros y excepciones
  (México, whisky) se aproximan por regla; no hay acento
  secundario ˌ ni asimilaciones finas de espeak.
- **Catálogo 57 + emociones centradas**: 20 originales +
  graves/agudas naturales (semitonos base y por mezcla) + 16
  de la fase de emociones + frescas mexicanas Citlali/Xóchitl/
  Rodrigo/Cuauhtémoc, F0 medido por tanda. 16 modos centrados
  independientes de la voz (estilo <=0.10, vel 0.94–1.06, tono
  <=±0.6 st salvo miedo/asombro +1.0, pausas moderadas,
  silencios dramática/suspenso; intensidad abierta). MCP
  abierto igual: cualquier id/mezcla/emoción/acento/peso_rr/
  modismos/pausas sin rechazar ningún tipo de voz.
- **Recibo**: `backend`, `g2p`, `modelo` (dir, archivos,
  verificado), ajustes (incl. fonemas usados), motivo de
  fallback. Degradación siempre declarada, nunca silenciosa.
- **Puente con timeout**: `EDIT_KOKORO_TIMEOUT_S` (def. 120 s);
  un proceso colgado se detiene y el fallback lo nombra.

## Brecha: inferencia ONNX nativa en Rust

No hay crate ONNX en el registro offline local (`ort`/`tract`
ausentes; `ort` además descarga binarios de onnxruntime al
compilar, lo que rompería la compilación offline y el
empaquetado). Por eso la inferencia es un **puente de proceso
local documentado**: `tools/kokoro/sintetizar.py` con
kokoro-onnx (MIT) + onnxruntime del Python del usuario
(`EDIT_KOKORO_PYTHON`). Contrato del puente: entradas
`tokens int64 [1,N]` (0 + fonemas + 0), `style float [1,256]`
(fila según nº de fonemas del vector mezclado), `speed float
[1]`; salida `audio float` 24 kHz. Ruta para cerrarla sin
romper offline: vendorizar un runtime ONNX con licencia
compatible (p. ej. tract, MIT/Apache) tras medir que ejecuta
el grafo int8 completo (operadores cuantizados incluidos) o
cargar `libonnxruntime` del usuario por FFI propio con
verificación de hash; hasta medirlo, no se afirma.

Otras brechas: Python+onnxruntime no viajan en el instalador
(el usuario los aporta o suena el fallback declarado); voces
de la mezcla ausentes en el modelo se declaran y se usa el
resto; el G2P propio no cubre otros idiomas.
