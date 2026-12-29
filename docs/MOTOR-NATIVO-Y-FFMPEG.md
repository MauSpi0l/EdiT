# Motor nativo y FFmpeg: qué sustituye hoy, qué no y por qué

Respuesta corta a «¿el motor ya no depende de FFmpeg?»: **no todavía
como producto general, sí en una ruta completa y seleccionable**.
Con material en el perfil nativo (Y4M + WAV PCM) EdiT importa,
analiza y exporta sin invocar FFmpeg ni ffprobe. Con material de
cámara típico (MP4/MOV H.264/HEVC + AAC) la decodificación, el mux
de entrega y varias mediciones siguen siendo de FFmpeg. Este
documento es el mapa verificado por código y pruebas, no una
promesa: cada fila dice el motor, el límite exacto y el motivo.

## Contrato de selección (nuevo, único)

Vocabulario en todas las superficies: `auto | nativo | ffmpeg |
craft` (alias históricos `native | external` siguen aceptados).

- Pedir un motor concreto **nunca cae en silencio a otro**: si no
  puede con la operación y el material, devuelve **abstención con
  motivo** y no crea ni sustituye nada.
- `auto` es **el motor nuestro por defecto: la persona no elige**.
  Resuelve NATIVO primero siempre que el nativo cubra
  material×operación con paridad; FFmpeg solo trabaja como
  **excepción declarada** (`Decision.excepcion=true`, motivo visible
  en panel/CLI/JSON) en la frontera donde el nativo aún no llega.
  Pedir FFmpeg explícitamente no es excepción: es la solicitud.
- Craft es **opt-in explícito** (`DOUNO_CRAFT_MEDIA`, ruta absoluta
  local) y jamás entra en `auto`.
- La capacidad nativa se decide **por contenido y validación de
  perfil**, no por extensión.

Superficies donde se selecciona hoy:

| Superficie | Cómo |
|---|---|
| CLI lectura | `douno motor --in <archivo> --motor auto\|nativo\|ffmpeg\|craft --op probe\|audio\|gris` → JSON con motor, motivo y medición |
| CLI montaje/export | `douno autocut\|init\|render --backend auto\|nativo\|ffmpeg\|craft --out salida.y4m\|salida.mp4`; en nativo además `render --grade-json grade.json --lut-cube look.cube --subtitulos pista.srt --formatos-subtitulos srt,vtt,ttml` (pedirlos con ffmpeg se abstiene) |
| Librería | `douno_media_io::motor::{decidir, probe_nativo, audio_mono48, gris5, audio_estereo48, video_rgb}`, `probe_con_decision`/`audio_con_decision`, `douno_export::Backend::{select, decidir}` |
| Studio/panel | Selector «Motor de medios» en el inspector (sección Movimiento, sobre el Panel VFX): `auto|nativo|ffmpeg|craft` journalado como clase única `motor` (motivos → digest → commit → undo/redo; sin registro se muestra `auto` declarado). Bajo el selector, filas por material de la secuencia y operación (probe/audio/gris/exportar `.y4m`/`.mp4`) con el motor que trabajaría o la abstención y su motivo, decididas por `motor::decidir` + `Backend::select` sin lógica duplicada; material no localizado se declara como tal. CLI: `panel-op SOLICITUD.json` con `{"id":"motor:selector","clase":"motor","payload":{"solicitud":"nativo"}}` + `primitivas-preview/commit`, y `panel-motor JOURNAL` (vista JSON de solo lectura). El compositor `Nativo` (linear-render) sigue siendo para Y4M estricto; la decodificación de cámara y la entrega MP4 (máster y distribución comprimida) ya son del motor propio (ver mapa). |

Implementación: `crates/media-io/src/motor.rs` (decisión, probe,
audio, gris), `crates/export/src/lib.rs` (`Backend::select` con
abstenciones), `crates/export/src/native.rs` (compositor Y4M +
mezclador determinista voz/música), `crates/cli/src/main.rs`
(comando `motor`). Pruebas de mezcla sin FFmpeg:
`cargo test -p douno-export --test motor_nativo_mezcla`.

## Mapa por operación

