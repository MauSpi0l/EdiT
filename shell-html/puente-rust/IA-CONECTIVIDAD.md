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
| `GET /api/ai/state[?since=REV&ab=SEQ]` | Snapshot compacto o delta reversible verificado con `sh` (incluye `pm` params); sondear rev con `since=ultima_rev` |
| `POST /api/ai/plan` | Plan compuesto: validar (`dry_run`) o aplicar atómico |
| `POST /api/ai/ecap` | Familias ECAP `{c,a,base_rev?,dry_run?}` |
| `GET /api/ai/perception?lv=0..6[&tgt=&at=&have=sha16,..&ev_sha=sha]` | Percepción selectiva + caché de evidencias sha256 |
| `GET /api/ai/exec?since=seq` | Registro de operaciones IA (delta) |
| `GET /api/ai/budget` | Presupuesto tokens medido |
| `GET /api/mcp/manifest` · `POST /mcp` | MCP JSON-RPC: `edit_catalog/edit_state/edit_plan/edit_apply/edit_ecap` |

## Catálogo (`GET /api/ai/catalog`)

42 ops con código estable, **todas `st:"aplica"`**: timeline
`ed.trk+ ed.trk- ed.rename au.trk ed.import ed.ins ed.rm ed.mv
ed.trim ed.split ed.lock ed.ripple ed.roll ed.slip ed.slide
ed.dup ed.mark ed.trans ed.speed ed.lift ed.extract ed.sel`,
organización `org.tag org.save` (+ lectura ECAP `org.query`: biblioteca,
colecciones inteligentes, duplicados y relaciones asset→clips),
journal `jr.undo jr.redo jr.snap`, parámetros `co.adj au.adj mo.adj
vx.adj d3.adj ex.out` y semánticas por departamento `fx.add fx.byp
mo.kf mo.layer sub.cue au.bus au.voice vx.node d3.obj` (journaladas como
SetParam tipado, undo exacto; inventario en
`../OPERACIONES-AUDITORIA-FINAL.md`) con args
`n:str,v:num|str|bool|[num]|null,tgt?:str` (`v:null` borra;
`tgt` defecto `proyecto`, o `clip:N`/`track:N`/`bus:x`; rangos del
motor por nombre, ver `cap.require`).

**Payload motion/VFX/3D resoluble** (consumidor de params en
preview/render/export): `mo.layer{id,k:tipo|v:{json}|campos
tipo/color/opacidad/x/y/ancho/alto/texto/inicio/fin}`,
`vx.node{id,k:tipo,cantidad,color,pluma}`,
`fx.add{c,fx,v:cantidad|bool|{json},cantidad,color,pluma}` +
`fx.byp`, `d3.obj{id,k:primitiva,material,pos,escala,color}`.
Journalan `layer:<id>[:campo]` / `node:<id>[:campo]` /
`fx:<nombre>[:campo|:bypass]` / `obj:<id>[:campo]` y se resuelven
a capas motion, efectos keying/máscara, pila de efectos de clip,
grano y escenas 3D reales. `v:null` borra base+campos. Lo no
resoluble (`mesh` sin primitiva, tipo desconocido, datamosh sin
historial de fuente) abstiene nombrado en el recibo de consumo,
nunca se inventa.

**Voz abierta `au.voice`** (también `edit_voice` en la superficie
y `project_ecap` nativo, misma semántica): catálogo de 57 perfiles
mexicanos (frescas LUMA Citlali/Xóchitl, DOUNO Rodrigo/Cuauhtémoc;
graves/agudas naturales) EdiT medidos en `voces[]` del catálogo
(LUMA/DOUNO/EdiT sobre Kokoro-82M Apache-2.0) o **cualquier**
`catalogo_id`, `mezcla` `{voz:peso}`/spec, `velocidad`,
`semitonos`, `emocion` (16 modos centrados o texto libre)/
`intensidad`, `peso_rr` (defecto 2 = R/rr mexicana pesada y
poderosa rɾ; 0 simple, 1 r, 3 rɾɾ), `modismos_mex` (defecto sí:
qué onda/órale/ándale/ahorita/tantito con prosodia propia),
`pausas`, `acento` texto libre y campos extra — ningún tipo de
voz se rechaza; velocidad/semitonos/peso_rr fuera de rango útil
se acotan con ajuste declarado. Dialecto es-MX (mexicana, no
española) salvo acento peninsular pedido. Journala `voz|tgt|*` (mezcla por componente incluida,
undo exacto) y con `texto`/`out` sintetiza tras el commit a
`<sesion>/voces/*.wav` + `*.recibo.json`: Kokoro si el modelo
(~116 MB, no viaja en el repo) está en `EDIT_KOKORO_DIR`, si no
fallback por formantes **declarado** en el recibo. `dry_run`
muestra perfil normalizado + backend sin sintetizar.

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
divergentes: si el digest difiere, es otra versión del contrato
(contrato v4).

