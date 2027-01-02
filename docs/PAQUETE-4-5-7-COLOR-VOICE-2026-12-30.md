# Paquete 4-5-7 — Color HDR/SDR, tracking/rotoscopia nodal, audio, EdiT Voice y UX contextual

Base `e2502dd`, rama `seq/color-voice`. Solo brechas reales auditadas
contra lo existente; ningún motor duplicado. Commit local, sin subir.

## 1. Color HDR/SDR — `douno-color::hdr_sdr`

Existía: PQ/HLG, ACES, ΔE2000, scopes, mapeo del máster PQ en
`hdr_pipeline`, metadata MaxCLL/MaxFALL en entrega. Faltaba el trim
de colorista auditable sobre píxeles decodificados.

- `trim_hdr_a_sdr`: Rec.2020 lineal en cd/m² → Rec.709 lineal
  (blanco SDR = 1). Curva tonal Hermite con rodilla (identidad
  exacta bajo la rodilla, pendiente ≈1 al salir, blanco exacto en
  el pico declarado), factor escalar por píxel (conserva tono),
  conversión de primarios con la matriz existente y compresión de
  gamut hacia el eje acromático a luminancia constante (bisección),
  no recorte de canales.
- Informe medido: MaxCLL, MaxFALL, p99, fracción sobre rodilla y
  sobre pico, fuera de gamut antes/después (después = 0 por
  construcción) y ΔE2000 medio de la compresión frente al recorte
  ingenuo en los píxeles fuera de gamut.
- Abstención nombrada ante parámetros/píxeles inválidos; sobre el
  pico declarado el detalle se funde en blanco y se cuenta
  (`sobre_pico`), no se disimula.
- Frontera: no es trim Dolby Vision ni certificación de pantalla;
  HDR físico sigue NOT_MEASURED.

## 2. Tracking / rotoscopia nodal — `linear-render::nodal`

Existía: `FeatherMask` animada, `TrackedMask` por tracking NCC,
homografía en `nucleos`, DAG nodal tipado con spec/ROI/incremental.
El grafo nodal no consumía ninguna de las tres.

- `Op::RotoMask` y `Op::TrackedMask` como nodos máscara del DAG
  (spec tipado, ROI halo por feather en px, coste declarado).
- Frame perdido de tracking: máscara a 0 (la capa no se compone,
  como declara `tracked_mask`) y nodo nombrado en
  `Plan::abstained_mask_nodes`. Nunca posición inventada.
- `Op::PlanarWarp`: homografía destino→origen (warp inverso sin
  huecos) para tracking planar/screen replacement; ROI `Global`
  conservador; homografía singular rechazada en el plan.
- Render completo e incremental por región implementados a la vez
  (preview = export); la firma de caché de las máscaras animadas
  lleva el frame para no servir la máscara de otro cuadro.
  Plantillas/subgrafos remapean `PlanarWarp` como el resto.

## 3. Audio: restauración + automatización — `douno-audio-analysis::restauracion`

Existía: de-click/de-hum/de-esser offline y en streaming,
automatización por muestra solo para ganancia/fader.

- `declip` nuevo: rachas clavadas en el techo declarado puenteadas
  con Hermite entre bordes y pendientes; programa limpio bit a bit
  intacto; rachas largas omitidas y contadas. Medido contra el
  original sin recortar en test (error cuadrático < 35 % del de la
  señal recortada, pico reconstruido > techo).
- `RestauracionNode`: de-hum → de-esser existentes como insert del
  grafo realtime con automatización de cantidad 0..=1 por muestra
  absoluta (seco bit a bit en 0), latencia 0 y cola declarada para
  PDC, sin asignación en `process` (buffer preasignado) y
  snapshot/restore bit-exacto (filtros, envolvente, ganancia e
  informe; snapshot añadido a `DehumStream`/`DeesserStream`).
