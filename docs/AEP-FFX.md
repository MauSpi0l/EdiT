# Importar After Effects: `.aep` y `.ffx`

EdiT lee proyectos `.aep` y presets de animación `.ffx` con un lector
RIFX propio en Rust (`crates/studio-runtime/src/aep.rs`), determinista
y sin IA. La especificación viva es la documentación de formato de
py-aep (Fortiche Production, MIT; atribución en `THIRD_PARTY.md`):
reimplementado desde sus tablas de chunks, sin copiar código Python.

## Qué entra

- **Proyecto `.aep`** (`Egg!`): carpetas, composiciones (tamaño, fps,
  duración, fondo, renderer), footage (ruta guardada, sólido con su
  color, proxy, perdido), capas (tipo, tiempos, estiramiento, blend,
  padre, track matte, switches), el árbol completo de propiedades
  (grupos, flujos, valores y keyframes con interpolación, velocidad,
  influencia y tangentes), efectos con definiciones de parámetros
  (`pard`: tipo, defecto, rango, opciones de popup), máscaras y rutas
  bezier, texto (documentos COS: texto, fuente, tamaño, tracking,
  color, caja), formas (ruta/rectángulo/elipse, relleno, trazo) y
  cámaras (zoom, foco, apertura, profundidad de campo).
- **Preset `.ffx`** (`FaFX`): rutas de propiedad guardadas
  (`LIST:tdsp`) con sus cargas (efectos `LIST:sspc` y flujos
  `LIST:tdbs`) en orden, base de tiempo del preset.

## Cómo entra (sin pérdida silenciosa)

1. `analizar_aep` / `analizar_ffx` producen el modelo tipado y un
   **inventario firmado** conserva/transforma/abstiene.
2. La persona aprueba ese digest exacto; `op_importar_aep` /
   `op_importar_ffx` rechazan cualquier otro. Sin aprobación no se
   toca el journal.
3. Cada composición con capas componibles (sólidos y formas con
   relleno/trazo) entra como plantilla motion journalada: se compone
   en revisión y entrega, y deshacer/rehacer es el del journal.
   QC (`qc_proyecto`) exige ids únicos, fuentes existentes, claves
   ordenadas y valores finitos antes de importar.
4. El preset se aplica a una pieza de referencia con su transformada
   y opacidad guardadas (posición supuesta en 1920×1080, declarado).

## Qué se abstiene, nombrado

- **Expresiones**: no se ejecutan; cada una queda nombrada con su
  propiedad y el valor guardado se conserva.
- **Efectos de terceros** (y los incluidos/propios sin equivalente
  componible, salvo Fill estático que pasa a relleno): parámetros
  conservados en el modelo, no se componen sin su plugin. El estado
  opaco del plugin (`sdat`) no se interpreta ni se ejecuta.
- **Footage de archivo**: el medio no viaja dentro del `.aep`; la ruta
  guardada se conserva para enlazarlo al entregarlo.
- **Texto y cámara**: conservados con fuente/estilo y óptica; no se
  componen como título sin la fuente entregada ni se aplica la cámara
  en la composición 2D del panel.
- Máscaras, track matte, padre, capas 3D/apagadas/ajuste/nulo/guía,
  blends sin equivalente, composiciones anidadas (entran como su
  propia pieza) y chunks de estado de panel: nombrados en el
  inventario, nunca perdidos en silencio.

## Transformaciones declaradas

- fps de la composición → rejilla del panel de 30 fps (los tiempos en
  segundos se conservan; la transformada se muestrea cuadro a cuadro
  evaluando hold/lineal/bezier temporal como AE).
- Píxeles de composición → unidades de alto del panel; opacidad y
  escala en fracción AE → fracción del panel; color AE → lineal.
- Orden de capas AE (arriba→abajo) → orden de composición motion.

## Límites

Archivo ≤ 64 MiB, ≤ 2 M chunks, profundidad ≤ 64, cotas de items,
capas, propiedades y claves; todo rechazo es un error nombrado, sin
lectura parcial silenciosa.
