# Flujo punta a punta, presets de entrega y QC

Segunda ola, paquete 3. Tres piezas que componen: presets de entrega como
datos versionados, un flujo E2E con material sintético generado por FFmpeg
que los consume, y QC automático del archivo resultante. Sin IA: todo es
señal determinista y medición.

## Presets de entrega (`douno-corrientes::presets`)

Un preset es un dato `edit.delivery-preset` v1 con digest SHA-256 de su
JSON canónico: geometría, fps, LUFS objetivo con tolerancia, techo de
true-peak, bitrates, códecs, upscale máximo declarado y ancho de
subtítulo. Catálogo v1:

| id | geometría | LUFS | techo | vídeo |
|---|---|---|---|---|
| `horizontal-1080p30` | 1920×1080 | −14 ±1 | −1 dBTP | 12 000 kbps |
| `horizontal-4k30` | 3840×2160 | −14 ±1 | −1 dBTP | 45 000 kbps |
| `vertical-1080x1920-30` | 1080×1920 | −14 ±1 | −1 dBTP | 10 000 kbps |
| `vertical-720x1280-30` | 720×1280 | −14 ±1 | −1 dBTP | 6 000 kbps |
| `cuadrado-1080-30` | 1080×1080 | −16 ±1 | −1 dBTP | 10 000 kbps |

Dos decisiones con evidencia, nunca un aprobado opaco:

- `evaluar(preset, material_medido)` aplica la regla única de
  normalización (`douno_core::normalization`, extraída de
  `studio::audio_loudness` para que medidor y presets decidan igual) y
  devuelve el plan con LUFS/TP predichos, o se **abstiene con motivos**
  si el material no califica: sin medición de loudness (silencio), upscale
  por encima del máximo declarado (no se inventan píxeles; 1080p→4K se
  abstiene), o techo de true-peak que impide llegar al objetivo dentro de
  tolerancia sin remodelar la dinámica con un limitador.
- `verificar_salida(preset, salida_medida)` es QC chequeo a chequeo del
  archivo exportado: resolución y fps exactos, duración a un fotograma,
  LUFS dentro de tolerancia, true-peak bajo techo, subtítulos presentes.
  Sin medición de loudness, el QC no aprueba a ciegas.

## Flujo E2E (`crates/export/tests/e2e_sintetico.rs`)

Material sintético generado en temporal por el proveedor FFmpeg (nada
binario en el repo): referencia de 3 planos de 2 s y material propio de
4 planos de 2,5 s a 1280×720/30 (testsrc2 con hue por plano), voz
sintética por ráfagas con hum de 50 Hz y ruido, 1 s inicial de solo
ruido/hum como perfil. Cadena completa:

1. Importar: `media_io::probe` + ffprobe (duración, geometría, audio).
2. Limpiar audio: `Cleanup::dialogue()` hacia el objetivo del preset.
3. Montaje por estilo por referencia: perfil de la referencia, propuesta
   geodésica sobre los planos del material (objetivo 8 s), aprobada por
   digest.
4. Color: LUT de la propuesta como `.cube`, validada por `douno-color`,
   aplicada con `lut3d` del proveedor.
5. Subtítulos: textos temporizados por pausas (actividad sobre el
   material original; tras normalizar, el suelo limpio taparía las
   pausas), QC de legibilidad con el ancho del preset, SRT → `mov_text`.
6. Proyecto del montaje aprobado y audio limpio recortado a su duración.
7. Exportar final según preset y preview 640×360 (preset derivado) por la
   ruta unificada `douno_export::entrega::exportar_con_preset`.
8. Subtítulos re-extraídos y comparados texto a texto, y paridad
   preview/export en un fotograma (MAE ≤ 8/255 y PSNR ≥ 27 dB declarados),
   más abstención 4K y QC fallido sin publicación (abajo).

El preset E2E deriva del catálogo a 720p (mismo objetivo/techo) para que
la prueba corra en segundos; el catálogo 1080p/4K se verifica en
unitarios.

## Ruta de entrega unificada (`douno-export::entrega`)

`exportar_con_preset(proyecto, destino, opciones)` es la operación de
exportar con preset del editor; `render_with` legado y esta ruta comparten
el grafo interno de `crates/export/src/lib.rs`. Contrato:

1. **Abstención previa, sin crear archivo**: preset inválido o códecs no
   soportados (h264/aac), fps del proyecto distinto del preset, sin audio
   limpio medible, sin subtítulos, TTML de entrada (el proveedor FFmpeg
   no tiene demuxer TTML en esta máquina; studio convierte a SRT/VTT),
   LUT/grade inválidos, y la evaluación `presets::evaluar` sobre el
   material medido (geometría de la fuente más pequeña por ffprobe,
   loudness del audio limpio): upscale, silencio o techo que impide el
   objetivo se abstienen con motivos.
