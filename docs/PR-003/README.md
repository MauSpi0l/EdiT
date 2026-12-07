# PR-003 · Proyecto multipista y migración

Este workspace parte de PR-002 sobre 0.9.3 R2. La versión de Cargo permanece en 0.9.3. No se añadieron dependencias. El Markdown maestro se conserva en docs. La ruta de los PR siguientes continúa en §8.1. PR-001 sigue abierto.

## Prueba en Windows x64

Instala Rust MSVC 1.85, Visual Studio Build Tools con C++, FFmpeg y ffprobe en PATH y una fuente local compatible. En PowerShell, desde la raíz, usa nombres de salida nuevos. La demo dura 12 segundos y usa 320 × 180 para que la verificación sea económica.

```powershell
cargo build --workspace --locked
cargo test --workspace --locked
cargo test --locked -p douno-studio --test production -- --ignored --nocapture
$studio = ".\target\debug\douno-studio.exe"
& $studio migrate demo/production.studio.json demo/sequence.v2.json
& $studio check demo/sequence.v2.json
& $studio restore demo/sequence.v2.json demo/restored.json
Get-FileHash demo/production.studio.json, demo/restored.json
& $studio render demo/sequence.v2.json demo/review.mp4 demo/cache demo/report.json
```

Para escritorio usa BUILD-STUDIO.cmd y START-STUDIO.cmd. Los scripts emplean el lockfile. El botón Guardar copia nueva genera v1 a partir del modelo histórico y puede omitir extensiones desconocidas. Usa restore para recuperar el texto original exacto. Para volver al código previo extrae BY-MAUCHRYS-PR002.zip en otra carpeta y abre el v1 que no se modificó.

## Contrato y límites

- El modelo en crates/core/src/project_v2.rs representa una secuencia con perfil racional, posiciones i64, fuentes en muestras, vínculos A/V, títulos y pistas ordenadas. Las pistas distintas admiten simultaneidad. Los elementos de cada pista deben estar ordenados y no solaparse. Los títulos importados permanecen limitados al plano propietario.
- crates/studio-runtime/src/migration.rs importa Studio v1 a 30 fps. Conserva el JSON original, SHA-256, referencias, opciones globales y advertencias. Los IDs derivan de los identificadores de plano. V1 contiene video, A1 diálogo, A2 el bucle musical y G1 títulos. Las claves locales de layers, clip_groups y retime pasan al identificador del video. El estilo original sigue siendo necesario para el render Compatible.
- El destino debe ser un archivo nuevo junto al original para conservar rutas relativas. La publicación requiere enlaces físicos. Los medios no se duplican. Se comprueban hashes y rangos declarados. No se vuelve a sondear cada stream. Un cambio de fuente tipográfica implícita puede impedir la apertura verificada en otro equipo.
- Studio verifica la equivalencia de la secuencia con la proyección v1 al abrir v2. Si el documento cambió, se rechaza la proyección antes de descartar ediciones. El modelo multipista todavía no gobierna la UI ni el render. El siguiente paso es el bus transaccional. No hay compositor nuevo.
- Cada conversión relee dependencias para comprobar integridad. Falta medir el coste con bibliotecas grandes. Los hashes detectan cambios accidentales y no sustituyen firmas.

## Evidencia

El demo de tres colores y señales de prueba fue creado para este PR. El README de closure/time-2 indica que se omitieron los medios sintéticos. La prueba histórica con el proyecto original queda pendiente. La carpeta demo contiene los cinco archivos de la nueva prueba. Cada test trabaja con una copia temporal.

| Registro | Resultado |
| --- | --- |
| build3.log y tests3.log | Linux x64, 134 aprobadas, 6 ignoradas por defecto |
| e3.log | 6 E2E ejecutadas explícitamente y aprobadas |
| cli.log | 360 frames, 576000 muestras por canal y restauración idéntica por bytes |
| win3.log | cargo check cruzado MSVC del workspace con opciones predeterminadas |
| hashes.txt | Herramientas, fuentes, binarios de prueba, cachés y resultados audiovisuales |

### Comparación de render

production.studio y repeat son dos ejecuciones v1 con cachés nuevas. test.v2 usa v2 con caché independiente. shared usa v2 con la caché inicial v1. En los cuatro casos coinciden el hash de video decodificado, el identificador del proyecto, la huella de entradas y las métricas redondeadas de sonoridad. Difieren los cuatro hashes de audio decodificado. El PCM de los planos sí coincide. En premix con cachés nuevas, mix1 y mix3 corresponden a v1, mix2 a v2. mix2 coincide con mix3 y difiere de mix1. No está probada la causa. La paridad exacta del audio final sigue abierta. Para reproducir, repetir render y premix con destinos nuevos y comparar con los comandos siguientes.

```powershell
& $studio premix demo/production.studio.json demo/v1.raw demo/cache-v1
& $studio premix demo/sequence.v2.json demo/v2.raw demo/cache-v2
Get-FileHash demo/v1.raw, demo/v2.raw
ffmpeg -v error -i demo/review.mp4 -map 0:v -map 0:a -f streamhash -hash sha256 -
```

Sin ejecución nativa Windows, prueba física CPAL, GPU estricta, HDR ni distribución. El ZIP contiene fuentes y evidencia. No incluye ejecutable.

### Comprobación cruzada adicional

Con Rust 1.85.0 en Linux, ui3.log registra una advertencia y full3.log tres del escritorio. Ambos finalizaron correctamente. No se enlazó un binario Windows.

```sh
rustup target add x86_64-pc-windows-msvc
cargo check --locked --workspace --target x86_64-pc-windows-msvc
cargo check --locked -p douno-studio --features desktop --target x86_64-pc-windows-msvc
cargo check --locked -p douno-studio --features desktop,native-audio --target x86_64-pc-windows-msvc
```
