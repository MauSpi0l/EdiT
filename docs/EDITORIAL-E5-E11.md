# E5–E11 · Guía de montaje y mapa de ejecución

Base editorial 20c9732bcdac36a28fc8cf1353afde00ee73df16 del [PR 78](https://github.com/MauSpi0l/EdiT/pull/78). Motor, adaptación OTIO e interfaz nueva en Rust. El proyecto mantiene sus proveedores existentes.

## Qué puede hacer el editor

| Etapa | Cómo probarla en Timeline V2 | Límite comprobable |
|---|---|---|
| E5 | Selecciona un clip, elige destino, mueve el cursor y abre «Usar esta toma en el cursor». Marca las pistas que deben seguir el desplazamiento. Revisa la duración y confirma. | Reutiliza el intervalo de la fuente sin efectos. Sobrescribir reemplaza el grupo del destino, incluido el diálogo vinculado. Solo imagen es el valor inicial. Una colisión, un bloqueo o un título atravesado cancelan el lote. |
| E6 | Activa «Recortar bordes». Arrastra desde la mitad izquierda o derecha del clip. Esc cancela y soltar confirma. | Los visores muestran la secuencia guardada en los cuadros anterior y posterior al borde propuesto. No simulan todavía el resultado compuesto del cambio. |
| E7 | En «Efectos en cadena» añade un paso, ajusta intensidad y usa «Fijar aquí» en dos posiciones del cursor. Sube o baja pasos en una cadena lineal. «Omitir» crea una mezcla con peso cero y mantiene las claves. | La mezcla recupera el efecto al 100 % con «Restaurar efecto». Hasta 32 nodos SDR. La reordenación libre de un grafo ramificado queda pendiente. Para opacidad elige lineal o suave y confirma en «Aplicar al clip». |
| E8 | En «Seguir un detalle con luz» abre la fuente y pulsa un detalle texturizado. Confirma la luz localizada después del análisis. | Seguimiento de traslación en dos direcciones, ventana de búsqueda de 12 píxeles sobre fuente reducida, retorno con tolerancia de un píxel y límite de salto. Elipse fija y hasta 120 cuadros. Si la identidad es incierta hay que reposicionar el punto o dividir la toma. |
| E9 | Usa «OpenTimelineIO» para guardar un archivo nuevo o añadir sus pistas en el cursor. Alinea las cámaras en pistas distintas. En «Multicámara» fija duración y pulsa la cámara para escribir imagen en la pista superior Programa. | Audio continuo del montaje existente. Los ángulos requieren sincronización previa y fuente sin efectos. Las pilas se aplanan al importar. No hay edición recursiva ni sincronización por forma de onda. |
| E10 | Importa audio en el flujo de medios y mezcla una pista de diálogo independiente. Comprueba native_pcm24_ranges en el recibo de audio. | Decodifica intervalos de derivados WAV PCM24 estéreo 48 kHz por bloques. Se mantienen el conformado inicial y otros códecs externos. No acredita reproducción física. |
| E11 | Compara dos montajes OTIO o valida sesiones emparejadas con las órdenes siguientes. | La comparación cubre cortes de imagen. No demuestra calidad perceptual, superioridad comercial ni tiempos de Premiere sin sesiones reales. |

## Contrato OpenTimelineIO

El adaptador nativo usa Timeline.1, Stack.1, Track.1, Clip.2, Clip.1 en lectura, Gap.1, ExternalReference.1, TimeRange.1 y RationalTime.1. Exporta únicamente cortes de video, sin mezcla, títulos, color ni animación. Los nombres de archivo y las URL locales pueden revelar rutas de origen. Para importar se exige coincidencia de URL con un medio registrado y de SHA-256 cuando existe en metadata.edit. No busca rutas externas del documento. Solo pistas Video sin transiciones, marcadores, efectos o tiempos fuera de rejilla. Admite ocho niveles anidados completos, 4 MiB y 64 operaciones por transacción. Las pistas se añaden sobre el proyecto y se pueden deshacer en bloque.

Se probó un recorrido con OpenTimelineIO oficial 0.18.1 como verificador externo. El proyecto de muestra pasó de Rust al lector y escritor oficial y volvió al historial Rust. Coincidieron tres intervalos de 150, 90 y 120 cuadros a 30 fps, con entradas 0, 5 y 10. Se detectó una alteración de un cuadro. No se distribuye el verificador con Studio.

~~~sh
douno-studio otio-picture-export JOURNAL cuts.otio
otioconvert -i cuts.otio -o official.otio
douno-studio editorial-compare JOURNAL cuts.otio official.otio
douno-studio otio-picture-request JOURNAL official.otio 0 review.json
douno-studio edit-commit JOURNAL review.json
douno-studio editorial-study JOURNAL study.json
~~~

El comparador verifica orden, pista, huella de fuente registrada, inicio en muestras, cuadro de entrada y duración de cada corte. No compara pistas vacías, hueco final ni archivos de audio. En un estudio de una tarea, study.json contiene task, hardware, premiere_build, edit_build, reference y pairs. Cada par declara operator, edit_first, edit y premiere. Cada sesión incluye otio, recording, elapsed_ms y actions_ms ordenados. Usar rutas relativas al estudio. Se exigen 5–100 operadores, orden contrabalanceado, archivos de grabación distintos y cortes idénticos a la referencia. El informe registra hashes y medianas emparejadas. Revisar manualmente grabaciones, identidad y fidelidad de los tiempos. Los archivos sintéticos en pruebas unitarias validan el contrato y no son ensayos humanos.

## Brecha con el mismo denominador

Se mantiene la [matriz de 20 tareas](EDITORIAL-E1-E4.md). De 14/20 se pasa a 16/20 con evidencia técnica local. E5 aporta inserción y sobrescritura selectivas. E7 añade la reordenación de pasos, la omisión y la mezcla de ramas con controles animados. La prueba de interfaz es parcial y no reemplaza una prueba de usabilidad. El indicador mide cobertura acotada y no equivale al porcentaje del producto Premiere.

| Frente | Antes | Ahora | Falta para completar esta matriz |
|---|---:|---:|---|
| Montaje | 2/3 | 2/3 | Anidado editable con cambio de ángulos |
| Interfaz | 2/3 | 2/3 | Usuarios nuevos completan el flujo en Windows sin asistencia |
| Seguimiento | 1/3 | 1/3 | Corregir trayectorias en el monitor y recuperar identidad tras oclusión |
| Multipista | 3/4 | 4/4 | Ampliar corpus de colisiones y secuencias largas |
| Efectos | 2/3 | 3/3 | La matriz no cubre composición nodal general |
| Trim | 4/4 | 4/4 | Queda fuera de la matriz el retiming de efectos al recortar |

## Evidencia reproducible

La rama editorial superó en Linux 118 pruebas de biblioteca de Studio, 33 de medios, 27 de comandos incluyendo pruebas optativas, 4 del escritorio sin pantalla y una secuencia nativa sin FFmpeg. La comparación PCM24 usó 8193 cuadros desde la muestra 123 y coincidió byte a byte con FFmpeg. El flujo de clic, navegación y bordes no se ha probado con una persona en Windows.

~~~sh
cargo test --locked -p douno-media-io --lib
cargo test --locked -p douno-studio --lib --test native_media
cargo test --locked -p douno-studio --test commands -- --include-ignored
cargo test --locked -p douno-studio --features desktop --bin douno-studio desktop_sequence
~~~

Referencias de diseño y contraste: [OpenTimelineIO](https://opentimelineio.readthedocs.io/en/latest/tutorials/adapters.html), [FilmCraft OTIO](https://github.com/storytold/filmcraft/blob/c04952a608b924d28036ac186d1668febc20e5fe/crates/interchange/src/otio.rs), [Premiere multicámara](https://helpx.adobe.com/premiere/desktop/edit-projects/set-up-multi-camera-sequences-for-editing/change-the-order-of-cameras-in-source-and-program-monitors.html) y [máscaras](https://helpx.adobe.com/premiere/desktop/add-video-effects/work-with-masks/object-masking.html). Se conserva el aviso MIT de FilmCraft en third_party/filmcraft.

## Mapa continuo por importancia

Cada intervención conserva el historial, la reversión, el vínculo con la fuente y una prueba de salida. Las dependencias indican qué base adelantar sin cambiar el orden de importancia.

| ID | Prioridad | Reutilización y dependencia | Prueba de salida propuesta |
|---|---|---|---|
| E12 | Tracking y restricciones espaciales | E8, historial de identidades, anclas temporales E19 | Arrastrar una corrección local y propagarla. Medir IoU, pérdidas, intercambios de ID y P95 con cruces y oclusiones. |
| E13 | HDR nativo Windows | D3D11 residente R13, reloj de E6, validación de señal C6 | Registrar adaptador, PresentMon, WASAPI, FPS, P99, desfase y medición física. Separar software de pantalla real. |
| E14 | Fuentes e instrumentos | Bloques PCM E10, caché y pistas aisladas | Reconstrucción de mezcla, fuga entre pistas, SI-SDR, tiempo real y RAM con stems conocidos. |
| E15 | Aislamiento de voz | E14 y DSP actual | A/B a igual sonoridad, conservación de consonantes y evaluación ciega con música y ruido. |
| E16 | Composición nodal general | E7 y dominios SDR, lineal y HDR | Tipos por puerto, detección de ciclos, mezcla alfa, caché por rama y comparación CPU/GPU. |
| E17 | Reconstrucción 3D | Trayectorias E12 y calibración de cámara | Error de reproyección, deriva y rechazo de movimientos degenerados con escenas conocidas. |
| E18 | Rotoscopia avanzada | E12, profundidad opcional E17 y máscaras temporales | Bordes finos, pelo y transparencias, estabilidad temporal y corrección manual por tramo. |
| E19 | Keyframes y animación | Extender desde E7. Adelantar interpolador y mapeo de tiempo para E12 y E16 | Curvas Bézier editables, tangentes, copia, recorte, cambio de velocidad y división con continuidad de valor y pendiente. |
| E20 | Gradación HDR por zonas | E13, E16 y transformaciones E21 | Parches PQ y HLG, continuidad entre zonas, preservación de neutros, clipping y diferencia en pantalla medida. |
| E21 | Gestión Log | CE2, identificación explícita de cámara, gamut y rango. Adelantar ingestión antes de E20 | Cartas y grabaciones Log reales por cámara frente a una referencia independiente, con metadatos incompletos y doble transformación rechazados. |

En paralelo a E12–E21 quedan las pruebas con usuarios, anidado editable y el comparativo emparejado de E11. No se ha programado ejecución autónoma de estas diez fases.
