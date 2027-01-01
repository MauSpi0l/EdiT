# EdiT — Conectividad IA del puente Rust (contrato compacto v1)

Para que una IA conectada (Muse, Codex, cliente MCP…) entienda las
funciones de EdiT, se conecte y actúe gastando pocos tokens: en vez de
prosa y estado verboso, un **contrato tipado con códigos cortos
estables** que ambas partes comparten. La IA lee el catálogo una vez,
después pide solo deltas y manda planes compuestos compactos que el
puente valida en seco y aplica atómicamente al journal real
(`douno-session`/`douno-core`). Sin IA dentro del producto: esto es la
capa de conexión externa, determinista y verificable.

Solo `127.0.0.1`, mismos límites del puente (cabecera ≤16 KiB, cuerpo
≤256 KiB). Nada se borra sin confirmación explícita; nada se publica.

## Endpoints

| Ruta | Qué hace |
|---|---|
| `GET /api/ai/catalog` | Catálogo semántico compacto versionado (`v:1`) |
| `GET /api/ai/state` | Snapshot compacto del proyecto |
| `GET /api/ai/state?since=REV&ab=SEQ` | Delta desde REV (o snapshot declarado si no se puede) |
| `POST /api/ai/plan` | Plan compuesto: validar (`dry_run`) o aplicar atómico |
| `GET /api/mcp/manifest` | Manifiesto MCP (tools + schemas) |
| `POST /mcp` | JSON-RPC 2.0 mínimo: `initialize`, `ping`, `tools/list`, `tools/call` |

## Catálogo (`GET /api/ai/catalog`)

20 capacidades con código estable: `ed.trk+ ed.ins ed.rm ed.mv
ed.trim ed.split ed.lock ed.ripple ed.roll ed.slip ed.slide` (aplican),
`jr.undo jr.redo jr.snap` (journal, aplican) y `co.adj au.adj mo.adj
vx.adj d3.adj ex.out` (**abstienen hoy**, marcadas `st:"abst"` con
`why`, porque `douno-core::Command` no tiene comando de parámetro).

Campos cortos por capacidad: `c` código · `d` dominio · `i` intención
· `a` args `nombre:tipo[rango]unidad` (`?`=opcional; unidades
`f`=frame@fps, `s`=muestra de audio, `t`=track id, `c`=clip id,
`as`=asset id o índice en `as[]`) · `pre` precondiciones · `ef`
efecto · `rv` reversible con undo · `tk` tokens estimados por op ·
`st` `aplica|abst` · `why` motivo de abstención · `syn` sinónimos
`[es, en]`. El propio catálogo trae la leyenda (`f`, `u`, `plan`,
`state_f`) para que la IA no necesite este documento.

```json
{"c":"ed.split","d":"ed","i":"cortar clip en frame","a":"t:u64,c:u64,at:u64f,nid?:u64",
 "pre":"at interior estricto (c.s,c.s+c.f); clip no bloqueado; nid libre",
 "ef":"clip partido en 2 en at","rv":1,"tk":14,"st":"aplica","syn":["cortar,dividir,partir","split,cut"]}
```

## Estado compacto y delta (`GET /api/ai/state`)

Snapshot: `r` rev · `h` head[:8] · `u`/`rd` undo/redo · `pf`
`[w,h,fps_num,fps_den]` · `sel:null` (**selección desconocida: el
puente no la recibe de la shell y no la finge**) · `as` asset ids ·
`tr` `[[tid,"v"|"a",[[cid,as_idx,s,f,ss,lk],…]],…]` · `abn` último
seq de abstención. Ejemplo real (demo, rev 0): **295 B / ~74 tk**
frente a 1545 B / ~387 tk del `/api/state` verboso (−80 %).

Con `?since=REV` devuelve solo cambios si el snapshot de REV sigue
retenido en memoria (últimas 128 revisiones de esta ejecución):
`ch` con entradas `["tr+",tid,kind] ["tr-",tid] ["tr~",tid,kind]
["c+",tid,clip] ["c-",tid,cid] ["c~",tid,clip] ["pf",…] ["as",…]`,
más `ab` abstenciones recientes `[[seq,rev,kind],…]` (filtrables con
`&ab=SEQ`). Delta real tras un split: **213 B / ~54 tk (−87 %)**;
sin cambios: 153 B / ~39 tk.

Si REV no está retenida (anterior al arranque o expulsada), **se
declara** (`delta:0, snap:1, why:…`) y va snapshot compacto completo:
nunca un delta fingido. `since` futura → `409 since_futuro` + snapshot.

## Planes (`POST /api/ai/plan`)

```json
{"goal":"cortar y bloquear","base_rev":0,"dry_run":true,
 "ops":[{"c":"ed.split","a":{"t":1,"c":101,"at":450}},
        {"c":"ed.lock","a":{"t":1,"c":202,"lk":true}},
        {"c":"co.adj","a":{"n":"exposure","v":0.3}}]}
```

- `base_rev` obligatoria: si no es la rev actual → **409
  `base_rev_obsoleta`** con delta/snapshot adjunto para replanear.
- Máx. 64 ops. Args cortos del catálogo (también se aceptan alias
  largos `track/clip/at_frame/…`). Ids automáticos (`ed.trk+`,
  `ed.split` sin `nid`) se asignan y se devuelven en el plan
  normalizado `n`.
