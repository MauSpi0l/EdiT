# Auditoría ECAP/MCP/IA — punto por punto (2027-01-01)

Base: `c6d6cd2`. Rama local `auditoria/ecap-mcp-ia-2027`. **No subir hasta completo** (orden de Mau).

## Corregido en esta pasada (con test `auditoria_excepciones_protegidos_target_lv_ctx`, puente 18/18)

| # | Excepción | Corrección |
|---|---|---|
| 1 | Shell enviaba dominios `montaje/edicion/tresd/journal` rechazados y valor=etiqueta | `WS_DOMAIN` único, propiedad numérica tipada, target clip, superficie sin op fingida |
| 2 | Catálogo HTML 14 códigos, sin ECAP ni `edit_ecap` | 39 códigos (20 ops + 19 ECAP), tools con `edit_ecap` |
| 3 | Shell leía `data.rev`, plan responde `r` | acepta `r`/`rev` |
| 4 | Protegidos solo en `rev.delta` (bypass co.adj/shell/raw/ECAP) | `toca_protegida` en plan, ECAP, shell param y raw commands |
| 5 | Remove shell/raw sin confirmación | exige `confirm:true`, abstención declarada |
| 6 | Target `clip:99999` aceptado | `target_existe` clip/track/asset en plan/ECAP/shell/raw |
| 7 | Rangos por nombre cruzados entre dominios; texto sustituía numérico | core valida `(dominio,nombre,tipo,rango)`; clave sin `|` |
| 8 | Localhost sin Origin/Host | 403 si Host/Origin no localhost |
| 9 | IA no sabía contexto (sel null, sin meta/workspace/playhead) | shell manda `ctx{ws,space,sel,playhead_s,clip}`; estado compacto trae `ctx`+`meta` |
| 10 | `lv=256/abc` caía a 0 | 400 lv fuera de 0..6 (GET y ECAP) |
| 11 | Query sin %decode | `pct_decode` |
| 12 | Q dims parciales promediadas, desconocidas ignoradas, pesos sin cota, store sin detalle | 22/22 exigidas, desconocida error, pesos 0..1, store journala `q`+`q_detalle` |
| 13 | Budget solo medía respuesta y no limitaba | total req+resp, plan abstiene si supera `tk_max` |
| 14 | exec.log truncaba en silencio | `total/has_more/gap` |
| 15 | MCP aceptaba sin jsonrpc / tools/call sin id como notificación | validación JSON-RPC 2.0, sin id solo `notifications/*` |
| 16 | intent.set solo meta; prot/steps inválidos descartados en silencio | campos audiencia/emocion/identidad/direccion/libertad/aceptacion/tipo; tipos inválidos = error |
| 17 | Percepción tgt ausente ok vacío sin declarar; truncamiento sin nota | `abs[]` tgt sin clips + `trunc{clips_total}` |

18. `value` ausente en param borraba en silencio; target no canónico se desviaba a proyecto; clip bloqueado aceptaba params → corregido: ausente=400, null borra, target inválido=400, bloqueado=422.
19. MCP nativo declara 9 ops pero runtime acepta casi todo Edit+lock/undo/redo; schema color sin hdr_advanced ni source_sha256 en status; rangos shell/puente/nativo divergentes; docs README divergentes → registrado, sin corregir en esta pasada.

## Sigue incompleto — no subir como «todo completo»

1. **Parámetros journalados ≠ efecto audiovisual**: `co/au/mo/vx/d3/ex` guardan params con undo exacto, pero no hay consumidor verificado en render/preview/export que los aplique; `ex.out` es preset, no entrega ejecutada. Falta registro tipado por departamento (nombres/unidades/consumidor) y export real desde puente.
2. **Dos MCP divergentes**: puente HTTP 5 tools genéricas ECAP vs MCP nativo stdio (`local_agent.rs`) solo video+color SDR/HDR, sin audio/motion/vfx/3d/export/ECAP/meta. Unificar contrato o declarar uno canónico.
3. **Proyecto/visor demo**: puente crea assets demo, shell visor CSS; sin importar material real, sin frame/preview real, percepción sin píxeles/entidades/transcripción si el proyecto no los trae (abstención honesta, pero incompleto vs spec niveles 3–6).
4. **Persistencia parcial**: exec.log, abstenciones, budget contadores e historial delta viven en memoria del puente; otro agente no retoma tras reinicio (meta/memorias/sem/ref/plan sí persisten en journal).
5. **Catálogo arranque ~2.2k tokens**: supera «cientos» en primera lectura; falta catálogo por familia/bajo demanda y paginación de params en estado.
6. **Departamentos genéricos**: un `*.adj` por dominio; faltan operaciones tipadas ruedas/LUT, EQ/buses, keyframes tiempo/easing, nodos VFX, objetos 3D, cola/QC/render; timeline sin importar/duplicar/marcadores/velocidad/transiciones.
7. **Fotos v5**: Chromium headless bloqueado en esta VM por política WebGL (`Hatch WebGL domain policy is required`); v4 siguen vigentes visualmente.
8. **Suite completa workspace** no corrida en esta pasada (solo puente 18/18 + core/timeline/session compilan); falta suite/CI antes de snapshot.

## Veredicto

Contrato HTML=MCP(puente)=Rust y garantías ECAP quedan corregidos en lo auditable local.
**No está todo completo**: faltan consumidor real de parámetros/export, MCP nativo unificado,
material/visor real y persistencia exec/budget. Subir solo cuando eso cierre o Mau acepte la frontera.
