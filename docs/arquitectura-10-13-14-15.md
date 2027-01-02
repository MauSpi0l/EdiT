# Arquitectura 10/13/14/15 — auditoría de código y cierre

Auditoría sobre el árbol `65317c1` (shell HTML v4+, egui, puente
Rust MCP/ECAP) de los apartados 10 (UI integral), 13
(eficiencia/rendimiento/tokens), 14 (exportación/QC) y 15
(certificación E2E), con lo implementado en esta rama marcado
**(nuevo)**. Estados: **conectado** = existe y lo usa la
superficie real; **parcial** = existe con frontera declarada;
**ausente** = no existe (con ruta de solución, no callejón).

## 10 · UI integral

| Pieza | Estado | Evidencia / frontera |
|---|---|---|
| Paneles redimensionables | conectado | shell: grips L/R/timeline + altura de pista (`dragGrip`, `--lw/--rw/--tlh`); egui: `SidePanel::resizable` |
| Paneles acoplables/desacoplables | parcial | dock contextual por workspace + ocultar L/R; sin ventana flotante ni detach a otra ventana del SO (ruta: viewport egui secundario / `window.open` con estado compartido) |
| Layouts persistentes | conectado | presets LUMA/DOUNO/Color/Audio/Motion/VFX/3D + disposición en `localStorage` restaurada al abrir; **(nuevo)** layouts de usuario con nombre (guardar/aplicar/borrar) |
| Fullscreen de panel | conectado | visor ya; **(nuevo)** visor/proyecto/inspector/timeline desde el menú de disposición |
| Multimonitor | parcial | fullscreen por panel lo coloca el SO en su pantalla; sin ventana de programa dedicada a segundo monitor (ruta: viewport egui `show_viewport_deferred` con el frame del visor) |
| DPI / escala | conectado | `devicePixelRatio` en canvas/scopes/meters; escala UI 90–125% persistida; egui hereda `pixels_per_point` de eframe (sin control propio) |
| Teclado | conectado | shell: transporte J/K/L, flechas, I/O, C, Alt+1…8, Ctrl+K/J/Z/Y/D; egui: Ctrl+K/I/O/E, Alt+1…8, F1, flechas |
| Menús contextuales | conectado | shell: visor y clips (`oncontextmenu`); egui: `context_menu` en timeline; menús acotados, nunca pantalla completa |
| Atajos personalizables | conectado **(nuevo)** | shell: 11 acciones reasignables desde Ayuda, persistidas, conflicto rechazado nombrando la acción dueña; transporte fijo declarado. egui: solo tecla de corte configurable (`panel.cut_key`) |
| Búsqueda global de comandos | conectado | Ctrl+K con categorías, sinónimos es/en y contexto (shell y egui) |
| Progreso | parcial→conectado | egui: worker con estado; shell: la entrega era un temporizador simulado con QC fingido — **(nuevo)** progreso real por trabajos `ex.out` terminados y QC del recibo; sin puente, abstención nombrada |
| Cancelación | conectado | egui: bandera del runner; **(nuevo)** shell y cola: entre trabajos (el render en curso termina con su recibo, declarado) |
| Recuperación | conectado | journal transaccional + `session::integridad::recuperar` (prefijo válido byte a byte); puente persiste exec/budget/historial; **(nuevo)** cola de entrega reanudable por manifiesto+sha256 |

## 13 · Eficiencia, rendimiento y tokens

