# EdiT — Shell HTML/CSS/JS con Motion

Prototipo separado. **No toca** la versión Rust/egui subida al PR #141 (`4e5cf38`, CI 9/9)
ni se sube sin aprobación de Mau.

## Qué es
- `index.html`: shell completa en un archivo (~104 KB, 1460 líneas), sin dependencias ni nube.
- 8 workspaces: Montaje, Edición, Color, Audio, Motion, VFX, 3D, Exportación (Alt+1..8).
- LUMA espacioso / DOUNO denso (más controles visibles), misma identidad suiza:
  Ink/Paper/Signal Blue/Lime/Coral/Lilac, grafito neutro, un acento dominante.
- Motion propio: spring interruptible que conserva posición y velocidad (subrayado FLIP,
  píldora LUMA/DOUNO), hover/focus/activo/deshabilitado en todo control,
  `prefers-reduced-motion` respetado.

## Controles detallados y funcionales (v2)
- **Color**: ruedas Lift/Gamma/Gain arrastrables (doble clic centra, flechas),
  exposición/contraste/saturación/temperatura/matiz/altas/sombras/vibrancia/viñeta,
  curvas RGB con puntos arrastrables, cualificador HSL, LUT, HDR PQ,
  ámbitos Onda/Histograma/Vectorscopio dibujados, antes/después, auto/reiniciar/copiar a.
- **Audio**: faders verticales arrastrables con medidores vivos, M/S por canal,
  limpieza, compresor, EQ 4 bandas, normalizar −14 LUFS, estéreo/5.1, transcribir.
- **Motion**: capas con ojo/candado, texto editable en vivo, transform con keyframes,
  curva de velocidad arrastrable, easing, fila de keyframes (añadir/ir/eliminar),
  expresión compilada antes de journalar, plantillas.
- **VFX**: grafo nodal con cables SVG, nodos arrastrables con puertos, biblioteca que
  añade nodos, bypass/duplicar/eliminar, inspector del nodo activo.
- **3D**: jerarquía de escena, gizmo XYZ arrastrable, transformación completa,
  material PBR, luz, FOV, foto→geometría y morphing.
- **Exportación**: 7 presets, formato completo (resolución/fps/códec/audio/subtítulos/
  canales), QC llano, cola, progreso con cancelación, entregar todo.
- **Montaje/Edición**: medios con búsqueda/filtros/orden, insertar/anexar/sobreescribir,
  transformar, ritmo/beat, color rápido, acciones con atajo visible.
- **Timeline**: regla con entrada/salida y scrub del cabezal, clips que se mueven y
  recortan por los bordes (imán al cabezal), pistas con ojo/candado, añadir pista,
  zoom, cortar/duplicar/eliminar, menú contextual en clip y visor.
- **General**: paleta de comandos Ctrl+K (22 comandos), ayuda con Ritmos e IA/MCP,
  menús acotados ≤320×480 con scroll (nunca abarcan la pantalla), toasts,
  paneles ocultables y redimensionables arrastrando, timeline redimensionable.

## Responsividad
Breakpoints 1320 / 1080 / 860 / 720 px: paneles se estrechan, el izquierdo se colapsa,
en ≤720 el visor es protagonista y el inspector se abre como panel; navegación con scroll.
Fotos reales: `~/workspace/your_files/edit-shell-html-fotos-v2/` (1600×960, 1024×768, 640×800).

## Journal reversible de verdad
Cada acción guarda estado antes/después: deshacer restaura valores, clips y selección;
rehacer los reaplica. Historial clicable en el pie (salta a una revisión).
Verificado en Chromium headless por CDP: cortar 8→9 clips, deshacer 9→8, rehacer 9;
slider de exposición journala y deshacer restaura 0; paleta 22 comandos; menú 223×303.

## Contrato con el motor (puente tipado)
La shell no edita por su cuenta: cada acción emite una intención tipada
`{rev, kind, label, before, after, ws, space}` → journal reversible → preview.
En el prototipo el journal vive en JS para demostrar el contrato; la conexión real
pendiente es el proceso Rust local que reciba intenciones, aplique al journal verdadero
y devuelva estado + preview por frames. El visor es escena CSS de demostración,
no material real de Mau.

