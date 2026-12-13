# Revisión funcional de Studio · PR 1–137

[Tabla de implementaciones](implementaciones.csv) · [Evidencia MOT17](MOT17.csv) · [Inventario de partida](README.md)

## Qué cubre la tabla

Cada fila indica el SHA inspeccionado, la capacidad principal, una decisión o una comprobación pendiente y las rutas de código. Se consultó la lista de archivos de cada PR en GitHub y se leyó el contenido de cada ruta en el SHA indicado. Se comparó contra el candidato con la nueva entrega de programa. La fila 137 toma como origen el primer candidato b74e37e. El #136 apunta al mismo origen que el #135. El #121 se volvió a consultar tras avanzar su rama a 01b7c1b, ya presente en el candidato.

Las 3 812 apariciones de archivos incluyen rutas repetidas entre PR acumulativos. Se compararon los bytes de 2 250 coincidentes, 1 534 modificados y 28 ausentes. Las ausencias corresponden a #82, #83, #84, #100, #103 y #119. Los recuentos de funciones se obtuvieron con el analizador de Rust de tree-sitter, por ruta y nombre de módulo o impl y función. Incluyen pruebas internas, excluyen directorios tests y pueden agrupar nombres de implementaciones alternativas. Se inspeccionó el archivo completo en cada punta, incluso cuando el PR solo modificó una parte. Los nombres son indicios de revisión, no un porcentaje de cobertura funcional. Los programas JS, Python y C++ se compararon por archivo. La tabla no demuestra que cada control funcione.

## Decisiones para los once PR externos al historial inicial

| PR | Resultado |
|---|---|
| 6 | El compositor ya disponía de entrega PQ. Se habilitó desde Entrega y desde el mezclador con un mismo máster, controles de pico, blanco y rodilla, y rechazo de combinaciones inválidas. |
| 16 | El botón principal antes utilizaba render_checked y omitía el mezclador. Ambos accesos MP4 ahora usan render_program, con comprobación de revisión y huella, sin Solo de escucha ni aislamiento WAV. El máster SDR anterior sigue disponible para normalización y mezcla heredada. |
| 28 | Se mantiene la ejecución adaptativa del planificador. Se recuperó la comparación de carga RGB de av_batch con preview_batch y se registran tiempos del primer lote y su repetición. El PCM se coteja con sequence-audio-cached. |
| 53 | Se conserva media_ingestion y la cola de importación actual. Su rama no aportaba diferencias en la fusión virtual inicial. |
| 54 | Las funciones de Clock, el diagnóstico HTTP del banco de pruebas y el comando SetSequenceRate ya existen. Se conectó el cambio exacto de frecuencia en Proyecto. Se excluyen secuencias con ajustes de montaje o subtítulos y se revalidan cortes, bloqueos, efectos y límites mediante el diario. |
| 82, 83, 84 | Las funciones de identidad y cálculo espacial E12 quedan en investigación. Se conserva el seguimiento de referencia y la edición guiada de máscaras. Requieren validación anotada adicional antes de exponerlas. |
| 100, 119 | El caso reservado no recuperó enlaces ni redujo cambios de identidad. No se sustituyó el algoritmo en producción. |
| 103 | Los controles de color, nodos, máscaras y la separación de telemetría ya tienen rutas actuales. Se conserva el flujo de rotoscopia por intervalo, sin reintroducir su dependencia de E12. |

Entre los nombres ya ausentes de su ubicación anterior hay rutas actuales de muestreo y carga observada, music_features, exact_ratio_and_window_bounds, with_batch, write_batch, gpu_plan, composición gráfica residente y reduced_motion en theme. Compartir una finalidad no acredita equivalencia para todos los medios. Se conservan los originales en Git.

## Pruebas reproducibles

Ejecutar con Cargo.lock, FFmpeg, ffprobe, fuente de sistema y Chromium. La prueba de escritorio usa eventos de puntero egui en el espacio de trabajo ancho. Invoca la acción de conversión exacta a 25 fps, rechaza 30000/1001 para el intervalo de un segundo y pulsa Exportar MP4 SDR. Espera el trabajo real y comprueba proveedor, color, 25 cuadros, 48 000 muestras por canal y existencia del archivo. La prueba PQ utiliza el mismo servicio de entrega, sin simular la pantalla.

```sh
cargo test --locked --workspace --lib --no-fail-fast
cargo test --locked -p douno-studio --features desktop --bin douno-studio -- --include-ignored
cargo test --locked -p douno-studio --test production -- --include-ignored --test-threads=4
cargo build --locked -p douno-studio
CHROMIUM=$(command -v chromium) python3 frontend/luma/tests/native_session_smoke.py
cargo check --locked --target x86_64-pc-windows-msvc -p douno-studio --features desktop,native-audio,gpu --bin douno-studio
```

La revisión requiere distinguir una comprobación cruzada sin enlazar del instalador Windows, una entrega etiquetada de la medición HDR física y una prueba de archivos de la escucha en equipo real. El catálogo de secuencias aún no ofrece render anidado, el ajuste por cuadros permanece limitado a imagen y el corpus oficial EBU sigue pendiente. Falta recorrer individualmente en el escritorio todas las funciones de la tabla.