**Paridad nativa fase 2 (contrato v4)**: el MCP nativo ejecuta ya
`ed.lift` (`lift_range`, hueco multipista), `ed.extract`
(`ripple_range`, cierra), `ed.dup` (`duplicate_video` con diálogo
enlazado/títulos/efectos re-ligados; matte/projective abstienen
nombrados), `ed.sel` (`set_selection`, mismas claves
`proyecto|selection/playhead`), `ed.trk-` (`remove_track`,
compañero enlazado desenlazado declarado) y `ed.rename`
(`rename_track`, `Track.name` en documento) por
`project_preview -> project_commit` (confirm destructivo =
preview+commit con operador que habilita ediciones), y por
`project_ecap` los ricos `org.tag/org.save/org.query`
(asset=sha256 registrado, params `meta|…`, colección=regla
reevaluada, usos `[track_id,item_id]`), `ref.profile/ref.set/ref.get`
(AV Signature medida desde asset registrado, firma troceada +
memoria audiovisual, mismas claves que el puente) y `ex.out`
(`n/v` journala `export|proyecto|n`; `out` entrega real local en
`<journal>/entregas/` con `<out>.recibo.json`, preset
`entrega_propia` o MP4 de programa completo `render_program`, sin
sobrescribir ni publicar; `draft` abstiene nombrado en nativo).
Sin material real registrado, org/ref abstienen nombrados; ninguna
ruta RPC registra media (operador, `ed.media`).

**ECAP en ambas superficies**: memoria/intención/evaluación ya no
son solo del puente. La semántica vive en `douno_core::ecap` y la
ejecutan `edit_ecap` (puente, journal v1) y `project_ecap` (MCP
nativo, journal v2, params en el documento): mismo plan
`{c,a,base_rev}` u `ops[]` atómico -> mismos params
`domain|target|name`, misma revisión, misma abstención por
protegida/sin cambio, undo exacto en cada journal (test de
paridad en `local_agent`). Divergencias declaradas: contadores
`budget.get` (puente persistidos / nativo de sesión), `exec.log`
(registro IA del puente / eventos del journal v2), `ops` de
`research.query` (catálogo de cada superficie; hits idénticos),
targets `clip:N` (existencia en puente / etiqueta opaca en
nativo) y consumo de params de render (puente consume; nativo
renderiza el programa tipado).

**Percepción medida + media efectiva**: `perception.get` lv2 mide
loudness BS.1770 y beats de assets WAV 48 kHz reales en disco; lv3
mide píxeles/scopes de assets PPM reales. Además entrega media al
agente multimodal como content blocks MCP: lv3/4 frames
representativos PNG reales (visor del puente o asset PPM declarado
imagen fija), lv5 fragmento (secuencia de 8 frames PNG + WAV del
asset, mono 16 kHz declarado), lv6 ambos. Args `media:false`
apaga, `media_bytes` acota (techo 1 MiB crudo por llamada) y
`frag_s` 1..8 la ventana; el manifiesto `media{presupuesto_b,
usados_b,tokens_est,omitidos,items[bytes,sha256,fuente]}` va en el
texto y los bloques `image`/`audio` base64 tras él en `content[]`
(HTTP: embebidos en `_media`). Lo que no cabe se reduce de
geometría declarada o se omite nombrado, nunca se trunca. El MCP
nativo `project_perception` hace lo mismo desde el proof compuesto
del motor y la mezcla renderizada. Sin insumo real, abstención
nombrada en `abs[]` en ambas superficies.

### ECAP/ESL: familias como códigos compactos

`ecap[]` = tuplas `[código,args,st:aplica|lee|abst,efecto]`:

