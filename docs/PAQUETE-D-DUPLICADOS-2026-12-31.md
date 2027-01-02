# Paquete D — duplicados seguros (2026-12-31)

Base `consol3@93a0196`, rama `paquete-d/duplicados-seguros-20261231`.
Método: grep de definiciones + consumidores reales (Rust, CI,
`include_str!`, lanzadores) antes de tocar nada. Solo se retira o
unifica con evidencia; lo distinto se desambigua por nombre, no se
finge unificación. Sin subir, sin videos/material/canción.

## Unificado de verdad (un solo tipo)

| Duplicado | Antes | Ahora |
|---|---|---|
| `Espacio` ×4 | enums idénticos Luma/Douno en `session::busqueda`, `estabilidad::ux_abstraccion`, `superficie_mcp` y `superficie_profesional::ModoEspacio` | `douno_core::Espacio` único; los 4 sitios lo re-exportan (`ModoEspacio` como alias). Serialización idéntica (`luma`/`douno`); la descripción corta que publicaba el MCP se conserva literal en `descripcion_breve` y su `parse` pasa a `parse_espacio` con el mismo error. `estabilidad` gana dep a `douno-core` (Cargo.lock: +1 línea) |
| Telemetría ×2 | `telemetria::Telemetria` (ms, bytes) e `ir_optimizacion::Telemetria` (ns) con `ResumenTelemetria`/`InformeBanco`/`percentil` duplicados | Una sola `telemetria::Telemetria` con almacenamiento en ns: `registrar` (ms), `registrar_ns`, `resumen` (ms) y `resumen_ns` (mismos campos/textos que la copia). `ir_optimizacion` re-exporta el tipo y borra su copia (~65 líneas) |

`EspacioDestino` (nucleos) no se toca: añade `Ambos`, no es un
espacio. Test nuevo `telemetria_unica_ms_y_ns_misma_muestra`
prueba que ambas vías alimentan el mismo acumulador.

## Desambiguado (conceptos distintos, mismo nombre)

| Nombre | Conceptos | Nombres ahora |
|---|---|---|
| `Presupuesto` ×3 | RAM/caché/tile (`adaptativo`), plazo/VRAM de ruta (`planificador`, ya importado como `PresupuestoRuta` en `produccion`), segmentos de síntesis (`gen-audio`) | `PresupuestoRam`, `PresupuestoRuta`, `PresupuestoAudio` |
| `Arena` ×2 | scratch de bytes reutilizable (`adaptativo`, solo su test) vs bump allocator FP32 fijo (`nucleos::planificacion`, solo su test) | `ArenaBytes`, `ArenaF32` |
| `Kernel`/`InformeBanco`/`planificar` en `ir_optimizacion` | clase textual vs `ir::Kernel` tipado; informe de banco IR vs `telemetria::InformeBanco`; plan de IR vs list-scheduling de `ejecutor::planificar` | `KernelFusionado`, `InformeBancoIr`, `planificar_ir` |

Sin alias de compatibilidad: grep probó que ningún consumidor
externo usaba los nombres colisionantes (los únicos usos eran
internos o ya aliasados), y el compilador verifica el resto.

## Retirado sin consumidor

- `frontend/luma/rhythm-studio/` (index.html, rhythm.mjs,
  rhythm.test.mjs): ningún `include_str!`, ningún paso de CI lo
  ejecutaba (luma-ci verifica studio/native-session/glass-suite),
  su salida no era documento EdiT, y el propio doc lo declaraba
  prototipo no-dependencia; la capacidad vive en Rust
  (`rhythm_adaptive`, `rhythm::director`, controles nativos).
  Historia en `docs/RHYTHM-STUDIO.md` y en git.
- El resto de `frontend/luma` **sí tiene consumidor**:
  `luma_session.rs` embebe `studio/native-session/*` y
  `studio/src/studio.css`; luma-ci y varios workflows lo prueban.
  No se toca.

## No retirado, con evidencia (frontera)

- **Los 3 IR** (`ir::GrafoIr`, `ir_optimizacion::Programa`,
  `ir_unificado::GrafoUnificado`): no son tres copias, son dos
  motores con semánticas distintas y la forma canónica que los
  conecta y verifica equivalencia preview/export. Consumidores
  reales: `export::render_plan` y `linear-render::scrub` usan
  `GrafoUnificado`; `produccion` también; los ejemplos
  `banco_4k60`/`banco_ir` ejercitan cada motor. Retirar uno
  rompería la equivalencia verificada. Lo duplicado *dentro*
  (telemetría, Kernel, planificar) sí se resolvió arriba.
- **GUI legacy Python** (`studio/studio.py` +
  `production_runtime.py`): `START-STUDIO.cmd` ya lanza el exe
  Rust y ningún workflow/instalador la usa, pero
  `scripts/validate_088.py` y `validate_studio_088.py` la
  importan y ejercitan (Tk, lote, render), y
  `PUBLICATION-MANIFEST.json` la lista como importación histórica
  PR-003. Retirarla exige retirar/migrar esos validadores en el
  mismo paquete y decidir el destino del manifiesto: no es un
  duplicado *seguro* hoy. `desktop.rs` tampoco: es la entrada
  `gui` real (contiene la ruta legacy de proyecto y la
  `desktop_sequence`).
- `studio/gpu-lab.html`/`monitor.html`: labs citados en docs, sin
  consumidor de código; quedan para un paquete de labs con la
  misma decisión que la GUI Python.

## Evidencia

- Grep final: una sola definición de `Espacio`, `Telemetria`,
  `InformeBanco`; cero `struct Presupuesto`/`struct Arena` a secas.
- Tests dirigidos Rust 1.95.0 `--locked -j2`: core+performance+
  nucleos+gen-audio+session+estabilidad 320 pasados/0 fallos;
  studio-runtime `--lib -- superficie paleta mcp` 66/0;
  export `planificador_transversal` 1/0; `cargo check
  --all-targets` linear-render+export OK (warnings preexistentes,
  ninguno en archivos tocados). Suite completa no corrida.