| Operación | Nativo | FFmpeg | Craft | Estado |
|---|---|---|---|---|
| Probe Y4M/WAV | ✅ completo (duración, geometría, fps, cuadros, canales) | ✅ | — sin contrato | Nativo por defecto en `auto`; `probe()` ya no llama ffprobe para Y4M/WAV |
| Probe MP4/MOV (ISO-BMFF) | ⚠️ solo cabecera `moov/mvhd`: duración y nº de pistas, códecs sin tocar, declarado `solo_cabecera` | ✅ completo | — | El probe nativo **no** afirma qué lleva cada pista |
| Probe otros contenedores | ❌ abstención (solo firma por `filmcraft_sniff`) | ✅ | — | MKV/WebM/AVI/MXF…: ffprobe |
| Audio mono 48 kHz p/ análisis | ✅ WAV PCM16 mono/estéreo y PCM24 estéreo, exacto; PCM16 también en flujo con memoria acotada (`wav_mono48_streaming`) | ✅ cualquier códec, con resampleo | ✅ opt-in, contrato `audio-mono48` | Downmix con convenciones distintas (ver paridad) |
| Gris 96×54 a 5 fps p/ movimiento | ✅ Y4M, plano luma crudo, por filas en flujo (`gray_streaming`, memoria acotada) | ✅ cualquier video | ❌ sin contrato | Rango luma distinto (ver paridad) |
| Decodificar video p/ preview/compositor | ✅ Y4M estricto C420jpeg 709 limitado asumido (`provider::NativeReader`) | ✅ resto (incl. GPU hwaccel calificado) | ⚠️ fotograma preview opt-in, nunca proof/export | Studio `Nativo` ≠ sin FFmpeg si el material no es Y4M |
| Exportar timeline | ✅ Y4M + WAV sidecar con mezcla de pistas WAV (voz + música, ducking, limitador), color grade/LUT y sidecars de subtítulos SRT/VTT/TTML; `auto`→`.mp4` = MP4 de distribución comprimido propio (H.264/AAC medidos 2026-12-28), nativo→`.mp4` = MP4 máster sin comprimir | ✅ MP4 MPEG-4/H.264 + AAC solo si se pide explícitamente, mezcla, ducking, limitador, LUT, subtítulos `mov_text` | ❌ sin contrato de export/mux | craft→export se abstiene con motivo; sin fallback silencioso |
| Entrega con preset + QC | ✅ presets propios máster Y4M+WAV / MP4 máster raw+PCM / PNG+WAV / MP4 de distribución H.264+AAC con loudness propio y QC reparseado+hash (distribución: re-decodificación completa) (`entrega_preset`, `entrega_unificada`) | ✅ render + loudnorm + ffprobe QC (presets de destino de `entrega.rs`, aún FFmpeg) | ❌ | En el editor se presenta como función de entrega profesional; el motor queda detrás |
| Loudness (medición) | ❌ (hay medidores propios en studio, pero la entrega usa `loudnorm`) | ✅ | ❌ | Migrar = certificar medidor propio contra BS.1770 |
| HDR conform/entrega | ❌ | ✅ libx265/zscale | ❌ | — |
| Conform/proxies/VFR/preflight de formatos | ❌ (índice temporal reutiliza, no decodifica) | ✅ | ⚠️ sesión/canal opt-in | `format_router` es preflight FFmpeg declarado |
| H.264 nativo (sintaxis) | ⚠️ piezas: NAL/RBSP, SPS/PPS, CAVLC, transformada inversa, slice I_PCM restringido, tracks ISO-BMFF | ✅ decodificador completo | ✅ puente externo (ver abajo) | **No es un decodificador H.264**: sin CABAC completo, inter-predicción ni reconstrucción general |
| Windows Media Foundation | ⚠️ opt-in `feature=native-mf`, solo Windows: source reader D3D11 + encode AVC NV12, sin llamador en el producto hoy | — | — | No seleccionado por Studio/export; no certificado en físico |

## Mapa por formato/códec

| Material | Nativo hoy | Qué falta y por qué |
|---|---|---|
| Y4M progresivo, ≤8K, <30 min: base 8-bit C420/C420jpeg y extendido C422/C420p10/C422p10 con conform propio declarado al canónico 8-bit 4:2:0 (importar, analizar, exportar; salida también en perfil extendido) | Probe, gris, decode, export | Croma 4:4:4, mono, 12/14/16-bit, entrelazado, PAR≠1:1, rango completo declarado, dimensiones impares: fuera de perfil, abstención nombrada |
| WAV PCM16 48 kHz mono/estéreo | Probe, audio exacto, sidecar export | — |
| WAV PCM16 8/16/22,05/32/44,1/88,2/96 kHz mono/estéreo | Probe (duración a 48 kHz), audio y export con conform propio sinc-Blackman (anti-alias al bajar; 44,1 byte a byte histórico) | Otros rates y bit depths: abstención en vez de resampleo silencioso |
| WAV PCM24 estéreo 48 kHz | Probe, audio exacto (nuevo en la ruta `motor`), loop/seek | Mono/multicanal PCM24: no |
| MP4/MOV/M4A (ISO-BMFF) | Firma + cabecera `mvhd` + metadata de pistas | Decodificar H.264/HEVC/AAC: faltan CABAC/inter/reconstrucción y decodificador AAC propios; es el trabajo grande, no un interruptor |
| MKV/WebM/AVI/MXF/TS/Ogg/FLAC/MP3… | Solo firma (`filmcraft_sniff`) | Sin demuxer/decodificador nativo; FFmpeg o Craft |
| Imágenes (PNG/JPEG) | PNG: decoder propio con inflate completo (Adam7 se abstiene nombrado) y encoder stored; JPEG: decoder propio Huffman baseline/progresivo 8-bit, gris y 4:4:4/4:2:2/4:2:0/4:1:1, reinicio, IDCT propio; ambos en probe/gris/RGB/proxy de foto | JPEG aritmético/sin pérdida/12-bit/CMYK y PNG Adam7: abstención exacta con ruta de cierre |
| Salida MP4 | ⚠️ máster sin comprimir propio: muxer ISO-BMFF `raw ` RGB24 + `sowt` PCM16, parser QC propio, ffprobe lo lee exacto | H.264/AAC comprimido ✅ | Sin encoder H.264/AAC propio; el máster no es formato de distribución (tamaño) |
| Salida Y4M+WAV | ✅ exacta, sin pérdida | No es formato de entrega al público: es máster/intercambio |

