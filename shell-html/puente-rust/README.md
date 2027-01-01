# EdiT — Puente Rust local (shell HTML ↔ motor real)

Proceso Rust propio que sirve la shell HTML y aplica sus intenciones
tipadas al **journal verdadero** de `douno-session` / `douno-core`
(mismo árbol del repo, por
path-deps). **No toca** la versión Rust/egui subida ni el repo, y no
se sube nada a GitHub.

- Solo `std::net::TcpListener`, sin frameworks. Solo `127.0.0.1`.
- Límites: cabecera ≤ 16 KiB, cuerpo ≤ 256 KiB, shell ≤ 4 MiB,
  timeouts de 5 s. Peticiones secuenciales (un solo escritor del journal).
- Dependencias: `douno-core`, `douno-session` (path), `serde =1.0.228`,
  `serde_json =1.0.145` (versiones del workspace del motor) y
`douno-timeline` por path (ya transitivo vía session; simula planes
IA en seco con las reglas exactas del motor).

## Correr

```bash
export PATH="$HOME/.rustup/toolchains/1.95.0-x86_64-unknown-linux-gnu/bin:$PATH"
export CARGO_TARGET_DIR="$HOME/workspace/.cargo-target-shell"
cd ~/workspace/edit-shell-html/puente-rust
cargo run --offline -- --port 47831
# abrir http://127.0.0.1:47831/
```

Opciones: `--port N` (defecto 47831), `--session DIR` (defecto
`./sesion-demo` junto al crate: se crea con proyecto demo si no
existe, se reabre si ya tiene revisiones), `--shell RUTA` (defecto
`../index.html`, se relee en cada petición).

Parar: en terminal, escribir `salir` + Enter (o Ctrl-D) cierra limpio
y libera el `writer.lock` de la sesión. Si el proceso se mata
(Ctrl-C/kill), el lock queda huérfano y la siguiente apertura se
niega con motivo: hay que retirar `writer.lock` a mano tras confirmar
que no queda ningún escritor vivo. El puente nunca lo borra solo.

## API

| Ruta | Qué devuelve |
|---|---|
| `GET /` · `GET /index.html` | la shell HTML |
| `GET /api/health` | `{ok, rev, undo, redo, latency_ms, servicio, motor, puerto, session_dir, shell_existe}` |
| `GET /api/state` | status del journal (revision/cursor/undo/redo/head/snapshots) + proyecto resumido (profile, assets, tracks/clips, clips_total) + abstenciones registradas + capacidades |
| `POST /api/intent` | aplica una intención; responde `{ok, rev, undo, redo, latency_ms, applied, abstained, error?}` |
| `GET /api/ai/catalog` · `GET /api/ai/state?since=rev` · `POST /api/ai/plan` | conectividad IA compacta: catálogo con códigos cortos, estado/delta (con `pm` params) y planes atómicos (ver [IA-CONECTIVIDAD.md](IA-CONECTIVIDAD.md)) |
| `POST /api/ai/ecap` · `GET /api/ai/perception?lv=0..6` · `GET /api/ai/exec?since=seq` · `GET /api/ai/budget` | ECAP/ESL: familias research/ref/intent/perception/sem/plan/cap/mem/exec/eval/rev/budget, percepción selectiva, registro IA y presupuesto tokens |
| `GET /api/mcp/manifest` · `POST /mcp` | MCP JSON-RPC mínimo (`tools/list`, `tools/call`: edit_catalog/edit_state/edit_plan/edit_apply/edit_ecap) |

Intención con operación de la shell:

```bash
curl -s -X POST http://127.0.0.1:47831/api/intent -H 'Content-Type: application/json' -d '{
  "kind":"edicion","label":"Cortar clip 101",
  "op":{"type":"split","track":1,"id":101,"at_frame":450}}'
curl -s -X POST http://127.0.0.1:47831/api/intent -H 'Content-Type: application/json' \
  -d '{"kind":"journal","label":"Deshacer","op":{"type":"undo"}}'
```

O con comandos del motor tal cual (`Command` de douno-core, tag `op`):

```bash
curl -s -X POST http://127.0.0.1:47831/api/intent -H 'Content-Type: application/json' -d '{
  "kind":"edicion","label":"Bloquear clip",
  "commands":[{"op":"lock","track":1,"id":101,"locked":true}]}'
```

Códigos: `200` aplicado o abstención declarada (`ok:false,
abstained:true`), `400` JSON/forma inválida, `404` ruta, `405`
método, `413` demasiado grande, `422` rechazo del motor (no se
publica revisión).

## Frontera honesta: qué aplica y qué abstiene