## Verla
Abrir `index.html` en navegador, o con parámetros:
`index.html?ws=color&space=douno` · `&open=paleta|ayuda|menu|journal`

Atajos: Espacio, ←/→, J/K/L, I/O, C, Ctrl+Z / Ctrl+Mayús+Z, Ctrl+D, Supr,
Alt+1..8, Ctrl+K, G guías, ? ayuda, Esc cierra.

## v3 · Profundización UI (2027-01-01)
Solo `index.html` (+ este README); sin tocar Rust/egui ni subir nada.
- **Grafito en 3 niveles** (`--g0` hundido visor/carriles, `--g1` paneles,
  `--g2` tarjetas/controles, `--g3` hover) con divisiones sutiles y
  luminosidad; etiquetas secundarias con más contraste.
  Dirección: 40% minimalismo / 30% suizo / 20% industrial / 10% brutalismo moderado.
- **Tipografía sin nube**: stacks Outfit (identidad/encabezados) → Inter
  (controles) → mono (timecodes/mediciones: JetBrains Mono/IBM Plex Mono/
  ui-monospace). En esta VM `fc-list` no lista Outfit ni Inter: caen al
  fallback del sistema hasta instalarlas localmente.
- **Iconos SVG** consistentes `.ic16/.ic20/.ic24` (trazo 1.8, rejilla 24);
  glifos de texto principales reemplazados (header, transporte, timeline,
  biblioteca, capas, pistas, acciones).
- **Clips sin degradados**: colores planos + miniaturas canvas por semilla
  (tira de fotogramas) y ondas dibujadas desde datos deterministas.
- **Biblioteca**: cuadrícula/lista con toggle, búsqueda también por
  metadatos, metadatos contextuales por tipo y hover preview con scrub
  de miniatura + timecode.
- **Timeline**: miniaturas/ondas en clips, playhead continuo (una línea
  regla→pistas, arrastre suave con interpolación), pistas redimensionables
  por el borde inferior, herramientas compactas, zoom real 50–400%
  (ventana sobre la secuencia).
- **Color**: ruedas con manipulador visible (anillo, ticks, cruceta),
  entrada numérica x/y y luminancia por rueda; dock de ámbitos permanente
  (onda/histograma/vectorscopio) en el visor; curvas con entrada numérica
  x/y por punto.
- **Audio**: mezclador amplio con insertos por canal, paneo L/C/R, escalas
  dB junto a cada fader, buses Voz/Música y EQ gráfica interactiva
  (nodos frecuencia/ganancia arrastrables, doble clic centra).
- **Sliders**: doble clic restablece el valor de fábrica y edición
  numérica directa (Enter/Esc), por delegación global.
- **Layout**: presets LUMA/DOUNO/Color/Audio + escala UI 90/100/110/125%,
  paneles dock/redimensionables, todo guardado en `localStorage`
  (`edit-shell-layout-v3`) y restaurado al abrir.
- **Visor**: overlays activables (guías, zonas seguras, timecode,
  histograma, dock de ámbitos) y pantalla completa.
- **Inspector**: secciones plegables y propiedades animables con toggle
  de keyframe (◆ SVG) que journala y añade keyframe en el cabezal.
- **Ctrl+K**: 51 comandos/herramientas, búsqueda por nombre y grupo.
- **Estaciones** Color/Audio/Motion/VFX/3D/Exportación con barra de
  contexto conectada al clip/pista/timecode de la timeline.
- **Puente**: servida por http(s), cada intención del journal (incluidos
  undo/redo y un `hello` inicial) se envía `POST /api/intent` con
  `{rev,kind,label,ws,space,ts,after}`; el pie muestra motor conectado,
  revisión del servidor (respuesta `{ok,rev}` opcional) y latencia.
  Sin respuesta: aviso en el pie y el journal local sigue mandando.
  En `file://`: modo local declarado, sin red.
