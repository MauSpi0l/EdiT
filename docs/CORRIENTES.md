# Sistema de corrientes componibles — EdiT

**Fecha:** 2026-12-28 · **Dirección de Mau:** «todas las corrientes, no solo
la geodésica, todo complementado funcionando en conjunto, mejora sobre
mejora, pasar el límite». **Código:** crate `douno-corrientes`
(`crates/corrientes`), determinista, offline, sin IA esencial.

La doctrina de estilo y tecnología fijó la Corriente Geodésica como nombre,
el tiempo propio como concepto formal central, el montaje que respira como
principio editorial y el iris como firma. Este documento actualiza esa
doctrina en un punto: **las corrientes ya no son una metáfora con piezas
sueltas, son capas componibles con contrato**, y juntas producen el flujo
de un clic. Mejora sobre mejora significa, en ingeniería: la salida
tipada de cada capa es la entrada de la siguiente, y cada capa declara
qué no rompe nunca, cómo se mide y cómo se deshace.

## 1. El contrato de una corriente

Cada corriente registrada en `douno_corrientes::registro()` declara:

- **Invariantes**: lo que promete no romper (verificable por pruebas).
- **Métrica propia**: nombre, unidad y dirección de mejora.
- **Puertos tipados** de entrada/salida (`Puerto`): una composición solo
  es válida si cada entrada la produce el material, la referencia, el
  destino elegido o una capa anterior (`validar_composicion`).
- **Complejidad declarada** y **punto de conexión** para el paquete que
  la implemente en profundidad.
- **Operación reversible**: cada propuesta es una `Capa` con datos,
  explicación legible, métrica medida e inversa serializable. Aplicar la
  propuesta completa y deshacerla devuelve el estado exacto (prueba
  `flujo::tests::un_clic_punta_a_punta_reversible`).

| Corriente | Aporta | Invariante central | Métrica |
|---|---|---|---|
| Montaje que Respira | Ritmo objetivo desde la referencia (cuantiles de plano, pausa protegida, energía) | La frase manda sobre el beat; las pausas quedan protegidas | Desviación de ritmo (log-ratio) |
| Corriente Geodésica | Camino de cortes de menor coste editorial, DP exacto, pesos visibles, coste desglosado por corte | Ningún corte atraviesa diálogo protegido (coste infinito); óptimo exacto, desempate determinista | Coste editorial total |
| Tiempo Propio | Mapa τ(t) lineal a tramos, racional exacto, monótono, invertible | Nunca invierte causalidad; τ⁻¹∘τ = identidad en los nodos; velocidad local dentro de límites declarados | Error de ida y vuelta (muestras) |
| Invariante Iris | Paleta de la referencia como grade + LUT 17³ derivada | Si la paleta ya coincide, grade identidad; se transfiere estilo, nunca contenido | Distancia de paleta tras el grade |
| Sonido | Ganancia de loudness hacia el objetivo del destino + limpieza DC paramétrica | La ganancia nunca empuja el pico sobre el techo; sin medición no se adivina | Error de loudness (LU) |
| Subtítulos | Cues legibles desde frases temporizadas (CPS, ancho, duración) | El texto nunca se reescribe; lo que no cabe se declara excepción | CPS máximo |
| Entrega por destino | Perfil que fija geometría, fps racional, loudness y ancho de texto | Dimensiones pares; Sonido y Subtítulos no adivinan objetivos | Conformidad del perfil |

Honestidad formal: «geodésica» es optimización exacta en un grafo de
candidatos; «tiempo propio» es contabilidad exacta del tiempo de fuente
recorrido. No hay relatividad física ni modelos aprendidos en ninguna capa.

## 2. Composición: el flujo de un clic

`flujo::proponer_todo(referencia, material, destino, pesos, estado)`:

```text
Entrega fija objetivos ─┬─> Sonido (LUFS/techo) ──────┐
                        └─> Subtítulos (ancho/CPS) ───┤
Referencia ─> Respira (ritmo) ─> Geodésica (cortes) ─> Tiempo Propio τ ─┤
Referencia+material ─> Iris (paleta → grade/LUT) ──────────────────────┤
                                                        propuesta completa
```

