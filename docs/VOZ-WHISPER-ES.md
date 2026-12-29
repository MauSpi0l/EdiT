# Voz a texto en español: Whisper existente + complemento propio

Orden de Mau (2026-12-29): usar lo que ya existe de Whisper, sobre
todo por el español, y complementarlo. Texto desde el audio del
video, sin que la persona dé el texto.

## Ruta elegida y por qué

| Ruta | Licencia | Veredicto |
|---|---|---|
| whisper.cpp (`whisper-cli`) + modelo ggml base multilingüe | MIT código y pesos | **Elegida**: ya estaba integrada como proveedor opcional (`speech/` junto al binario), modelo fijado por SHA-256, offline, CPU |
| whisper-rs (bindings Rust a whisper.cpp) | Unlicense; whisper.cpp MIT | Compatible, pero enlaza C++ en el binario principal; se prefiere proveedor externo opcional para que el editor no dependa de IA ni de C++ |
| Puerto Rust propio del transformer | MIT pesos | No: varias sesiones y paridad por demostrar; usar lo existente fue la orden |

Modelo: `ggml-base.bin` multilingüe, 142 MiB en disco, ~388 MB RAM
de referencia, artefacto aparte en `speech/` junto al binario,
nunca en el repo. El `.en` no sirve para español. Tiny (75 MiB)
queda como modelo ligero opcional. Hash fijado en
`rhythm::proveedor_voz`; si falta o no casa, abstención nombrada:
«Instala el paquete de voz local de Studio».

Descarga exacta cuando se empaque (no ejecutada aquí: 142 MiB):
`https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin`
junto a `whisper-cli` de whisper.cpp, verificando el SHA-256 fijado.

## Complemento propio (Rust, determinista, sin IA)

- Conversión de la mezcla del editor (float32 estéreo 48 kHz) a
  mono PCM16 16 kHz propia (`convertir_voz_16k`): esta ruta ya no
  invoca FFmpeg.
- Alineación palabra a palabra dentro de tramos de voz medidos
  (`alinear_texto_voz`, ya existente).
- Cues por programación dinámica (`segmentar_cues_dp`): coste de
  lectura con duración ≤7 s, ≤84 caracteres, CPS objetivo 17,
  premio a pausa y puntuación. Nunca parte una palabra.
- Turnos deterministas: pausa ≥1,2 s abre turno nuevo para
  revisión; no afirma identidad de hablante.
- QC de exactitud: `tasa_error_palabras` (WER Levenshtein con
  normalización española) para medir contra referencia.
- Superficie: menú Sonido → «Transcribir voz a texto», idioma
  Español por defecto en la UI, vocabulario opcional, revisión en
  Subtítulos y journal de pista de subtítulos con undo existente.

## Evidencia y frontera

- Muestra sintética es-MX previa (docs/E31-E34.md): Base con
  vocabulario recuperó «arco iris», mantuvo error «botas» por
  «gotas». WER con hablantes reales: pendiente de material de Mau.
- Sin paquete `speech/` instalado aquí no se midió latencia ni
  memoria reales del modelo en esta máquina; cifras de arriba son
  de referencia del proyecto, no medición propia.
- El camino crítico sigue sin IA: sin proveedor, todo lo demás
  funciona y la transcripción se abstiene nombrándolo.
