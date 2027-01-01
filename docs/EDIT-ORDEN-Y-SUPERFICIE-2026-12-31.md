# EdiT — orden del programa y superficie (2026-12-31)

Sello: **douno · BY MAUCHRYS**. Este documento es el mapa para diseñar:
el orden en que se edita, qué archivo pinta cada cosa (con nombre claro),
cómo se conecta cada botón y el estado honesto de los principios de
superficie (retícula viva, FLIP, spring, gesture, dirty flags, batching
wgpu con presupuesto cero sorpresa, presets firma). Lo que no existe se
dice que no existe; nada se finge. La Ayuda dentro del programa (F1,
`crates/studio-runtime/src/desktop_sequence/help.rs`) cuenta lo mismo en
lenguaje de edición.

## 1. El orden del programa

```
Importar → Montaje → Edición → Color / Audio / Gráficos → Entrega (QC)
```

| Paso | Rubro | Para qué | Salida del paso |
|---|---|---|---|
| 0 | Importar (Ctrl+I / arrastrar) | Entra el material con inventario: qué entra, qué cambia, qué no entra y por qué | Fuentes en Medios |
| 1 | Montaje | Armar la estructura: elegir tomas I/O, escenas, ritmo, estilo por referencia | Secuencia en pistas |
| 2 | Edición | Corte fino: mover, recortar, transiciones, velocidad, Inspector | Montaje cerrado |
| 3a | Color | Corrección y look por clip/capas, instrumentos Señal | Programa de color aplicado |
| 3b | Audio | Mezcla, buses, DSP, Ritmos, transcripción/subtítulos | Mezcla + cues en historial |
| 3c | Gráficos | Títulos/Motion, efectos sobre el clip, escena 3D | Capas gráficas en historial |
| 4 | Entrega (Ctrl+E) | Presets, Entregar todo, subtítulos, estéreo/5.1, resumen QC | Archivos verificados |

Los rubros comparten montaje, selección, cursor y Deshacer: el orden es
el camino pensado, no una jaula. Luma (esencial) y DOUNO (experto) son
dos profundidades de la misma superficie sobre el mismo historial.

### Cómo se conecta cada cosa

```
borrador → Aplicar → historial (journal) → vista previa → entrega
```

- **Borrador**: mover un control del Inspector prepara el ajuste; no es
  aún parte del montaje y se puede descartar sin rastro.
- **Aplicar**: el botón (Aplicar color / al clip / capa / operación)
  confirma. Solo se activa con cambios pendientes.
- **Historial**: la única fuente de verdad. Gestos propios, Ritmos,
  Conexiones e IA por MCP entran igual; Ctrl+Z revierte exacto
  (mezcla y subtítulos incluidos).
- **Vista previa**: el visor Programa pinta el historial aplicado.
- **Entrega**: lee ese mismo historial; lo entregado es lo que
  Deshacer puede revertir. Si algo no puede cumplirse sin perder
  elementos, hay abstención nombrada antes de crear archivos.

IA/MCP: capa opcional al borde (`douno-studio mcp-stdio [carpeta]
[--allow-edits]`). Sin `--allow-edits` solo descubre y previsualiza;
con él, el asistente desarrolla desde el prompt **sin aprobación por
operación**, pero todo entra en el historial con inventario y Ctrl+Z lo
revierte. Línea roja siempre: nunca borrar originales, nunca publicar
sin Mau. El permiso se fija al arrancar; ningún mensaje lo sube.

Efectos ≠ 3D: el efecto transforma la imagen de un clip (pila de hasta
16, Inspector · Movimiento / biblioteca Efectos, Usar → formulario →
Aplicar); la escena 3D pone objetos y cámara en el cuadro (viewport con
asas Mover/Rotar/Escalar, clave por cuadro en el historial;
Controles · Relieve y 3D para relieve/web). Se combinan, no se confunden.

## 2. Inventario de archivos de la superficie (nombre claro)

Raíz: `crates/studio-runtime/src/`. La GUI de secuencia es el binario
con feature `desktop` (eframe/egui). «Nombre claro» es cómo llamarlo al
diseñar; el archivo no se renombra en este paquete.

### Cáscara y sistema de diseño — `ui/`

