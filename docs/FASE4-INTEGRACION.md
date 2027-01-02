# Fase 4 — Integración (IR creativa + imagen/web + espacial)

Rama local `fase4/integracion-2027`, sin subir, sin material de
Mau, sin tocar `main`. Une sin perder capacidades:

1. `fase4/ir-creativa-2027` (`913bc58`): IR creativa unificada,
   compilador lazy/CSE/fusión/teselas/SIMD/Roofline/memo,
   familias ESL img/web/gx/d3/mo/vx/cr/engine + macros
   (contrato v5), consumidor preview/export con recibo.
2. `fase4/imagen-web-2027` (`6721a30`, `1c6d259`, `d995153`):
   imagen→código (SSIM/ΔE2000, layout/tipografía, OCR plantilla
   opcional, híbrido raster residual, SVG/HTML editable), web
   declarativo (variables CSS, componentes/template/use con
   slots, flex/grid, expresiones, JS aislado determinista con
   reloj racional, serializador canónico) y sync trilateral
   imagen-código-web-video-3D con pieza journalada `imagen_web`.
   Merge limpio sobre base común `cd38511` (sin conflictos de
   texto; `web_capas` de IR y `web_ir` de imagen-web coexisten:
   capas compartidas en estabilidad vs IR web declarativa).
3. Módulo espacial drop-in → `crates/linear-render/src/
   espacial_fase4.rs` declarado en `lib.rs` (anti-huérfano):
   composición 2.5D/3D, extrusión Bézier con bisel, procedural,
   booleanas CSG SDF, pila de modificadores reversible, PBR
   Cook-Torrance con sombras PCF, volumétrica, DOF, motion
   blur, reflejos de entorno, refracción de una capa,
   partículas deterministas, tracking con oclusión por
   profundidad, reconstrucción→Gaussian splats, morphing
   malla/SDF, dirección semántica (intención→3 planes Q(x) con
   motivos), ramas creativas por deltas y memoria persistente
   con cadena de hashes.

## Cableado real (consumidores, no declaración)

- Serde en todos los tipos de escena (salvo `Frame`, cuya
  profundidad infinita no es JSON): la escena viaja editable.
- `ComposicionEspacial` {nombre, inicio, fin, opacidad, escena,
  intent, memoria} con `validate/activa/aplicar/dirigir/
  ramificar` e `InformeEspacial` medido (triángulos, píxeles
  testeados, hash determinista).
- Preview/proof/entrega SDR: `Style::composiciones` +
  `needs_full_frame` + `Engine::etapas_finales` en orden
  declarado composiciones → splats → WASM → pipeline de color;
  informes en `Engine::informes_espaciales`.
- Entrega nativa: `OpcionesNativas::composiciones`, validación
  previa (presupuesto 8, rango dentro de la línea de tiempo,
  abstención nombrada), aplicación en `aplicar_etapas_finales`
  tras escenas 3D, informe en la entrega y huella en el
  RenderPlan (nodo `etapas_finales`).
- Superficie: pieza journalada `comp_espacial`
  (`studio-runtime::comp_espacial`: validar/motivos/op/catálogo)
  → `Style` en secuencia y `OpcionesNativas` en entrega; en
  HDR PQ se abstiene nombrándolo (etapa SDR, mismo contrato que
  pipeline/WASM), nunca se descarta en silencio.
- Agente: ops ESL/MCP `comp.escena`, `comp.direccion`,
  `comp.rama` (autoridad común `esl_fase4`, journal 1 revisión,
  undo exacto) → params `comp|proyecto|escena/intent/rama:<id>`
  → consumidor export que parsea/valida, aplica dirección
  (Q(x)) y rama sobre la memoria, con recibo aplicado/
  abstención por clave. Sin escena previa, dirección/rama
  abstienen nombrado.

## Límites declarados (brechas, no humo)

- Render espacial CPU de referencia: no tiempo real; la ruta
  GPU residente existente es la aceleración pendiente. Sin
  GI/path tracing; reflejos de entorno, no de objetos;
  refracción de una capa sin cáusticas; booleanas SDF con
  resolución acotada; DOF por gather.
- La composición se mezcla por opacidad sobre el cuadro (el
  frame espacial es opaco con fondo propio); no hay alfa
  recortado por objeto contra el vídeo debajo.