- Frontera: estéreo 48 kHz como `cleanup`; otro layout lo rechaza
  el builder por canales, sin truncar. Dispositivo físico
  NOT_MEASURED.

## 4. EdiT Voice: corpus autorizado — `douno-gen-audio::corpus`

Sin corpus no se inventa nada. Lo que entra es el contrato completo
para cuando Mau aporte datos legales:

- `ManifiestoCorpus`: entradas con hablante (seudónimo), texto,
  SHA-256 del audio, duración, idioma, licencia y consentimiento
  (grabación/entrenamiento/clonación/comercial por separado).
  `validar()` devuelve todos los motivos de abstención de una vez:
  licencia desconocida, sin consentimiento, hash duplicado,
  frecuencia distinta del reloj, duración fuera de 0,2–60 s, etc.
- `plan_entrenamiento`: particiones entrenamiento/validación/prueba
  disjuntas por hablante (deterministas por semilla; partición
  vacía = abstención, no reasignación silenciosa), etapas
  (normalización, frontal G2P existente, alineación monotónica,
  entrenamiento, cuantización, evaluación), pasos estimados y
  huella del corpus. Umbral declarado de 5 h y ≥3 hablantes; por
  debajo, abstención con la vista previa por formantes como vía.
- `medir_inteligibilidad`: WER/CER solo con corpus legal y pares
  referencia/hipótesis aportados; sin pares no hay número y nunca
  se presenta como MOS/naturalidad.
- Cuantización real INT8/INT4 por grupos de 64 con escala f32
  (INT4 empaquetado en nibbles) y FP16, ida y vuelta con error
  medido (máx/RMSE/SNR) y bytes exactos que coinciden con el plan.
  `plan_cuantizacion` degrada por sensibilidad (vocoder →
  codificador → duración → estilo) para caber en presupuesto o se
  abstiene nombrando el mínimo INT4.
- `ManifiestoVoz` exige ahora `huella_corpus`: pesos sin
  procedencia de corpus no cargan.
- Frontera: entrenamiento no ejecutado; calidad/inteligibilidad/
  naturalidad NOT_MEASURED hasta entrenar con corpus real y medir.

## 5. UX contextual — `studio-runtime::ui::contextual`

Existía: pestañas Clip/Movimiento/Color/Texto/Máscara/Todo sin
derivación de la selección; un aux de audio caía en «Texto».

- Sección **Sonido** nueva; página Audio del workspace la selecciona.
- `Seleccion` → recomendada con motivo llano (audio → Sonido,
  gráfico → Texto, video con máscara → Máscara, HDR → Color, video
  → Clip; sin selección no se recomienda nada). Se marca con ● y
  motivo; nunca cambia la pestaña por el usuario. «Todo» sigue
  mostrando todo: lo contextual ordena, no esconde.
- El aux manda por rol de pista (diálogo/música → Sonido).
- Scopes SDR e instrumentos HDR solo en Color/Todo.
- Frontera: pintado en GUI física NOT_MEASURED.

## Evidencia

Rust 1.95.0, `--locked`, target compartido:

- `douno-color`: 112 + 8 pasadas / 0 falladas (5 nuevas de trim).
- `douno-gen-audio`: 29 pasadas / 0 falladas (5 nuevas de corpus).
- `douno-audio-analysis`: 87 + 4 + 1 + 1 + 8 pasadas / 0 falladas
  (5 nuevas de restauración).
- `douno-linear-render`: 374 pasadas / 0 falladas / 1 ignorada
  previa (2 nuevas nodales, incluida equivalencia ROI = cuadro
  completo para roto/planar).
- `douno-studio --features desktop` (bin): 52 pasadas / 0 falladas
  / 15 ignoradas previas (2 contextuales nuevas); lib completa:
  358 pasadas / 0 falladas / 4 ignoradas previas.
- Suite completa del workspace: no ejecutada en este paquete
  (crates tocados sí, completos); queda para la integración.
