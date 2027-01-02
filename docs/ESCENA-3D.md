# Escena 3D — douno · BY MAUCHRYS

Núcleo 3D propio en Rust (fase 3D, 2026-12-28), determinista, sin IA
esencial y sin dependencias nuevas. Vive en
`crates/linear-render/src/scene3d.rs` (escena + rasterizador) y
`crates/studio-runtime/src/panel3d.rs` (clase journalada `scene3d`
del panel VFX · Motion). Ejemplo listo:
`examples/escena3d-pieza.json`.

## Qué hay (medido)

- **Escena serializable completa**: cámara perspectiva u ortográfica
  con keyframes de posición/objetivo/fov; luces ambiente,
  direccional, puntual (inverso cuadrado con corte suave) y spot
  (cono + penumbra), con keyframes de intensidad y de
  posición/dirección/color/ángulo de cono por canal (`claves` de
  luz; la sombra se construye con la dirección de cada frame);
  fondo opaco o transparente; opacidad de pieza; SSAA 1/2/4.
- **Sombras**: shadow maps direccionales (256–2048) con PCF 3×3 y
  sesgo por pendiente. Medido: suelo con cubo, suma de luz
  3272.7 con sombra vs 3396.5 sin (ratio 0.964 en la escena de
  prueba; la sombra es local, no un oscurecimiento global).
- **Primitivas subdivididas** con normales y UV propias: cubo,
  esfera, cilindro (con/sin tapas), cono, toro y plano. Conteos y
  normales unitarias verificados por prueba.
- **Importación OBJ** (`panel3d-obj archivo.obj` → JSON incrustable):
  v/vt/vn/f, índices negativos, polígonos en abanico, normales
  suaves calculadas si faltan, costuras UV/normal conservadas.
  `mtllib`/`usemtl` se ignoran (el material lo pone el objeto);
  directivas desconocidas o índices fuera de rango se abstienen con
  línea. Presupuesto 4 MiB.
- **Materiales PBR simplificado**: base lineal, metalness,
  roughness, opacidad, emisivo, doble cara, checker procedural y
  **textura de imagen** de color base: RGBA sRGB autocontenida en
  el documento (base64 canónico, ≤4096 por lado, ≤4M píxeles por
  textura y ≤16M por escena), muestreo bilineal con decodificación
  sRGB→lineal por texel, envoltura repetir/borde/espejo por eje y
  transformación UV (desplazamiento/escala/rotación); multiplica
  color base y alfa como el `baseColorTexture` de glTF, en el
  mismo render preview=salida. Convención: v=1 es la fila de
  arriba de la imagen (primitivas derechas); malla sin UV con
  textura se abstiene nombrada. `panel3d-textura IMAGEN.png NOMBRE`
  entrega la textura lista para incrustar (decoder PNG propio con
  inflate completo: gris/RGB/paleta/gris+alfa/RGBA 8/16 bit;
  entrelazado Adam7 se abstiene declarado).
  **Mapa de relieve** (normal map) en el mismo material: RGB crudo
  sin decodificar sRGB (no es color), misma convención
  UV/envoltura/transformación y presupuestos que la textura de
  color, fuerza 0..=8 (`fuerza_normal`, 1 = tal cual). La tangente
  sale de las derivadas UV del triángulo en mundo y la bitangente
  de `signo·(N×T)` con la mano de la UV (espejada incluida),
  ortonormalizada por píxel contra la normal interpolada;
  triángulo con UV degenerada no perturba su normal (declarado) y
  malla sin UV con relieve se abstiene nombrada. Medido en cartel
  con sol lateral: sin relieve 0.199, mapa plano 0.196 (≈identidad),
  inclinado hacia la luz 0.843, contra la luz 0.000, fuerza 0
  idéntico a sin mapa; región preview = frame completo bit a bit.
  Sombreado GGX directo (D GGX, G Smith, F Schlick; π plegado en la
  irradiancia, convención Blender: sol de intensidad 1 ≈ albedo
  pleno de frente) + ambiente. Medido: brillo máximo R dieléctrico
  8.93, metal 182.4 (especular tintado), rugoso 0.91.
- **Jerarquía padre-hijo** con vacíos/grupos, ciclos y profundidad
  rechazados al validar; normales con inversa-transpuesta (escalas
  negativas/espejo correctas).