| Familia | Códigos |
|---|---|
| research | `research.note{titulo,texto,fuente,conf?,decision?}` registra investigación del agente (EdiT sin red; proc agente/usuario, nunca medido; texto ≤2000 sin copias) · `research.query{q,lim?}` consulta compacta ordenada sobre research/ref/sem/mem · `research.get{id?}` |
| ref | `ref.profile{asset,nombre?,id?,decision?,rasgos?}` AV Signature medida desde material registrado (ritmo/cortes/paleta/loudness/evidencias temporales/rasgos adaptar-descartar, journal troceado + memoria audiovisual; sin copiar contenido) · `ref.set{id,rasgo,decision}` · `ref.get{id?,have?,ev_sha?}` compacto/completo + evidencia cacheada sha256 |
| intent | `intent.set{meta,prot?}` meta del video + protegidos · `intent.get` |
| perception | `perception.get{lv,tgt?,at?,media?,media_bytes?,frag_s?,have?,ev_sha?}` niveles 0–6, media embebida lv3/5/6, evidencia cacheada sha256 |
| sem | `sem.set{kind:persona\|evento\|relacion\|objeto\|accion\|lugar\|escena,nombre,tgt?,conf?,decision?,de/rel/a,evidencia?}` con procedencia/confianza/evidencia temporal · `sem.get{id?,kind?,decision?,tgt?}` (entidades solo si hay datos; legado tgt/n/v sigue) |
| plan | `plan.set{goal,steps?}` · `plan.get` |
| cap | `cap.require{c}` límites + alternativas por capacidad |
| mem | `mem.set{k:creativa\|audiovisual\|operativa,n,v}` · `mem.get{k?}` |
| exec | `exec.log{since?}` operaciones IA + elementos usados, delta por seq |
| eval | `eval.q{I,R,N,E,T,C\|dims,w?,store?}` Q(x) evaluable |
| rev | `rev.delta{vars,allow_partial?}` dirección incremental |
| budget | `budget.set{tk_max}` · `budget.get` libro integral por fase · `budget.usage{input_tk?,output_tk?,razonamiento_tk?,fuente}` usage declarado por el agente |

Mutaciones ECAP: exigen `base_rev` actual (409 si obsoleta),
journalan params en **1 revisión** y también entran en planes
atómicas con `ed.*`/param. Lecturas no necesitan `base_rev`.
`dry_run:true` valida en seco sin efectos.

Persistencia: meta, protegidos, 3 memorias, sem, ref, plan, budget y
eval viven en `Project.params` (journal, sobreviven reinicio, undo
exacto). El registro `exec`, los contadores `budget`, el historial
de deltas (últimas 64 revs), las abstenciones y el contexto de
shell persisten en `<sesion>/puente-estado.json` (atómico; si se
corrompe se declara y arranca vacío sin tocarlo); la caché de
evidencias persiste en `<sesion>/evidencias/` y viaja con el
proyecto al abrirlo; el journal es la verdad del proyecto.

Consumidor de params + entrega real: los params color/audio/
motion/vfx/export/subtítulos/timeline se consumen en preview,
render y export (`douno_export::consumidor`). `ex.out` con `n/v`
fija params de entrega; `ex.out{out,preset?,draft?}` (solo en el
plan) renderiza de verdad en `<sesion>/entregas/<out>` con
`<out>.recibo.json` (params aplicados/abstenciones nombradas) +
QC del preset. `dry_run` de esa op devuelve el recibo de consumo
sin renderizar. `ed.import{path,id?}` importa cualquier material
que el motor reconoce (MP4/MOV/MKV/WebM/MXF/AVI/TS/Ogg, Y4M/WAV,
audio e imagen) con probe real reutilizando el demux de cámara y
el reconocimiento de douno-media-io: el asset journalado lleva
geometría/fps/duración/codec medidos en su `analyzer` y SHA-256
real. Sin abstención por formato: solo rechaza archivo corrupto o
no-material, nombrado como tal. `POST /api/media/register` expone
el mismo probe en `probe:{formato,width,height,fps,frames,
codec_video,codec_audio,duration_samples,...}`.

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
si hay params · `ctx` · `meta` · `abn` · `sh` (sha256[:16] del
estado compacto canónico, sin campos de transporte). Delta
`?since=REV&ab=SEQ`: cabecera `r/h/u/rd/abn/sh` + `ch` con
entradas `[pf|as|ctx|meta|sel,valor]`, `tr+/tr-/tr~`, `c+/c-/c~`,
`pm+/pm~/pm-` y órdenes `trord/cord/pmord` cuando la secuencia
difiere. Es **completo, reversible e idempotente**: aplicar `ch`
sobre el snapshot de REV reconstruye el estado actual exacto,
verificado contra `sh` — el puente se autoverifica antes de
enviarlo y el cliente (`scripts/ciclo_autonomo.py: aplicar_delta`)
verifica al recibir; si no casa, snapshot declarado, nunca delta
dudoso. `since=rev_actual` es el sondeo barato de revisión (delta
vacío salvo ctx/meta/sel/abn sin revisión nueva); si REV no está
retenida (historial persistido, últimas 64) se declara y va
snapshot; futura → 409 + snapshot.