| Archivo | Nombre claro | Qué pinta / decide |
|---|---|---|
| `ui/theme.rs` | Tema Dark Neo | Tokens: grafito, iris/neón por rubro, retícula 4/8/12, radios, tipografía 11/13/15, contraste ≥4.5 por test. Solo presentación |
| `ui/components.rs` | Componentes | Botón de acción (hover/foco animado), títulos, clips del timeline, playhead |
| `ui/shell.rs` | Cáscara | Geometría de paneles izquierdo/derecho, altura del monitor, layout ancho |
| `ui/luma.rs` | Primitivas Luma | Piezas de presentación Luma; reexporta componentes/cáscara |
| `ui/contextual.rs` | Inspector contextual | Qué pestaña del Inspector se recomienda según la selección, con motivo |
| `ui/instruments.rs` | Instrumentos | Scopes (forma de onda/vectorscopio/histogramas) e informe HDR |
| `ui/quality.rs` | Medición UI | Muestras p50/p95 del pase de interfaz y culling horizontal de clips |
| `ui/motion.rs` | Controles vivos (modelo) | Spring interrumpible, FLIP, gesture velocity, Live Physics vs Deterministic Scrub. **Puro, sin egui; ver §3** |

### Ventana principal y rubros — `desktop_sequence.rs` + `desktop_sequence/`

| Archivo | Nombre claro | Qué pinta / decide |
|---|---|---|
| `desktop_sequence.rs` | Ventana del editor | Cabecera (Nuevo/Abrir/Importar, rubros, Conexiones, Controles, Paneles, Atajos, Ayuda, Luma/DOUNO, Exportar), barra inferior, entrega, bucle de tareas |
| `desktop_sequence/room.rs` | Rubros | Páginas Montaje/Edición/Color/Audio/Gráficos/Entrega sobre el mismo documento |
| `desktop_sequence/help.rs` | Ayuda (F1) | Esta explicación dentro del programa: jerarquía por rubro con color, tarjetas, tutorial numerado |
| `desktop_sequence/assembly.rs` | Montaje | Bandeja de medios, armar secuencia, pausas voz/ritmo, preferencias |
| `desktop_sequence/library.rs` | Medios | Bandeja de fuentes (vista derivada; colocar = comando de historial) |
| `desktop_sequence/source.rs` | Visor Origen | Revisar fuente, I/O, sin clips temporales en el timeline |
| `desktop_sequence/viewport.rs` | Vista del timeline | Coordenadas en cuadros, paneo sin mover puntos de edición |
| `desktop_sequence/timeline.rs` | Pistas | Gestos de puntero/teclado → operaciones editoriales |
| `desktop_sequence/fluidez.rs` | Fluidez del timeline | Índice espacial por pista (visibles/imán en O(log N + visibles)) |
| `desktop_sequence/trim.rs` | Recorte de bordes | Arrastrar bordes con imán |
| `desktop_sequence/cuts.rs` | Cortes | Vista de cortes y render del corte real |
| `desktop_sequence/tools.rs` | Herramientas de edición | Marcas, colocar, selección múltiple |
| `desktop_sequence/transport.rs` | Transporte | Play/pausa/JKL, reloj de audio o monotónico, nunca encola cuadros |
| `desktop_sequence/inspector.rs` | Inspector | Pestañas Clip/Movimiento/Color/Texto/Máscara/Sonido de lo seleccionado |
| `desktop_sequence/direct.rs` | Atajos directos | Borradores del Inspector que conservan claves/óptica; Aplicar al clip |
| `desktop_sequence/trial.rs` | Comparar borrador | Probar un ajuste contra lo guardado sin publicar en el historial |
| `desktop_sequence/grade_controls.rs` | Controles de color | Borrador de color ligado a revisión; Aplicar color; escena CE2 con dirty flag |
| `desktop_sequence/color_layers.rs` | Capas de color | Estilos y grades por intervalo; solo la acción confirmada toca el historial |
| `desktop_sequence/wheels.rs` | Ruedas de color | Manipulación directa Lift/Gamma/Gain sin estado paralelo |
| `desktop_sequence/nodes.rs` | Nodos de color | Claves y grafo de grade del clip |
| `desktop_sequence/mastering.rs` | Mastering | DSP de máster compartiendo grafo/perfil/revisión con la entrega |
| `desktop_sequence/motion.rs` | Efectos y catálogo | Pila de efectos del clip (x/16), catálogo de operaciones Usar → formulario → Aplicar/abstención |
| `desktop_sequence/escena3d.rs` | Escena 3D | Viewport 3D, asas Mover/Rotar/Escalar → clave journalada por cuadro |
| `desktop_sequence/conexiones_ui.rs` | Conexiones | Grafo creativo: señales que modulan otras, plantillas, Guardar en historial |
| `desktop_sequence/controles.rs` | Controles | Ventana Montaje/Sonido/Relieve y 3D/Efectos/Buscar (Luma/DOUNO) |
| `desktop_sequence/index.rs` | Índice | Buscar clip/rol/marcador y saltar |
| `desktop_sequence/organization.rs` | Organización | Pista primaria, multicámara, organización del proyecto |
| `desktop_sequence/visuals.rs` | Miniaturas y ondas | Caché acotada de pósters/ondas; sin picos ni miniaturas sintéticas |
| `desktop_sequence/picker.rs` | Selector de archivos | Diálogos del sistema; filtro desde la puerta única de importar |
| `desktop_sequence/review.rs` / `review_file.rs` | Revisión | Gestos de revisión e intercambio offline (solo metadatos salen) |
| `desktop_sequence/suite.rs` | Distribución | Arreglos por tarea del puesto, nunca del historial |
| `desktop_sequence/workflow_test.rs` | Pruebas de flujo | Entrada real a la ventana (requiere FFmpeg/ffprobe en PATH) |

