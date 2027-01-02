# Grafo creativo conectado + Web-3D conectado (paquete 2-3, 2026-12-30)

Base `e2502dd`, rama local `seq/web3d`. Sin subir.

## Auditoría de partida (qué existía, qué no)

Existía y no se duplicó: grafo creativo en memoria
(`crates/nucleos/src/grafo_creativo.rs`, 6 familias, 16 dominios,
curvas, ciclos con camino, sensibilidad analítica), composición HTML
declarativa journalada (`composicion_html`), geometría procedural y
foto→forma (`forma_rapida`), morphing entre planos (`morphing`),
escena 3D PBR (`scene3d`).

Brechas reales cerradas:

1. El grafo no persistía en el proyecto ni muestreaba sobre el reloj
   racional; `studio-runtime` no dependía de `douno-nucleos`.
2. Ningún parámetro real consumía el grafo (sonido→partículas,
   fonemas→facial, tracking→máscaras/luz, color→atmósfera,
   física→Foley eran solo nodos).
3. `douno-estabilidad::web_ir` (DOM/SVG→IR), `nucleos::foto3d`
   (foto→malla/splats) y `nucleos::particulas_pbr` no tenían llamador
   fuera de su crate.

## Lo construido

- **Persistencia tipada** (`GrafoPersistido` v1 en nucleos): DTO
  versionado `deny_unknown_fields`, reconstrucción validada con las
  reglas del editor, digest SHA-256 canónico; un ciclo a mitad de
  gesto se persiste exacto y `validar_evaluable` lo rechaza al
  aprobar nombrando el camino.
- **Reloj racional** (`PistaSenal`, `evaluar_en`, `evaluar_serie`):
  claves en ticks de tasa propia (30000/1001, 48000/1…), interpolación
  lineal/escalón con fracción exacta en i128; el mismo instante en
  otra tasa da los mismos bits (fotograma 15 a 29.97 = muestra 24024
  a 48 kHz, probado).
- **Clase del journal `grafo_creativo`** (secuencia, multi-instancia):
  payload con grafo persistido + pistas + enlaces tipados a 21
  parámetros reales (unidad y rango del nodo deben casar con el
  destino), motivos visibles, fila en el catálogo del panel, sitio en
  el dominio Movimiento de DOUNO, `panel-op grafo_creativo`.
- **Conexión a composición**: enlaces visuales (escala tipográfica,
  máscara x/y/opacidad; máscara -1..1 → ±0.5 unidades de alto sobre
  la base, declarado) horneados cuadro a cuadro en claves `Scalar`
  por `panel::capas_de_registros` (preview = entrega). Enlace visual
  sin capa destino se rechaza: nada aprobado sin efecto en silencio.
- **Parámetros reales sonoros/3D** (`ParametrosReales`): emisión del
  sistema de partículas SoA, luz puntual/spot de la escena 3D,
  Foley de gen-audio con nivel dB/brillo Hz/aspereza, atmósfera
  (viento por densidad de textura, brillo, aspereza), pan/distancia
  espacial, pose labial/facial con área de boca medible, tempo e
  intensidad de la composición musical.
- **Web-3D** (`grafo_web3d::web_a_capas`, `objeto_desde_foto`,
  `morph_mallas`, `objeto_procedural`): SVG/HTML de la IR web en
  fotograma racional → capas motion (polígono, elipse, línea, ruta
  Bézier aplanada 16/12 pasos declarados) con abstenciones nombradas
  (texto sin glifo en esta ruta, sin relleno ni trazo, script);
  foto→malla extruida → objeto PBR (color medio lineal sRGB EOTF,
  rugosidad/metalicidad) renderizado por el motor 3D propio;
  morphing entre mallas de igual topología con extremos exactos
  (topologías distintas se abstienen nombrándolo); forma procedural
  de la biblioteca → objeto PBR.

## Frontera declarada

Los enlaces sonoros/3D/faciales se aplican al generar su pieza con
las funciones de `grafo_web3d`; no se hornean solos en la entrega
nativa porque cada pieza generada entra por su clase journalada con
su digest (los motivos de la pieza lo nombran). La pose facial es
contorno labial medible, no rig con skinning. Gaussian Splatting
sigue sin llamador de superficie (la foto entra como malla PBR).

## Evidencia (Rust 1.95.0, `-j2`, target compartido)

- `douno-nucleos` 92/0 (grafo_creativo 21/21: 16 previos + 5 nuevos
  de persistencia/reloj), `douno-estabilidad` 46/0.
- `douno-studio --lib` 368/0/4 ignorados (incluye catálogo contra
  clases reales y cobertura de superficie con la clase nueva);
  `grafo_web3d` 10/10 medidos (partículas nacidas, píxel de máscara
  compuesta, área de boca vocal vs bilabial, RMS/brillo Foley y
  atmósfera, pan L/R, píxeles SVG rojo/verde, render PBR de foto y
  estrella procedural, morph de mallas extremos exactos).
- E2E journal `grafo_web3d_e2e` 2/2: commit → replay → capa en
  composición → undo hash exacto → redo; abstenciones (enlace no
  tipado, ciclo, digest alterado) no entran y el documento no cambia.
- Clippy sin avisos en los archivos nuevos/tocados del grafo.
- Suite completa del workspace no re-ejecutada en este paquete.