- Panel visual dedicado (controles 3D en shell) y certificación
  Windows/GPU/material real siguen abiertos: esto es motor +
  journal + consumidor + recibo probados con sintético.
- Suite completa y CI por job quedan para la subida aprobada;
  aquí se corrió la suite afectada (ver parte de integración).

## Auditoría de profundidad (correcciones aplicadas)

- **Bases**: no eran incompatibles. Ambas ramas fase 4 parten de
  `cd38511`, cuyo padre es `109d65f` (merge fase 3): `c312359`
  y `6721a30` tienen padre `cd38511`. La información «bases
  distintas» mezclaba el snapshot fase 3 con su fix CI hijo.
  Merge `9d4fe3d` limpio, sin perder ninguna de las dos.
- **Espacial drop-in**: ya no es módulo aislado: serde, pieza
  journalada `comp_espacial` (panel-op + catálogo), etapa final
  en Engine y entrega nativa, ops ESL/MCP `comp.*` con
  consumidor y recibo. No se declara completo: ver matriz.
- **imagen_web sin MCP/shell**: corregido — `panel-op
  imagen_web` despachado en CLI, entrada de catálogo, op
  ESL/MCP `img.pieza` (puente shell + nativo) con consumidor
  export que hornea el SVG; misma pieza que la clase journal.
- **IR sin panel**: la op `ir.sistema` entra en la lista IA de
  la shell; panel visual propio de grafos IR sigue ausente
  (paridad lo declara brecha). No se finge panel.
- **Web frame inicial**: corregido — `resolver_web` hornea
  cuadro a cuadro (claves x/y/ancho/alto/opacidad, reloj
  racional, tope 4096 con abstención nombrada), igual que
  `capas_de_pieza`. De paso, bug real: puntos de polígono
  normalizados a ±0.5 por epsilon float invalidaban capas
  animadas; ahora se acotan a [-0.5,0.5].
- **Normal derivada**: sigue siendo derivada de luma
  (aproximada declarada, no medida); mejorada a Sobel 3×3.
  Normal/profundidad medidas exigen insumo real (reconstrucción/
  tracking) y quedan parciales, no fingidas.

## Matriz especificación fase 4 (cerrado/parcial/ausente)

| Frente | Estado | Evidencia |
|---|---|---|
| IR creativa grafos cooperativos/puertos/canal paralelo | parcial | nucleos ir_creativa + consumidor_ir E2E; sin panel IR propio |
| Compilador lazy/CSE/fusión/teselas/SIMD/Roofline/memo | parcial | performance compilador + render_plan::compilar_entrega; SIMD declarado, kernel medido lo elige fisico |
| Familias ESL img/web/gx/d3/mo/vx/cr/engine/macros | cerrado* | esl_fase4 tests + consumidor_params fase4 + puente/nativo misma semántica (*en sintético) |
| Imagen→código SSIM/ΔE/layout/OCR/híbrido/SVG editable | parcial | edit-analysis imagen_codigo tests; OCR plantilla opcional, no general |
| Web declarativo variables/componentes/flex-grid/JS racional | parcial | estabilidad web_ir pruebas_fase4; subconjunto declarado, abstenciones nombradas |
| Sync imagen-código-web-video-3D | parcial | studio imagen_web tests; residuo solo en render_video, no en capas |
| Espacial 2.5D/3D extrusión/procedural/booleanas/modificadores | parcial | espacial_fase4 12 tests + consumidor comp; CPU referencia, sin GPU residente |
| PBR/sombras/volumétrica/DOF/motion blur/reflejos/refracción | parcial | tests espacial; sin GI, reflejo entorno, refracción 1 capa |
| Partículas/tracking/Gaussian/morphing/oclusión | parcial | tests espacial; tracking por PoseTrack, no detector nuevo |
| Dirección semántica Q(x) + ramas + memoria | parcial | dirigir/ramificar con consumidor comp.* y recibo; reglas deterministas, no IA |
| Superficie humana (panel/shell) | parcial | catálogo + panel-op + lista IA shell; sin controles visuales dedicados comp/IR |
| Certificación Windows/GPU/material real/CI | ausente | no ejecutado en esta integración local; no se declara |

«Cerrado» solo con consumidor real + test; módulo aislado con
tests propios cuenta parcial hasta que compone en preview/export.