- **Validación secuencial en seco** sobre un clon del proyecto con
  `douno_timeline::apply_batch` (las reglas exactas del motor, sin
  duplicarlas): orden, conflictos y precondiciones por op en `res`
  (`st: ok|abst|err`, `e` motivo). Una op que falla no entra a la
  simulación; las siguientes se juzgan sin ella.
- `dry_run:true` no aplica, no cambia la rev y ni siquiera registra
  abstenciones: cero efectos.
- **Atomicidad honesta, verificada en el motor**:
  `Session::edit(commands[])` valida el lote sobre un clon y publica
  **una** revisión; si algo falla no se publica nada. Por eso todas
  las `ed.*` de un plan entran en 1 rev (`rev_delta:1`). En cambio
  `jr.undo/redo/snap` son commits separados del motor: en un plan
  deben ir **solos**; mezclarlos se rechaza por op en vez de fingir
  una transacción que no existe.
- Si alguna op abstiene o erra, **no se aplica parcial** (422, rev
  intacta) salvo `allow_partial:true` explícito; entonces aplica solo
  las `ok` y declara `partial:1, skipped:[índices]`.
- `ed.rm` (destructiva) exige `confirm:true` en el plan o `a.cf:1`;
  sin confirmación abstiene y no se borra nada.
- Al aplicar (no en dry-run), las abstenciones quedan registradas
  como nota del puente en memoria, igual que `/api/intent`
  (visibles en `/api/state`, `persistente:false`).
- Respuesta: `ok, dry, applied, base_rev, r, n` (normalizado),
  `res`, `ch` (delta resultante), `m` (medición).

## MCP (`POST /mcp`, `GET /api/mcp/manifest`)

JSON-RPC 2.0 mínimo sin dependencias nuevas, mismo contrato:
`initialize`, `ping`, `tools/list`, `tools/call` con tools
`edit_catalog`, `edit_state` (`{since?,ab?}`), `edit_plan`
(dry-run forzado) y `edit_apply`. El resultado va como un único
`content` de texto JSON compacto (sin `structuredContent` duplicado:
ahorra la mitad de tokens); abstención/rechazo → `isError:true` con
motivo. Errores JSON-RPC: `-32700` parse, `-32601` método, `-32602`
tool desconocida. Notificaciones (sin `id`) → 204 sin cuerpo.

```bash
curl -s -X POST http://127.0.0.1:47831/mcp -H 'Content-Type: application/json' -d '{
  "jsonrpc":"2.0","id":1,"method":"tools/call",
  "params":{"name":"edit_apply","arguments":{"base_rev":0,
    "ops":[{"c":"ed.split","a":{"t":1,"c":101,"at":450}}]}}}'
```

## Medición de tokens (bytes/4 ≈ tokens, declarado aproximado)

Toda respuesta IA trae `m:{b,tk,ref_b,ref_tk,save_pct}` donde `ref_*`
es el `/api/state` verboso actual (`m.b` excluye `latency_ms` del
transporte); los planes añaden `req_b/req_tk` (lo que mandó la IA) y
`plan_tk` (suma de `tk` del catálogo). Medido en vivo con la sesión
demo (rev 0, 2 pistas/3 clips):

| Pieza | Bytes | ~Tokens | vs verboso |
|---|---:|---:|---:|
| `GET /api/state` verboso (referencia) | 1545 | 387 | — |
| Catálogo completo (una vez por sesión) | 5961 | 1491 | inversión inicial |
| Estado compacto | 295 | 74 | −80 % |
| Delta sin cambios | 153 | 39 | −90 % |
| Delta tras split+lock | 213 | 54 | −87 % |
| Plan apply split+lock (petición IA) | 114 | 29 | — |
| Plan apply split+lock (respuesta) | 498 | 125 | −67 % |
| Manifiesto MCP | 1487 | 372 | — |

Lectura honesta: el catálogo cuesta ~1491 tk **una vez** (en la demo
es más grande que el estado verboso, `save_pct` negativo y así se
reporta); a partir de ahí cada turno cuesta decenas de tokens
(delta + plan) en vez de cientos de estado verboso + prosa, y el
ahorro crece con el tamaño del proyecto, porque el delta no crece
con él. Cada op individual cuesta 8–22 tk según `tk` del catálogo.

## Fronteras

- Param color/audio/motion/vfx/3d/exportación **abstiene declarado**
  hasta que el motor tenga un `Command` tipado de parámetros en el
  journal completo; el catálogo ya lo marca para que la IA no lo
  intente a ciegas ni lo dé por hecho.
- El historial de deltas y las notas de abstención viven en memoria
  del puente: tras reiniciar, `since` antiguo devuelve snapshot
  compacto declarado, no delta reconstruido.
- Selección, cabezal y superficie no llegan al puente: `sel:null`.
- `douno-timeline` entra como dependencia path directa (ya era
  transitiva vía `douno-session`) solo para simular planes con las
  reglas exactas del motor. Sin dependencias externas nuevas.
- La shell HTML aún no usa esta capa; es para la IA conectada
  (MCP/HTTP local). No se sube nada; el repo EdiT no se toca.

## Tests

```bash
cargo test --offline   # 13 tests (5 previos + 8 IA/MCP): catálogo
                       # único/compacto, delta/since, dry-run sin rev,
                       # compuesto 1 rev, 409 base_rev, abstención sin
                       # parcial, rm sin confirm, MCP list+call
```
