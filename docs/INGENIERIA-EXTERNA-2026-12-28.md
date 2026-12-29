# Ingeniería externa traducida a Rust propio (2026-12-28)

Orden de Mau: qué hacen Whisper, FFmpeg, Remotion y yt-dlp que EdiT no,
y traducir/mejorar su lógica de ingeniería a Rust. Regla: inspiración
limpia desde especificaciones y documentación; nada de copiar código
propietario o incompatible. Sin IA en el producto.

## Tabla por plataforma

| Plataforma | Licencia | Lo que hace que EdiT no | Lógica adoptada en Rust propio | Frontera honesta |
|---|---|---|---|---|
| Whisper | MIT (código y pesos) | Generar el texto desde la voz (ASR multilingüe, traducción a inglés, marcas por segmento/palabra) | Alineación de texto ya transcrito a tramos de voz medidos, palabra a palabra, sin cruzar silencios (`alinear_texto_voz`) | ASR es IA: fuera del producto por doctrina; queda como proveedor opcional externo si Mau lo decide |
| FFmpeg | LGPL-2.1+; partes GPL opcionales | Cobertura casi total de códecs/formatos/protocolos y grafo de filtros maduro | Grafo de filtros tipado como DAG con puertos, orden determinista y fusión de puntuales en una pasada (`validar_grafo`) | Excepciones declaradas: FFV1 inter, DTS/TrueHD, DV/VC-1, RAW propietario; se cierran una por una con conformidad |
| Remotion | Source-available, no open source; licencia de empresa sobre 3 personas | Composición como función pura de fotograma+props en React/navegador, render distribuido | Interpolación con política fuera de rango explícita, resorte analítico amortiguado y fotograma local de secuencia (`interpolar`, `resorte`, `fotograma_local`) | Sin React ni navegador: el mismo modelo determinista en Rust nativo |
| yt-dlp | Unlicense en el núcleo; dependencias con otras licencias | Extractores para miles de sitios, selección de formato, postprocesadores | Manifiesto HLS/DASH de flujo propio/autorizado y selector de rendición con motivo visible (`analizar_hls`, `analizar_dash`, `elegir_rendicion`) | Sin extractores por sitio, sin cookies de navegador, sin PO Token; flujo protegido se rechaza nombrándolo |

## Denominadores

- Ingesta autorizada: 10 capacidades (URL directa, HLS, DASH, selección
  de rendición, descarga reanudable con huella, mezcla A/V separada,
  subtítulos del manifiesto, metadatos/capítulos, autorización propia
  acotada, procedencia con derechos y deshacer). Este paquete cierra
  análisis HLS/DASH y selección explicada: 2 de las 10 en el núcleo;
  transporte y superficie de importación son el siguiente paquete.
- Composición por fotograma: interpolación, resorte y secuencia local
  cerrados en el núcleo y expuestos en el catálogo del editor.
- Texto a la voz: alineación por palabra cerrada sin ASR; generar el
  texto sigue siendo frontera IA opcional.
- Grafo: validación tipada, orden y fusión cerrados; ejecutar el grafo
  sobre el DAG incremental existente es el siguiente paquete.

## Superficie en el editor

Catálogo del panel, en lenguaje de edición y menú por modelados:
«Composición por fotograma» (Movimiento), «Alinear texto a la voz»
(Sonido) e «Importar flujo autorizado» (Escenas), con abstenciones
nombradas. Backend oculto.

## Fuentes

- Whisper: https://github.com/openai/whisper (MIT; arquitectura
  encoder-decoder, log-Mel, marcas por palabra por DTW sobre atención).
- FFmpeg: https://ffmpeg.org/doxygen/9.1/md_LICENSE.html y
  https://ffmpeg.org/doxygen/9.1/md_README.html (LGPL/GPL por
  componentes; libavcodec/libavformat/libavfilter como grafo dirigido).
- Remotion: documentación oficial de spring/interpolate/Sequence y
  licencia source-available (no copiar código).
- yt-dlp: https://github.com/yt-dlp/yt-dlp/tree/2026.07.04,
  https://github.com/yt-dlp/yt-dlp/blob/2026.07.04/supportedsites.md y
  https://github.com/yt-dlp/yt-dlp/wiki/PO-Token-Guide (núcleo
  Unlicense; no copiar extractores).
