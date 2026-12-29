# Montaje en Timeline V2 · E1–E4

> **Nota de obsolescencia (2026-12-28):** este documento describe la arquitectura dual Rust 1.85/1.95. Desde la migración a Rust 1.95.0 + edition 2024 hay un solo toolchain para todo el workspace; lo aquí descrito sobre convivencia/separación de toolchains ya no aplica. Se conserva como registro histórico. Ver docs/CORRIENTES.md.


Base examinada f4d35aee28d03e8c163cd892b83b78325d364c18. Alcance del [PR 78](https://github.com/MauSpi0l/EdiT/pull/78).

## Cómo usarlo

En Studio abre Timeline V2, migra una copia o abre el historial existente. Usa ↑ y ↓ para saltar entre bordes de video. Ctrl + Mayús + K divide las pistas de video que cruzan el cursor e incluye su diálogo vinculado. Los huecos y bordes exactos quedan intactos. Con un bloqueo, un gráfico atravesado o un efecto incompatible, se cancela el lote. Deshacer revierte el lote entero. Límite de 64 cortes. No divide música ni audio independiente.

Selecciona un clip y mueve el cursor con la regla. Quitar antes conserva el cuadro del cursor. Quitar después lo excluye. La variante que cierra el hueco desplaza el material posterior de otras pistas. Orden de capas y diálogo permite subir o bajar la pista completa y asignar el diálogo vinculado a otra pista libre. Usa nombres únicos al añadir pistas.

En Efectos en cadena ajusta la intensidad y elige un paso. Cada clic inserta un nodo en la salida SDR previa, antes de la LUT. Deshacer recupera la versión anterior. Movimiento y exposición se confirma con Aplicar al clip. Para volver a cortar se admite movimiento sin claves y nodos Visual con exposición, saturación, contraste e intensidad constantes, además de Mix. Se rechazan máscaras, animaciones y parámetros sin adaptación temporal. El compositor conserva su límite de 32 nodos de programa.

En Seguimiento carga una solicitud JSON de timeline-track-request. Se revisan la revisión, el clip, el desplazamiento del centro ponderado por alfa y el cambio de área entre cuadros. El umbral inicial de 15 % se mide en coordenadas normalizadas por ancho y alto. El área admite un factor 2 en ambos sentidos. Son valores ajustables de partida. Una panorámica rápida puede activar el control y un intercambio de identidad con geometría similar puede pasar inadvertido. Hace falta una máscara externa, hasta 120 cuadros. Esta revisión opcional no cambia la ruta directa de la CLI.

## Matriz de aceptación local

Se definió después de examinar los flujos y las pruebas. Cada fila vale un punto. Los 14 casos con evidencia de 20 seleccionados representan cobertura interna del 70 %. No miden reducción desde una línea base, productividad, paridad con Adobe ni facilidad de aprendizaje. El índice histórico de 30 familias de CAPABILITY-COMPARISON-R4 usa otro denominador. Para comparar versiones futuras conservar las filas y publicar los fallos.

| Frente | Tarea | Evidencia o condición pendiente |
|---|---|---|
| Montaje | Mover grupo y recuperar estado tras reabrir | linked_move_undo_redo_persistent |
| Montaje | Exportar mezcla de dos pistas de video y dos de diálogo | multitrack_visual_and_audio_proof, MP4 y número de muestras |
| Montaje | Cortar entre ángulos sincronizados de una secuencia anidada | Pendiente en V2 |
| Interfaz | Saltar al borde anterior y siguiente | shortcut_from_egui_to_journal, eventos de teclado |
| Interfaz | Ejecutar corte desde el teclado y persistirlo | shortcut_from_egui_to_journal, una pista desde egui |
| Interfaz | Importar, montar y publicar sin ayuda en Windows | Pendiente con usuarios nuevos |
| Seguimiento | Detectar ausencia, salto y cambio de área | position_area_and_loss_are_independent, máscaras sintéticas |
| Seguimiento | Seleccionar y corregir sujeto desde el monitor sin JSON | Pendiente |
| Seguimiento | Recuperar identidad tras oclusión con sujetos similares | Pendiente en corpus anotado |
| Multipista | Cortar dos pistas con diálogo y rollback ante bloqueo | editorial_cut_all_atomic_linked_and_replay |
| Multipista | Cambiar orden y verificar oclusión por píxeles | multitrack_visual_and_audio_proof |
| Multipista | Insertar diálogo por pista y comprobar solo audible | multitrack_insert_route_reorder_remove_undo y prueba de mezcla PCM |
| Multipista | Insertar o sobrescribir intervalo con destino y sincronía selectivos | Pendiente |
| Efectos | Encadenar dos pasos, renderizar y deshacer | editorial_nodes_preserve_history_and_render |
| Efectos | Cortar y acortar manteniendo encuadre y color constantes | editorial_recut_preserves_pixels_and_rejects_animation, comparación del cuadro 143 |
| Efectos | Reordenar, omitir y ramificar nodos animados visualmente | Pendiente |
| Trim | Ajustar duración y desplazar material posterior | global_ripple_moves_linked_tracks_and_music |
| Trim | Mover corte compartido conservando duración | roll_and_slide_atomic |
| Trim | Deslizar origen con límites de fuente | slip_preserves_timeline_and_bounds |
| Trim | Mover plano ajustando vecinos | roll_and_slide_atomic |

## Decisiones y orden de inversión

1. Aprovechar InsertMedia y MoveDialogueTrack para insertar o sobrescribir con destinos, bloqueo de sincronía por pista y previsualización de los cambios. Cubrir huecos, colisiones, rollback y vínculos de audio. Después, recorte por arrastre con vista de ambos lados.
2. Convertir el inspector de pasos en tarjetas reordenables con comparación temporal y bypass. Mantener índices topológicos y preservar ramas ajenas. Adaptar claves y máscaras por rango antes de admitir cortes animados.
3. Sustituir el intercambio manual de archivos de seguimiento por selección en el monitor y revisión de cuadros dudosos. Medir IoU, cambios de identidad y latencia P95 en oclusiones y cámara rápida.
4. Resolver anidado y multicámara con un solo reloj. Verificar reproducción física y exportación en Windows. Cronometrar las mismas tareas en Premiere y EdiT, con medios y equipo idénticos. Registrar errores, asistencia y tiempo de cinco principiantes y cinco editores como piloto propuesto.

## Fuentes y dependencias

- [Premiere, atajos](https://helpx.adobe.com/in/premiere/desktop/get-started/keyboard-shortcuts/default-keyboard-shortcuts.html), [Rolling Edit](https://helpx.adobe.com/premiere/desktop/edit-projects/trim-clips/perform-rolling-edits.html) y [máscaras](https://helpx.adobe.com/premiere/desktop/add-video-effects/work-with-masks/object-masking.html) orientan las tareas de referencia.
- [FilmCraft edit](https://github.com/storytold/filmcraft/blob/c04952a608b924d28036ac186d1668febc20e5fe/crates/edit/src/lib.rs) aporta el criterio de intervalo abierto de split_track_item. EdiT conserva IDs, vínculos y límites de muestras en su historial. El modelo de [WAV por bloques](https://github.com/storytold/filmcraft/blob/c04952a608b924d28036ac186d1668febc20e5fe/crates/media/src/wav.rs) inspiró la conversión mono nativa en bloques de 4096 cuadros. Se conserva el vector final, se elimina la copia PCM completa de entrada. Sin medición de RAM. Véase third_party/filmcraft/LICENSE-MIT.
- El puente opcional tools/craft-media-bridge exige Rust 1.95 y fija craft-libs 3509e578. FilmCraft consultado fija 51ae85bc. Mantenerlos separados del núcleo 1.85 hasta comparar decodificación, búsqueda temporal y consumo. El análisis nativo de WAV PCM16 48 kHz mono o estéreo no reemplaza FFmpeg para formatos comprimidos.
- [Kdenlive](https://docs.kdenlive.org/en/user_interface/menu/tool_menu.html) sirve como referencia para modos de inserción. [OpenTimelineIO](https://github.com/AcademySoftwareFoundation/OpenTimelineIO) es candidato para intercambio y pruebas de ida y vuelta, con un adaptador aislado. No se añadió una segunda representación editable ni dependencias al workspace.

## Reproducción

Ejecutar con Rust 1.85, FFmpeg y ffprobe. Las pruebas de máscaras declaran SDR exclusivamente para el material de demostración sin etiquetas. La prueba egui no abre una ventana física.

```sh
cargo test --locked -p douno-media-io --lib
cargo test --locked -p douno-studio --lib editorial::tests
cargo test --locked -p douno-studio --test commands -- --include-ignored
cargo test --locked -p douno-studio --features desktop --bin douno-studio editorial_ui_tests
```
