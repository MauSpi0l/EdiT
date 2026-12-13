# Registro central de integración y pendientes — EdiT Studio
Corte: 2026-12-12. Padre de migración 01b7c1be097e01e573164ec27face7e3213e8b7e (PR #122); AppShell 5c154f2 (PR #121). Este inventario inicial se basa en código y documentación del árbol padre, no acredita todos los PR históricos ni hardware. Una función de motor no se considera terminada para usuario hasta disponer de superficie real y pruebas. Mantener este archivo en cada PR que cambie capacidades, incluida la incorporación de motores nuevos.

Estados: N = control nativo existente (no implica flujo completo certificado); W = control web LUMA existente; P = exposición parcial; M = pendiente de migración/validación. No habilitar botones ficticios. El usuario no tiene que conocer el nombre técnico del motor.

| ID | Familia / referencia | Superficie actual comprobable | Brecha de integración y criterio de cierre |
|---|---|---|---|
| I01 | Journal V2, E1–E11 montaje | N: Sequence Studio, corte, trim, selección, undo/redo, OTIO cortes | M: layout ancho y arrastre, nesting y multicam según soporte real; prueba de revisión/identidad, no prometer paridad OTIO completa |
| I02 | Ingesta R12, E35–E40 | N: bandeja y arrastre; W: importación nativa | M: gestión de medios/búsqueda, progreso/cancelación, relink/proxy verificado; no mostrar formatos no admitidos |
| I03 | Color C1–C6 / CE2, docs COLOR-STUDIO-C*, CE2-* | P: Sequence efectos SDR y luz localizada; W: colorControls con primarias, ruedas, curvas, scopes y CE2 | M: migrar controles reales y autoridad cromática al workspace nativo, definir compatibilidad por operación, comparar salida en dominio admitido; no inventar ruedas/scopes nativos |
| I04 | HDR R7–R9 / R13 | P: gesto gráfico HDR experimental, vista previa Sequence SDR; W: controles HDR existentes | M: presentación HDR física, señalización SDR/HDR, GPU resident y A/V; medir hardware, no confundir Present con visualización certificada |
| I05 | Audio E13–E15 | N: mixer, medición, escucha, separación, restauración, perfiles | M: instrumentos y workspace audio; vincular datos reales y revisión del journal, validar salida, ganancia, latencia y escucha |
| I06 | Motion E22–E23 | N: Tipografía y gráficos, keyframes posición, animadores, fuentes variables, texto 3D | M: inspector contextual y manipulación directa, pruebas de gesto y equivalencia render; mantener diseño por selección |
| I07 | Rotoscopia E18 / tracking T01–T13 | P: seguimiento guiado de luz, máscara revisable, rotoscopia | M: exposición de identidad/seguimiento solo tras validar candidato y métricas, revisión humana y control de máscaras; corpus independiente pendiente donde corresponda |
| I08 | Profundidad E17 / E24–E30 | P: profundidad estéreo en Proyecto; Nodal de prueba | M: elegibilidad, cobertura y precisión mostradas con evidencia, no presentar reconstrucción general como certificada |
| I09 | Ritmo / transcripción E31–E40 | N: montaje por voz y ritmo, subtítulos, comparación cortes | M: precisión temporal/palabras, paquete opcional Windows, WER y audición; no fabricar detección ni métricas |
| I10 | Composición E16/E17 | N: Nodal Studio separado, grafo de prueba y guarda copia; W: composición existente | M: panel profesional y conexión de nodos solo si admitida, mantener fijación revisión/digest y distinguir prueba de edición |
| I11 | Exportación / Production Studio | N: entrega, revisión, exportación con controles existentes | M: flujo de entrega profesional, recibos, errores y compatibilidad; pruebas de salida |
| I12 | Rendimiento / preview / adaptive scheduler | N: respuesta del visor, P95, ajuste automático; Q01: tiempos de update | M: perf real de CPU/GPU/RAM, latencia input→present, A/V, 4K y reposo; no estimar a partir de tiempo de update |
| I13 | Agente local / MCP | W/CLI según rutas documentadas; no se presupone UI nativa | M: identificar operaciones autorizadas, preflight, confirmación, recibos, auditoría y permisos; sin ampliar RPC |
| I14 | LUMA native-session y browser | W: workspaces, Color, Audio, Composición, Entrega | M: armonizar tema y controles después de desktop, preservar CSP, IDs y contratos; no mezclar modelos browser y journal |

## Backlog ordenado
| ID | Trabajo | Gate / evidencia |
|---|---|---|
| Q00 | Certificar #121 y #122 exactos, revisar logs, skips y lint | No integrar independientemente; FF únicamente tras padre/candidato aprobados y revisión visual |
| Q01 | Movimiento reducido, semántica clip, culling y métricas UI | Código candidato; 3 pruebas nuevas + CI; test lector real y perf pendiente |
| Q02 | Instrumentos reales inferiores, sin duplicar mixer | M02, reordenar presentación sin duplicar handlers y sin alterar prioridad de acciones |
| Q03 | Inspector contextual y componentes de precisión | M03/Fase 3: sliders, toggles, foco, accesibilidad de nodos y curvas |
| Q04 | Color / Audio / Motion / Nodal / Production | M04–M07 según I03–I11, un candidato por superficie y trazabilidad |
| Q05 | Accesibilidad de aplicación completa | Tab/Shift+Tab, teclado, foco visible, lector de pantalla Windows, contraste texto AA de pares y controles; DPI 100/150/200%, 900x600, 1280x760, 1920x1080 |
| Q06 | Rendimiento comparativo | Mismo fixture, resolución, hardware y SHA, 30 repeticiones mínimo tras calentamiento; P50/P95/P99 de actualización e input→present; CPU/GPU/RAM, FPS y drops, sin confundir métricas |
| Q07 | Certificación visual y empaquetado | Capturas antes/después reales, flag off/on, lint y build/test/check, recibos, instalación, no regresión |
| Q08 | Consolidación de UI | Documentar tokens/componentes, eliminar solo código muerto probado y unificar rama tras certificación |
| Q09 | Descubrimiento y alta continua | Revisar PR de motor: SHA, API disponible, destino visible, control/estado/error, tests, límites, evidencia física si aplica, y dependencia; no dar por integrado lo no expuesto |

## Protocolo de rendimiento (metas propuestas, no resultados)
UI a 60Hz: presupuesto de 16.67 ms para frame completo; objetivo de update P95 <= 8 ms en equipo de referencia, medir por separado composición, GPU y presentación. Comparación flag off/on: no degradar trabajo editorial, export ni calidad; mismo contenido/zoom y misma configuración. Registrar reposo sin reproducción, arrastre, zoom, timeline largo, scrubbing, color y mezcla. Muestras Q01 son ventana de update, no sustituyen perfil de sistema ni prueba de reproducción. Iris Xe y Windows 11 requieren ejecución real. Si una meta no se cumple, registrar coste y corregir con pruebas de equivalencia.

## Contrato para cualquier motor nuevo
1. Identificar PR/SHA y punto de entrada real (crate, API, comando).
2. Registrar ubicación en Studio y alcance, estado y condiciones de disponibilidad.
3. Reutilizar autoridad y contratos existentes. El control solo debe habilitarse con capacidad real, no por el nombre del motor.
4. Exponer progreso, cancelación, errores y resultados cuando la API realmente los provea; conservar autorización y revisión del journal.
5. Verificar operación e interfaz: flag legado, prueba de paridad de salida, teclado, coste de actualización y captura real. Registrar límites y evidencia.
6. No fusionar ni marcar completado por compilación solamente; registrar evidencia de cada gate y skips.

## Q02 — instrumentos reales, primer candidato
- Panel inferior derecho redimensionable (~25%, acotado), timeline restante, mixer y diagnóstico existentes reubicados una vez; compact mantiene mixer/diagnóstico anteriores y añade scopes opcionales. No recrear Mix, no duplicar acciones. Orden mixer cambia después del monitor en modo ancho; dispatch final conserva prioridad. Verificar escucha, corte, busy, foco y acciones simultáneas.
- I03: scopes nativos sobre captura del RGB SDR visible, FilmCraft histogram/waveform/parade/vectorscope + paint. Muestra nearest <=128x72 (27,648 bytes RGB), worker bajo demanda, máximo uno activo, cuatro texturas de trazas acotadas (<=212,484 bytes RGBA de contenido; sin incluir overhead/temporales). No copia completa, no nueva decodificación, no lectura GPU, no disco. Frame/epoch identifican captura anterior. No es scope continuo/HDR, ni oráculo de salida a máxima resolución. Histograma comparte conteos FilmCraft y usa raster de barras propio. No cambia algoritmo de motor.
- I05: mixer conserva controles y despacho de MixAction; medidores existentes son de la última exportación, no reproducción. Q02 no crea un motor de medidores en vivo. I12: métricas de actualización y preparación en mismo panel, sin inventar GPU/CPU/RAM. Pendiente medidores en vivo con tap real, validación cromática física y refresco adaptativo solo si medido.
- Tres pruebas nuevas (muestra, imágenes reales de señal plana, ancho); CI y captura pendientes. Registrar resultados por SHA y límites. Mantener Q03–Q09 abiertos.

## Q02.5 — telemetría de escucha nativa (candidato)
- I05: pico y RMS estéreo de PCM entregado al callback CPAL de Escuchar selección V2, con flag y native-audio. Reutiliza PCM del motor y cola existente; mailbox último valor sin copias completas. No es medidor DAC, true peak, LUFS, playback continuo ni post-fader por pista independiente. Históricos siguen separados. 3 pruebas unitarias del tap; CI de feature y dispositivo físico pendientes.
- Pendientes: Q02.5b medición física latencia/underruns/cancelación y comparación con FFplay; Q02.5c medidores por pista y buses solo si se conecta salida real de cada etapa; Q02.6 scopes adaptativos; Q02.7 HDR; Q03 inspector contextual. Mantener orden de certificación #121–#124 antes de promover.

## Q02.5b–d — instrumentos acústicos ampliados
- #125 57019d2 falló E0500 en UI quality (Windows/Linux); corrección fdfa457 preserva préstamo por campo. Este candidato depende de ese SHA corregido. No promoción hasta CI.
- b: diagnóstico CPAL (retardo informado, primer envío desde inicio de transporte, muestras enviadas, underruns, lock misses, máximo tiempo de tap). No certificación física: falta loopback, percentiles, comparación sin telemetría. Protocolo: mismo dispositivo 48k estéreo F32, 30 repeticiones de 10 s, registrar dispositivo/driver, SHA, buffer, P50/P95/P99 loopback y preparación por separado; repetir bajo carga, cancelar y comprobar salida silenciosa. No usar timestamp CPAL como DAC medido.
- c: pista y bus post-fader/pre-DSP por bloque original del grafo (1024 frames DSP, 8192 caché, parciales en límites); copia solo resúmenes pico/RMS ya calculados, incluidos aciertos caché, máximo 1500 bloques, 30 s. Selección del bloque por cursor PCM enviado; no medición independiente de pista en dispositivo ni exactamente ventana 20 ms. UI muestra fuente y alcance. Pendiente meter por canal en pistas, suavizado y prueba física.
- d: Peak Hold máster por sesión, sin perder picos de ventanas no vistas, reinicia por nueva escucha. LUFS integrada/máximas momentánea y corta del intervalo completo tras reproducción, misma ponderación K y gating existente; lectura PCM por chunks 4096, no copia completa. True peak estimado por sinc ventana 32 taps, 4x, zero padding en límites; no conformidad BS.1770 Annex 2, falta corpus oficial y comparación externa. No análisis avanzado dentro del callback; no retraso inicial por esta segunda pasada, tarea sigue ocupada hasta terminar/cancelar análisis. No LUFS en tiempo real. Q02.6/Q02.7/Q03 siguen abiertos.

## Q02.5d / Q02.6 / Q02.7 / Q03 — instrumentos e inspector
- Dependiente de #126 e906e41; no mover ni fusionar candidatos anteriores. True Peak: FIR de 48 coeficientes y cuatro fases, referencia ITU-R BS.1770-5 Annex 2 pp.18–19; pruebas sintéticas equivalentes a EBU Tech 3341 (2023) 15–19, no archivos oficiales. Pendientes 20–23 y corpus oficial, CI exacto y tolerancias. No declarar conformidad normativa integral.
- Scopes SDR: auto opt-in sobre cuadro visible estable, un worker, sin backlog, captura manual conservada; intervalo min 125 ms, max 2 s, ocho veces coste de cálculo previo. No analizar durante arrastre, gesto, espera o reproducción de gráficos; sin repintado periódico en reposo. No afirmar frecuencia física ni uso CPU medido. Muestreo original <=128x72.
- HDR: captura explícita mediante preview::Session Mode::HdrPq10, revisión/digest del journal, espera en worker, cancelación y timeout 120 s; analiza bytes PQ10 nativos del compositor de referencia tras mapeo, no SDR ni superficie residente. ST2084 LUT 1024, luminancia Rec.2020, waveform/histograma log(1+nits), RGB máximos, recuentos >100/400/1000. Muestra <=9216; memoria de motor y fotograma PQ10 completo siguen existiendo, no afirmar cero copia o HDR físico. No segundo compositor persistente; libera sesión al concluir. Pendiente scope de superficie residente, parade/vector HDR, comparación CPU/GPU y calibración física. 
- Inspector: pestañas Todo/Montaje/Color/Gráficos/Máscara/Movimiento sobre controles existentes; conserva handlers, orden y autoridad editorial, bloquea cambio de pestaña durante tareas/gestos. No agrega motores ni controles sin respaldo. Todo por defecto, legacy sin pestañas. No es todavía inspector independiente por objeto de audio/3D ni workspace cromático completo; falta migrar controles especializados de LUMA y validar interacción física. Pruebas sintéticas de FIR, temporización, PQ10 y visibilidad. CI y revisión real pendientes.

- Refinamiento: scopes SDR durante reproducción solo cuando el cuadro está preparado y coincide; texturas reutilizadas. HDR añade parade PQ y vector BT.2020 NCL; rasteriza una sola vez, selección usa textura. No equivale a scopes residentes. Gate oficial EBU 15–23 habilitado como test explícito (requiere corpus auténtico; no ejecutado). Evidencia y procedimiento en CERTIFICACION-INSTRUMENTOS.md.

## Q02.7.1 / Q02.5d.1–2 continuation
- HDR resident draft scopes: same D3D11 texture SRV, 64x36 GPU sampling, 9 KiB mailbox, nonblocking Map, 125ms cap; prior sample frame labelled draft, no full frame readback. WARP test; real hardware cost not measured. Not yet committed-frame continuous scopes. Enable EDIT_HDR_SCOPES=1 explicitly with resident/unified route. See certification document for limits.
- Dynamic LUFS (M/S/I) in selection audition: feeder-derived K energy, 100ms hops, publication gated by submitted frames, no new callback work. 30-second bound, source discontinuity invalidation and device gaps disclosed; full timeline playback remains open.
- EBU original 15–23: blocked by inaccessible binary and terms; test strengthened to authorized local originals with SHA and stream decode, no recordings in repo. 0/9 official cases executed; no certification claim. Keep independent physical and normative gates open.

## Production instrumentation candidate
# Production gate — instruments and native inspector
## Candidate scope
Dependent on #128 3f79994. Code is not physical certification. Feature flags and existing journal/engine authority preserved. No main changes.
- HDR: SC02 samples finished PQ10 slot, tags committed/draft, GPU timestamp/disjoint query and nonblocking Map/GetData(DONOTFLUSH). 9 KiB; measured compile/setup, CPU issue, map/copy, IPC, GPU dispatch; queries unavailable => null. Runtime no flush or active wait. Continuous committed receipts via existing HDR async transport and LUMA monitor indicator. Scope telemetry in HdrAsyncStatus includes full-generation coarse 100us upper quantiles, total readback and ready/not-ready counts. No claim that receipt timing equals displayed event. Native egui draft HDR scopes show measured costs. Committed LUMA has receipt/diagnostic, not yet all four native HDR plots in continuous playback. SC02 needs matching rebuilt helper, cannot use older executable with scopes enabled.
- SDR: actual worker wall time, CPU snapshot, texture content bytes and CPU egui update time measured in panel; not GPU upload timing or process memory. No new background polling.
- Audio: direct audio clip selection, track controls, dialogue envelopes and range audition; no independent trim/move beyond existing contracts. Graphics: direct highlight by title identity, existing owner retained only for title handlers; filtered graphic inspector, selected title, existing advanced editor. Locked controls keep engine authority. Legacy selection preserved.
- Native color: revision-bound explicit draft, SetColorProgram transaction, same canonical LUMA SDR/HDR types. Primaries, exposure, saturation, contrast, vibrance, blacks/shoulder, seven zones, master/RGB point curves, matrix, qualifier, region, strength, inline LUT, node/mix, HDR advanced exposure/three zones/saturation. Retains other fields, keys, graph routing; no silent destructive replace. No per-slider rendering. Not full LUMA feature parity (CE2 scene curves/constraints, spatial warper, camera matching, calibration, film finish, preview comparison still pending).
- Continuous LUFS: full-sequence audio-only master audition in native CPAL, up to existing 7200-second timebase and graph staging limits. K-weighted 100ms hops, rolling 30 hops, sorted absolute-gated energies and exact relative gate, 64 latest summaries; max 72,000 f64 energies (~563 KiB payload). Full prepared PCM is still written to temporary disk by existing renderer (max ~2.76 GB at 2h), not full PCM RAM; startup cost unmeasured. Track/bus prepared timelines and final excerpt true peak only <=30s, master live M/S/I available longer. Does not integrate LUFS into browser A/V or continuous native V2 video playback. Device gaps disclosed. Tests prefix parity and >30s. No normative certification.

- Physical gate protocol: [PRODUCTION-INSTRUMENT-GATE.md](PRODUCTION-INSTRUMENT-GATE.md). Hardware, authorized EBU, continuous A/V LUFS and complete native color workspace remain open.

## A/V integration and optical workflow
- See AV-INTEGRATION.md. HDR committed scope plots + logical audio cursor LUFS; AVL energy gate; adaptive costs; independent imported audio transactions; typed CE2 scene controls; optical PQ10 pattern assistant. No physical results, no complete native A/V, SDR A/V LUFS or full CE2 migration. EBU originals pending.

## Q08.1–3 native integration
- Native CPAL controller over verified HDR transport, bounded PCM ring, committed scopes/LUFS and exclusive owner. All-pixel HDR histogram/maximum GPU reduction SC03 plus spatial sample, adaptive cadence. Resident CE2 post-composite draft hot swap with source/halo admission. See NATIVE-AV-CE2.md. Physical playback, native SDR, interactive grading while playing, original EBU and full LUMA parity open.

## Editorial core authority
- See EDITORIAL-TOOL-AUTHORITY.md: exact resolver, unified placement, explicit targets, Replace, Ripple start and sync dialogue. Fit to Fill remains ratio-only until schema/render/audio agreement. Inherited native audio compile error corrected in cumulative candidate. Main untouched.

## Advanced editorial registry
- [CAPABILITY-REGISTRY.md](CAPABILITY-REGISTRY.md): preserves user 80-map and separate 44-list; ADV01–09 candidate controls and constraints. No invented mapping or implementation for remaining points.

## Organization ADV10–22
- See ORGANIZATION-STRUCTURE.md and CAPABILITY-REGISTRY.md. Catalog, subclips, duplication, camera events/FFT/TC, permutation, stacking and magnetic policy candidates. True nested/compound renderer, 64-camera multiview and recursive storyline remain gaps.
