# Paquete D · Motion: anuncio de mapa + director motion

Fecha: 2026-12-29. Rama `paquete-d/motion-mapas` desde `2e4d902`
(integración A+B+C). Sin IA en el producto, determinista, sin marcas
ni assets de Google ni del reel de referencia: pin, fuente de trazo
y paleta propios de EdiT.

## Qué hace el reel de mapas y cómo lo hace EdiT

| Panel del reel (12 s, editor multipista) | En EdiT |
|---|---|
| Logo/pin que cae con rebote | Pin propio (gota con hueco) que cae con rebote muestreado, glow aditivo y marca en fuente propia |
| Barra de búsqueda, tecleo «Search here» → destino | Barra con lupa propia, texto de reposo que se disuelve, tecleo carácter a carácter, cursor que avanza y parpadea al beat, botón «Ir» que se enciende al terminar |
| Zoom de mapa | Cámara determinista (zoom/centro/rotación horneados a claves revisables) sobre mapa procedural con semilla: manzanas, calles, avenidas, parque y río |
| Ruta luminosa que se dibuja | Ruta por tramos con glow aditivo + núcleo, viajero luminoso, origen y pin de destino con anillos por beat |
| Tarjetas UI flotantes 3D | Tarjetas con perspectiva simulada determinista: rotación, escorzo, sombra desplazada, borde luminoso, icono y parallax orbital |
| Cámara que orbita | Órbita sinusoidal durante las tarjetas + golpe de zoom en cada corte |
| Texto «Never miss a turn» | Lema cinético palabra por beat con glow neón |
| Glow/neón | Fusiones Add/Screen en ruta, pin, lema y destellos de corte |
| Cortes rápidos al ritmo | Cortes de fase ajustados a la rejilla de beats del BPM declarado, con error medido en el informe QC |

Parámetros (`MapaMotion`): destino, texto de buscador, marca, lema,
tarjetas, cinco colores, duración, fps, BPM, semilla del mapa y
ancho de lienzo. Entra al editor como clase journalada
`motion_mapa` (panel-op, catálogo, motivos con informe QC, digest de
aprobación, undo/redo exactos). La escena se genera al componer:
misma escena en revisión y entrega.

## Ampliación: las seis skills del video (68,6 s, 2058 cuadros)

Análisis cuadro a cuadro (hoja de contactos cada 2 s + detección de
cortes): hook de producto (bolsa de café, perfume) → editor
multipista → presentación de las seis skills → LottieFiles (director:
duración 0,20 s, curva de frenado, «sentir») → Three.js (producto 3D
que gira en el escenario que quieras) → Remotion (subtítulos
animados karaoke, mapas en movimiento) → GSAP («tu animador», curva
de salida, letras/logos/formas sincronizados) → HyperFrames (logo +
fotos → anuncio vertical editado, 113 mil estrellas) → Impeccable
(revisión de diseño, 130 reglas) → cierre.

Ingeniería inversa limpia en `crates/motion-graphics/src/director.rs`,
solo la lógica, sin copiar código:

1. **Director de timing**: duración y curva por clase de movimiento
   (micro 0,20 s, entrada, entrada pesada con anticipación y
   sobrepaso, salida más rápida, pop, transición), escalonado
   (stagger) ajustado al beat y auditoría de planes.
2. **Producto 3D**: caja/bolsa/botella procedurales, cámara orbital,
   sombreado lambertiano por cara, etiqueta que sigue al frente,
   brillo especular y sombra de contacto, horneado a capas.
3. **Subtítulos animados**: karaoke palabra a palabra con pop,
   pop y barrido, placa trasera, tiempos por palabra o reparto
   uniforme determinista.
4. **Easing profesional**: 16 curvas (potencias, seno, circular,
   exponencial, retroceso, elástica, rebote) con aproximación
   Bézier medida y muestreo a claves para las que sobrepasan.
5. **Anuncio desde logo+fotos** (`motion_anuncio`): hook de marca →
   producto 3D → beneficios escalonados → fotos con Ken Burns (capa
   de video del editor o tarjeta de color dominante) → llamada con
   pulso al beat.
6. **Revisión de diseño determinista**: reglas medibles con
   severidad P0–P3 y puntaje (contraste, márgenes, texto pequeño,
   solapes, easing mecánico, degradado cliché). Sin modelo de
   lenguaje: mide, no opina. Su primera pasada encontró fallos
   reales del propio generador (tecleo fuera de la barra, tarjetas
   ilegibles) que se corrigieron antes de cerrar el paquete.

## Licencias verificadas (2026-12-29)

| Referencia | Licencia | Uso en EdiT |
|---|---|---|
| LottieFiles motion-design-skill | MIT | Solo la lógica de timing; implementación propia |
| Three.js | MIT | Solo la lógica 3D; implementación propia |
| Remotion | Source-available (licencia propia; gratis ≤3 personas, empresa de pago) | Solo la lógica de subtítulos/mapas; nada de código |
| GSAP | Propietaria gratuita (Webflow); prohíbe herramientas visuales competidoras | Solo matemática de easing clásica, nombres propios; nada de código |
| HyperFrames | Apache-2.0 | Solo la lógica anuncio-desde-logo+fotos, por decisión del encargo |
| Impeccable | Apache-2.0 | Solo la lógica de revisión por reglas |

Ningún código de terceros entró al árbol; no hay atribuciones nuevas
que registrar en `THIRD_PARTY.md`.

## Frontera declarada

- Las tarjetas «3D» del mapa son perspectiva simulada determinista
  (rotación/escorzo/sombra/parallax), no malla 3D; el producto del
  anuncio sí es geometría 3D proyectada por caras, sin texturas ni
  iluminación global (la escena 3D completa ya existe en `scene3d`).
- La fuente de trazo propia es estilizada y legible, no tipografía
  profesional: para títulos finales sigue la tipografía del editor
  con fuente del usuario. Carácter sin glifo = abstención nombrada.
- El muestreo de QC (`muestrear`) usa gamma 1/2.2 declarada; la
  entrega compone en luz lineal por el compositor existente.
- Rendimiento del muestreo por píxel medido en el reporte del
  paquete; la entrega usa el compositor por teselas existente.
