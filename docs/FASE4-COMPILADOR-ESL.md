# Fase 4 — Compilador audiovisual + familias ESL

Contrato MCP/ESL **v5**. Autoridad común: LUMA, DOUNO y MCP
ejecutan la misma semántica (`douno_core::esl_fase4` →
`Command::SetParam` journalado en 1 revisión con undo exacto en
puente shell HTML y MCP nativo `project_ecap`). Ninguna familia
queda declarada sin consumidor: el consumidor de params de
preview/export compone capas/grafo/objetos y el recibo declara
aplicado o abstención nombrada por clave.

## Compilador (`douno-performance::compilador`)

Sobre el `GrafoUnificado` existente, sin duplicar motores
(semántica puntual en `ir_optimizacion`, Roofline en
`planificador`, identidad en `ir_unificado`):

1. **Lazy**: solo ancestros de salidas demandadas; resto podado
   y reportado.
2. **CSE**: subexpresiones idénticas por hash de contenido
   colapsan a un nodo.
3. **Fusión de kernels**: cadenas puntuales de un consumidor en
   una pasada sin búferes intermedios (conteo en el informe);
   vecindad/LUT rompen la fusión y declaran halo.
4. **Teselas + SIMD**: plan de teselas con halo y bytes por
   tarea; carriles SIMD declarados (la ruta medida de CPU la
   sigue eligiendo `fisico::SelectorKernel` en producción).
5. **Roofline / selección de motor** por kernel: intensidad
   ops/byte, cuello y motivo escrito. GPU solo si está
   declarada disponible, gana por Roofline y supera el umbral
   de despacho (1 Mpx); trabajo chico = CPU escalar por
   latencia. Nunca sustitución silenciosa.
6. **Memo caché por contenido**: clave (hash de nodo, tesela,
   factor), LRU acotada en bytes con aciertos/fallos/expulsiones.
7. **Invalidación granular**: `hashes_sucios(viejo, nuevo)` =
   hashes del grafo viejo ausentes en el nuevo (cierre
   descendente de lo cambiado); el resto se reutiliza.

Caller de producción: `render_plan::compilar_entrega` compila
el grafo de la entrega (misma identidad que `grafo_hash`) y
`engine.select` entra en esa identidad.

## Familias ESL nuevas (17 + macros)

| Código | Journal | Consumidor |
|---|---|---|
| `img.trace` / `img.parts` | config `img\|tgt\|trace/parts:id` + capas `motion\|layer:id\|campo` | capas motion compuestas |
| `web.compile` | `web\|proyecto\|compilado:id` + `rango:id` | `web_ir` sin navegador → capas motion |
| `web.export` / `web.sync` | `export:id` / `sync:id` (reloj racional) | recibo; sin compilar abstiene |
| `gx.link` / `mo.bind` | `motion\|layer:b\|bind:prop` | resuelto al componer (escalar constante) |
| `gx.swap` | posiciones x/y intercambiadas | sin posiciones journaladas abstiene |
| `gx.group` | `motion\|proyecto\|grupo:id` + marca en capas | opacidad de grupo multiplica |
| `d3.depth` | `3d\|obj:id\|profundidad` | z de la escena 3D |
| `d3.extrude` | añade `extruir_cara` a la pila | modificadores no destructivos |
| `d3.material` | `3d\|obj:id\|material/color/...` | material de la escena |
| `vx.relight` | grafo VFX `reluz` + `normal_derivada` | normal de gradiente de luma, **aproximada declarada** |
| `vx.occlude` | grafo VFX profundidad + `profundidad_derivada` | profundidad = 1−luma, **aproximada declarada** |
| `cr.branch/compare/merge` | `cr\|proyecto\|rama:id` con hash al ramificar | identidad/comparación/fusión journaladas |
| `engine.select` | `engine\|proyecto\|select` | identidad RenderPlan + recibo |
| `macro.define/run/list` | `plan\|macro:id\|ops` | expansión atómica 1 revisión, tokens invocar vs expandido (bytes/4 declarado) |

## Fronteras honestas

- Normal/profundidad derivadas de luma son aproximación
  declarada en el recibo, no medida de superficie/distancia.
- `img.trace` sin capas declaradas solo journala la config; el
  trazado con píxeles lo hace la superficie con el asset y
  journala las capas resultantes.
- Web: primitivas sin relleno y texto se omiten contadas en el
  recibo; animación web se evalúa en el fotograma inicial del
  rango con el reloj sync (no por cuadro todavía).
- GPU física/4K60 siguen sin certificar en esta máquina: la
  selección Roofline declara disponibilidad, no la finge.