## Conform Y4M extendido (10-bit / 4:2:2, 2026-12-28)

Perfil extendido declarado (`PerfilY4m` en `media-io/native.rs`):
`C422`, `C420p10`, `C422p10` progresivos, rango limitado BT.709
asumido como en el base. Todo lector entrega el fotograma canónico
del editor (8-bit 4:2:0 centrado); el conform vive en `Y4m` y lo
heredan importar (provider/panel), analizar (gris/probe/RGB) y
exportar (render nativo). La salida nativa puede escribirse en
perfil extendido (`OpcionesNativas.perfil_salida`, CLI
`--perfil-salida base|color-detallado|profundidad-alta|color-y-profundidad`);
sin pedirlo, la salida es byte a byte la histórica.

Conversión y paridad medida (pruebas en `native::tests`, sintético
determinista):
- 10→8 bit `(v+2)>>2` con clamp a 255: barrido completo
  0..=1023, error máximo 0 frente a `round(v/4)` acotado; anclas
  de rango limitado exactas (64↔16, 940↔235, 512↔128, 960↔240).
- 4:2:2→4:2:0: croma co-sitiado a la izquierda/por fila →
  centrado, filtro horizontal [3,1]/4 y vertical [1,1]/2 en la
  profundidad de origen, borde replicado. Contra referencia
  flotante de siting: error máximo 0,25 niveles (8-bit) y 0,5
  (10-bit).
- Ida/vuelta canónico→extendido→canónico: base y `C420p10`
  exactos (0); 4:2:2 error máximo 51 niveles de croma en patrón
  adversario alternante (suavizado del filtro, declarado: la
  expansión replica filas y no inventa detalle).
  10-bit→canónico→10-bit: ≤3 niveles de 10-bit (cuantización).
- Abstenciones nombradas: `C444`, `Cmono`, `C420p12` y demás
  etiquetas fuera de perfil, `XCOLORRANGE=FULL`, dimensiones
  impares y muestras de 10-bit >1023 al leer. Nada se
  reinterpreta en silencio.

Límite honesto: el trabajo interno sigue en 8-bit 4:2:0; el
perfil extendido amplía qué material entra y sale sin FFmpeg, no
la profundidad del compositor (HDR sigue fuera).

## Paridad medida contra FFmpeg (sintético determinista)

Pruebas `#[ignore]` (requieren FFmpeg, como el resto del repo),
ejecutadas el 2026-12-28 con FFmpeg 9.1:

```
cargo test -p douno-media-io --test motor_paridad -- --ignored --nocapture
cargo test -p douno-export   --test motor_paridad_export -- --ignored --nocapture
```

| Medición | Resultado | Lectura |
|---|---|---|
| Audio mono48, WAV estéreo 1 s (440/220 Hz) | 48000 = 48000 muestras; tras el factor declarado, máx. dif. 6·10⁻⁸, MAE 1·10⁻⁸ | **Convenciones de downmix distintas**: nativo promedia `(L+R)/2`; FFmpeg rematrix usa `(L+R)/√2` = √2× el promedio (verificado con constantes: L=R=0,5 → nativo 0,5, FFmpeg 0,7071). Sin declarar el factor, la «diferencia» cruda llega a 0,18: no es error, es otra convención. Quien compare niveles entre rutas debe aplicar √2. |
| Gris5, Y4M 96×54 2 s | 51840 = 51840 bytes (10 fotogramas); MAE crudo 6,31/255, máx. 21; tras conversión de rango MAE 1,00/255 | **Rango luma distinto**: nativo devuelve el plano crudo; FFmpeg expande limitado→completo `clamp((y−16)·255/219)` (constantes: 30→16, 128→130, 240→255). Ojo: EdiT escribe `C420jpeg` con luma estilo limitado (negro=16); la etiqueta dice jpeg/completo y la convención interna es limitado. El análisis de movimiento ve brillos/diferencias ~16 % mayores por la ruta FFmpeg. Unificar etiqueta o conversión es decisión pendiente, aquí solo queda medida y declarada. |
| Probe duración WAV/Y4M | dif. 0 muestras contra ffprobe | Exacto |
| Probe MP4 solo-cabecera | 96000 = 96000 muestras en el sintético | `mvhd` declara el contenedor; con AAC real el priming puede mover la duración decodificada ~10–25 ms: por eso `solo_cabecera` viaja en el resultado |
| MP4 H.264/AAC, audio pedido nativo | Abstención con motivo; `auto`→FFmpeg, 96000 muestras | Sin fallback silencioso |
| Export mismo proyecto 320×180, 60 cuadros | Nativo: 60 cuadros, 96000 muestras exactas. FFmpeg MP4: 60 cuadros, 2,0000 s, MPEG-4/AAC | QC de cuadros/geometría/duración a la par |
| Export luma cuadro 30 | MAE 5,96/255 | Pérdida MPEG-4 q3, declarada; el nativo es el exacto |
| Export audio | Correlación 1,00000; razón RMS 1,3396; priming AAC alineado 1200 muestras | Nominal 0,9·√2=1,273 (`volume=0.9` de la ruta FFmpeg × downmix √2); el resto es AAC/limitador. Sin clips de audio la ruta nativa no aplica ganancia: sidecar = música tal cual recortada/rellenada |
| Mezcla nativa voz+música (nuevo) | RMS por ventana nativo [0,2545 solo música, 0,3566 con voz, 0,2406 recuperación] vs FFmpeg [0,3789, 0,3743, 0,3789]; razones [1,49, 1,05, 1,58] | Misma receta (música ×0,9, sidechain umbral 0,025 ratio 8 ataque 15 ms release 250 ms, limitador 0,95). La razón no es un único factor: la música estéreo L=R se infla √2 en el downmix de FFmpeg y la voz mono duplicada conserva nivel en ambas. Residual de música bajo la voz despejado por energía: nativo 0,183 vs FFmpeg 0,324 — el detector de pico nativo atenúa más que el RMS de FFmpeg con los mismos parámetros, y su release recupera más lento (0,2406 vs 0,2545 a 0,5–0,9 s tras la voz; FFmpeg ya recuperó). Diferencia medida y declarada, no igualdad |

