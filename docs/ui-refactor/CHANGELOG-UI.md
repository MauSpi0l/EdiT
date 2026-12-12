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

## Migración 01 — Sequence Studio / layout ancho
- Candidato dependiente del AppShell 5c154f2 en rama aislada, sin mover PR #121.
- Fila superior de tres paneles y timeline inferior ancho con separador horizontal; compact fallback y protección de cambio de modo durante gesto.
- Dos pruebas nuevas, geometría y corte desde layout ancho contra journal real. Pendientes CI, lint y captura Windows; no es migración de todas las pantallas ni docking completo.

## Q01 — calidad y trazabilidad
- Movimiento reducido común; semántica y foco para hit targets existentes de video; texto de regla contrastado.
- Culling de marcadores/propuestas fuera de pantalla, construcción diferida de etiquetas y métricas UI de 120 muestras.
- Registro de integración y backlog común de Studio, tres pruebas adicionales. Candidato dependiente, no certificado ni fusionado.

## Q02 — instrumentos reales
- Panel inferior derecho para mixer/diagnóstico existentes; timeline conserva resto. Scopes SDR nativos bajo demanda desde RGB del visor, FilmCraft, worker único y cache de texturas acotada.
- Tres pruebas nuevas; candidato dependiente, no certificación física ni medidores en vivo.

## Q02.5 — telemetría acústica
- Escucha nativa V2 opt-in mediante PCM verificado y transporte CPAL existente; tap post-drain, mailbox atómico, peak/RMS L/R, 20 ms nominales. UI distingue escucha real, preparación y fin. Sin medidores de pista vivos, ni telemetría FFplay; pruebas y certificación física pendientes.

## Q02.5b–d
- Corrige E0500 del medidor inicial, agrega diagnóstico de dispositivo, peak hold, resúmenes de pista/bus sincronizados al cursor de envío, análisis acotado de sonoridad/pico interpolado tras escucha. No certificación física ni dBTP normativo. Candidato dependiente.

## Q02.5d–Q03
- FIR ITU, pruebas EBU sintéticas, scopes SDR adaptativos, captura de instrumentos PQ10 y categorías del inspector real. Candidato dependiente, sin certificación integral o física; ver notas.

- Reutilización de texturas, scopes HDR parade/vector y gate oficial EBU explícito; CI adicional para instrumentos/inspector y FIR. Sin resultados físicos.

## Resident telemetry
- Dynamic LUFS M/S/I aligned to submitted samples; compact GPU resident draft scope sampling with 9 KiB staging and nonblocking readback; existing WARP parity test extended.
- EBU official local authorized gate hardened; not executed. No physical validation yet.

## Production instruments
- Measured GPU/IPC scope telemetry, committed HDR receipt and generation stats, independent timeline audio/title selection, canonical LUMA grade drafts, full-sequence master LUFS and SDR scope diagnostics. Hardware offscreen test opt-in; physical gate and EBU remain pending.

## A/V integration and optical workflow
- Committed HDR scopes, audio lane master LUFS with AVL energy index, adaptive instrumentation, standalone imported audio edit, native CE2 primaries and optical measurement helper. No hardware or EBU certification.

## Q08.1–3
- Rust native HDR A/V controller, GPU full-frame luminance reduction, persistent scene-color updates with explicit provisional UI and gates. Matching presenter rebuild required. Physical and exact CI pending.
