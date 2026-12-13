# EdiT · Candidato único de Studio

La base de comparación es main en 090968bde932222987852e3dd9ef6d3fe6461b21. La punta a0e1d5755cd636090ab9e847e83cca67f977fa9d del #135 desciende de esa base e incluye la cadena #121–135, con 63 commits adicionales. El PR acumulativo añade la colocación por cuadros y las pruebas en el mismo motor. Para revertir antes de la promoción basta con retirar el candidato. No se modifica el esquema de proyecto.

## Inventario anterior a la creación de este PR

- [178 ramas](ramas.csv). Las 125 integradas incluyen main. Otras 23 tienen historia diferente pero la fusión virtual no cambia el árbol de main. Hay 15 incluidas en la cadena, 14 pendientes de corrección o evaluación y una auditoría histórica. De las 14, hay 12 con conflicto textual y dos con diferencias que Git aplicaría sin conflicto. Los archivos residuales se calculan con git merge-tree --write-tree contra #135. En un conflicto indican rutas de revisión, no una resolución.
- [135 PR](PR.csv). La base por nombre enlaza candidatos, la inclusión se comprueba por ancestros de cada SHA. De 42 abiertos, 20 ya son alcanzables desde main y 15 desde la cadena nueva. Los siete restantes son #28, #82, #83, #84, #100, #103 y #119. Un PR abierto puede estar incluido por otra vía.
- [172 commits fuera de main](commits.csv). Una fila por SHA compartido o individual. Los patch-id estables se calculan sobre commits sin fusión. El mismo identificador permite detectar repeticiones con otro SHA. Los cambios reescritos o agrupados requieren revisión. Una ausencia de equivalencia directa no demuestra funcionalidad nueva.
- [425 ejecuciones observadas](ci.csv). Consulta por SHA del evento pull_request. Incluye intentos anteriores y omisiones. Un resultado vacío no descarta otros eventos. La evidencia de los padres no certifica el nuevo SHA.

En #28 hay conflicto en luma_av.rs y native_session_smoke.py. El candidato ya prepara audio frío en paralelo según el plan de ejecución. Conservar el plan y verificar equivalencia PCM antes de recuperar cualquier cambio anterior. #103 arrastra la línea experimental de identidad junto con controles de color y rotoscopia. Mantener los controles de la cadena actual y revisar por separado sus diferencias de interfaz.

## Montaje

En Colocación, activar las cuatro marcas, elegir Solo imagen y Sin colisión en una pista no magnética, revisar Fit to Fill y confirmar. Para duraciones distintas usa una razón entre 1/8 y 8, de 1 a 64 cuadros de destino. Cada cuadro genera un elemento editable en la misma transacción. El muestreo usa el reloj racional de la secuencia. La cámara lenta puede exigir un cuadro de margen al final del medio. No hay interpolación, cambio de velocidad del audio ni propiedad de velocidad continua en el clip. El catálogo de secuencias todavía carece de render anidado y compound clips.

## Evidencia de identidad

Los ZIP de [#100](https://github.com/MauSpi0l/EdiT/actions/runs/48941372150) y [#119](https://github.com/MauSpi0l/EdiT/actions/runs/49017690314) se comprobaron contra el SHA-256 publicado en Actions. [Métricas y tiempos por secuencia](MOT17.csv) conserva las detecciones FRCNN fijas, la asociación y los resultados de cada perfil. Los tiempos pertenecen al proceso por fragmento y se repiten por perfil para facilitar filtros.

MOT17-11 reservado, 120 cuadros, conserva seis cambios de identidad con T08 y con ambos candidatos. Cero enlaces recuperados, precisión indefinida, HOTA 0.562808, DetA 0.437607 y AssA 0.725037. MOT17-10 y MOT17-13 conservan 55 y 56 cambios respectivamente. No promover #100 ni #119. La evaluación de cajas no establece la precisión de máscaras. Las pruebas de máscara comprueban render, reversión y seguimiento en ejemplos controlados. Sigue pendiente medir IoU y bordes sobre máscaras anotadas.

## Reproducción de las pruebas

Desde la raíz, con FFmpeg, ffprobe y una fuente local, ejecutar sobre el SHA del PR y después sobre el resultado de integración con main vigente.

```sh
cargo test --locked --workspace --lib --no-fail-fast
cargo test --locked -p douno-studio --features desktop --bin douno-studio
cargo test --locked -p douno-studio --test commands -- --include-ignored --test-threads=2
cargo test --locked -p douno-studio --test production -- --include-ignored --test-threads=2
cargo test --locked -p douno-studio --test native_media
cargo build --locked -p douno-studio
python3 docs/unificacion/bench.py target/debug/douno-studio
```

En Linux con Rust 1.100.1, perfil de desarrollo sin símbolos, main pasó 143 pruebas de biblioteca de Studio y authored_sequence_roundtrip. El candidato pasó 668 pruebas de biblioteca del workspace, 25 de escritorio y 22 de producción. Se ejecutó aparte la prueba de scopes a 1080p. Faltan los originales de EBU y dos corpus de voz. La prueba studio_unified_reopen_export utiliza medios de demo, verifica cambios de píxeles para exposición, máscara y texto, deshace, rehace, vuelve a leer el diario, aplica una mezcla con fundidos y comprueba 360 cuadros de vídeo y audio de 48 kHz por FFprobe. No simula la instalación ni el cierre del escritorio.

[Mediciones locales](linux-debug.json) de 100 procesos por caso con caché de archivos caliente y otras pruebas en paralelo. Se varía el número de marcadores sobre los mismos medios. Los p95 de edit-status fueron 5.85, 43.93 y 194.68 ms para 0, 20 y 100 eventos. Los resultados miden la apertura del diario junto con el proceso CLI. Para reproducción falta un corpus de complejidad audiovisual creciente y el registro físico.

## Condiciones pendientes para distribución

Repetir instalación y proyecto completo en Windows con Iris Xe y otra GPU disponible. Registrar versión de driver, pantalla, códec, perfil, FPS sostenidos, cuadros perdidos, p95/p99 de interacción, CPU, GPU, RAM, VRAM, desfase A/V y sesiones prolongadas. Comparar la referencia de exportación con visor, salida HDR y medición óptica. Registrar audio multicanal, ida y vuelta de intercambio y corpus EBU por separado. El CI digital no acredita estas condiciones.
