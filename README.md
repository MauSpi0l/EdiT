# douno · BY MAUCHRYS | 0.9.3 R2 + PR-002 + PR-003

[Guía de migración, evidencia y límites de schema 2](docs/PR-003/README.md). El demo incluido es sintético. Para volver exactamente a v1 usa el comando restore. Guardar una copia desde el escritorio genera el formato histórico de Studio.

**Migration to Rust, with an optional native graphical interface.** The new `douno-studio` executable replaces Python/Tkinter as the entry point. All previous Rust engines and historical research/scripts remain in this cumulative workspace. The new route uses FFmpeg as a temporary media provider and does not yet invoke all the previous Rust rendering engines.

## Windows · candidato de EdiT Studio

Consulta el [flujo de escritorio, matriz de 53 funciones y pruebas reproducibles](docs/unificacion/ESTUDIO-53.md). El [registro de recuperación](docs/unificacion/RECUPERACION-PRODUCTO.md) distingue las pruebas de interfaz de la certificación en hardware.

1. En el código fuente, usa Rust 1.85 MSVC con Visual Studio Build Tools y ejecuta `BUILD-STUDIO.cmd`. El paquete compilado se puede abrir directamente.
2. Usa FFmpeg y FFprobe con libx264 en PATH. Activa un controlador compatible con OpenGL. El ejecutable de escritorio se inicia con `START-STUDIO.cmd` desde el repositorio.
3. Importa con **Ctrl+I** o arrastra archivos. **Nuevo** permite elegir el formato antes de importar. **Abrir** reconoce el archivo `baseline.json` del montaje y proyectos V1 como copia. Los cambios aplicados se guardan en revisiones locales.

```sh
cargo build --release --locked -p douno-studio --features desktop,native-audio
```

La CLI también se puede compilar sin la interfaz.

```sh
cargo build --release --locked -p douno-studio
```

## Testing and migration

`powershell -ExecutionPolicy Bypass -File scripts/validate-studio-089.ps1`

Read [Native runtime 0.8.9](docs/NATIVE-089.md) for commands, implementation status and limitations. [Historical 0.8.8 workflow](docs/STUDIO-088.md) is retained as reference, not the current launcher. See `docs/VALIDATION-089.json` for verified vs pending tests. The full original workspace's CI remains distinct from the new Studio acceptance.

## 0.9.0 — first consolidation
Select **Rust / PTS** in Studio to use the original Rust linear tile compositor; existing projects default to Compatible. Native per-shot JSON style supports the existing color and motion graph; titles still use drawtext. `douno-studio proof PROJECT SHOT_INDEX FRAME SIDE OUT.ppm` uses the same native composition before encoding (no compatibility title). See `docs/CONSOLIDATION-090.md` for limitations and acceptance gates. Build/test full workspace with `cargo test --workspace` and `cargo build --release -p douno-studio --features desktop`. Native connector integration requires FFmpeg and FFprobe.

## Current development — 0.9.1

See [stage 2 architecture and limitations](docs/POTENTIALIZATION-091.md) and [validation status](docs/VALIDATION-091.json). Native / PTS mode now creates title outlines through the shared compositor; use the **Proof nativo** control on a selected shot. For calibrated DSP, set Room tone to a matching noise-only WAV and select the dialogue shot and cleaning settings. The existing compatible mode remains available. The queue accepts both older JSON arrays and a dependency graph; see `examples/automation-graph.json` (replace example paths with actual projects). This source is not yet a certified desktop release.

R2 adds bounded decoder shutdown and automatic managed-cache eviction. Use the R2 cumulative source archive in preference to the initial 0.9.3 snapshot. These are code-level hardening changes pending acceptance.