**Aplica al journal real** (revisión inmutable en disco, undo/redo
del motor): `add_track` (id automático si se omite), `insert`,
`remove`, `move`, `trim`, `split` (new_id automático si se omite),
`lock`, `ripple_trim`, `roll`, `slip`, `slide`, `undo`, `redo`,
`snapshot`, `commands[]` con cualquier `Command` de douno-core, y
**parámetros color/audio/motion/vfx/3d/exportación**
(`op.type="param"`, `domain/name/value/target`) vía
`Command::SetParam` → `Project.params` (clave
`domain|target|name`; `value:null` borra; rangos del motor). Las
mutaciones ECAP (intent/mem/sem/ref/research.note/plan/budget/
rev.delta) journalan params igual, en 1 revisión atómica.

**Abstiene declarado, nunca finge**: intenciones de superficie
(workspace/espacio/cabezal/reproducir/pausar), cualquier `kind`
sin `op` ni `commands`, `research.query` (puente sin red: alt
`research.note`) y percepción sin datos (entidades/transcripción/
píxeles si el proyecto no los trae). La respuesta trae `ok:false,
abstained:true` y el motivo; la rev no cambia. La nota queda
registrada en memoria del puente y visible en `GET /api/state`
(`abstenciones`, `persistente:false`).

**Proyecto demo**: si la sesión no existe se crea una base de
demostración (1920×1080@30, pista de video con clips 101/103, pista
de audio con clip 201; assets `demo-*` que no apuntan a material
real, declarado en las notas del proyecto). No es material de Mau.

**Shell aún no cableada**: `../index.html` todavía usa su journal JS
de demostración; este puente ya sirve la página y recibe intenciones
por la API, pero la shell no hace `fetch('/api/intent')` todavía.
Cablearla es el siguiente paso, sin tocar este contrato.

## Tests

```bash
cargo test --offline   # 17 tests: split/undo/redo, add_track+commands,
                       # param aplica/undo, superficie abstiene, rechazos,
                       # shell+reabrir, IA/MCP (catálogo+ecap+dim22, delta
                       # pm, dry-run, atómico, 409, sin parcial, rm/confirm,
                       # MCP x5) y ECAP (intención/memorias/rev.delta,
                       # percepción 0-6, eval.q, cap, budget, exec)
```

## Proyecto real, medios, visor y fuentes (v6)

| Ruta | Qué hace |
|---|---|
| `GET /api/project` | proyecto abierto: dir, rev, medios (real/demo, existe en disco), pistas/clips |
| `POST /api/project/open {dir,create?,nombre?}` | abre journal existente o crea proyecto real vacío; si falla, el anterior queda intacto |
| `POST /api/project/save` | snapshot journalado (cada edición ya persistió como revisión) |
| `GET /api/media` | assets registrados con existencia real |
| `POST /api/media/register {path,insert?,track?}` | probe+SHA-256 reales, `RegisterAsset` al journal (id=hash); `insert` añade clip al final de V1 en la misma revisión |
| `GET /api/frame?asset=ID&at=SEG&w=&h=` | PNG de frame real (`Preview` de douno-media-io) |
| `GET /api/viewer?frame=N&w=&h=` | PNG del clip de vídeo superior en ese frame; hueco = 404 nombrado |
| `GET /api/fonts` · `GET /fonts/<archivo>` | fuentes UI desde `EDIT_UI_FONT_DIR`/`--font-dir` o `assets/fonts` empaquetado; sin archivos, fallback declarado con `faltantes` |

Opciones nuevas: `--media-root DIR` (o `$EDIT_MEDIA_ROOT`; defecto
`$HOME`) limita qué rutas se pueden registrar; `--font-dir DIR` (o
`$EDIT_UI_FONT_DIR`) sirve `Outfit.woff2`/`Inter.woff2`/
`JetBrainsMono.woff2` si existen con su licencia junto a ellos; sin
él se usa el directorio empaquetado `assets/fonts` del repo (ver su
README: dejar ahí los OFL + `LICENSE-OFL.txt` y verificar con
`scripts/verificar-fuentes-ui.py`). En esta VM no hay archivos
Outfit/Inter: el fallback del sistema se declara en `/api/fonts`
(`fallback`, `faltantes`, `origen`) y en la shell.
`ed.import` y `POST /api/media/register` sondean cualquier
contenedor reconocido (MP4/MOV/MKV/WebM/Y4M/WAV/audio/imagen) con
el demux/reconocimiento de douno-media-io y registran geometría,
fps, duración y codec medidos; solo el archivo corrupto o
no-material rechaza, nombrado.
El material registrado nunca se sube: el puente es solo 127.0.0.1 y
los frames se decodifican en local.
