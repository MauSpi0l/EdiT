# Fase5 paridad/superficie — nota de integración (base cd38511)

Rama `fase5/paridad-superficie-2027`, worktree
`~/workspace/audits/EdiT-fase5-paridad`, nacida de `cd38511`
(fase3; `109d65f` ancestro verificado). Por auditoría, esta rama
**no toca** `crates/core/src/mcp_contract.rs`,
`crates/studio-runtime/src/panel.rs` ni `shell-html/index.html`
(fase4-integración `9d4fe3d` los tiene en curso). Todo lo que
exige esos archivos queda aquí como parche exacto para que la
integración central lo aplique sobre el head final de fase4.
Sin material/canción, sin merge a main, sin subir.

## 1. Contrato MCP: parche pendiente (aplicar en integración)

La implementación ya ejecuta estas ops; el contrato aún las
declara sin superficie en una columna. Al aplicar el parche,
retirar la excepción `PENDIENTES_CONTRATO_FASE5` del test
`paridad_puente_contrato_unico` del puente (el propio test
fallará si la excepción queda tras actualizar el contrato).

Cambios de columna/why en `OPS` (`mcp_contract.rs`):

- `research.note`: why → registro estructurado
  `research|nota:<id>|rec` + memoria operativa en **ambas**
  superficies (`douno_core::ecap`), o legado n/v.
- `research.get`: nativo `-` → `project_ecap`; why → registros
  compactos o uno completo por id en ambas; sin registros
  abstiene nombrado.
- `sem.set`: why → `sem|ent:<id>|rec` + memoria creativa en
  ambas (puente valida además tgt clip/asset; nativo valida
  tgt `ref:` contra firma), o legado tgt/n/v.
- `sem.get`: why → registros compactos filtrables o uno
  completo + legados en ambas.
- `budget.get`: why nativo → mismo libro integral persistido
  en `token-ledger.json` junto al journal (fases
  ecap/percepción/reporte de `project_ecap`) + `tk_max`.
- `budget.usage`: nativo `-` → `project_ecap`; why → usage
  declarado en ambas; solo razonamiento suma al integral.
- Puente `aplica` (hoy `-`) para las ops tipadas nuevas del
  puente, con why de consumidor real: `co.version`,
  `co.timeline`, `au.mix`, `mo.motion`, `mo.title`, `fx.prim`,
  `vx.matte`, `d3.scene`, `ed.replace`, `ed.subclip`.
  (Detalle de args/efecto en el CATALOGO del puente y en §2.)

El digest del contrato cambiará al aplicar el parche: es lo
esperado (versión de catálogo nueva sobre fase4 v5).

## 2. Qué cierra esta rama sin esos archivos

- Core ECAP estructurado compartido (research/sem ricos +
  `research.get`/`sem.get` ricos) — `crates/core/src/ecap.rs`.
- Ledger integral nativo + `budget.usage`/`budget.get` por
  fases persistido junto al journal —
  `crates/studio-runtime/src/local_agent.rs`.
- Ops tipadas del puente con consumidor de params real
  (preview/export) — `shell-html/puente-rust/src/main.rs`.
- Panel de voz egui con catálogo completo (antes fijo a
  `luma-clara`) + id libre + semitonos —
  `controles_nativos.rs` + `desktop_sequence/controles.rs`.
- Subclips de organización en params listados por `org.query`
  en ambas superficies (`organizacion::subclips_params`).
- Certificación MCP → journal → preview/commit → percepción →
  export dry/abstención + ledger persistente, con test
  `fase5_certificacion_mcp_journal_preview_export`.
- Interfaz responsiva egui por workspace: `ModoResponsivo`
  completo/compacto/mínimo en `ui/shell.rs`, aplicado en
  `desktop_sequence` sin mutar la distribución guardada.
- Ruta fase6 lista en `docs/FASE6-RUTA-CERTIFICACION.md`.
- Ya existían y se verificaron, sin tocar: paneles shell
  organización/lift-extract/rampa τ/cola y detach/multimonitor
  web sincronizado; lift/extract/organización/cola nativos con
  journal y undo (matriz `paridad.rs`).

## 3. Pendiente que exige los archivos evitados

- `shell-html/index.html`: layouts de usuario dentro del
  proyecto (hoy `localStorage`): al guardar layout, journalar
  también `proyecto|proyecto|layout:<nombre>` vía puente y
  cargarlo desde params del estado al conectar; detach ya
  existe (ventana sincronizada, no panel nativo del SO).
- `panel.rs`: sin cambios necesarios en esta rama.
- Foto Windows/material real y certificación física: insumo
  externo, no código (ver matriz fase3).
