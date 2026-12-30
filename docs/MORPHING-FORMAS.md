# Morphing completo y formas sin perder tiempo (paquete 5)

Dos capacidades del editor, journaladas con motivos, digest de
aprobación y undo/redo de hash exacto, compuestas igual en
revisión y en entrega nativa. Sin IA en el producto, sin compras,
sin código de terceros.

## Morphing entre planos

Clase `morphing` (panel-op `morphing`, transición «Morphing con
malla» en el inspector de corte). No es la morfosis automática de
flujo (`Flow`, que sigue existiendo): aquí manda la persona.

- **Cortes**: se ata al par de clips contiguos como cualquier
  transición, con handles reales, fundido de audio enlazado y
  reserva de ventana del plan de puentes. Morphing sin malla se
  abstiene al aprobar; nunca disuelve en silencio.
- **Mallas deformables**: rejilla 2×2…17×17 por zona. Cada celda
  debe conservar orientación en τ muestreado; una malla que se
  pliega se abstiene nombrando la celda.
- **Zonas de cambio**: hasta 8, con máscara completa/rectangular/
  elíptica/poligonal, feather por distancia firmada, peso e
  inversión. Fuera de toda zona, disolución declarada.
- **Recorte**: área afectada por lados con feather; fuera solo
  disolución. Recorte temporal τ: antes del tramo se retiene el
  saliente y después el entrante, declarado en los motivos.
- **Correspondencia de puntos**: manual (payload en milésimas) o
  propuesta automática determinista por bloques con consistencia
  bidireccional (`proponer_correspondencia`); sin evidencia en
  ≥50% de los puntos se abstiene y la malla propuesta es editable
  antes de aprobar.
- **Interpolación τ**: easing propio (`lineal`, `suave`,
  `entrada`, `salida`, `geodesica` exacta sinh(2τ)/sinh(2) y su
  inversa). Extremos exactos: τ=0 saliente, τ=1 entrante.
- **Tracking**: `seguir_puntos` sigue cada punto cuadro a cuadro
  sobre la ventana con confianza medida; perdido = posición
  retenida marcada con confianza 0, nunca inventada. La
  trayectoria desplaza la posición intermedia sin romper los
  extremos declarados.
- **QC**: `componer_morph` devuelve cobertura real de zonas,
  desplazamiento máximo y avance; la revisión ve el mismo cuadro
  que la entrega (puente del compositor y entrega nativa comparten
  el warp en luz lineal premultiplicada).

## Forma que no existe, sin salir del editor

Clase `forma_rapida` (panel-op `forma_rapida`): genera su escena
3D al componer, con la misma preparación que `scene3d`.

- **Biblioteca procedural** (`forma-catalogo`): cubo redondeado,
  esfera, cápsula, cilindro, cono, toro, pirámide, prisma,
  estrella, corazón, flecha, engranaje, gota y hélice, con
  tamaño/detalle/variación determinista por semilla.
- **Silueta**: contorno dibujado → extrusión con bisel
  (triangulación por recorte de orejas propia). Contorno que se
  cruza consigo mismo: abstención nombrando los vértices.
- **Foto determinista sin IA**: máscara por alfa o por distancia
  al fondo de las esquinas → contorno (componente mayor, trazado
  de frontera) → simplificación Douglas-Peucker → extrusión; o
  relieve por luminancia en rejilla. Foto que no separa sujeto de
  fondo: abstención con la cobertura medida. Huecos, piezas
  separadas y cara trasera se declaran en el inventario.
- **Importación OBJ/glTF/.blend** (`forma-importar`): inventario
  conserva/transforma/abstiene firmado antes de tocar el journal;
  la op solo entra con el digest del inventario revisado.
  `.blend` se lee con lector propio del formato (cabecera, bloques
  y diccionario SDNA): objetos de malla con transformada, ejes
  Z-arriba → Y-arriba declarados; materiales, modificadores,
  animación, nodos, shape keys, cámaras y luces se abstienen
  nombrados por censo de bloques. Mallas Blender 4.x sin
  geometría legible por SDNA se abstienen con la ruta glTF/OBJ.
  `.aep`/`.ffx` siguen siendo abstención declarada con ruta
  abierta.
- **Plantillas compartibles firmadas** (`edit-forma-v1`,
  `forma-plantilla`): nombre, autor, forma y color firmados por
  SHA-256; importar verifica el digest exacto o se abstiene. La
  pieza instanciada cita la huella corta de su plantilla.

## Inventario y licencias

Todo importar/generar produce inventario conserva/transforma/
abstiene visible en los motivos aprobados. Implementación propia
en Rust (MIT OR Apache-2.0 del proyecto); el lector `.blend` se
escribió desde la estructura pública del formato, sin código de
Blender (GPL) ni assets de terceros. Sin dependencias nuevas:
solo serde/serde_json/sha2 ya declaradas.