| Color LUT en salida nativa (nuevo) | LUT identidad ida/vuelta 709: MAE 0,0000/255, máx 0 (en gama; fuera de gama el cubo recorta al dominio, como `lut3d`). Composición grade 33³ + LUT creativa vs aplicar en serie: MAE 0. Contra FFmpeg `lut3d` misma LUT/cuadro: MAE 1,524/255, máx 10 | **Matriz distinta declarada**: nativo convierte YUV↔RGB BT.709 limitado (convención del perfil); FFmpeg sin etiquetas usa el defecto swscale BT.601 limitado. Grade horneado y orden grade→LUT son los mismos de la ruta de entrega; muestreo tetraédrico en ambos |
| Subtítulos en salida nativa (nuevo) | Sidecars SRT/VTT/TTML generados por el motor propio desde los cues del documento, reimportados con el parser del editor: mismos tiempos/texto; E2E journal pista con digest→undo/redo exacto→entrega nativa→reimporte igual a la exportación del journal | Cues no alineados al milisegundo, fuera de la línea de tiempo o solapados: abstención nombrando el cue, sin recorte ni redondeo silencioso |
| Resampleo 44,1→48 kHz (nuevo) | Seno 440 Hz vs referencia matemática: MAE 0,333 LSB, máx 1,145; 15 kHz pico 26214 exacto; constante interior exacta. Contra FFmpeg `aresample=48000`: MAE 0,055 LSB, desplazamiento 0, 48000=48000 muestras | Sinc Blackman radio 64, silencio de borde declarado (~1,45 ms). Solo 44,1→48; otros rates se abstienen |

Además, humo de superficie con FFmpeg saboteado en el entorno
(`DOUNO_FFMPEG=/nonexistent DOUNO_FFPROBE=/nonexistent`):
`motor --motor nativo --op audio|gris|probe` sobre WAV/Y4M responde
completo, y sobre MP4 se abstiene (audio) o declara
`solo_cabecera` (probe). Es decir: la ruta nativa no invoca el
proveedor ni «por si acaso».

## Qué sustituye hoy, en una frase por ruta

- **Ruta nativa completa sin FFmpeg**: clips Y4M + música y pistas
  de audio WAV PCM → probe, análisis de audio/movimiento, montaje
  (`autocut --backend nativo`) y export Y4M+WAV con mezcla voz +
  música (ducking sidechain y limitador 0,95, misma receta que la
  ruta FFmpeg; paridad medida arriba), color grade/LUT y sidecars
  de subtítulos SRT/VTT/TTML. Sin clips de audio el sidecar sigue
  siendo la música exacta sin ganancia. Límites: la voz debe ser
  pista WAV PCM16 44,1/48 kHz mono/estéreo (audio embebido en
  Y4M/MP4 o códec: abstención con motivo antes de crear archivos,
  nunca omisión silenciosa), <30 min.
- **Ruta FFmpeg (producto general)**: todo lo demás, en especial
  material de cámara y entrega MP4 con QC.
- **Craft**: puente externo opt-in (`tools/craft-media-bridge`,
  workspace aparte con dependencias git de craft-libs; no es
  miembro del workspace ni se compila por defecto). Contrato hoy:
  audio mono48 y fotograma preview. Sin binario configurado se
  abstiene; no sustituye a FFmpeg en probe/gris/export.

## Inventario de rutas FFmpeg directas (2026-12-28, frente motor A)

Reenrutadas por el contrato `motor::decidir` en esta fase (nativo
primero, FFmpeg solo excepción declarada):