| Pieza | Estado | Evidencia / frontera |
|---|---|---|
| Paralelismo | conectado | pool persistente con DAG (`performance::ejecutor`), audio en paralelo al vídeo en entrega, scheduler A/V por política |
| SIMD | parcial | kernels AVX2/FMA y SSE4.2/AVX-512 con detección en runtime (`nucleos::ejecucion`, `performance::fisico`); NEON declarado sin kernel propio medido en Apple Silicon físico |
| Cachés | conectado | caché de bloques de audio, frames preview, caché L1/L2 con desalojo (`performance::memoria`), presupuesto por RAM libre real |
| Pool de memoria | conectado | arena de bytes reutilizable + pool de búferes con adopción sin copia (mismo puntero verificado en test) |
| Decode incremental | parcial | seek exacto e índice temporal en media-io; sin decode especulativo por GOP medido en material de cámara físico |
| Render por regiones | parcial | invalidación por revisión/plan y preview por fotograma; sin dirty-rect del compositor certificado |
| Prefetch | parcial | precarga en preview/planificador; sin medición p95 en máquina física |
| Proxies | conectado | proxy intra verificado por sha256 con recibo (`luma_proxy`, vía FFmpeg declarado) + proxy VFR con presupuesto de disco |
| Invalidación | conectado | delta por revisión, snapshots compactos, identidad de plan (preview=export por hash) |
| CPU/GPU/RAM adaptativo | conectado | política por RAM libre real (Linux/cgroup, Windows, macOS `vm_stat`), gobernador EWMA de preview, presupuestos 2–32 GB degradando preview/proxy, nunca calidad final |
| Zero-copy real | parcial | adopción de búferes sin copia en CPU; DXGI/GPU zero-copy solo si la plataforma lo declara — sin certificación física Windows/GPU |
| Estrategia por medición | conectado | planificador Roofline/Pareto con costos, telemetría y recibo de producción en la entrega |
| Tokens: digest | conectado | digest del catálogo MCP (`mcp_contract::digest`), estado compacto |
| Tokens: delta | conectado | `rev.delta`, estado `?since=rev` completo/reversible/idempotente verificado con `sh` (sha256[:16] canónico; autoverificación del puente + verificación del cliente, snapshot declarado si no casa), exec `?since=seq`; el harness sondea rev por delta, no por estado completo |
| Tokens: macroops/lotes | conectado | plan atómico multi-op en 1 revisión, dry-run, `allow_partial` declarado; sin macroops con nombre reutilizable (ruta: plan guardado en memoria operativa) |
| Tokens: caché de evidencias | conectado **(nuevo)** | caché única `douno_core::evidencia_cache` entre sesiones (puente `<sesion>/evidencias`, nativo junto al journal), verificada por sha256 del payload, presupuesto 64 MiB con poda, corrupta nombrada y re-medida; puente: protocolo `ev=[sha,bytes,cache,r_ev]` para `perception.get`/`ref.get`, `have:[sha16]` omite lo que el cliente ya tiene, `ev_sha` recupera verificado, índice clave→sha persistido; nativo: `cache:hit\|miss\|corrupta` por huella de entrada (documento + metadatos de assets + lv/tgt/at/media + contrato); frontera: assets por ruta+longitud+mtime, no hash de contenido; payload >4 MiB no se guarda y se declara |
| Tokens: presupuestos por fase | conectado | ledger por 11 fases (catálogo/estado/delta/percepción texto+media/plan/ecap/herramienta/razonamiento/reporte), `budget.set/get`, bloqueo sobre límite |
| Tokens: reintentos | parcial | abstenciones nombradas y reintento de cola de entrega registrado; sin política de reintento del agente (es del agente, EdiT registra) |
| Estimado/reportado/razonamiento | conectado | fórmulas declaradas (texto `ceil(bytes/4)`, imagen por tiles, audio por segundo); `budget.usage` solo suma razonamiento reportado por el agente, nunca inventado; sin reporte = `sin_reportar` |

## 14 · Exportación y QC