La persona decide la intención (referencia y destino) y aprueba el lote.
Lo incierto no se esconde: sale como **excepciones ordenadas por impacto**
(coste declarado de equivocarse), y cada capa explica su decisión con su
coste o su medición. Donde un paquete paralelo aún no aterriza, la capa
usa la primitiva existente equivalente y deja el puerto tipado:
`sonido::MedicionAudio` (desde `audio_loudness::measure`),
`iris` sobre `douno_color::reference_gain`/`Grade`,
`subtitulos::CuePropuesto` convertible a `studio_tools::Cue` para
`captions::sidecar`, `entrega::PerfilDestino` mapeable a
`douno_core::OutputProfile`, `tiempo_propio::MapaTau` como formato que el
paquete τ/retime debe adoptar o convertir, y `geodesica::Candidato` como
lo que el análisis de material debe producir.

## 3. DPM medido y límites antes/después

DPM = decisiones humanas / minutos terminados (doctrina §3.4). En el flujo
las decisiones son 1 (aprobar el lote) + 1 por excepción corregida. El
contraste manual es un **modelo declarado** (una decisión por corte, cue,
color y loudness), no una medición con personas; la línea base con
editores reales sigue pendiente y no se inventa.

Medición sobre material sintético determinista
(`cargo run -p douno-corrientes --example escala`, perfil debug; en
release será menor):

| Escala | Material | Candidatos | Propuesta | Cortes | Transiciones DP | Excepciones | DPM flujo | DPM modelo manual |
|---|---|---|---|---|---|---|---|---|
| 1× | 1 min | 239 | 0,9 ms | 29 | 2.355 | 0 | 1,00 | 51,00 |
| 10× | 10 min | 2.399 | 11,7 ms | 299 | 23.955 | 9 | 1,00 | 50,10 |
| 100× | 100 min | 23.999 | 195 ms | 2.999 | 239.955 | 83 | 0,84 | 50,01 |

El DPM se mantiene ~1 decisión por minuto terminado a cualquier escala
(aprobar el lote; las excepciones de baja confianza crecen con el
material pero se diluyen por minuto), frente a ~50 del modelo manual:
una reducción de ~50× en este flujo sintético, muy por encima de la
meta doctrinal de reducir a la mitad. Las excepciones a escala son
cortes elegidos con confianza baja del análisis sintético.

Límites que el sistema mueve, declarados con su prueba:

- **Decisiones**: de O(cortes + cues) a O(1 + excepciones). El DPM no
  crece con la escala; cae (gate 1,5× de la doctrina §4.4 verificado en
  `flujo::tests::dpm_y_escala_10x`).
- **Tiempo de propuesta**: DP con ventana por duración máxima de plano,
  transiciones ~lineales en candidatos (10× material → <15×
  transiciones, medido en la misma prueba), no cuadráticas.
- **Exactitud temporal**: τ y su inversa componen a la identidad exacta
  en los nodos; la composición de mapas redondea solo en la frontera
  declarada (≤1 muestra).
- **Lo que no se promete**: calidad editorial con material real, línea
  base DPM con personas, ni que la paleta mediana capture un look
  completo. Eso se mide con corpus real antes de prometerlo.

## 4. Cómo crece el sistema (mejora sobre mejora)

Una corriente nueva entra si declara invariantes, métrica, puertos,
complejidad e inversa, y si compone con las existentes sin romper sus
invariantes. Cada paquete que profundice una capa (audio, color,
subtítulos, τ, referencia, edición) sustituye la implementación detrás
de su puerto tipado sin tocar el flujo: la composición es el producto, y
cada mejora de una capa compone con todas las demás.

## 5. Superficie de producto (tercera ola)

El flujo completo se expone con las piezas existentes, sin rehacer la
interfaz:

```text
importar ─> propuesta de corrientes ─> vista previa con motivos
        ─> commit por digest (explícito) ─> exportar con QC
```