| Ruta | Antes | Ahora |
|---|---|---|
| `media-io::probe` / `audio_with` | nativo parcial, caída silenciosa a ffprobe/FFmpeg | `probe_con_decision`/`audio_con_decision`: decisión + `excepcion` visibles; Craft opt-in declarado |
| `preview::build_proxy` | FFmpeg siempre, incluso Y4M | Y4M en perfil: proxy nativo (remuestreo + letterbox vecino, geometría/fps/duración verificados igual); resto excepción `ProxyPreview` |
| `corrientes_medir` sondeo/vídeo/audio | ffprobe + FFmpeg siempre | Y4M: sondeo y RGB nativos; WAV: estéreo nativo exacto con el mismo acumulador de medición; resto excepción |
| CLI `grade-match` `read_rgb` | FFmpeg siempre | Y4M nativo primer fotograma; imagen/MP4 excepción (sin decodificador de imagen nativo) |
| Exportación `auto` | por extensión, sin motivo | `Backend::decidir`: `.y4m` nativo por defecto, `.mp4` excepción declarada de mux |
| Panel «Motor de medios» | motivo en texto | `fila.excepcion` estructurado, inspector marca «excepción declarada», vista `por_defecto=nativo` + conteo |

Restantes directas, con motivo (frontera declarada, no silencio):

| Ruta | Motivo de seguir FFmpeg |
|---|---|
| `export::render_interno`, `export::studio::graph`, `cli::advanced playback`, `linear-render::transport` | Grafo de mezcla/composición + encode MP4 H.264/AAC: sin encoder/muxer propios (migración paso 3–5) |
| `export::entrega` (preset + loudnorm + QC) | Loudness BS.1770 certificado y QC ffprobe: medidor propio sin certificar (paso 6) |
| `linear-render::{source, hdr_delivery, mastering}`, `media-io::{vfr, gpu_decode, format_router}` | Decodificación cámara/HDR/VFR/conform: sin decodificador H.264/HEVC/AAC propio completo (paso 4) |
| `studio-runtime::Runner::probe/ff` y llamadores (aesthetic, dialogue, separación…) | Necesitan streams/códecs detallados que el probe nativo de cabecera no afirma; sintetizarlos sería inventar |
| `cli::audio_studio` (sync 8 kHz, alineado 192 kHz) | Resampleo/asetrate sin resampleador nativo certificado (paso 2) |
| `export::studio::probe_gpu`, `mastering::verify_cleanup` | Sondas del propio proveedor (Vulkan/latencia de filtro): miden FFmpeg, no material |
| `linear-render/examples/native_ingest_r12` | Referencia independiente contra la que se mide el nativo: debe seguir siendo FFmpeg |


## Migración para dejar de depender de FFmpeg (orden honesto)

1. **Superficie** ✅ (2026-12-28): selector en el inspector +
   `auto` = el nuestro por defecto con excepción declarada
   estructurada; rutas internas de mayor valor reenrutadas por el
   contrato (ver inventario arriba). Restan las fronteras con
   motivo: encode/mux MP4, loudnorm/QC, decodificación cámara/HDR,
   conform, resampleo y probes de streams detallados.
2. **Conform nativo de entrada**: WAV 44,1 kHz ✅ (resampleador
   propio medido contra FFmpeg, ver paridad) y Y4M 10-bit/4:2:2 ✅
   (perfil extendido C422/C420p10/C422p10 con conform propio al
   canónico, ver «Conform Y4M extendido»); quedan otros rates WAV.
## Banco de escalabilidad 1×/10× (2026-12-28, frente C)

Material sintético determinista: Y4M 320×180@30 + WAV PCM16 estéreo
48 kHz, 2 s (1×) y 20 s (10×), más Y4M 1280×720 de 2 s para coste
por píxel. Cada operación corre en su propio proceso
(`cargo run -p douno-media-io --example escala_motor -- generar
<dir>` y luego `<op> <escala> <dir>`), mejor de 3 repeticiones,
pico RSS del proceso (`VmHWM`). Números en **debug y con la VM
cargada por otros frentes**: valen los ratios y la memoria, no son
cifras de release. El tiempo del ejemplo incluye un checksum por
muestra/byte (equivalencia entre rutas); las gates de tiempo sin
checksum están en `crates/media-io/tests/escala_motor_nativo.rs` y
`mezcla_escala_voces` (ignoradas por caras, ejecutadas aparte en
verde: salidas exactamente 10×, flujo == API entera bit a bit,
bloques acotados, ratio ≤15).

| Operación | 1× | 10× | Ratio | Pico RSS 1×→10× | Memoria de la ruta |
|---|---|---|---|---|---|
| probe Y4M+WAV | 0,18 ms | 1,73 ms | 9,6 | 2,7→2,7 MiB | índice 8 B/fotograma |
| audio mono48 `Vec` | 5,10 ms | 104,4 ms | 20,5¹ | 3,0→6,4 MiB | salida entera 4 B/muestra |
| audio mono48 en flujo | 5,02 ms | 108,7 ms¹ | —¹ | **2,6→2,6 MiB** | bloque ≤4096 muestras (16 KiB) |
| gris5 `Vec` | 2,57 ms | 22,6 ms | 8,8 | 2,8→3,2 MiB | salida 5184 B/fotograma a 5 fps + 1 fila |
| gris5 en flujo | 1,96 ms | 20,8 ms | 10,6 | **2,6→2,7 MiB** | 1 fila fuente + 5184 B |
| gris5 720p `Vec`/flujo | 2,48 / 2,35 ms | — | — | 2,7 / 2,7 MiB | antes: fotograma completo residente |
| mezcla voz+música 10 s, 64 voces secuenciales vs 1 | 124 ms | ratio **0,94** | — | salida entera² | O(muestras × voces activas) |

