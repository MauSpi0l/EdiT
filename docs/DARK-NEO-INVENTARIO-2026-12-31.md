# EdiT Dark Neo 2026 — inventario botón→función→conexión y sistema de diseño

Sello: **EdiT · BY MAUCHRYS**. Orden de uso: Importar → Montaje (ritmo/escenas) →
Edición (timeline/inspector) → Color → Audio → Gráficos → Exportar/Entrega (QC).
Luma = rápido/asistentes; DOUNO = profesional/paneles; mismo journal, sin perder
estado al conmutar. Backend oculto; abstención nombrada, nunca pérdida silenciosa.

## Mapa por rubro (estado: ✅ aplica journal/preview/export · 🟡 archivo/insumo · 🔴 abstiene nombrado)

| Rubro / botón | Para qué | Conexión | Estado |
|---|---|---|---|
| Cabecera Conexiones | Grafo creativo: un gesto mueve otros | journal conexiones → preview | ✅ |
| Controles | EDL, sonido, relieve/3D, efectos, Buscar Luma/DOUNO | journal/CLI según grupo | ✅/🟡 |
| Luma/DOUNO | Conmutar espacio sin perder selección/playhead | estado sesión, mismo journal | ✅ |
| Nuevo/Abrir/Importar | Proyecto e ingesta con inventario entra/cambia/no-entra | reconocimiento 36/36 → journal | ✅ |
| Montaje | Escenas, corrientes, estilo por referencia, ritmo | análisis → propuesta → journal undo | ✅ |
| Edición timeline | Cortar, recortar, mover, marcas, pistas M/S, zoom/imán | commands Edit → journal → preview/export | ✅ |
| Inspector Clip | Transformar, transición 33 tiles, tiempo/pista, capas | borrador → Aplicar → journal | ✅ |
| Inspector Color | Ruedas Lift/Gamma/Gain, curvas, LUT, HDR, capas | PipelineColor → preview=export | ✅ SDR; HDR parcial 🔴 |
| Inspector Texto | Títulos cinéticos, animadores, texto 3D | journal gráfico → render | ✅ |
| Inspector Máscara | Rotoscopia, seguir sujeto, Bézier | journal → render | ✅ |
| Inspector Movimiento | Efectos 38 tiles, fusión 12, lente, estabilizar, catálogo 50 | formulario Usar → journal (20), archivo (4), abstiene (26) | ✅/🟡/🔴 |
| Audio mezclador | LUFS, buses, DSP, limpieza, transcribir, montaje musical | mezcla en journal → export/QC; monitor 5.1 🔴 | ✅ |
| Gráficos | Mover/escalar/girar/3D, escena 3D, splats, relieve web | journal → render por cuadro | ✅ |
| Proyecto | Subtítulos cues en journal, OTIO/EDL, multicámara, organización | journal → MP4 mov_text / intercambio | ✅ |
| Entrega/Exportar | 12 presets, Entregar todo, QC llano, Estéreo/5.1, subtítulos | RenderPlan/QC → archivo verificado | ✅ |
| Ayuda (HELP) | Para qué sirve cada cosa, tutorial, Ritmos, IA/MCP | solo lectura, no toca journal | ✅ |
| IA/MCP | Prompt→bloques→EdiT construye, sin aprobar por operación | MCP stdio → journal undo; línea roja borrar/publicar | 🟡 sin ventana pintada |

Catálogo 50 operaciones (panel.rs `catalogo()`): 20 aplican al journal desde
formulario, 4 con archivo e inventario, 26 abstienen nombrando insumo exacto
(SDK RAW cine, corpus Voice, clave firma, material/archivo). No están rotas:
aplicar sin insumo fingiría resultado o perdería elementos.

## Principios Dark Neo aplicados

- Retícula 12 columnas / 8 pt: gutter 8, grid 4, padding panel 12, botón 10×6.
- Tiempo material: playhead neón, ondas/scopes visibles, timecode instrumento.
- Tipografía instrumento: jerarquía 11/13/15, mono para tiempo/medición.
- Superficies baja fricción: negro azulado profundo, bordes neón por rubro
  (violeta acción, cian video/ambiente, magenta gráficos, verde diálogo),
  radios panel 14 / control 9, sliders con estela, selección trazo 1.5.
- Contraste texto normal ≥4.5 verificado por test (tokens theme.rs).
- Trazabilidad: borrador vs aplicado, Revisar→Confirmar, abstención con motivo,
  QC llano y digest/journal visibles en lenguaje de edición.
- Controles vivos (ui/motion): spring interrumpible con velocidad, FLIP,
  gesture velocity, Live Physics vs Deterministic Scrub reproducible,
  spec declarativa inspeccionable. Determinismo manda en scrub/export;
  física viva solo en interacción, nunca en el resultado editorial.
