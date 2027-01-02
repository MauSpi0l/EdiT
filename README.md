# EdiT · douno — BY MAUCHRYS | 0.9.3

Editor de video nativo en Rust (Windows x64 primero), determinista y sin
dependencia de IA en el producto: montaje, color, audio, subtítulos, VFX,
Motion Graphics y 3D desde la ventana de escritorio `douno-studio`, con la
misma superficie disponible por CLI.

**Motor propio por defecto.** El material de cámara cubierto por la tabla
medida (contenedores MP4/MOV/MKV/WebM/MXF/AVI/MPEG-TS/PS/Ogg y los códecs
declarados en `crates/media-io/src/camara.rs`) se decodifica con el motor
nativo, y la entrega MP4 H.264/AAC y WebM VP9/Opus se codifica y muxa
también en nativo. FFmpeg/FFprobe ya no son el proveedor temporal de la
ruta principal: quedan solo como excepción declarada en la frontera que el
motor propio no cubre, con el motivo visible y sin sustitución silenciosa.
Fuera de la tabla medida el motor se abstiene con motivo; no finge paridad.

## Windows · arrancar desde el código fuente

1. Instala Rust 1.95.0 MSVC (fijado en `rust-toolchain.toml`) con Visual
   Studio Build Tools y ejecuta `BUILD-STUDIO.cmd`. Compila
   `douno-studio` en release con las features `desktop,native-audio` y el
   lockfile respetado.
2. Ejecuta `START-STUDIO.cmd` para abrir la ventana. Acepta los mismos
   argumentos que el ejecutable: `START-STUDIO.cmd --version`,
   `START-STUDIO.cmd --help` o `START-STUDIO.cmd gui <montaje|archivos…>`.
   Sin argumentos abre la interfaz.
3. FFmpeg y FFprobe son opcionales para el material cubierto en nativo.
   Si están en PATH, junto al ejecutable o en su carpeta `bin`, solo se
   usan en las fronteras declaradas que el motor propio no cubre. Ojo: el
   instalador portable de CI (`scripts/Install-Studio.ps1`, ver
   `docs/INSTALL-WINDOWS.md`) todavía exige rutas explícitas de
   FFmpeg/FFprobe; esa exigencia es del instalador, no del motor.
4. Importa con **Ctrl+I** o arrastra archivos. **Nuevo** permite elegir el
   formato antes de importar. **Abrir** reconoce el archivo
   `baseline.json` del montaje y proyectos V1 como copia. Los cambios
   aplicados se guardan en revisiones locales.

Consulta el [flujo de escritorio y su matriz de funciones](docs/unificacion/ESTUDIO-53.md)
y el [registro de recuperación](docs/unificacion/RECUPERACION-PRODUCTO.md),
que distingue las pruebas de interfaz de la certificación en hardware.

```sh
cargo build --release --locked -p douno-studio --features desktop,native-audio
cargo test --workspace --locked
```

La CLI también se puede compilar sin la interfaz:

```sh
cargo build --release --locked -p douno-studio
```

Esto es un candidato de desarrollo, no una versión comercial firmada: el
paquete portable de Windows es sin firmar, la certificación en hardware
físico (GPU/HDR/audio) y con material real sigue pendiente, y
`BUILD-STUDIO.cmd` no compila el presentador HDR
(`edit-hdr-presenter.exe`), que hoy solo produce el CI de Windows.

## Historial de versiones anteriores

Lo que sigue describe estados anteriores (0.8.8–0.9.3 R2) y se conserva
como referencia; donde contradiga la cabecera, manda la cabecera. La
[guía de migración de schema 2](docs/PR-003/README.md) sigue vigente para
volver exactamente a v1 con el comando `restore`.

## Testing and migration

`powershell -ExecutionPolicy Bypass -File scripts/validate-studio-089.ps1`

Read [Native runtime 0.8.9](docs/NATIVE-089.md) for commands, implementation status and limitations. [Historical 0.8.8 workflow](docs/STUDIO-088.md) is retained as reference, not the current launcher. See `docs/VALIDATION-089.json` for verified vs pending tests. The full original workspace's CI remains distinct from the new Studio acceptance.

## 0.9.0 — first consolidation
Select **Rust / PTS** in Studio to use the original Rust linear tile compositor; existing projects default to Compatible. Native per-shot JSON style supports the existing color and motion graph; titles still use drawtext. `douno-studio proof PROJECT SHOT_INDEX FRAME SIDE OUT.ppm` uses the same native composition before encoding (no compatibility title). See `docs/CONSOLIDATION-090.md` for limitations and acceptance gates. Build/test full workspace with `cargo test --workspace` and `cargo build --release -p douno-studio --features desktop`. Native connector integration requires FFmpeg and FFprobe.

## Current development — 0.9.1

See [stage 2 architecture and limitations](docs/POTENTIALIZATION-091.md) and [validation status](docs/VALIDATION-091.json). Native / PTS mode now creates title outlines through the shared compositor; use the **Proof nativo** control on a selected shot. For calibrated DSP, set Room tone to a matching noise-only WAV and select the dialogue shot and cleaning settings. The existing compatible mode remains available. The queue accepts both older JSON arrays and a dependency graph; see `examples/automation-graph.json` (replace example paths with actual projects). This source is not yet a certified desktop release.

R2 adds bounded decoder shutdown and automatic managed-cache eviction. Use the R2 cumulative source archive in preference to the initial 0.9.3 snapshot. These are code-level hardening changes pending acceptance.