| Pieza | Estado | Evidencia / frontera |
|---|---|---|
| Formatos/codecs | conectado | 12 presets nativos: Y4M+WAV, MP4 máster PCM, PNG+WAV, MP4/MOV/MKV distribución, GIF, HDR10 PQ, WebM VP9+Opus, HEVC, HEVC10, HLG; «Entregar todo» 13 formatos |
| VFR | parcial→conectado **(nuevo)** | entrega VFR nativa journalada (`export|proyecto|vfr` PTS en muestras 48 kHz) en MP4/MOV/MKV de distribución, sin B-frames, PTS reparseados del contenedor verificados (±1 muestra); máster Y4M sigue CFR, VFR+bitrate fijo abstiene nombrado |
| Multicanal | parcial→conectado **(nuevo)** | entrega 5.1 journalada (`canales=5.1`) en `master_y4m_wav`/`png_wav`: WAV 6 canales L R C LFE Ls Rs por upmix declarado desde la mezcla estéreo final (C=mono·0.7071, LFE=mono·0.5 sin filtrar, surrounds −6 dB), loudness BS.1770 5.1 (LFE excluido, surrounds ×1.41); comprimidos/MP4-PCM/GIF abstienen nombrados, nunca bajan a estéreo en silencio; frontera: no es mezcla 5.1 por buses en la entrega desde params |
| Metadatos de color | conectado | HDR10 ST 2086/MaxCLL medidos, BT.2020/PQ y HLG declarados con blanco de referencia |
| Intercambio editorial | conectado | OTIO, EDL con pérdidas nombradas, AAF/XML en superficie, sidecars SRT/VTT/TTML y tx3g dentro del MP4 |
| Secuencias | conectado | PNG+WAV con primero/último releyidos exactos |
| Proxies de entrega | conectado | draft y resolución por params en `ex.out` |
| Presets | conectado | preset por params o por extensión declarado en recibo; bitrate fijo con QC ±10% |
| Cola multiformato | conectado **(nuevo)** | `cola_entrega` con caller de superficie: `ex.out {cola:[{out,preset?,draft?}]}` o `{cola:true}` journalada (`export|proyecto|cola`), secuencial en `entregas/` con recibo por trabajo, manifiesto de recuperación verificado por sha256 (hechos/recuperados), cancelación entre trabajos declarada (la llamada síncrona no interrumpe un render en curso) |
| Background | conectado **(nuevo)** | hilo con progreso compartido y bandera de cancelación |
| QC negros/clipping/discontinuidades/sync/defectuosos | conectado **(nuevo)** | `qc_senal`: negros, congelados, clipping imagen/audio, silencio, DC, saltos de audio, desfase A/V, cortes como evento (no defecto); umbrales declarados en el informe; base declarada: máster Y4M+WAV del preset; **(nuevo)** mismo analizador sobre el comprimido re-decodificado (`senal_redecodificada`) obligatorio en distribución MP4/MOV/MKV y WebM, intentado en HDR10/HEVC con abstención declarada en el detalle si el decoder propio no casa cuadros/geometría |
| MCP entrega local | conectado | `ex.out` solo en `entregas/`, nombre base sin rutas, recibo JSON + QC (ahora con señal) + sha256; nada se publica |

Dominios conectados en esta fase **(nuevo)**: Motion
precomposiciones journaladas (`precomp:<id>` Scene JSON +
instancia con desplazamiento/escala de tiempo, contenedora sin
pintar si la referencia abstiene) y curvas Bézier por clave;
grafo VFX nodal tipado journalado ejecutado por canal RGB
lineal en preview/export (solo entrada `imagen` alimentada;
profundidad/normal abstienen nombradas); 3D selección validada
+ pila de modificadores no destructiva (subdividir, extruir,
proporcional, bisel, espejo) y export glTF de pieza por CLI
`panel3d-gltf` con inventario firmado. Contrato MCP v4:
texto de param hasta 32768 chars para esos payloads JSON.

## 15 · Certificación E2E

- Existente: `scripts/ciclo_autonomo.py` (registrar → investigar →
  interpretar → presupuesto → planificar → construir → observar →
  corregir por Q → exportar → registro).
- **(nuevo)** `scripts/certificacion_e2e.py`: referencias
  sintéticas con `ref.profile` medido y decisiones por rasgo,
  intención con protegida, edición multidisciplinaria atómica
  (montaje/color/audio-bus/motion kf+capa/VFX nodo+fx/subtítulos),
  defecto inducido (+3 EV) detectado por el QC de señal,
  corrección `rev.delta` respetando la protegida, entrega local
  multiformato (Y4M + MP4) con QC limpio y sha256 verificados,
  eval.q, exec.log, budget y limitaciones en `evidencia.json`.
  Sin publicar nada; workdir fuera del repo.
