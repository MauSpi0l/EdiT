# Auditoría de interfaz — Fase 0 (12-12-2026)

> **Nota de obsolescencia (2026-12-28):** este documento describe la arquitectura dual Rust 1.85/1.95. Desde la migración a Rust 1.95.0 + edition 2024 hay un solo toolchain para todo el workspace; lo aquí descrito sobre convivencia/separación de toolchains ya no aplica. Se conserva como registro histórico. Ver docs/CORRIENTES.md.


Estado: auditoría inicial; mapa de zonas pendiente de aprobación. Base propuesta: main, commit 090968bde932222987852e3dd9ef6d3fe6461b21. Rama aislada feat/ui-restyle. No se modifica código, dependencias, comportamiento ni otras ramas. Acento propuesto #F2B134, español como idioma existente. La referencia visual es un concepto, no captura del producto.

## Stack e inventario comprobado
- Cargo workspace, Rust 1.85 / edición 2021, Cargo.lock; douno-studio en crates/studio-runtime. Desktop opcional eframe/egui 0.31.1 (glow, default_fonts, x11), audio opcional CPAL 0.15.3. UI immediate-mode, sin router web; estado de Studio y Workspace, journal y transacciones existentes.
- Desktop: src/desktop.rs (Production Studio, apertura, biblioteca, inspector, revisión, exportación); src/desktop_sequence.rs (Sequence Studio E40, paneles redimensionables, monitor, timeline, proyecto, mezclador, herramientas y entrega); src/desktop_sequence/inspector.rs, assembly.rs y nodes (controles especializados); src/desktop_nodal.rs (composición nodal de prueba).
- LUMA: frontend/luma/studio/src (HTML/CSS/JS, Canvas2D, modelo e historial browser); studio/native-session/index.html, app.js, style.css (sesión conectada a Rust); studio/src/studio.css compartido. Sin npm en la ruta documentada; Python build.py genera dist reproducible; Node 22 para pruebas/sintaxis y Playwright 1.57.0 solo desarrollo. Landing glass-suite separada, fuera de alcance inicial.
- LUMA native-session: HTML español, workspaces editWs, audioWs, automationWs, diagnosticsWs, compositionWs, colorWs, deliveryWs; paneles media, program, native-inspector y native-timeline; splitters leftSplit/rightSplit/bottomSplit. Canvas proof, controles de transporte, estado y métricas, clip/pistas, scopes y editor cromático CE2, mezcla, composición diagnóstica, exportación. No se presume paridad con desktop E40.
- src/luma_session.rs sirve /, /app.js, /style.css, /studio.css y RPC existentes, autenticación token, Host/Origin y CSP restrictiva. No cambiar rutas, RPC, CSP ni identidad del journal. Mantener IDs DOM, listeners, hidden, estados de admisión y disabled; conservar IDs egui y orden de transacciones.
- Componentes existentes: egui Button, ComboBox, TextEdit, Slider, checkbox, collapsing, SidePanel, ScrollArea, CentralPanel, TopBottomPanel, painter; HTML button, input, select, range, checkbox, details, progress, canvas, panel-head, panel-tabs, searchbox, native-controls, clip y splitter. Inventario inicial de superficies principales, no exhaustivo de todos los diálogos.

## Deuda visual observada
- desktop.rs declara INK (16,17,20), IRIS (166,160,244), MUTED (156,160,173); Visuals::dark con colores de panel/ventana/selección particulares. desktop_sequence.rs repite IRIS y colores de painter; assembly.rs e inspector.rs tienen colores locales, algunos representan datos (no sustituir indiscriminadamente). Anchuras iniciales 255/245 en Sequence y controles agrupados en columnas largas.
- studio.css declara tokens --bg, --panel, --surface, --raised, --line, --text, --muted, --accent azul #1f8bff y --cyan #4fd1ff, pero mantiene valores directos en foco, botones, campos, marca y otros controles. native-session/style.css repite fondos, acentos, selección, clips, carriles de 46px, cabeceras, cabezal azul y anchos de 236/312px. Diferencias visuales entre rutas.
- Layout LUMA ya tiene paneles y separadores: reutilizar, no introducir framework ni biblioteca de docking. En desktop usar paneles egui existentes; docking libre, maximización y colapso son propuestas de estado de presentación, no capacidades acreditadas.
- No recolorear fotogramas, LUT, muestras, escalas de scopes o colores con significado diagnóstico. No inventar miniaturas, waveform, medidores, métricas CPU/GPU/RAM ni controles sin proveedor. No cargar fuentes o iconos externos; usar fuentes y recursos disponibles, revisar licencia antes de incorporar otros. Mantener movimiento reducido, evitar animar el cabezal, datos y el monitor por CSS.

