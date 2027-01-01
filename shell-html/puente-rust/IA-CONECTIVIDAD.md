# EdiT — Conectividad IA/ECAP del puente Rust (contrato compacto v1+ECAP)

Para que una IA conectada (Muse, Codex, cliente MCP…) entienda las
funciones de EdiT, se conecte y actúe gastando pocos tokens: un
**contrato tipado con códigos cortos estables** que ambas partes
comparten. La IA lee el catálogo una vez, después pide solo deltas,
percepción selectiva y manda planes/ECAP compactos que el puente
valida en seco y aplica atómicamente al journal real
(`douno-session`/`douno-core`). Sin IA dentro del producto: esto es la
capa de conexión externa, determinista y verificable.

**Parámetros ya aplican**: color/audio/motion/vfx/3d/exportación van
por `Command::SetParam{domain,target,name,value}` →
`Project.params` (clave `domain|target|name`, undo/redo exactos,
rangos validados por el motor). Ya no abstienen.

Solo `127.0.0.1`, mismos límites del puente (cabecera ≤16 KiB, cuerpo
≤256 KiB). Nada se borra sin confirmación explícita; nada se publica.

## Endpoints

| Ruta | Qué hace |
|---|---|
| `GET /api/ai/catalog` | Catálogo semántico compacto (`v:1`): ops + `ecap[]` + `dim22` + `q` |
| `GET /api/ai/state[?since=REV&ab=SEQ]` | Snapshot compacto o delta (incluye `pm` params) |
| `POST /api/ai/plan` | Plan compuesto: validar (`dry_run`) o aplicar atómico |
| `POST /api/ai/ecap` | Familias ECAP `{c,a,base_rev?,dry_run?}` |
| `GET /api/ai/perception?lv=0..6[&tgt=&at=]` | Percepción selectiva |
| `GET /api/ai/exec?since=seq` | Registro de operaciones IA (delta) |
| `GET /api/ai/budget` | Presupuesto tokens medido |
| `GET /api/mcp/manifest` · `POST /mcp` | MCP JSON-RPC: `edit_catalog/edit_state/edit_plan/edit_apply/edit_ecap` |

## Catálogo (`GET /api/ai/catalog`)

37 ops con código estable, **todas `st:"aplica"`**: timeline
`ed.trk+ ed.trk- ed.rename au.trk ed.import ed.ins ed.rm ed.mv
ed.trim ed.split ed.lock ed.ripple ed.roll ed.slip ed.slide
ed.dup ed.mark ed.trans ed.speed ed.sel`,
journal `jr.undo jr.redo jr.snap`, parámetros `co.adj au.adj mo.adj
vx.adj d3.adj ex.out` y semánticas por departamento `fx.add fx.byp
mo.kf mo.layer sub.cue au.bus vx.node d3.obj` (journaladas como
SetParam tipado, undo exacto; inventario en
`../OPERACIONES-AUDITORIA-FINAL.md`) con args
`n:str,v:num|str|bool|[num]|null,tgt?:str` (`v:null` borra;
`tgt` defecto `proyecto`, o `clip:N`/`track:N`/`bus:x`; rangos del
motor por nombre, ver `cap.require`).

Campos cortos por op: `c` código · `d` dominio · `i` intención · `a`
args · `pre` precondiciones · `ef` efecto · `rv` reversible · `tk`
tokens estimados · `st` · `syn` `[es,en]`. El catálogo trae su
leyenda (`f`, `u`, `plan`, `state_f`, `ecap_f`, `perc`, `cap`, `q`).

**Contrato único con el MCP nativo**: el catálogo incluye el bloque
`contrato` de `douno_core::mcp_contract` — mismo catálogo por
departamento, permisos (lee/escribe/confirma/operador/abstiene),
rangos de parámetros, programas de color `sdr|hdr|hdr_advanced`,
reglas lock/undo/redo y `digest` que sirve el MCP nativo stdio en
`project_catalog`. Cada op declara dónde se ejecuta de verdad
(puente = params journalados; nativo = `Edit` tipado con
`source_sha256`) o su frontera nombrada. Ya no hay dos catálogos
divergentes: si el digest difiere, es otra versión del contrato.

**Percepción medida**: `perception.get` lv2 mide loudness BS.1770 y
beats de assets WAV 48 kHz reales en disco; lv3 mide píxeles/scopes
de assets PPM reales. El vídeo comprimido no lo decodifica el puente:
sus píxeles los mide el MCP nativo `project_perception` (proof
compuesto del motor, loudness/beats de extracto renderizado,
transcripción solo desde cues existentes). Sin insumo real,
abstención nombrada en `abs[]` en ambas superficies.

### ECAP/ESL: familias como códigos compactos

`ecap[]` = tuplas `[código,args,st:aplica|lee|abst,efecto]`:

