# PR-002 · Tiempo editorial

Base MauSpi0l/EdiT closure/time-2 a0d2326d0ba8d60f954b373c8828f84d6d8ea1d2. Los ZIP en orden de environment.txt suman 249 entradas. Se sobrescriben 31 rutas contando cada reemplazo. Quedan 218 archivos en 15 crates. No se verificó el inventario de 231. Para revertir, extraer esos cinco ZIP con unzip -oq en un directorio vacío. changes.txt identifica el código y manifiestos modificados. El resto de la entrega añadida es este directorio de evidencia.

Rate reexporta Rational. OutputProfile admite además 24000/1001, 30000/1001 y 60000/1001 y equivalentes. En v1 rules y timeline usan validate_compatible. Los métodos anteriores siguen disponibles. Para datos nuevos usar checked_frame_at con política explícita y checked_samples_at con piso. Project::clip_timings produce (track_id, clip_id, ClipTiming) en orden de almacenamiento. Cada elemento puede fallar. La vista no sustituye la validación de assets, locks o solapamientos.

Clip::timing resta los extremos absolutos en muestras. El intervalo de frames [1,2) a 30000/1001 cubre [1601,3203) a 48 kHz. Su longitud es 1602. Usar la duración local daría 1601. El origen del medio está en muestras. No se ha activado Split fraccional, ni cambiado la persistencia de Session o el render. El índice VFR sigue en media-io. El JSON de RationalTime y TimeRange valida tasas y orden al deserializar. Rational por sí solo conserva el formato histórico y requiere validate.

## Reproducción desde la raíz

Rust 1.85.0. El lock se resolvió aquí con CARGO_RESOLVER_INCOMPATIBLE_RUST_VERSIONS=fallback. No regenerarlo para repetir las pruebas. serde_json ya existía en el workspace y se utiliza en core solo para pruebas. Sin bibliotecas nuevas en producción.

```sh
cargo build --workspace --locked
cargo test --workspace --locked
cargo test --locked -p douno-studio --test production -- --ignored --nocapture
RUSTFLAGS="-D warnings" cargo test --release --locked -p douno-core
rustup target add x86_64-pc-windows-msvc
cargo check --locked --workspace --target x86_64-pc-windows-msvc
```

En PowerShell establecer $env:RUSTFLAGS="-D warnings" antes del test release y Remove-Item Env:RUSTFLAGS después. Los E2E requieren FFmpeg, ffprobe, libx264, drawtext y fuentes locales.

## Resultado

Linux x64 con funciones predeterminadas. Build correcta. final.log registra 127 aprobadas y seis ignoradas. production.log registra esas seis aprobadas por separado en 54.22 s. release.log registra 21 aprobadas de core, incluidas las de integración. Windows MSVC pasó cargo check cruzado. Enlace y ejecución Windows, GUI, GPU estricta, HDR, CPAL físico y distribución sin ejecutar. CI de la rama sin cambios. PR-001 queda abierto. Para PR-003 falta demo/production.studio.json y sus medios. El proyecto adaptativo transitorio de las pruebas es distinto.