¹ El tiempo del ejemplo incluye el checksum por muestra, que
domina en debug; la gate sin checksum mide audio en flujo
1 s→10 s: 2,61→26,17 ms, **ratio 10,0**, y gris ratio 10,3. La API
`Vec` de audio paga además fallos de página al materializar la
salida (ratio ~16–20 medido): es coste de su contrato, declarado,
y la ruta de escala es el flujo.
² La mezcla aún materializa la salida (4 B/muestra estéreo) y lee
música/voces enteras con `read_wav`: a 30 min son ~346 MB por
pista. Es el siguiente hueco de memoria, no está cerrado.

DPM: cada operación completa pide 1 decisión humana (elegir
motor/salida; `auto` decide el resto), así que DPM = 1/minutos de
material: 30,0 a 1× (2 s) y 3,0 a 10× (20 s). Las decisiones no
crecen con la escala; el DPM cae 10×.

### Cuellos cerrados con antes/después (checksums idénticos)

- **Mezcla O(muestras × voces) → O(muestras × activas)**: barrido
  de voces activas ordenado por índice original (la suma f64 va en
  el mismo orden; salida idéntica muestra a muestra). Ratio
  64 voces secuenciales vs 1: **2,84 → 0,94**.
- **Gris con fotograma fuente completo → por filas**:
  `gray_streaming`/`gray96x54_at` leen solo las 54 filas luma
  necesarias. Memoria 1,5·W·H → W + 5184 B (a 8K, ~50 MB → ~13 KB).
  720p: 6,85 → 2,48 ms y RSS 4,0 → 2,7 MiB. A 320×180 es algo más
  lento que antes (1,64 → 2,57 ms, 54 seeks): se paga en pequeño,
  se gana en grande y en memoria siempre. Con H ≤ 36 se lee el
  fotograma de una vez. `gray()` pasa por el flujo, salida idéntica
  (probado contra el muestreo histórico en 5 geometrías).
- **Audio en flujo + conversión directa**: `wav_mono48_streaming`
  entrega bloques de ≤4096 muestras con memoria acotada (la API
  `Vec` cuesta 4 B/muestra; 30 min = 345 MB) y la conversión pasó
  de cadena de iteradores a bucle directo por canales, misma
  aritmética exacta: gate 1 s/10 s de 7,94→109,86 ms (ratio 13,8)
  a 2,61→26,17 ms (ratio 10,0); audio `Vec` 2 s/20 s de
  16→210 ms a 5,1→104 ms.

## Mapa vivo de completitud (medido por enumeración, 2026-12-28)

Método, para que el porcentaje sea reproducible y no inflado: cada
operación enumera sus subcapacidades; ✓ = 1 (nativo completo),
◐ = 0,5 (solo dentro del perfil Y4M/WAV, o existe en Rust
—compositor `linear-render`/studio— pero no llega a la salida
nativa seleccionable), ✗ = 0 (frontera FFmpeg/Craft o inexistente).
El % es sobre material general; en perfil la ruta es completa
salvo lo marcado.

| Operación | Subcapacidades (✓/◐/✗) | Nativo |
|---|---|---|
| Importar (15 formatos) | Y4M✓ WAV16✓ WAV24✓ MP4✓ MOV✓ M4A✓ MKV✓ WebM✓ (VP8/VP9/AV1+Opus) AVI✓ MXF✓ (MPEG-2/DNx medidos) TS✓ MP3✓ FLAC✓ PNG✓ JPEG✓ (foto probe/gris/RGB/proxy, paridad medida) | **15/15 = 100 %** (reconocimiento universal 36/36, corpus 29 casos exactos 2026-12-28) |
| Analizar (8) | probe✓ (completo también en cámara MP4/MOV/MKV/MXF) audio48◐ gris5◐ voz/silencio◐ movimiento◐ waveform/picos◐ loudness BS.1770◐ (medidor propio en salida nativa, Δ0,04 LU vs ebur128; sin superficie de análisis) preflight/VFR✗ | **4/8 = 50 %** |
| Editar en salida nativa (10) | cortes✓ orden/segmentos✓ huecos✓ escala/letterbox✓ draft✓ mezcla✓ (en flujo, entradas WAV 48 kHz en flujo) transiciones✓ (fundido cruzado) VFX/motion✓ (keying/máscara/sólido-blend journalados) títulos✓ (quemados, barra baja) velocidad/τ✓ (Ramp exacto + WSOLA) | **10/10 = 100 %** (en perfil; fuera, 0) |
| Color (6) | LUT✓ corrección✓ (grade+LUT en salida nativa) scopes◐ espacio 709 asumido◐ HDR conform◐ HDR entrega✓ (HDR10 PQ nativo con metadata medida 2026-12-28) | **3/6 = 50 %** |
| Audio (9) | música exacta✓ voz WAV✓ ducking✓ limitador✓ limpieza✓ (cadena del editor en la mezcla final, antes de loudness) loudnorm✓ (BS.1770+true-peak propio, ganancia lineal con abstención) resampleo✓ (8–96 kHz del perfil →48 propio) códecs AAC✓/MP3·FLAC✗◐ multicanal>2✗ | **7,5/9 = 83 %** |
| Subtítulos (6) | sidecar SRT✓ VTT✓ TTML✓ quemados✓ (cues en su ventana, barra baja) `mov_text`✗ integrados en export nativo✓ | **5/6 = 83 %** |
| Exportar por formato (9) | Y4M+WAV✓ WAV solo✓ (formato propio con QC en la entrega unificada) MP4✓ (máster raw+PCM y distribución H.264/AAC propia medida 2026-12-28: CRF23 720p 43,77 dB/SSIM 0,9936 a 3640 kbps vs libx264 44,59/0,9956 a ~3050; CBR2500 40,63 vs 42,85; AAC 160k SNR 45,7 vs 51,9 dB; roundtrip bit-exacto FFmpeg↔propio) MOV✓ MKV✓ WebM✓ (VP9+Opus propio) GIF✓ HDR10✓ secuencia PNG✓ preset+QC✓ | **9/9 = 100 %** |

