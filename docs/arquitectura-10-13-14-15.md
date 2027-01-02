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
| Tokens: delta | conectado | `rev.delta`, estado `?since=rev`, exec `?since=seq` |
| Tokens: macroops/lotes | conectado | plan atómico multi-op en 1 revisión, dry-run, `allow_partial` declarado; sin macroops con nombre reutilizable (ruta: plan guardado en memoria operativa) |
| Tokens: caché de evidencias | parcial | percepción selectiva lv0–6 con media acotada y memorias del proyecto; sin caché de evidencias direccionada por contenido entre sesiones |
| Tokens: presupuestos por fase | conectado | ledger por 11 fases (catálogo/estado/delta/percepción texto+media/plan/ecap/herramienta/razonamiento/reporte), `budget.set/get`, bloqueo sobre límite |
| Tokens: reintentos | parcial | abstenciones nombradas y reintento de cola de entrega registrado; sin política de reintento del agente (es del agente, EdiT registra) |
| Estimado/reportado/razonamiento | conectado | fórmulas declaradas (texto `ceil(bytes/4)`, imagen por tiles, audio por segundo); `budget.usage` solo suma razonamiento reportado por el agente, nunca inventado; sin reporte = `sin_reportar` |

## 14 · Exportación y QC

| Pieza | Estado | Evidencia / frontera |
|---|---|---|
| Formatos/codecs | conectado | 12 presets nativos: Y4M+WAV, MP4 máster PCM, PNG+WAV, MP4/MOV/MKV distribución, GIF, HDR10 PQ, WebM VP9+Opus, HEVC, HEVC10, HLG; «Entregar todo» 13 formatos |
| VFR | parcial | proxy VFR y conform CFR declarado; entrega VFR nativa no (la secuencia es CFR por diseño) |
| Multicanal | parcial | mezcla 5.1 en superficie/premix; entrega nativa estéreo (ruta: preset multicanal con QC por canal) |
| Metadatos de color | conectado | HDR10 ST 2086/MaxCLL medidos, BT.2020/PQ y HLG declarados con blanco de referencia |
| Intercambio editorial | conectado | OTIO, EDL con pérdidas nombradas, AAF/XML en superficie, sidecars SRT/VTT/TTML y tx3g dentro del MP4 |
| Secuencias | conectado | PNG+WAV con primero/último releyidos exactos |
| Proxies de entrega | conectado | draft y resolución por params en `ex.out` |
| Presets | conectado | preset por params o por extensión declarado en recibo; bitrate fijo con QC ±10% |
| Cola multiformato | conectado **(nuevo)** | `cola_entrega`: secuencial, progreso, segundo plano, cancelación entre trabajos, reintentos registrados, manifiesto de recuperación verificado por sha256, corrupto nombrado sin sobrescribir |
| Background | conectado **(nuevo)** | hilo con progreso compartido y bandera de cancelación |
| QC negros/clipping/discontinuidades/sync/defectuosos | conectado **(nuevo)** | `qc_senal`: negros, congelados, clipping imagen/audio, silencio, DC, saltos de audio, desfase A/V, cortes como evento (no defecto); umbrales declarados en el informe; base declarada: máster Y4M+WAV del preset |
| MCP entrega local | conectado | `ex.out` solo en `entregas/`, nombre base sin rutas, recibo JSON + QC (ahora con señal) + sha256; nada se publica |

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

## Brechas con ruta (no bloqueos muertos)

1. **Windows/GPU/HDR/4K60 físico**: harness y abstenciones
   listos; falta máquina física para certificar p95/VRAM y
   zero-copy DXGI. Ruta: banco de certificación ya existente
   ejecutado en hardware.
2. **Detach/multimonitor real**: ruta viewport egui secundario;
   hoy fullscreen por panel + dock.
3. **Entrega multicanal y VFR nativa**: ruta preset con QC por
   canal / timescale variable; hoy estéreo CFR declarado.
4. **QC sobre el comprimido re-decodificado**: hoy señal sobre
   el máster + reparseo/bitrate del contenedor; ruta: decode
   propio del preset y mismo analizador.
5. **Caché de evidencias entre sesiones y macroops con nombre**:
   ruta memoria operativa + digest de contenido.
6. **NEON/Apple Silicon**: kernel y banco existen en x86; falta
   medición en hardware ARM.