- **Animación en τ local**: keyframes de objeto (pos/rot Euler XYZ
  R = Rz·Ry·Rx/escala), cámara y luces con modo de interpolación
  por segmento de llegada —`bezier` (easing, histórico), `lineal`
  y `hold` (mantiene y salta en la clave)— más
  **expresiones seguras del panel** por canal (`pos.*`, `rot.*`,
  `scale.*`, `cam.pos.*`, `cam.target.*`, `cam.fov`) muestreadas
  completas al aprobar y horneadas en memoria al preparar.
- **Rasterizador CPU de referencia**: clipping near/far en espacio
  de vista (la malla calibrada anterior se abstenía), interpolación
  perspectiva-correcta, z-buffer, transparentes ordenados de lejos
  a cerca, culling de frustum por objeto con estadísticas, render
  por región **bit-idéntico** al frame completo (paridad de teselas
  exacta en prueba; preview/export MAE 0.002021 a 160×90 vs
  640×360 en el E2E).
- **Composición en el editor**: clase `scene3d` multi-instancia en
  el journal (motivos → digest → commit → undo/redo exactos),
  compuesta sobre el vídeo y bajo motion/títulos en SDR, HDR y
  caché residente (la clave por tesela incluye la escena). Catálogo
  del panel e inspector la listan; CLI `panel-op scene3d`,
  `panel3d-obj`, `panel3d-render PIEZA FRAME W H SALIDA.ppm`.
- **Viewport/autoría** (`panel3d`): selección por píxel
  rayo-triángulo sobre la escena preparada (expresiones horneadas;
  misma visibilidad, cara trasera y near/far que el rasterizador:
  lo que se ve es lo que se selecciona), centro del objeto en
  píxeles y **gizmo mover/rotar/escalar** que convierte el
  arrastre en pantalla (eje X/Y/Z, mover libre en el plano de
  cámara, escalar uniforme, ajuste/imán opcional) en una clave del
  objeto en el frame actual, journalada con motivos y digest en el
  mismo registro `scene3d`. Arrastrar un canal gobernado por una
  expresión, un eje de frente a la cámara o desde el centro se
  abstiene nombrado. CLI `panel3d-seleccionar PIEZA FRAME W H X Y`
  y `panel3d-gizmo ID PIEZA ARRASTRE.json` (emite la operación).
  La GUI aún no dibuja el viewport: el modelo de autoría está
  completo y probado; falta pintarlo en la ventana.
- **glTF con textura**: export/import de `baseColorTexture` y
  relieve `normalTexture` (con su fuerza `scale`) PNG embebidos
  en el buffer (o data URI al importar), sampler con envoltura,
  `KHR_texture_transform` y `alphaMode BLEND` si hay alfa; filas
  invertidas en la frontera glTF (su UV nace arriba), reversible
  exacto y declarado en el inventario — en el relieve no se toca
  ningún canal: al invertirse solo la imagen y no la coordenada
  v, el vector muestreado en cada UV es el mismo. Ida y vuelta
  medida: píxeles de color y relieve exactos, fuerza exacta,
  diferencia máxima de píxel de render <1e-4. JPEG, URI externa,
  metallic-roughness/occlusion/emissive textures, fuerza fuera
  de cotas 0..=8 y `alphaMode MASK` se abstienen nombrados;
  nearest/mipmaps se transforman a bilineal declarado.
