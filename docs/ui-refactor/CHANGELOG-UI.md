# Changelog UI

## Fase 0
- Auditoría inicial y mapa propuesto en AUDITORIA.md, sin cambios funcionales.

## Fase 1 — candidato
- Tema nativo opcional, tokens semánticos, colores ámbar y grises azulados, tipografía y espaciados de controles.
- Integración mínima con Production Studio, Sequence Studio y Nodal Studio. No cambia lógica de edición, rutas, exportación, audio, renderizado ni contratos.
- Tres pruebas unitarias de tema. LUMA no modificado. No dependencias nuevas.
- Para activar: PowerShell `$env:EDIT_UI_RESTYLE = '1'; .\\START-STUDIO.cmd`. Para volver: `Remove-Item Env:EDIT_UI_RESTYLE -ErrorAction SilentlyContinue` y reiniciar.
- Estado: candidato pendiente de CI exacto, comprobación visual y lint separado. No promoción a main.