- Verificado en Chromium headless (puppeteer-core + sandbox, pipe CDP):
  58 iconos, 8 clips con canvas y fondo plano (`backgroundImage:none`),
  hover TC, ruedas/curvas numéricas, EQ arrastrable, zoom 482→964px,
  altura de pista 46→70px, scrub a 45s, layout Audio (rw 420px) +
  escala 125% persistidos, journal cortar 8→9→undo 8→redo 9, paleta 51,
  puente con fetch capturado (hello + intención con `after`, pie
  conectado/rev/latencia y estado de error), 1024 y 640 sin scroll
  horizontal, **0 errores de consola**. El Chromium sandbox no tiene red,
  así que el POST real contra un servidor queda para la integración del
  puente; el hook y su payload están verificados.

## v3 · Puente Rust real integrado (2027-01-01)
- `puente-rust/`: proceso Rust propio (solo std TcpListener, 127.0.0.1:47831)
  que sirve esta shell y aplica intenciones al journal verdadero de
  `douno-session`/`douno-core` (path-deps a `../../crates/` del mismo árbol).
- La shell ahora manda `op` tipada: `add_track` (añadir pista) y undo/redo
  de lo aplicado aplican al journal real; el resto viaja como
  `op.type="param"` y el motor **abstiene declarado** (sin Command de
  parámetro en douno-core hoy), con motivo y rev intacta. El pie distingue
  «aplicada al journal» vs «última abstención declarada».
- Evidencia viva: health rev 0 → add_track rev 1 (0.314 ms) → param color
  abstención rev 1 sin cambio; `cargo test` del puente 5/5.
- Correr: ver `puente-rust/README.md`. Fotos v3:
  fotos de verificación fuera del repo.
- Frontera: proyecto demo del puente (no material de Mau), visor CSS demo,
  parámetros color/audio/motion/vfx/3d/export aún sin Command tipado en el
  motor; Outfit/Inter no instaladas en esta VM (fallback declarado).

## v4 · Estaciones especializadas + IA (2027-01-01)
Shell + puente en `shell-html/`, junto a la superficie egui del mismo árbol.
Evaluación de Mau aplicada por prioridad:

- **P0 dock/contextual**: cada workspace nace con su distribución
  (Color/Audio/Motion/VFX/3D con paneles propios); arrastrar paneles se guarda
  por workspace+espacio en `localStorage` (`edit-shell-layout-v4`).
  LUMA = aire, filas altas, menos decisiones; DOUNO = densidad real
  (más carriles, buses, capas y herramientas), misma identidad/proyecto/journal.
- **P0 sincronización**: barra de sincronización permanente — selección
  (papel, etiquetada en el clip) ≠ playhead (azul, con TC), si el playhead está
  dentro/fuera de la selección, ir a selección / seleccionar en playhead, y
  contexto nodo/capa/objeto por estación. Timeline con scroll propio y
  «ver todas»: ninguna pista se corta en silencio.
- **P1 VFX**: grafo nodal independiente bajo visores Entrada/Resultado (ya no
  sobre el video), pan/zoom/ajustar, buscador, subgrafos (agrupar/entrar/salir),
  puertos tipados imagen ○ / máscara ◆ / profundidad ● / datos ■ con cables por
  tipo, miniatura por nodo, estado procesando/error, antes/después por nodo y
  **medido** (confianza/error/tiempo, no editable) separado de **editable**.
- **P1 3D**: vistas Perspectiva/Frontal/Lateral/Superior/Cámara/Geometría,
  gizmo Mover/Rotar/Escalar por eje X/Y/Z, outliner con jerarquía y relaciones,
  PBR + textura, animación cámara/objeto/luces, y fuentes separadas:
  manual / foto→geometría / Gaussian Splatting / morphing.
- **P1 Motion**: timeline de animación independiente con capas expandibles,
  keyframes por parámetro, curva de valor y de velocidad, controladores,
  precomposiciones con breadcrumb, anclaje arrastrable, trayectoria visible y
  navegación composición ↔ montaje principal.
- **P1 Audio/Color**: mezclador amplio en el centro (visor reducido, buses en
  DOUNO, insertos, paneo, escala dB, EQ) y scopes grandes en carril propio
  fuera de la imagen (Onda/Histograma/Vectorscopio), nunca encima.