- **Coste medido** (ejemplo de 3842 triángulos con sombra 1024 y
  SSAA2, frame 45): el raster reparte regiones ≥256×256 en bandas
  horizontales entre hilos `std` (núcleos, tope 8;
  `DOUNO_3D_HILOS=1..16` lo fija) con píxeles **bit-idénticos** a
  un hilo (SHA del PPM idéntico en A/B) y presupuesto de trabajo
  compartido entre bandas. Debug en máquina compartida con otros
  agentes (A/B entrelazado, mediana de 3): 640×360 de 1.49 s a
  0.97 s y 1920×1080 de ~12.1 s (1 hilo, base) a 4.45 s (4 hilos);
  las micro-optimizaciones de un hilo (orden de dibujo y luces
  precomputadas al preparar, interpolación sin cierres) aportan
  ~5–15 % sin cambiar ni un bit. Release (misma máquina, cuota de
  ~1.5 CPU): 1920×1080 de 0.647 s (1 hilo) a 0.476 s (4 hilos) y
  640×360 de 0.085 s a 0.059 s, mediana de 3, mismo SHA; la
  preparación y el shadow map siguen en serie y acotan la ganancia
  (Amdahl), siguiente palanca tras la GPU. En máquina libre la
  cifra de
  referencia anterior era 5.7 s/frame a 1080p en un hilo debug; la
  ganancia paralela escala con los núcleos. El preview del editor
  rasteriza por teselas con caché residente (solo teselas sucias;
  una tesela de export de 256×256 también se reparte en bandas);
  el export paga el frame completo. Release y la ruta GPU del
  punto 7 de crecimiento son la palanca, no bajar la calidad en
  silencio.
- **Presupuestos/abstenciones**: ≤256 objetos, ≤32 luces, ≤262144
  triángulos, ≤4096 claves por pista, pieza ≤3600 frames, ≤8
  escenas simultáneas, trabajo de raster ≤268M píxeles testeados
  por región, buffer SSAA ≤64M píxeles (renderizar por teselas).
  Todo lo demás fuera de cotas se abstiene con motivo.

## Alcance honesto frente a Blender

Esto es el núcleo de escena/render/animación de un editor de vídeo,
no Blender entero:

- No hay modelado (extruir, esculpir, booleanas, subdivisión
  Catmull-Clark), ni rigging/skinning, ni shape keys, ni
  simulaciones (fluidos, tela, partículas), ni Geometry Nodes, ni
  compositor nodal 3D propio (el nodal existente compone la pieza ya
  rasterizada).
- El sombreado es GGX directo + ambiente: sin GI, sin reflexiones
  de entorno (IBL), sin refracción/transmisión, sin SSS y sin
  roughness/metalness maps (color base y relieve sí).
- Sombras solo direccionales (shadow map); puntual/spot no
  proyectan sombra todavía.
- Sin motion blur 3D ni profundidad de campo; el SSAA es la
  antialias de la pieza.
- Importación OBJ+MTL y glTF 2.0 en el subconjunto declarado (sin
  FBX/USD, sin Draco, sin skinning/morphs); la textura citada en
  un MTL sin entregar la imagen se abstiene nombrada. El JSON de
  `panel-op` está acotado a 1 MiB por el lector CLI, así que
  mallas/texturas grandes entran por la API del journal o por los
  CLI `panel3d-*` (sin ese tope), no por `panel-op`.
- La GUI lista la operación en el inspector (catálogo) pero aún no
  dibuja el viewport 3D ni los gizmos en ventana: el modelo de
  selección/arrastre→clave está en `panel3d` probado y por CLI;
  pintarlo es trabajo de la superficie de escritorio.

## Ruta de crecimiento exacta

1. **Roughness/metalness maps** sobre la ruta de textura ya
   existente (el relieve ya entró con tangentes desde UV), y
   mipmaps generados en Rust para minificación sin aliasing más
   allá del SSAA.
2. **IBL simple**: entorno por gradiente/cubemap de 6 caras
   horneado en el payload, prefiltrado por roughness (mips
   generados en Rust). Sin esto el metal solo brilla de las luces.
3. **Sombras puntuales/spot**: cubemap de profundidad para puntual
   (6 pasadas del mismo `construir_sombra`) y mapa único para spot.
4. **glTF completo**: `.glb`, JPEG, skinning/morphs y las demás
   ranuras de textura sobre la ruta ya existente con inventario.
5. **Viewport dibujado en la GUI**: reusar
   `Preparada::render_region` en teselas sobre el preview
   existente y pintar selección/ejes con el modelo de `panel3d`
   (selección por rayo y gizmo→clave ya probados).
6. **Motion blur y DoF** como muestreo temporal/espacial
   determinista de la misma preparación (τ sub-frame), medido
   contra SSAA actual.
7. **GPU**: portar `sombrear`/raster a wgpu manteniendo el CPU como
   referencia bit-exacta de paridad, como el resto del motor.

Cada paso entra como clase/versión nueva del payload con
abstención si no valida; nada de lo anterior cambia el formato
actual de forma incompatible.
