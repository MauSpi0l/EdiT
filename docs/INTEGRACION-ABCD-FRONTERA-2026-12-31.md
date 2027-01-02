# Integración A–D + frontera ejecutable (2026-12-31)

Rama local `integracion/abcd-frontera-20261231`, worktree nuevo desde
consol3 `93a0196`. **No subida, no fusionada a main, sin
videos/material/canción, sin borrar ramas.** Rust 1.95.0.

## Commits integrados (cherry-pick en orden A→B→C→D)

| Paquete | Origen | Integrado | Qué cierra |
|---|---|---|---|
| A huérfanos | `46d6943` | `8545440` | edit-analysis/motion/rules con consumidor real en Studio (journal preview/commit) + anti-huérfanos de crates |
| B journal | `4af9d1b` | `15275d2` | mezcla y cues de escritorio en el journal (undo/redo exacto), MP4 con pista `mov_text` verificada |
| C botones | `ebce9b3` | `65586f3` | catálogo con formulario que aplica al journal o se abstiene nombrado, conmutador Luma/DOUNO pintado, Entrega GUI presets/Entregar todo/QC llano/subtítulos/5.1 |
| D duplicados | `8fbd3c6` | `eb343bc` | Espacio y telemetría únicos, Presupuesto/Arena desambiguados, rhythm JS sin consumidor retirado |
| Costura+frontera | — | `56351df` | ver abajo |

Conflictos: **1 archivo, 3 hunks** (`desktop_sequence.rs`, B×C):
unión sin perder capacidad — variante `Done::EntregaGui` sobre las
variantes de B con `View` (mezcla/cues journalados), campos
`espacio/entrega` de C + `mix_journal/cues_journal` de B en el
constructor, y brazo `EntregaGui` junto a los brazos de B
(Rendered/AudioExported/SavedVersion/Restored con vista). A y D
entraron limpios.

## Costura B+C cerrada en la integración (`56351df`)

Integrar no bastaba: B y C componían perdiendo estado del journal.

- Los cues del escritorio journalados (B) ahora viajan también en
  la entrega por preset/Entregar todo/ventana (C) vía
  `primitivas::opciones_nativas`, mandando sobre la pista aprobada
  igual que en el MP4 del montaje completo (cuadros+desfase →
  muestras 48 kHz alineadas al ms, error ≤ media ms declarado).
- «En pista» deja de abstenerse en el preset por defecto
  (`mp4_distribucion` lleva tx3g propio; el resto, pista dentro o
  SRT/VTT/TTML junto a la entrega).
- Pedir subtítulos sin cues ni pista en el montaje se abstiene
  nombrado **antes** de tocar el journal (antes: entrega sin pista
  en silencio o error al quemar pista vacía).
- Mezcla journalada no-defecto en la ruta preset se abstiene
  nombrada en vez de entregar otro sonido en silencio; el montaje
  completo la aplica (5.1 incluido). El informe declara
  `subtitulos_cues` y el resumen QC llano lo dice.
- E2E `integracion_abcd_e2e` 2/2; anti-huérfanos 2/2.

## Frontera ejecutable: verificado y huecos seguros cerrados

Checklist en paridad Rust (`douno-studio certificacion-formatos`) y
script (`scripts/certificacion-formatos.sh`): **18 rutas**.
Verificado existente: harness `edit-gpu-cert` + `banco_4k60` +
`scripts/certificacion-gpu.sh`; RAW cine `raw-frontera::sdk`
(detección/inventario por hash/carga dinámica, sin copiar SDK);
Voice `gen-audio::pipeline_voz` (manifiesto licencia/consentimiento
+ hashes, alineación, pesos INT8/INT4 con huella, WER/CER);
firma `Sign-Studio.ps1`/`sign-studio.sh` (fallo cerrado sin claves,
verificado: `--exigir` sale 2 aquí); AAF semántica acotada y
FCPXML roundtrip con inventario; códecs frontera reconocidos con
abstención nombrada en `media-io::camara`.

Huecos cerrados en `56351df`: GPU/API Vulkan/zero-copy/banco
4K60/HDR como rutas separadas (antes una sola fila GPU que decía
PRESENTE con solo existir `/dev/dri`); SDK con carpeta vacía =
FALTA (antes PRESENTE); manifiesto Voice y PFX declarados pero
inexistentes = FALTA (antes PRESENTE en Rust); resumen del script
cuenta abstenciones nombradas.