2. **Render en staging** junto al destino: geometría/fps/bitrates del
   preset, audio limpio aprobado sustituyendo a la mezcla del proyecto
   (sin música ni voz duplicadas) con la ganancia del plan y sin
   limitador, grade/look horneado a cubo y LUT `.cube` validados,
   subtítulos SRT/VTT muxados como `mov_text`.
3. **QC del archivo producido** con `verificar_salida` sobre la medición
   real (ffprobe + loudnorm BS.1770 del proveedor, en streaming, mismo
   instrumento para material y salida; la ganancia la decide la regla
   única de normalización). Solo se publica si pasa chequeo a chequeo;
   si falla, `ErrorEntrega::QcFallido` con el informe completo y no queda
   archivo destino. Nunca un éxito fingido.

La preview es la misma operación con su preset derivado (640×360) y
`draft` (encoder ultrafast), verificada contra su propio preset.

Requiere ffmpeg/ffprobe, por eso la prueba va `#[ignore]` como el resto
de pruebas con FFmpeg del repo:

```sh
cargo test -j2 -p douno-export --test e2e_sintetico -- --ignored --nocapture
```

### Medición (2026-12-28, ffmpeg 9.1, esta VM, ruta unificada)

- Limpieza: LUFS −32,12 → −14,00 (objetivo −14), TP −10,54 dBTP.
- Referencia 3 planos de 2,0 s; material 4 planos de 2,5 s; montaje
  4 segmentos, 8,000 s, coste 2,521.
- Actividad acústica: 4 tramos con pausas reales entre ráfagas.
- Plan (medición loudnorm del audio limpio recortado): ganancia +0,35 dB,
  LUFS predicho −14,00, TP predicho −10,19 dBTP, escala 1,00.
- QC salida: 1280×720 exacto, 30/1 fps, 8,000 s, **LUFS −13,96**,
  TP −10,20 dBTP, subtítulos presentes y re-extraídos intactos; preview
  640×360 con el mismo QC en verde.
- Abstención: preset 4K desde 720p, upscale 3,00×, sin archivo.
- QC fallido: objetivo −13,5 con tolerancia 0,0 → medido −13,46, chequeo
  `lufs` en rojo, declarado fallido y sin archivo publicado.
- Paridad preview/export: MAE 2,059/255, PSNR 28,32 dB.
- Tiempo de la prueba: ~36 s en debug (generación + 3 encodes + QC).

## Pendientes honestos

- La ruta con preset exige audio limpio medible y subtítulos (el QC del
  preset los exige); exportar la mezcla del proyecto sin limpiar sigue
  siendo `render_with`/studio sin preset. Medir la mezcla renderizada
  para preset sin limpieza queda pendiente, declarado como abstención.
- TTML de entrada no muxa directo (sin demuxer en el proveedor): convertir
  a SRT/VTT con studio. La geometría de destino usa letterbox
  (decrease+pad), no recorte cover para vertical/cuadrado.
- Material real (voz humana, cámara) y Windows físico sin certificar.
- El detector de actividad es un proxy RMS: con ruido de fondo real las
  pausas pueden no verse; la temporización se abstiene si no hay tramos.

## Banco 10× (`crates/export/examples/bench_10x.rs`)

Patrón `edit-bench`: sintético determinista, tiempo de CPU, mediana/p95,
gates con `--gate`. Gate de escalado declarado: ratio p95(10×)/p95(1×)
≤ 15× por capacidad (lineal = 10×; el margen absorbe ruido de máquina
compartida, no un cambio de complejidad), más techos absolutos p95 a 10×
como regresión.

```sh
cargo run --release -j2 -p douno-export --example bench_10x -- --gate
```

Medición 2026-12-28 (release, esta VM compartida):

| capacidad | 1× | p95 1× | p95 10× | ratio | detalle |
|---|---|---|---|---|---|
| limpieza por bloques | 3 s → 30 s | 80 ms | 810 ms | 10,12× | LUFS −10,92 → −16,00 |
| análisis de referencia | 60 → 600 frames | 20 ms | 200 ms | 10,00× | 30 planos detectados |
| propuesta de corrientes | 1 → 10 min | 0,04 ms | 0,30 ms | 7,50× | 299 cortes, DPM 1,000 |
| tracking NCC | 30 → 300 frames | 12,5 ms | 100 ms | 8,00× | 300/300 pasos aceptados |

Las cuatro escalan ~lineal. La limpieza de 30 s tarda ~0,8 s de CPU
(~37× tiempo real); el análisis de 60 s de referencia a 10 fps, 0,2 s.

e234 4K: no reproducido en esta ola. Es una prueba de producción
`#[ignore]` con deadlines de 180 s por fotograma y frames 3840×2160 en
RAM, sobre una VM compartida con otros agentes compilando: no era barato
ni fiable aquí. Queda para certificación con máquina dedicada/CI.
