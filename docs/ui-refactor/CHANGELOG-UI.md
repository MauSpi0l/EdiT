# Changelog UI

## Fase 0
- Auditoría inicial y mapa propuesto en AUDITORIA.md, sin cambios funcionales.

## Fase 1 — candidato
- Tema nativo opcional, tokens semánticos, colores ámbar y grises azulados, tipografía y espaciados de controles.
- Integración mínima con Production Studio, Sequence Studio y Nodal Studio. No cambia lógica de edición, rutas, exportación, audio, renderizado ni contratos.
- Tres pruebas unitarias de tema. LUMA no modificado. No dependencias nuevas.
- Para activar: PowerShell `$env:EDIT_UI_RESTYLE = '1'; .\\START-STUDIO.cmd`. Para volver: `Remove-Item Env:EDIT_UI_RESTYLE -ErrorAction SilentlyContinue` y reiniciar.
- Estado: candidato pendiente de CI exacto, comprobación visual y lint separado. No promoción a main.

## Fase 2 — primer candidato AppShell / componentes
- Fase 1 pasó CI profesional, editorial y tres pruebas de tema en ambos sistemas; dos workflows CE2 omitidos, sin captura ni lint independiente.
- Navegación contextual de salto, límites de paneles y espacio para timeline. Componentes nativos: encabezados, botones de acción con transición/foco, lectura temporal, clips por rol y cabezal. Todo opt-in.
- Dos pruebas de presentación nuevas. Pendiente CI exacto. No layout completo, docking libre, Fase 3 completa ni merge.