- **Corrida medida (2027-01-01, Linux headless, sintético)**:
  completa en 43,5 s, 51 llamadas al puente, rev 3→13,
  defecto inducido detectado (`clipping_imagen` en 3 rangos),
  corrección `rev.delta` con protegida intacta, entrega
  Y4M+MP4 con QC de señal sin defectos (90 cuadros, desfase
  A/V 0,0 ms), sha256 verificados, Q=0,73, exec 13 ops.
  Costo medido por el ledger: 33.837 tk estimados
  (estado 23.566 · plan 6.756 · ecap 3.045 · percepción
  texto 470; razonamiento `sin_reportar`). Con
  `tk_max=30000` el propio escenario quedó bloqueado en
  `eval.q` (total 31.436): el enforcement de presupuesto
  funciona y se nombra. Brecha medida: la fase `estado`
  domina el costo porque el harness consulta la revisión
  con estado completo; ruta: delta `?since=rev` también
  para sondear revisión. Evidencia de la corrida fuera del
  repo (`evidencia.json` del workdir del harness).
- **Fase 2 delta + caché de evidencias (2027-01-01, misma
  corrida sintética, base `048eeb3`)**: antes reproducido en
  ese HEAD 33.770 tk medidos (estado 23.567 en 25 sondeos ·
  plan 6.687 · ecap 3.046 · percepción texto 470;
  razonamiento declarado `sin_reportar`, total parcial).
  Después, con sondeo por delta `?since=rev` verificado por
  `sh` (1 snapshot + 24 deltas, 15 vacíos, 26/26 `sh` OK) y
  caché de evidencias sha256: **12.732 tk medidos**
  (estado 124 + delta 2.346 · plan 6.705 · ecap 3.067 ·
  percepción texto 490; razonamiento `sin_reportar`),
  −21.038 tk (−62,3 %; −62,4 % contra los 33.837 de la
  corrida original). Estado+delta: 23.567 → 2.470 tk
  (−89,5 %); el sobrecosto honesto de `sh`/`ev` en
  plan/ecap/percepción suma +59 tk. Mismas 43 llamadas del
  ledger, mismo escenario, Q=0,73, entrega Y4M+MP4 QC
  limpio. Reanudación entre sesiones (puente reiniciado
  sobre el mismo proyecto, agente heredando estado+shas,
  medido aparte): delta vacío 51 tk, percepción lv2 nueva
  499 tk (había cambiado desde rev8: miss honesto) y su
  repetición omitida por `have` 74 tk, `ref.get` omitido
  por `have` 97 tk, `budget.get` 436 tk; 2.184 bytes de
  evidencia no reenviados, `ev_cache=[4 entradas, 0 hits
  servidos, 2 hits cliente, 4 misses, 2184 B omitidos,
  0 corruptas]`.

## Brechas con ruta (no bloqueos muertos)

1. **Windows/GPU/HDR/4K60 físico**: harness y abstenciones
   listos; falta máquina física para certificar p95/VRAM y
   zero-copy DXGI. Ruta: banco de certificación ya existente
   ejecutado en hardware.
2. **Detach/multimonitor real**: ruta viewport egui secundario;
   hoy fullscreen por panel + dock.
3. **Entrega multicanal comprimida y mezcla 5.1 por buses**:
   hoy 5.1 WAV (máster/PNG) por upmix declarado; AAC/Opus/HEVC
   5.1 y buses 5.1 en entrega desde params abstienen nombrados.
   Ruta: encoders multicanal medidos + mezcla de buses en el
   consumidor. VFR queda en distribución H.264 sin B-frames.
4. **QC re-decodificado HDR/HEVC garantizado**: distribución y
   WebM ya lo exigen; HDR10/HEVC lo intentan y declaran
   abstención si el decoder propio no casa. Ruta: decoder
   10-bit/HDR certificado con corpus.
5. **Macroops con nombre**: caché de evidencias entre sesiones
   conectada (puente+nativo); falta plan guardado reutilizable
   en memoria operativa.
6. **NEON/Apple Silicon**: kernel y banco existen en x86; falta
   medición en hardware ARM.