**Caché de evidencias entre sesiones** (`perception.get`,
`ref.get`): cada payload de evidencia se guarda direccionado por
contenido en `<sesion>/evidencias/<sha256>.json` con índice
persistido `indice.json` (clave = código+args+head del journal+
stat de assets; desalojo a 128 entradas). La respuesta trae
`ev=[sha,bytes,cache,r_ev]`: cache `0`=miss calculada y guardada,
`1`=servida de caché sin recalcular, `2`=omitida porque el
cliente declaró `have:[sha16]` (ya la tiene en su contexto: el
payload no se reenvía), `3`=reparada (el guardado no verificaba
su sha; se recalculó y se dice). `a.ev_sha=sha|sha16` recupera el
payload verificado por hash en otra sesión; ausente/corrupto/
ambiguo = abstención nombrada (404/409), nunca payload dudoso.
Por HTTP: `GET /api/ai/perception?lv=2&have=sha16,..` /
`?ev_sha=sha`. Frescura: si el journal (head) o el material en
disco (bytes+mtime) cambian, la clave cambia y se recalcula; si
el contenido recalculado es el mismo, `have` omite igual. La
integridad del payload guardado la garantiza su sha256. Stats en
`budget.get`: `ev_cache=[entradas,hits,hits_cliente,misses,
bytes_omitidos,corruptas]`. Divergencia declarada: la caché es
del puente; el MCP nativo no la tiene (contrato lo dice). El
enforcement de presupuesto no se salta con caché: percepción
lv>=2 sobre `tk_max` sigue bloqueada aunque fuera a omitirse.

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

## Medición de tokens (contabilidad integral, barrera 5)

Toda respuesta IA trae `m:{b,tk,ref_b,ref_tk,save_pct}` contra el
`/api/state` verboso; planes/ECAP añaden `req_b/req_tk` (y
`plan_tk`). Además, cada intercambio IA/MCP —y la media PNG servida
para percibir— se clasifica en el libro mayor integral
(`douno_core::token_ledger`, persistido en `puente-estado.json`
como `ledger`, total por proyecto/sesión) por fase: `catalogo`,
`estado`, `delta`, `percepcion_texto`, `percepcion_media`, `plan`,
`ecap`, `herramienta` (MCP tools/list/manifest), `razonamiento`,
`reporte`, `otro`. Fórmulas declaradas (estimación, no el
tokenizador de ningún proveedor): texto `tk=ceil(bytes/4)`; imagen
`tk=ceil(w/512)*ceil(h/512)*170+85` por frame servido (por
resolución, no por peso PNG); audio `tk=ceil(segundos*25)`. El
razonamiento solo entra si el agente lo declara en el campo
`usage` de un plan/ECAP o con `budget.usage` (con `fuente`
obligatoria); sin reporte es `sin_reportar` y el total se declara
parcial — nunca se inventa. Del usage solo suma el razonamiento al
total integral (input/output ya están en el tráfico medido; se
guardan para contrastar). Enforcement: sobre `tk_max` se bloquean
aplicar planes, mutaciones ECAP y percepción `lv>=2` (429);
lecturas baratas y `budget.set` (subir el límite) nunca se
bloquean. `budget.get` devuelve fases `[fase,calls,req_b,resp_b,
bytes,tk_texto,tk_media,tk]`, fórmulas, usage y `compacto` de una
línea. Medición de un video sintético completo de principio a fin:
ver `MEDICION-TOKENS.md` junto a este crate.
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

- El puente no tiene red ni navegador: la IA investiga fuera y
  registra con `research.note` (fuente declarada, sin verificar en
  red); `research.query` solo busca en la memoria del proyecto.
- AV Signature (`ref.profile`): solo mide material registrado con
  archivo real (muestreo ≤96 frames, loudness WAV ≤30 s, clip/music
  maps, timeline); lo no medible va en `abs[]` con su insumo. La
  firma guarda relaciones agregadas y evidencias temporales, nunca
  frames/audio/texto de la referencia.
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