Media simple sin ponderar: **≈81 %** sobre material general (100+50+100+50+83+83+100 = 566/7 ≈ 80,9 %; importar universal+JPEG y exportar 9/9 con WebM/HDR10, 2026-12-28). En
perfil Y4M + WAV la ruta importar→analizar→editar→exportar es
completa sin FFmpeg, incluido color grade/LUT, sidecars de
subtítulos, resampleo 44,1→48 y —desde el bloque 13:00 del
2026-12-28— VFX/motion journalados (keying/máscara/sólido con
blend), velocidad/τ (Ramp exacto en vídeo + WSOLA en la voz,
duración declarada en el informe), limpieza de audio en la mezcla
final antes de loudness y lector WAV 48 kHz en flujo para las
entradas (44,1 kHz sigue materializado, declarado). Orden de
composición declarado: segmento con su estabilización por clip →
transición journalada o fundido de entrega (ambos a la vez se
abstiene) → VFX sobre negro → color → motion → títulos; audio:
mezcla (τ/WSOLA) → limpieza → loudness. El journal emite todo por
el puente `primitivas::opciones_nativas` (clase `entrega_nativa`
para fundido/títulos/loudness/cues quemados/preset). Desde el
bloque de salida VFX (2026-12-28) componen también en salida
nativa: máscara trackeada por cuadro (frame perdido declarado =
capa no compuesta ese cuadro, como en el editor), estabilización
(offsets/zoom del `Stabilizer`, segmento exacto, ≤120 cuadros) y
transición journalada con handles reales de fuente y el mismo
`dissolve::compose` del editor (28 de 32 tipos; `Slit`/`Echo`
exigen cuadros vecinos, `Flow` análisis y `Ramp` retime de
ventana: se abstienen nombrando el tipo). `tracking` es
semilla+evidencia sin efecto visual propio. Lo aún no compuesto
(keyframes de título gráfico, planes de estilo/corrientes sin
aplicar) se abstiene nombrándolo, nunca se descarta en silencio.
Evidencia: `salida_vfx_e2e` (journal→archivo con QC, undo exacto
y medición en píxeles de las tres primitivas). Evidencia: `motor_nativo_vfx`
(verde→negro luma 16,00; máscara 120/16; sólido rojo Y=63),
`motor_nativo_tau` (2× exacto; WSOLA 48 000 muestras, tono
220 Hz), `motor_nativo_limpieza` (hum 50 Hz 0,200→0,005),
`entrega_nativa_e2e` (journal→archivo con QC y undo exacto).
Bloque 14:00 (2026-12-28): muxer ISO-BMFF propio (MP4 máster
`raw ` RGB24 + `sowt` PCM16, parser QC, ffprobe/FFmpeg lo leen
byte a byte exacto en gate ignorado), secuencia PNG propia
(zlib stored declarado, píxeles exactos contra el Y4M), preset
de entrega con loudness propio y QC reparseado+SHA-256
(máster Y4M+WAV / MP4 máster / PNG+WAV, abstención antes de
crear archivos) y cues quemados en su ventana. En el editor es
función de entrega profesional (catálogo derivado del contrato
de presets, sin jerga de motor en superficie principal; detalle
en inspector avanzado). Bloque entrega unificada (2026-12-28):
«Entregar todo» (`douno_export::entregar_todo`, journal
`entrega_nativa.entrega_unificada`) produce en un solo gesto
todos los formatos del perfil en una carpeta nueva —máster
Y4M+WAV, MP4 máster, secuencia PNG+sonido, sonido solo WAV y
subtítulos SRT/VTT/TTML— desde un único render máster
verificado, con QC por formato sobre lo producido (geometría,
cuadros/muestras/duración, loudness/pico, subtítulos cue a cue,
SHA-256 por archivo), consistencia entre formatos, recibo
`entrega.json` y abstenciones declaradas en el plan antes de
crear archivos (subtítulos sin pista o no pedidos; MP4 de
distribución/MOV/MKV/WebM/GIF como frontera nombrada). Si un
formato no verifica se retira la carpeta entera. Evidencia:
`entrega_unificada` (export) y E2E en `entrega_nativa_e2e`
(journal→digest alterado rechazado→undo exacto→entrega con QC
por formato). Frontera FFmpeg hoy: decodificar
material de cámara, encoder MP4 H.264/AAC comprimido, HDR,
conform/proxies, `mov_text`. Frontera Craft:
solo audio mono48 y fotograma preview, opt-in, sin export.

