# Auditoría de operaciones — versión final preparada (sin subir)

Base: `c6d6cd2` (ECAP/SetParam). Rama local `final/operaciones-2027`.
Regla de Mau: subir solo cuando todo esté completo; este documento es
el inventario de qué operación existe en cada superficie y qué falta.

## Superficies cruzadas

| Superficie | Operaciones | Estado |
|---|---|---|
| Motor `douno-core::Command` | insert, remove, move, trim, split, lock, add_track, ripple, roll, slip, slide, set_param (12) | journal + undo exacto por replay |
| Catálogo IA/MCP puente | 33 códigos `st:"aplica"` + 19 ECAP + dim22 | ver abajo |
| MCP nativo `local_agent` | editorial_batch, discover_compact, execute_compact, negotiate_compact + project_status/preview/commit/color_preview con journal ligado | lock/undo/redo permitidos desde c6d6cd2 |
| Catálogo desktop | 50 clases: 20 aplican journal, 4 con archivo, 26 abstienen nombrando insumo | `catalogo_aplicar::via_de` exhaustivo con test |
| Shell HTML | 8 workspaces, Ctrl+K, diagnóstico ECAP; acciones → `/api/intent` y planes IA → `/api/ai/plan` | proyecto/visor demo hasta conectar material real |

## Operaciones añadidas en esta pasada (faltaban)

Antes el catálogo IA solo tenía timeline básico + parámetros genéricos
`*.adj`: la IA podía journalar cualquier parámetro, pero no descubría
las operaciones semánticas por departamento. Añadidas, todas
journaladas (SetParam tipado o Insert real), atómicas en plan y con
undo exacto, validadas contra el proyecto simulado:

- Edición: `ed.dup` duplicar clip, `ed.mark` marcador, `ed.trans`
  transición en corte, `ed.speed` velocidad/reversa, `ed.sel`
  selección+playhead compartidos.
- VFX: `fx.add` pila de efectos, `fx.byp` bypass, `vx.node` nodo del grafo.
- Motion: `mo.kf` keyframe por propiedad/frame, `mo.layer` capa/precomp.
- Subtítulos: `sub.cue` cue completo (start/frames/text, null borra).
- Audio: `au.bus` bus de mezcla gain_db/pan/mute/solo con rangos del motor.
- 3D: `d3.obj` objeto de escena.

Evidencia: puente **18/18 tests** (nuevo
`operaciones_semanticas_departamentos_journal_y_undo`: plan compuesto
de 11 ops en 1 revisión, undo restaura clips/params, inválido no
publica revisión). Catálogo 20→33 ops, códigos únicos verificados.

## Lo que sigue faltando (no fingir completo)

1. **Render/export real por IA**: `ex.out` journala preset/formato; no
   dispara render ni devuelve artefacto. Falta op de entrega que
   invoque el motor de exportación y registre recibo/QC.
2. **Importar material por IA**: no hay op `ed.import` (asset nuevo
   desde archivo); el registro de media MCP sigue local. Sin esto la
   IA no puede construir desde cero con material nuevo.
3. **Quitar pista / renombrar / mute-solo de pista**: el motor no tiene
   `RemoveTrack`; solo `add_track`. Requiere comando nuevo en core +
   replay/undo y consumidores desktop.
4. **Análisis medido por IA**: percepción 0–6 lee estructura/params;
   beats/escenas/loudness/scopes reales sobre material de Mau aún no
   se sirven como medición (demo declarado).
5. **Proyecto/visor reales en shell**: la shell sigue demo; conectar
   journal/material reales y frames del motor.
6. **Fuentes Outfit/Inter empaquetadas** (fallback en VM).
7. **Suite completa + fotos v5 + CI**: no corridas en esta pasada;
   snapshot solo tras cerrar 1–4 o declararlas frontera aceptada.

## Snapshot preparado

Commit local en `final/operaciones-2027` sobre `c6d6cd2`, sin videos/
material/canción, sin fusionar a main. **No subir** hasta que Mau
confirme que el alcance está completo (puntos 1–4 arriba).
