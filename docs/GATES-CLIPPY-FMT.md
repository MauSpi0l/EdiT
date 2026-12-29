# Gates clippy/fmt: deuda medida y ratchet de no-regresión

Medido el 2026-12-28 sobre `noche4/clippy` (base `582a7cd`, Rust
1.95.0, toolchain fijada en `rust-toolchain.toml` con componentes
clippy+rustfmt), tras pagar los paquetes mecánicos seguros de los
crates pequeños y medianos (84 warnings corregidos sin cambio de
comportamiento; sin reformateo masivo). Ojo: la medición anterior era
de `ola2/fx2-gates` y el código de las olas siguientes ya había hecho
crecer studio/linear-render por encima de aquella baseline (studio
292→326, linear-render 271→272, needless_range_loop de audio 12→13,
fmt 317→324 archivos): esa deriva es preexistente a este paquete, no
regresión suya, y queda registrada tal cual para que el ratchet vuelva
a ser exigible desde la realidad medida.

## Cómo correr el gate

```sh
python3 tools/gate_clippy_fmt.py            # gate completo
python3 tools/gate_clippy_fmt.py --fmt-only # solo fmt (segundos)
python3 tools/gate_clippy_fmt.py --update   # reescribe la baseline
```

Alcance fijo del gate (cambiarlo exige regenerar la baseline y
declararlo en el commit):

- **fmt**: `cargo fmt --all -- --check`; conteo = archivos fuera de
  formato por crate + hunks totales.
- **clippy**: `cargo clippy --workspace --all-targets --locked -j2`,
  features por defecto; conteo = ubicaciones únicas
  (código, archivo, línea, columna) por crate y código. Los duplicados
  entre targets (lib/test/bin) se deduplican; los errores siempre
  bloquean.

La baseline vive en `tools/gates-baseline.json`. El gate falla si
cualquier conteo supera la baseline o aparece un crate/código nuevo.
Bajar un conteo se anuncia como mejora y se registra con `--update`
en un commit propio, separado de features.

## Deuda actual

**fmt: 324 de 371 archivos `.rs` fuera de formato (87%), 1587 hunks.**
**clippy: 674 warnings únicos** (1256 emitidos entre targets), 0 errores.

| crate | clippy únicos | archivos fuera de fmt |
|---|---:|---:|
| studio-runtime (`douno-studio`) | 326 | 129 |
| linear-render | 272 | 94 |
| cli (`douno`) | 22 | 11 |
| audio-analysis | 17 | 12 |
| media-io | 14 | 28 |
| export | 11 | 4 |
| color | 4 | 17 |
| rules | 3 | 3 |
| corrientes | 1 | 0 |
| motion-graphics | 1 | 2 |
| performance | 1 | 1 |
| session | 1 | 1 |
| timeline | 1 | 1 |
| core | 0 | 8 |
| edit-analysis | 0 | 4 |
| style-reference | 0 | 7 |
| voice-detect | 0 | 1 |
| motion-analysis | 0 | 1 |
| **total** | **674** | **324** |

Códigos clippy dominantes (únicos): `possible_missing_else` 194,
`too_many_arguments` 107, `collapsible_if` 105, `needless_range_loop`
63, `manual_is_multiple_of` 32, `field_reassign_with_default` 30,
`suspicious_assignment_formatting` 24. Los tres primeros suman el 60%: son
en gran parte consecuencia del estilo denso de una línea heredado de
las PR #137–#140, no defectos. No hay `[workspace.lints]` definido:
todo es el nivel por defecto de clippy/rustc.

El único gate de CI existente es parcial y no bloqueante en warnings:
`ui-quality.yml` corre clippy solo sobre `douno-studio --features
desktop --bin douno-studio` y archiva el log ("record existing
warning debt; errors block"). Ningún workflow corre `cargo fmt`.

## Qué falta para un gate duro en CI

1. **Decidir la política de lints antes de corregir.** Con
   `[workspace.lints]` se puede declarar `allow` razonado para los
   códigos de estilo que el proyecto no quiere pagar
   (`possible_missing_else`, `too_many_arguments` en APIs internas
   densas, …) y `warn`/`deny` para el resto. Sin esa decisión, llegar
   a cero exige tocar ~700 sitios, la mayoría cosméticos.
2. **Pagar fmt en un commit mecánico único y aislado** (`cargo fmt
   --all`, sin cambios de lógica), idealmente en un momento de
   congelación de integración para no conflictuar con PRs abiertas, y
   registrarlo en `.git-blame-ignore-revs`. Hasta entonces, el ratchet
   impide que un archivo nuevo entre fuera de formato sin que el
   conteo de su crate suba y el gate lo cace.
3. **Bajar clippy por crate**: los pequeños y medianos ya quedaron en
   lo que exige decisión (possible_missing_else/too_many_arguments) o
   cambio de API/semántica (large_enum_variant, excessive_precision,
   neg_cmp_op_on_partial_ord, items_after_test_module). Los dos crates
   grandes (studio 326, linear-render 272) necesitan pasadas por
   código, no por archivo, registrando cada bajada con `--update`.
4. **Ampliar el alcance a features no-default** (`desktop`, `gpu`,
   `native-audio`, `native-ort`): hoy el gate no ve ese código; el
   job `ui-quality` cubre solo el binario desktop. Un gate duro debe
   declarar la matriz de features y SO (Windows incluido) que cubre.
5. **Añadir el job de CI** que corra `tools/gate_clippy_fmt.py` en
   cada PR. Cuando los conteos lleguen a cero (o a la política de
   lints decidida), sustituirlo por el gate duro clásico:
   `cargo fmt --all -- --check` y
   `cargo clippy --workspace --all-targets -- -D warnings`.

Mientras tanto, la regla práctica para código nuevo: cero warnings y
formateado con rustfmt antes de commitear (los módulos
`tracked_mask`/`title_keyframes` de esta rama entran así; la baseline
no subió por ellos).