### Modelo de superficie (sin pintar) — raíz del crate

| Archivo | Nombre claro | Qué decide |
|---|---|---|
| `superficie_importar.rs` | Puerta de importar | Extensiones y reglas únicas de ingesta |
| `superficie_entrega.rs` | Destinos en llano | «Para teléfono vertical» → preset real |
| `entrega_gui.rs` | Entrega de la ventana | Preset, subtítulos, estéreo/5.1, abstención previa, resumen QC |
| `superficie_mcp.rs` | Superficie MCP | Contrato del asistente: descubrir, previsualizar, aplicar con inventario |
| `superficie_asistentes.rs` | Asistentes | Modelo que la GUI consume sin payloads de programador |
| `superficie_profesional.rs` | Superficie DOUNO | El espacio profesional y su catálogo |
| `superficie_gen_audio.rs` | Generación de audio | Quinto dominio creativo en la superficie |
| `superficie_splats.rs` | Splats | Foto → Gaussian Splatting → escena del montaje |
| `panel.rs` | Panel VFX/Motion | Catálogo experto de operaciones (modelo) |
| `panel3d.rs` | Modelo 3D | Geometría, pintado del viewport y gizmo que consume `escena3d.rs` |
| `panel_motor.rs` | Selector de motor | auto/nativo/ffmpeg/craft (frontera declarada, nunca silenciosa) |
| `desktop.rs` / `desktop_nodal.rs` | Ventanas V1/nodal | Superficie de compatibilidad y vista nodal; V2 es la principal |
| `preview_upload.rs` | Subida de vista previa | Regiones sucias de textura por teselas 64×64 (ver §3) |

## 3. Principios de superficie: estado honesto

### Retícula viva — parcial

Existe la retícula como tokens (`ui/theme.rs`: grid 4 pt, gutter 8,
padding de panel 12, radios panel/control, jerarquía tipográfica
11/13/15) y la cáscara reparte anchos por fracciones con topes
(`ui/shell.rs`). **No existe** un motor de layout de 12 columnas ni
reflujo animado entre distribuciones: cada panel coloca con el layout
inmediato de egui y los anchos se recalculan por frame. «Viva» hoy =
tokens coherentes + culling (solo se pinta lo visible:
`fluidez.rs`, `ui/quality.rs::visible_x`), no una retícula que se
reorganice sola.

### FLIP / spring / gesture — modelo sí, pintado no (todavía)

`ui/motion.rs` (puro, sin egui ni reloj, 16 tests) implementa:
spring con solución cerrada del oscilador amortiguado (interrumpir
preserva valor y velocidad exactos), `GestureTracker` con velocidad de
gesto, `snap_target`/`fling_target`, FLIP (`Flip`, `diff_layouts`,
`FlipSpring`) y dos modos — Live Physics para interacción y
Deterministic Scrub reproducible para journal/preview/export.

**Honesto**: la GUI pintada aún no consume `ui::motion`. Lo que se mueve
hoy es el hover/foco de botones vía `animate_bool` de egui
(`ui/components.rs`, transición de tokens) y los repaints programados.
Conectar spring/FLIP/gesture a controles reales (conmutar Luma/DOUNO,
abrir paneles, soltar clips con velocidad) es trabajo pendiente de
superficie, no una capacidad ya sentida. La regla ya fijada: la física
viva solo vive en la interacción; scrub y export son deterministas.

### Dirty flags — puntuales, sin sistema general

- **Sí existe** en el borrador de escena CE2
  (`grade_controls.rs::SceneDraft.dirty`): marca cambios, habilita
  Aplicar/Descartar y dispara la vista previa viva del borrador.
- **Equivalente por comparación**: otros borradores del Inspector
  habilitan Aplicar comparando contra lo guardado (`direct.rs`), y los
  borradores van ligados a revisión (si el historial cambia, el
  borrador no se aplica a ciegas).
- **Regiones sucias de píxeles**: la vista previa sube solo las
  teselas 64×64 que cambiaron (`preview_upload.rs`); si cambian más de
  64 regiones o más de la mitad del cuadro, sube el cuadro completo.
  Sin cambios, no sube nada.