- **Importar**: `edit-new` / `edit-import` / `media-ingest`.
- **Propuesta + preview**: `corrientes-flujo JOURNAL REFERENCIA_JSON
  MATERIAL_JSON horizontal|vertical|cuadrado [OP_SALIDA_JSON]` encadena
  `primitivas::op_corrientes` + `preview_aplicar` en una llamada de solo
  lectura (`primitivas::flujo_guiado`). La salida JSON nombra los 5 pasos,
  los motivos (con DPM), la aplicación prevista y el siguiente paso
  exacto. Ayuda en español: `corrientes-flujo --help`.
- **Commit**: nunca lo hace el flujo guiado. Si el plan califica, la
  salida trae `approval_sha256` y el comando exacto
  `primitivas-aplicar-commit JOURNAL OP_JSON DIGEST` para que la persona
  firme lo revisado; si no califica, abstención con motivos y sin digest
  que firmar a ciegas. La op propuesta puede guardarse con
  `OP_SALIDA_JSON` (archivo nuevo, no sobrescribe).
- **Exportar con QC**: comando propio `corrientes-exportar JOURNAL
  PRESET_ID AUDIO_LIMPIO_O_- SUBTITULOS_O_- SALIDA_MP4 [OPCIONES_JSON]`
  (ayuda en español: `corrientes-exportar --help`; catálogo:
  `--presets`), que invoca `exportar_con_preset` (`douno-export`) sobre
  el montaje actual del journal con el catálogo de presets de
  `douno_corrientes::presets`. La salida del flujo guiado nombra el
  comando exacto con el preset sugerido por destino. Abstención previa
  sin archivo (material que no califica, sin audio limpio medible, sin
  subtítulos SRT/VTT, o journal con algo que la ruta no representa:
  títulos, efectos por clip, transiciones, capas de color no
  diagonales, varias pistas de vídeo…), render en staging, QC del
  archivo producido y publicación solo si pasa chequeo a chequeo; QC
  fallido no publica y el comando sale con error además del JSON. La
  capa Iris journalada por el commit se aplica como grade diagonal en
  lineal, declarado en `notas`; el audio limpio sustituye a la mezcla
  del journal. El compositor completo sigue siendo `sequence-render`.

Pruebas de la superficie con material sintético:
`crates/studio-runtime/tests/flujo_guiado.rs` (califica con motivos y
commit explícito con undo exacto; abstención sin digest ni publicación;
CLI ayuda/op/commit; paso 5 nombra `corrientes-exportar`) y
`crates/studio-runtime/tests/entrega_cli.rs` (ayuda en español y
presets; abstención previa sin archivo; E2E sintético por CLI con
FFmpeg `#[ignore]`: publica con QC, no sobrescribe, upscale se
abstiene).

## 6. Mediciones de las olas 1–2 (resumen con límites)

Manifiesto completo con la tabla y sus límites:
`docs/MANIFIESTO-CORRIENTE-GEODESICA.md`. Resumen verificado el
2026-12-28 con Rust 1.95.0, todo sobre material sintético determinista:

- Suite **973/0/64**; check workspace y desktop/gpu/native-audio en verde.
- DPM 1,00 (1× y 10×) y 0,84 (100×) frente a ~51 del modelo manual
  declarado (no medición con personas); propuesta 0,9/11,7/195 ms.
- Estilo por referencia: similitud 0,0001→0,4882, W1 2,167 s→0,
  ΔE 97,7→17,9, ΔLUFS 20→~0.
- Limpieza: SNR 8,12→17,77 dB; streaming 120 s SNR 8,14→18,07 dB,
  LUFS −13,39→−16,000, TP −0,81→−4,55, estado 5,72 MB.
- Entrega con preset: QC 6/6, LUFS −13,96, TP −10,20, paridad
  MAE 2,059/255 PSNR 28,32 dB; abstención 4K y QC fallido sin publicar.
- Banco 10×: limpieza 10,12×, referencia 10,00×, corrientes 7,50×,
  tracking 8,00×. e234 4K no reproducido en esta VM.
- Pendiente honesto: material real, Windows/GPU físico, línea base DPM
  con personas y gate duro clippy/fmt (hoy ratchet medido).