Estado en este entorno (VM sin GPU): **3 LISTO** (AAF, FCPXML,
banco 4K60 — internos, sin certificar contra el dueño/hardware),
**5 ABSTIENE** (VC-1, DVCPRO HD, DTS, TrueHD, HE-AAC),
**6 FALTA** (3 SDK RAW cine, corpus Voice, firma Windows, firma
macOS), **4 NOT_MEASURED** (GPU física, API Vulkan, zero-copy
D3D11/DXGI, HDR físico). `--exigir` sale 2 (fallo cerrado).
Nada de esto es éxito fingido: cada ruta nombra el insumo exacto
que falta y el harness que la certificaría al llegar.

## Evidencia (Rust 1.95.0, `--locked -j2`)

- Suite completa: **1888 pasadas / 0 falladas / 84 ignoradas**
  (base consol3: 1863/0/84; +25 de A–D y la costura).
- Ignoradas `--no-fail-fast -- --ignored`: **67 pasadas / 17 no
  ejecutables aquí**, todas por insumo externo nombrado: Craft/
  proveedor/GPU 10, corpus de códecs (`EDit_CODECS_DIR`/`EDit_PC_DIR`
  ausentes) 3, Whisper modelo/corpus es 2, EBU originals 1, y
  e234 4K por presupuesto RAM de esta VM (requiere 183 MiB, el
  presupuesto por memoria libre dio 119–170 MiB; la calidad final
  no se reduce en silencio — abstención correcta, no regresión
  de A–D: D solo renombró Presupuesto/Arena).
- Anti-huérfanos (`modulos_huerfanos`): 2/2 dentro de la suite.
- Diff contra `93a0196`: 49 archivos, +4470/−561, sin media.

## Porcentajes con denominador (recalculados aquí)

- Paquetes integrados: **4/4 = 100 %** (denominador: paquetes
  A, B, C, D autorizados; más 1 commit de costura/frontera).
- Suite por defecto: **1888/1888 ejecutadas = 100 %**;
  inventario total 1888/(1888+84) = **95,7 %** ejecutado por
  defecto, resto ignoradas con motivo externo.
- Ignoradas ejecutables en este entorno: **67/84 = 79,8 %**;
  17/84 = 20,2 % exigen insumo externo (arriba).
- Frontera: rutas con pipeline+detector+harness listos
  **18/18 = 100 %**; certificadas contra hardware/programa/
  corpus/claves reales **0/18 = 0 %** — ese es el cuello de
  botella, no el código.
- Cobertura vs FilmCraft/Premiere/DaVinci/After Effects/Blender:
  **no recalculada aquí** — la enumeración de subcapacidades de
  `2d4fe07` no vive en el repo y repetir el rango anterior sería
  humo. A–D cierran huecos de superficie/journal nombrados
  (catálogo que aplica, Luma/DOUNO pintado, entrega GUI, mezcla/
  cues en journal, huérfanos conectados, duplicados fuera), no
  una subida de porcentaje sin denominador.

## PR borrador local (no subir aún)

Título: `Integración A–D sobre consol3: huérfanos, journal
mezcla/cues+mov_text, botones/Luma-DOUNO/entrega, duplicados,
frontera honesta`

Cuerpo: los 5 commits de la tabla; conflicto único resuelto por
unión en `desktop_sequence.rs`; costura B+C sin pérdida de estado
del journal; checklist frontera 18 rutas en paridad Rust/script
con NOT_MEASURED honesto; suite 1888/0/84 e ignoradas 67 ok/17
externas (Rust 1.95 `--locked -j2`); sin videos/material/canción.
Base a decidir al subir: esta rama nace de consol3 local
`93a0196`, que difiere del HEAD remoto de #141 (`dcb964d`) en 7
archivos (5 bits ejecutables, 1 variante JPEG de test equivalente,
`professional-ci.yml` de Astra; el remoto además no trae `gpu` en
el release Windows) — reconciliar eso antes de apuntar el PR a
#141, y no fusionar links de la cadena por separado.

## Qué falta (orden honesto)

1. Decidir base y subir (reconciliación con #141 remoto, arriba);
   CI completa en la rama nueva, por job.
2. Insumos físicos/externos de las 18 rutas: máquina GPU/HDR
   (NVIDIA/AMD/Intel/Apple, zero-copy Windows), SDK RAW cine +
   material de cámara, corpus Voice autorizado, claves de firma,
   Avid/Final Cut reales, licencias/corpus de códecs frontera.
3. Veredicto de Mau sobre su material real (la suite no certifica
   que se sienta) y diseño de la superficie sobre el inventario
   ya conectado.
4. Ratchets históricos no tocados aquí: fmt/clippy por paquete.