- **Paleta Ctrl+K**: categorías, sinónimos ES (cuchilla→cortar, scopes,
  fader…), búsqueda sin acentos y acciones del contexto primero.
- **Diagnóstico Ctrl+J**: backend fuera de la superficie (motor, revisión,
  latencia, selección/playhead) + conectividad IA.
- **Atajos Windows**: Ctrl+Z / Ctrl+Mayús+Z / Ctrl+Y, Ctrl+D, Supr, Inicio/Fin,
  Alt+1…8, Ctrl+K, Ctrl+J. Sin símbolos macOS.
- **P2**: tipografía Outfit/Inter/mono (fallback declarado en esta VM),
  microinteracciones y foco consistentes.

### Conectividad IA · pocos tokens
Contrato completo en `puente-rust/IA-CONECTIVIDAD.md`. La shell lo expone en
Diagnóstico: catálogo semántico de códigos cortos (`ed.split`, `co.adj`…),
estado delta (`GET /api/ai/state?since=rev`), plan compuesto validado en seco
y aplicado atómico (`POST /api/ai/plan`, una revisión, abstención con motivo,
borrar exige confirmación) y MCP (`POST /mcp`, tools
`edit_catalog/edit_state/edit_plan/edit_apply`). Medido en el puente: estado
compacto 295 B/~74 tk (−80 % vs verboso), delta 153–213 B, plan split+lock
114 B/~29 tk de petición; catálogo 5961 B/~1491 tk una vez por sesión.
Tests del puente: 13/13.

Frontera honesta: parámetros color/audio/motion/vfx/3d/export abstienen en el
journal real hasta que exista `Command` tipado de parámetros; proyecto/visor
de la shell son demo, no material de Mau; Outfit/Inter no instaladas en esta VM.
Fotos v4: `~/workspace/your_files/edit-shell-html-fotos-v4/`.

## v6 · Proyecto/visor reales + fuentes + fotos (2027-01-01, frente comp/visor)
- **Proyecto real**: botones Proyecto/Guardar/+Medio en el visor →
  `POST /api/project/open {dir,create}` (journal existente o proyecto
  real vacío sin assets demo), `POST /api/project/save` (snapshot;
  cada edición ya era revisión inmutable), `POST /api/media/register
  {path,insert}` (probe + SHA-256 reales de `douno-media-io`,
  `Command::RegisterAsset` journalado con id=hash, clip al final de V1
  en la misma revisión atómica). Raíz de medios: `--media-root` /
  `$EDIT_MEDIA_ROOT` o `$HOME`; fuera se rechaza 403 con motivo.
- **Visor real**: con medios reales, la shell pide
  `GET /api/viewer?frame=N` (PNG decodificado por `Preview` del motor;
  Y4M nativo, resto FFmpeg excepción declarada en el probe) al mover
  el cabezal (debounce 180 ms) y la insignia declara «Frame real»;
  sin clip en el cabezal o en `file://`, insignia «Visor demo CSS».
  Nunca se fingen píxeles.
- **Fuentes**: verificada la VM — `fc-list` no lista Outfit/Inter/
  JetBrains Mono y no hay archivos en `/usr/share/fonts` ni en home,
  así que **no se empaqueta ninguna** (sin archivo presente + licencia
  junto a él no entra). Ruta: `EDIT_UI_FONT_DIR` / `--font-dir` con
  `Outfit.woff2`, `Inter.woff2`, `JetBrainsMono.woff2` + su archivo de
  licencia; el puente los sirve en `/fonts/<archivo>` (solo basenames
  permitidos) y `GET /api/fonts` declara presentes/fallback. La shell
  inyecta los `@font-face` solo en http (en `file://` no hay errores).
- **Fotos**: `tools/fotos-cdp.mjs` — Chromium headless por CDP-pipe
  (sandbox Hatch, `--disable-gpu --use-angle=swiftshader
  --enable-unsafe-swiftshader --disable-webgl`), sin puppeteer.
  El sandbox no tiene red: las fotos son `file://` con insignia demo
  honesta; la foto con frame real exige sandbox con acceso a
  127.0.0.1 o el navegador de Mau contra el puente.