| Familia | Códigos |
|---|---|
| research | `research.note` aplica (registra hallazgo suministrado) · `research.query` **abst** (puente sin red; alt: note) |
| ref | `ref.set/ref.get` perfil de referencia en `params ref|proyecto|n` (sin copiar contenido) |
| intent | `intent.set{meta,prot?}` meta del video + protegidos · `intent.get` |
| perception | `perception.get{lv,tgt?,at?}` niveles 0–6 |
| sem | `sem.set{tgt,n,v}` etiqueta suministrada · `sem.get` (entidades solo si hay datos) |
| plan | `plan.set{goal,steps?}` · `plan.get` |
| cap | `cap.require{c}` límites + alternativas por capacidad |
| mem | `mem.set{k:creativa\|audiovisual\|operativa,n,v}` · `mem.get{k?}` |
| exec | `exec.log{since?}` operaciones IA + elementos usados, delta por seq |
| eval | `eval.q{I,R,N,E,T,C\|dims,w?,store?}` Q(x) evaluable |
| rev | `rev.delta{vars,allow_partial?}` dirección incremental |
| budget | `budget.set{tk_max}` · `budget.get` bytes/~tk medidos |

Mutaciones ECAP: exigen `base_rev` actual (409 si obsoleta),
journalan params en **1 revisión** y también entran en planes
atómicas con `ed.*`/param. Lecturas no necesitan `base_rev`.
`dry_run:true` valida en seco sin efectos.

Persistencia: meta, protegidos, 3 memorias, sem, ref, plan, budget y
eval viven en `Project.params` (journal, sobreviven reinicio, undo
exacto). El registro `exec`, los contadores `budget`, el historial
de deltas (últimas 64 revs), las abstenciones y el contexto de
shell persisten en `<sesion>/puente-estado.json` (atómico; si se
corrompe se declara y arranca vacío sin tocarlo); el journal es la
verdad del proyecto.

Consumidor de params + entrega real: los params color/audio/
motion/vfx/export/subtítulos/timeline se consumen en preview,
render y export (`douno_export::consumidor`). `ex.out` con `n/v`
fija params de entrega; `ex.out{out,preset?,draft?}` (solo en el
plan) renderiza de verdad en `<sesion>/entregas/<out>` con
`<out>.recibo.json` (params aplicados/abstenciones nombradas) +
QC del preset. `dry_run` de esa op devuelve el recibo de consumo
sin renderizar. `ed.import{path,id?}` importa material `.y4m`/
`.wav` con probe propio (otros contenedores abstienen nombrados:
su probe vive en EdiT).

### Intención viva + dirección incremental

```bash
curl -s -X POST http://127.0.0.1:47831/api/ai/ecap -d '{"c":"intent.set","base_rev":0,
  "a":{"meta":"fiesta calida 60s vertical","prot":["color|clip:101|exposure"]}}'
curl -s -X POST http://127.0.0.1:47831/api/ai/ecap -d '{"c":"rev.delta","base_rev":1,
  "a":{"vars":{"audio|proyecto|gain_db":-6,"color|clip:101|contrast":1.2}}}'
```

`rev.delta` aplica **solo variables afectadas**: las que ya tienen
ese valor no se journalan; las protegidas (`intent.prot`, por clave
o nombre) no se tocan — si alguna bloquea, abstiene entero salvo
`allow_partial:true` explícito. Respuesta con `ch` (delta `pm±/~`),
`used{as,cl,tr,pm}` (elementos usados identificados) y `exec_seq`.

### Evaluación Q(x) y 22 dimensiones

`Q(x)=wiI+wrR+wnN+weE+wtT-wcC`, I..C en 0..1, pesos por defecto
`wi.25 wr.2 wn.15 we.2 wt.2 wc.2` (sobreescribibles con `w`).
Alternativa: `dims` con las 22 dimensiones declaradas en el catálogo
(`dim22` agrupadas I/R/N/E/T/C); se promedia por grupo y un grupo
sin datos es error nombrado, nunca inventado. `store:1` journala
`eval|proyecto|q`.

### cap.require

`{c:"co.adj"}` → `{st,i,a,pre,ef,rv,tk,lim,alt}`: límites reales
(p. ej. exposure [-8,8], gain_db [-60,24], pan [-1,1], opacidad
[0,1], temperatura [1000,20000]K, lufs [-40,0]) y alternativa
accionable por capacidad, incluidas las ECAP y las abstenciones.

## Percepción selectiva (lv 0–6)

Sobre el proyecto/assets **reales** del puente (music_map, clip
maps, params). Lo que no hay va en `abs[]` nombrado; no se inventa.
Filtros `tgt` (asset id o `clip:N`) y `at` (frame).

