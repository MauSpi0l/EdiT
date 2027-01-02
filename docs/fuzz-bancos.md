# Fuzz de parsers hostiles + bancos p95 (paquete 3)

Cierre del hueco nº1 de `EdiT-arquitectura-integral-2026-12-29.md`:
cero fuzzing en parsers que abren archivos hostiles, y bancos sin
p95/p99+RSS con gate. Sin dependencias nuevas y sin IA en producto:
PRNG propio (xorshift64*), mutaciones deterministas reproducibles
byte a byte, corpus sintético generado por código.

## Qué hay

- `crates/media-io/src/fuzz_bancos.rs` — harness, corpus, banco, gate.
- `crates/media-io/tests/fuzz_hostil.rs` — tests dirigidos (gate G2/G4
  en la suite normal).
- `crates/media-io/examples/banco_p95.rs` — CLI `manifiesto|fuzz|banco`.
- `corpus/sintetico/manifest.json` — identidad del corpus por SHA-256
  y tamaño, con split `fuzz`/`banco`/`holdout`. Sin vídeos ni
  binarios: regenerar con `fuzz_bancos::corpus()` debe reproducir
  cada hash exacto (lo exige el test de gobernanza).
- `scripts/ci-fuzz-bancos.sh` — paso de CI listo; **no** se subió
  ningún workflow (frontera del paquete).

## Contrato fuzz (G2)

Por caso: `Ok` o error **nombrado** (mensaje no vacío); nunca pánico.
Plan por semilla: todos los prefijos (frontera de truncado exhaustiva)
+ mutaciones PRNG: volteo de bits, campos de longitud hostiles
(0, 1, 2³¹−1, 2³²−1, 2²⁴ en BE/LE), rellenos 0x00/0xFF, truncar+voltear.

Parsers en memoria (todas las semillas × todas): sniff de firmas,
PNG, JPEG, framing NAL AVC/HEVC (anchos 1/2/4), configuración
avcC/hvcC, identidad SPS, RBSP, lector de bits Exp-Golomb, y FFV1
(extradata + cuadro) sobre su semilla.
Parsers de archivo (submuestreo del plan): `reconocer`,
`camara::inspeccionar`, `native_tracks::inspect`, `probe_nativo`.

Un hallazgo se reproduce exacto: el informe nombra
`semilla/mutación/parser` y la mutación es determinista.

## Banco (G4)

Release, ≥30 repeticiones, calentamiento no medido, muestras crudas
en ns en el JSON (no solo promedios), mediana/p95/p99 nearest-rank,
RSS pico VmHWM (Linux; en otras plataformas `null` = NOT_MEASURED,
nunca inventado) y huella de máquina (SO, arquitectura, CPUs, perfil).
Operaciones: reconocer WAV, probe nativo WAV, decodificar PNG 16×16,
sniff, framing NAL AVC.

Gate: contra una base JSON anterior (`--base` / `BANCO_BASE`),
p95 o RSS pico que superen la base en **>10%** salen con código 1 y
nombran banco, métrica y porcentaje. Banco ausente en la corrida
actual también bloquea nombrado. Sin base, el script emite el JSON
como futura base y declara el gate no comparable esa vez (no finge
verde). La base debe venir de la misma máquina/clase de runner: el
JSON lleva la huella para juzgarlo.

## Comandos

```sh
cargo test --locked -p douno-media-io --test fuzz_hostil -- --nocapture
cargo run --release --locked -p douno-media-io --example banco_p95 -- fuzz 5000
cargo run --release --locked -p douno-media-io --example banco_p95 -- banco --reps 30 --salida banco.json --base banco-anterior.json
scripts/ci-fuzz-bancos.sh 2000 100
```

## Frontera honesta

- Fuzz **determinista acotado**, no libFuzzer con cobertura: no
  explora ramas profundas guiado por cobertura ni acumula corpus
  evolutivo. Cierra truncado/mutación sobre cabeceras y framing; la
  siguiente capa es fuzz guiado por cobertura nocturno en CI cuando
  Mau autorice workflows.
- FFV1 solo se fuzzea sobre su semilla: `leer_parametros` no declara
  presupuesto de iteraciones frente a basura de otros formatos.
- Corpus sintético ≠ corpus real: holdout de cámaras/HDR/VFR sigue
  pendiente de material real de Mau (n=1 hoy). Las semillas sintéticas
  gobiernan regresión, no fidelidad.
- RSS solo medido en Linux (VmHWM); Windows/macOS = NOT_MEASURED
  hasta medir en hardware. GPU/VRAM fuera de este paquete.
- Los bancos miden operaciones de cabecera/decode pequeño del corpus
  sintético, no scrub/play ni render: latencia de editor p95 sigue
  siendo paquete aparte.

## Medición de cierre (2026-12-29, esta VM compartida)

Fuzz largo release (2000 mutaciones/semilla): 469 300 casos de bytes
+ 44 288 de archivo, 0 pánicos, 0 errores sin nombre, tras corregir
el hallazgo real que encontró: SOS JPEG con tabla Huffman ≥4
panica por índice en `jpeg.rs::tabla`; ahora abstención nombrada,
con test de regresión exacto en `fuzz_hostil`.

Banco release 30 reps (linux x86_64, 4 CPU declaradas, RSS VmHWM):
reconocer-wav p95 62 634 ns, probe-nativo-wav p95 56 074 ns,
png-decodificar-16×16 p95 39 279 ns, sniff p95 40 ns,
nal-avc p95 120 ns; RSS pico ≈3,5 MiB. Advertencia medida: entre
dos corridas seguidas en esta VM con frentes paralelos el p95 de
`reconocer-wav` varió +18,2% y el gate bloqueó (funciona, pero el
entorno no es un runner tranquilo); p99 de probe llegó a 69 ms por
contención. El gate >10% exige runner dedicado o más repeticiones
(el script usa 100 por defecto) antes de juzgar regresión real.