- **No existe** un sistema general de invalidación de UI: egui es modo
  inmediato y cada repaint repinta el pase completo de la ventana
  (con culling de clips). Hay ~24 `request_repaint`/
  `request_repaint_after` repartidos (transporte, espera de tareas,
  scopes) en vez de un planificador único de repintado. Es el hueco
  principal si se quiere «solo repintar lo sucio» en la interfaz.

### Batching wgpu y presupuesto cero sorpresa — en el render, no en la UI

- **La UI no usa wgpu**: eframe 0.31.1 con backend `glow` (OpenGL) y
  fuentes por defecto (`crates/studio-runtime/Cargo.toml`, feature
  `desktop`). El batching de formas/texto que haya es el interno de
  egui (teselación por textura/recorte); EdiT no tiene un batcher
  propio de UI ni presupuestos de draw calls de interfaz.
- **wgpu vive en el render residente** (`crates/linear-render`,
  feature opcional `gpu`, wgpu 0.19.4): el grafo completo de
  composición/color corre residente y se envía **un submit por banda**
  con todos los despachos en un solo encoder (programa, parámetros y
  entrada se suben una vez). Las operaciones sueltas
  (`resident_push_*`, `blend`) sí hacen un submit por operación.
- **Presupuesto cero sorpresa**: programa ≤ 16 384 vec4
  (`PROGRAMA_VEC4`), despachos ≤ 4 096 slots (`PARAMS_SLOTS`),
  superficies fijas + extras solo si el anidamiento las exige, VRAM
  calculable antes (`vram_asignada_bytes`). Si el grafo supera el
  presupuesto o no hay adaptador real, **abstención nombrada** y ruta
  CPU universal — nunca un resultado distinto en silencio. El
  planificador Roofline decide CPU/GPU con medición real (sonda), no
  con suposiciones.
- **Límites honestos**: la lectura de vuelta es síncrona
  (`map_async` + `poll(Wait)`) por banda; no hay zero-copy
  D3D11/DXGI certificado ni medición en GPU física de Mau todavía.
  «Cero sorpresa» cubre presupuesto y abstención, no latencia física.

### Presets firma — propuestos, no implementados

Hoy existen 12 presets de **entrega** (`crates/export/src/
entrega_preset.rs`): `master_y4m_wav`, `mp4_pcm`, `png_wav`,
`mp4_distribucion`, `mov_distribucion`, `mkv_distribucion`,
`gif_animado`, `mp4_hdr10`, `webm_distribucion`, `mp4_hevc`,
`mp4_hevc10`, `mp4_hlg`, más Entregar todo. Son formatos de salida,
no firmas creativas.

**Propuesta de presets firma** (paquete con nombre que fija look +
ritmo + entrega de una vez, journalado y deshacible como una sola
operación; si una parte no puede cumplirse, abstención nombrada de esa
parte, no del paquete entero en silencio):

| Firma propuesta | Fija | Entrega |
|---|---|---|
| Fiesta vertical | Ritmos Equilibrado, color vivo por escena, título Motion con humo, −14 LUFS | `mp4_distribucion` vertical + subtítulos en pista |
| Cine SDR | Color fílmico (curvas suaves, grano leve), Ritmos Narrativo, diálogo al frente | `mov_distribucion` + máster `master_y4m_wav` |
| Cine HDR | Como Cine SDR con PQ/BT.2020 y rodilla validada | `mp4_hdr10` (+ SDR derivado declarado) |
| Diálogo limpio | Limpieza de voz, buses diálogo/música, subtítulos transcritos revisados | `mp4_distribucion` + WAV de mezcla |
| Archivo maestro | Sin look, mezcla nativa, todo el perfil verificado | Entregar todo |

Reglas para cuando se construyan: la firma es un borrador compuesto
(se revisa parte a parte antes de Aplicar), entra en el historial como
una entrada con inventario entra/cambia/no-entra, es compartible entre
usuarios de EdiT como plantilla, y nunca pisa ajustes que el usuario
ya aplicó sin decir cuáles cambia.

## 4. Qué falta para que la superficie se sienta como se describe

1. Consumir `ui::motion` en controles reales (spring/FLIP/gesture en
   conmutador Luma/DOUNO, paneles y soltado de clips), con
   `EDIT_UI_REDUCED_MOTION` respetado.
2. Planificador único de repintado + dirty flags de paneles, para no
   repintar la ventana entera por cada aviso.
3. Presets firma como borrador compuesto journalado (§3).
4. Certificación física: GPU real (latencia/VRAM medidas), HDR y
   4K60 en el equipo de Mau; la UI glow no certifica eso.