| lv | Contenido |
|---|---|
| 0 | Metadatos: perfil, duración, assets `[id,has_audio,dur_s]`, música bpm/conf, conteos |
| 1 | + estructura `tr` compacta y `cortes_f` reales |
| 2 | + ritmo/escenas: beats→frames (tope 32), secciones, energía, `escenas_cand_f` |
| 3 | + `frames_ref` referencias temporales `[clip,as_idx,[ini,mid,fin],src_ini]` (sin píxeles: declarado) |
| 4 | + `sem.*` y candidatos de voz; entidades solo si hay datos, si no abstención nombrada |
| 5 | + transcripción/subtítulos si existen en params (`subtitulos|*`, `*transcrip*`) y fragmentos |
| 6 | + detalle: params, motion/brillo por asset, serie de energía (topes declarados) |

En la demo (sin beats ni análisis): lv2 declara «sin beats…»,
lv4 «sin entidades…», lv5 «sin transcripcion…».

## Estado compacto, delta y planes

Snapshot: `r` rev · `h` head[:8] · `u`/`rd` · `pf` · `sel:null`
(no fingida) · `as` · `tr` · `pm` `[[domain|target|name,valor]]`
si hay params · `abn`. Delta `?since=REV`: entradas `tr±/~ c±/~
pf as pm+ pm~ pm-`; si REV no está retenida se declara y va
snapshot; futura → 409.

Plan `{goal?,base_rev,ops:[{c,a}],dry_run?,allow_partial?,confirm?}`:
máx. 64 ops, `base_rev` obligatoria (409 + delta si obsoleta),
validación secuencial en seco con `douno_timeline::apply_batch`
(reglas exactas), atomicidad real en 1 revisión para
`ed.*`+param+ECAP-mutación (`jr.*` solo), sin parcial silencioso,
`ed.rm` exige confirm. Las lecturas ECAP en un plan dan error
dirigiendo a `/api/ai/ecap`. Respuesta: `n` normalizado, `res`,
`ch`, `used{as,cl,tr,pm}`, `exec_seq`, `m` medición.

## MCP (`POST /mcp`, `GET /api/mcp/manifest`)

JSON-RPC 2.0 mínimo: `initialize`, `ping`, `tools/list`,
`tools/call` con `edit_catalog`, `edit_state`, `edit_plan`
(dry-run forzado), `edit_apply` y `edit_ecap` (`{c,a,base_rev?}`).
Resultado como un único `content` de texto JSON compacto;
abstención/rechazo → `isError:true`. Errores `-32700/-32601/-32602`;
notificaciones → 204.

## Medición de tokens (bytes/4 ≈ tokens, declarado aproximado)

Toda respuesta IA trae `m:{b,tk,ref_b,ref_tk,save_pct}` contra el
`/api/state` verboso; planes/ECAP añaden `req_b/req_tk` (y
`plan_tk`). `budget.get` acumula bytes/~tk de petición y respuesta
de la sesión IA y contrasta el límite `tk_max` si se fijó.
Medido en vivo (demo rev 0–2, 2 pistas/3 clips):

| Pieza | Bytes | ~Tokens |
|---|---:|---:|
| `GET /api/state` verboso (referencia) | 1838 | 460 |
| Catálogo completo (una vez: ops+ecap+dim22) | 8821 | 2206 |
| Estado compacto | 314 | 79 |
| Percepción lv0 / lv1 / lv2 / lv3 / lv4 / lv5 / lv6 | 303/398/711/912/1113/1283/1605 | 76/100/178/228/279/321/402 |
| `intent.set` (meta+protegidos) | 393 | 99 |
| Plan param co+au aplicado (respuesta) | 692 | 173 |
| Delta tras params | 246 | 62 |
| `eval.q` / `cap.require` / `exec.log` / `budget.get` | 304/665/517/287 | 76/167/130/72 |
| Manifiesto MCP | 1853 | 464 |

Lectura honesta: el catálogo es inversión inicial (~2.2k tk una
vez); cada turno después cuesta decenas/cientos de tokens
(delta + plan/ECAP + percepción del nivel justo).

## Fronteras

- `research.query` abstiene: el puente no tiene red ni navegador.
  La IA investiga fuera y registra con `research.note`.
- Percepción sin datos abstiene nombrado (entidades, transcripción,
  píxeles); `frames_ref` son referencias temporales.
- Historial de deltas (64 revs), `exec`, `budget`, abstenciones y
  contexto persisten en `puente-estado.json`; params/meta/memorias
  en el journal. Lo no consumible de params (temperatura, capas
  motion sin payload, objetos 3D, buses sin ruta) abstiene
  nombrado en el recibo de entrega, no se ignora.
- Selección/cabezal no llegan al puente: `sel:null`.
- Sin dependencias externas nuevas; `douno-timeline`/`douno-export` por path para
  simular con las reglas exactas. No se sube nada.

## Tests

```bash
cargo test --offline   # 17 tests: previos + param aplica/undo,
                       # plan param atómico+used+delta, ECAP intención/
                       # memorias/rev.delta protegidos/persistencia,
                       # percepción 0-6 sin inventar, eval.q/dim22,
                       # cap.require, budget, exec.log delta, MCP x5
```