## Mapa de zonas propuesto (NO aprobado)
| Zona | Desktop Sequence E40 | LUMA native-session |
|---|---|---|
| Barra superior | Marca, proyecto/journal, Atajos, cancelar tarea, estado existente | topbar, project-name, reload, close |
| Workspaces | Agrupar controles existentes: edición, color, audio, gráficos/composición, entrega (sin habilitar nuevas operaciones) | siete botones Ws existentes, preservar IDs y estados |
| Superior izquierda ~23% | Proyecto, bandeja de medios, importación y búsqueda si disponible | media, importKind, importFile, assetSearch, assetBin |
| Superior centro ~45% | Monitor de secuencia, transporte, estado real | program, proof, timecode, show/play/playAv/pause, nativeHdr |
| Superior derecha ~32% | Inspector de clip, efectos, color, máscaras, títulos, claves y controles del espacio activo que ya existan | native-inspector y controles existentes por workspace |
| Inferior izquierda ~75% | Timeline, pistas, selección, montaje por voz/ritmo y subtítulos existentes | native-timeline, seek, tracks, zoom/pan, cortes y revisión |
| Inferior derecha ~25% | Mezclador, respuesta del visor, diagnósticos; scopes solo si disponibles en esa ruta | scopes existentes de Color, diagnósticos, trackMixer, compositionMap según workspace; no duplicar instancias |
| Barra de estado | v2-status, revisión/estado real | status/receipt/revision y métricas existentes, conservar aria-live |

Prioridad propuesta: Sequence Studio E40 desktop (primera ruta de uso), LUMA native-session (segunda, CI visual existente), LUMA browser standalone (tercera, verificar dist), Production Studio legacy/nodal (consistencia posterior). Mantener landing fuera. En pantallas pequeñas preservar scroll y acceso a controles; no introducir paneles vacíos ni menús ficticios.

## Línea base CI (evidencia remota, no nueva ejecución local)
Exacto main 090968bde932222987852e3dd9ef6d3fe6461b21:
- Professional Rust CI push https://github.com/MauSpi0l/EdiT/actions/runs/49022590799: seis jobs completados con éxito al consultar: dominio locked Linux y Windows, Color Studio Linux y Windows, cargo check con GPU/audio/desktop, Windows x64 producción + release build + aceptación instalador sin lanzamiento GUI.
- LUMA frontend CI dispatch https://github.com/MauSpi0l/EdiT/actions/runs/49022633807: success; Studio editorial https://github.com/MauSpi0l/EdiT/actions/runs/49022631886: success. CE2 matemática y digital también success (49022621555, 49022623556).
- Unified digital certification https://github.com/MauSpi0l/EdiT/actions/runs/49022590792: en progreso al consultar; otro Professional Rust CI dispatch 49022619060 en progreso.
- No se ha encontrado lint obligatorio separado ni typecheck TypeScript; node --check verifica sintaxis, no tipos. Clippy/fmt no ejecutados en esta intervención. No afirmar que pasan. No se ha levantado el programa ni obtenido captura real antes/después. Se consultaron ejecuciones existentes del SHA exacto en vez de lanzar duplicados; no hay ejecución local del checkout Windows mediante el conector.
- Comandos a conservar: cargo build --release --locked -p douno-studio --features desktop,native-audio; cargo test --locked --workspace (según perfil CI y dependencias); cargo check --locked -p douno-studio --features desktop,native-audio,gpu; cargo test --locked -p douno-studio --features desktop --bin douno-studio desktop_sequence. LUMA desde frontend/luma: python build.py --check; node tests/model.test.cjs; node --check sobre studio/src/config.js, model.js, studio.js y studio/native-session/app.js, multimedia/browser/media.js, glass-suite/src/config.js, app.js, renderer.js; python tests/generate_fixtures.py, browser_smoke.py, media_smoke.py, native_session_smoke.py con Chromium/FFmpeg y binario Rust.
- CI LUMA genera luma-browser-acceptance con validation/ y preview/; reutilizar artefactos antes/después si contienen capturas comparables, verificar contenido. Desktop requiere captura real y prueba manual Windows; instalador sin GUI no equivale a ello.
- Rama pedida feat/ui-restyle no coincide con glob feature/** de push LUMA; usar PR y gates existentes/manuales según corresponda, no cambiar workflows de main. Requerir pruebas de cada candidato exacto y no tratar saltos como éxito.

## Contrato para fases posteriores
1. Tokens de tema por tecnología con mismos valores semánticos; opt-in propuesto EDIT_UI_RESTYLE=1 en desktop, clase de tema opt-in en web (mecanismo concreto pendiente de revisión, sin relajar CSP). Default legado hasta validar. No dependencias nuevas.
2. Reordenar presentación, conservar IDs y handlers; separación de estado de layout de estado editorial. Usar gutters existentes y minimizar animaciones a hover/foco/transiciones 120–160 ms en web, equivalentes egui solo mientras hay actividad visual.
3. Migrar componentes sin modificar contratos; contraste AA para texto normal y foco visible; evitar acento de bajo contraste; revisar 900x600, 1280x760 y 1920x1080, teclado y reduced motion.
4. Capturas de un mismo fixture, mismas dimensiones y mismos datos; comparar comportamiento (importación, split, trim, undo/redo, exportación, selección, estado de botones y resultados) con flag apagado/encendido. No modificar pruebas para ocultar regresiones.
5. Preservar lockfiles, comportamiento, routes y seguridad. No ampliar alcance sin aprobación. Commits atómicos y PR con evidencias, sin force-push ni merge automático.

Bloqueo explícito: el usuario dejó MAPA_ZONAS vacío y exige confirmación antes de Fase 1. También falta confirmar prioridad propuesta entre desktop y LUMA. Esta rama solo documenta Fase 0.
