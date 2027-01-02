# Paquete 4 · Composición HTML tipo HyperFrames + video 3D a profundidad

Fecha: 2026-12-29. Rama `paquete-4/hyperframes-3d` desde
`feat/integracion-final-141` (db3d8a6). Sin IA en el producto, sin
compras, sin material de Mau, backend oculto tras el panel.

## HTML declarativo → timeline determinista

`crates/motion-graphics/src/html.rs`: parser HTML/CSS propio en
Rust (sin Chromium, sin Node, sin ejecutar JavaScript) de la
lógica tipo HyperFrames (Apache-2.0 verificado; atribución en
`third_party/hyperframes/NOTICE.md`, ningún código incorporado).

- Composición `data-composition-id/data-width/data-height/
  data-fps/data-duration`; elementos `data-start/data-duration`
  (segundos o `-frame`) y `data-track-index` (pista = z).
- CSS: selectores etiqueta/clase/id/descendiente, especificidad,
  variables `--x`/`var()`, longitudes px/%/vw/vh/rem/em/`calc()`,
  colores hex/rgb/rgba/nombrados/display-p3, degradados lineales
  (radial aproximado declarado), `border`, `border-radius`,
  `box-shadow` (sin desenfoque, declarado), `opacity`,
  `transform` translate/scale/rotate, layout absoluto, flujo en
  bloque y flex fila/columna con `gap`/`padding`, texto envuelto
  en la fuente de trazo propia, `<img>/<video>` como hueco de
  video del editor.
- Animación `@keyframes` + `animation` (duración, retraso,
  cubic-bezier/ease*, infinite, fill) horneada a claves por
  cuadro en τ local: seek por fotograma puro
  (`estado_en(frame)` en cualquier orden, mismo estado) y
  composición por fotograma (`componer`) idéntica a la escena
  motion en SDR (paridad revisión/entrega por construcción).
- HDR: gráficos SDR en luz lineal en el blanco de referencia
  declarado (203 nits); `data-hdr-nits="1000"` compone con
  factor 1000/203 sobre el fondo lineal, sin recorte a 1 y sin
  captura SDR del maestro (patrón HyperFrames).
- Inventario conserva/transforma/abstiene por elemento y
  propiedad: script, recurso externo, propiedad desconocida o
  carácter sin glifo quedan nombrados; el panel se abstiene si
  hay abstenciones. Informe QC: elementos, capas, contraste
  mínimo, factor HDR máximo.
- Plantillas compilables `plantilla_anuncio_html` (hook →
  producto → beneficios → llamada con pulso) y
  `plantilla_mapa_html` (buscador, ruta que crece, pin que cae,
  tarjetas UI con sombra, lema), como los reels de referencia.
- Editor: clase journalada `composicion_html` (panel-op, catálogo,
  motivos con informe QC, digest, undo/redo exactos); el journal
  guarda el HTML y la timeline se compila al componer.

## Video 3D a profundidad

`crates/linear-render/src/video3d.rs` sobre el motor 3D propio
(`scene3d`): cámara orbital con claves τ (dolly + órbita +
asentamiento), producto procedural caja/bolsa (malla con taper
propia)/botella (cuerpo+hombro+tapón)/esfera/toro con
materiales PBR (metalness/roughness/emisivo) y textura de
etiqueta procedural, tarjetas UI 3D flotantes con textura de
interfaz generada que entran escalonadas, pedestal y suelo
receptores de sombra, anillo emisivo, tres luces (clave con
sombra, relleno, contorno con intensidad animada τ) + ambiente,
giro/flotación/pop del producto en τ y fondo/emisivos HDR sin
recorte con `factor_hdr`. QC medido sobre fotograma renderizado
(cobertura, luminancia máx/media). Editor: clase journalada
`video_3d` que genera su `Escena` y entra por el mismo camino
que `scene3d` en preview y entrega.

## Frontera declarada

- No es un navegador: subconjunto HTML/CSS declarado arriba;
  fuera de él, abstención nombrada (nunca sustitución silenciosa).
- Texto en fuente de trazo propia; tipografía profesional sigue
  siendo la del editor con fuente del usuario.
- La composición HDR por elemento escala el elemento aislado;
  fusiones blend entre elementos HDR y SDR se componen en orden
  normal (declarado en el código).
- Etiquetas/tarjetas 3D llevan textura UI procedural (banda,
  marca y líneas), no texto rasterizado con fuente real.