Siguiente hueco por valor/coste, ordenado:

1. ✅ Mezcla en flujo, transiciones/títulos, loudness propio,
   VFX/motion, velocidad/τ, limpieza en export y lector WAV en
   flujo en salida nativa (2026-12-28): editar 10/10 en perfil.
   ✅ Formatos de entrega (muxer ISO-BMFF+PCM, secuencia PNG,
   preset+QC) y cues quemados (bloque 14:00): exportar 4/9,
   subtítulos 5/6, conform WAV 8–96 kHz, media ≈61 %.
   ✅ Bloque final 15:00–16:00 (2026-12-28): cuentagotas de color
   de escena (mediana lineal, capa journalada con procedencia,
   abstención por recorte/varianza), pila de efectos ordenable con
   bypass/duplicar y plantillas con inventario de impacto firmado,
   interop sin pérdida (OBJ+MTL con inventario, glTF ida/vuelta en
   el subconjunto declarado, AE por JSON/LUT/plantilla, `.aep`/
   `.ffx`/`.blend` abstención declarada), escena 3D compuesta en la
   salida con el mismo render del preview, corrientes aplicado como
   procedencia + capa Iris diagonal en el puente, y batería total
   desde el editor (13 registros en un journal → preset MP4 máster
   con QC LUFS −14,00). La media del motor no cambia (≈61 %: las
   subcapacidades nuevas viven dentro de editar/color ya contados);
   lo que sube es la profundidad desde el editor. Suite
   serializada 1132/0/77; gate de ignoradas ejecutables aquí
   (paridad FFmpeg/loudness/escala) 7 verdes.
2. **Conform nativo de entrada**: resampleador WAV 44,1→48 ✅ e
   Y4M 10-bit/4:2:2 ✅; quedan otros rates WAV.
3. **Loudness propio certificado** contra BS.1770 (saca
   `loudnorm` de la entrega).
4. ✅ **Muxer ISO-BMFF + PCM en MP4** (máster sin encoder de
   video) y PNG propio; siguiente: DEFLATE con compresión para
   PNG/MP4 de distribución y `mov_text` en el muxer.
5. **Decodificadores AAC y H.264 propios**: el salto grande
   (CABAC, inter-predicción, conformidad).
6. **Encoder H.264/AAC o Craft/MF con contrato de export+QC**.

## Migración para dejar de depender de FFmpeg (orden honesto)

El orden por valor/coste está en «Siguiente hueco» del mapa vivo
(color/subtítulos en salida nativa primero). Esta lista conserva el
detalle técnico de cada paso de independencia de FFmpeg:

1. **Superficie** ✅ (2026-12-28, continuación): selector de motor en
   el inspector de Studio usando `motor::decidir` + `Backend::select`,
   con motor/motivo/abstención por material y operación, persistido en
   el journal (clase `motor`). Límite honesto: la selección gobierna
   las decisiones declaradas del panel/CLI y la exportación por
   contrato; las rutas internas que hoy llaman FFmpeg directamente
   (conform, entrega con preset, preview de material no Y4M) siguen
   siendo FFmpeg declarado en el mapa, no quedan reenrutadas por el
   selector todavía.
2. **Conform nativo de entrada**: Y4M 10-bit/4:2:2 ✅ (perfil
   extendido, ver abajo); quedan WAV a otros rates (resampleador
   propio medido contra FFmpeg).
3. **Muxer ISO-BMFF + audio PCM en MP4** (sin H.264): entrega
   reproducible sin encoder de video, útil como máster.
4. **Decodificador AAC y H.264 propios**: el salto grande. Hay
   piezas de sintaxis (NAL, CAVLC, transformada, I_PCM); falta
   CABAC, inter-predicción, deblocking completo y conformidad.
   Hasta entonces, afirmar «sin FFmpeg» para material de cámara
   sería falso.
5. ✅ **Encoder H.264/AAC de entrega** (2026-12-28): encoders
   craft-libs medidos contra libx264/FFmpeg (números en la fila
   Exportar), preset `mp4_distribucion` + formato en «Entregar
   todo» + `auto`→`.mp4` nativo, QC por re-decodificación.
   Frontera que queda: presets de destino de `entrega.rs`
   (bitrate fijo + `mov_text` + loudnorm FFmpeg), MOV/MKV/WebM/GIF,
   HDR de producto (SEI verificado en sonda, sin ruta), VFR con
   B-frames (abstención declarada del encoder).
6. **Loudness propio certificado** contra BS.1770 para sacar
   `loudnorm` de la entrega.

Cada paso entra por el mismo contrato: capacidad declarada,
abstención con motivo fuera de perfil, paridad medida contra
FFmpeg antes de que `auto` lo prefiera.