## fase2 · Organización / lift-extract / rampa / detach (2027-01-01)
Frente B shell sobre la base de integración; solo `index.html`,
este README y `tools/test-shell-fase2.mjs`. Sin subir, sin material.
- **Panel de organización** (pestaña Organizar en Montaje/Edición/Color,
  `?open=organizar`): rating ★ 0–5 y etiquetas por medio
  (**org.tag**), colecciones inteligentes como **regla** reevaluada en
  vivo (**org.save**, nunca lista congelada; semilla «Mejores» y
  «Sin uso»), y **org.query** en superficie: medios/usados/sin-uso,
  duplicados por nombre+duración y filtro por colección en la
  biblioteca (badges ★/etiquetas en cuadrícula y lista). Todo vive en
  el estado journalado: undo exacto.
- **Lift / extract del rango I/O** (**ed.lift / ed.extract**): botones
  en timeline e inspector, atajos reasignables `;` / `'`, menú
  contextual de clip y paleta. Confirmación en dos pasos (permiso
  Confirm del contrato: la primera pulsación arma y declara, la
  segunda ejecuta), alcance todas-las-desbloqueadas o solo pista del
  clip, partición de clips en los bordes (la parte derecha conserva
  nombre/velocidad/rampa con id nuevo), bloqueos respetados, undo
  exacto. Lift deja hueco; extract desplaza solo el alcance.
- **Velocidad / rampa τ por clip** (**ed.speed**): presets constantes
  −100% (reversa)…400%, gráfica de rampa con claves arrastrables y
  entrada numérica posición%/rate (0 congela, negativo reversa,
  presets lenta→rápida / rápida→lenta / congelar centro, añadir/quitar
  clave, doble clic quita la rampa), badge τ en el clip y duración
  resultante τ=∫dt/rate declarada (con congelar/reversa abstiene la
  duración simple y lo dice). Semilla: Desierto 0.5×→1.5×→1×.
- **Detach / fullscreen / multimonitor web viable**: visor, proyecto,
  inspector y timeline se desacoplan a otra ventana del mismo
  documento (`?detach=viewer|left|right|timeline`) con solo ese panel,
  barra propia (pantalla completa en su monitor / volver) y
  sincronización de estado+playhead por BroadcastChannel con respaldo
  por evento `storage` de localStorage; al abrir pide el estado vivo a
  la principal. Fullscreen por panel ya existía y se mantiene.
  «Pantallas» usa Window Management (`getScreenDetails`, con permiso)
  para colocar el visor en otra pantalla; sin API o sin permiso,
  fallback manual declarado (arrastrar la ventana + fullscreen), nunca
  fingido. Entradas en barra de sincronización, menú de disposición y
  paleta Ctrl+K (70 comandos, sinónimos lift/extract/rampa/organizar/
  desacoplar).
- **Foto etiquetada**: `?foto=<texto>` pinta la etiqueta de evidencia
  sobre la captura. Fotos headless (Chromium CDP, `file://` demo
  declarado, sin material de Mau):
  `~/workspace/your_files/edit-shell-html-fotos-fase2/`
  (organización+rango/rampa+detach en DOUNO y timeline desacoplada).
- **Tests**: `node tools/test-shell-fase2.mjs [foto.png]` — 33
  comprobaciones en Chromium headless (organización+undo, lift/extract
  con partición/hueco/cierre+undo exacto, rampa/τ/constante+undo,
  detach=timeline solo-timeline, paleta y atajos), **0 errores de
  consola** con las fuentes propias regeneradas
  (`fonts/generar_fuentes_edit.py`; los binarios no se versionan).
- Frontera honesta: en `file://` todo es journal local de la shell
  demo; servida por el puente, estas acciones viajan como intención
  con su código ESL (confirmación incluida en lift/extract) y la
  aplicación al proyecto real sigue el contrato ya existente
  (ed.lift/ed.extract/ed.speed/org.* en el puente/MCP) — la shell no
  inventa ids del proyecto real. Multimonitor físico y Window
  Management con permiso quedan para el navegador de Mau; aquí se
  verificó el modo detach y el fallback declarado.
