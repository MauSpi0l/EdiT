# HyperFrames — atribución de referencia

HyperFrames (heygen-com/hyperframes) es Apache-2.0, verificado en
este repositorio en `docs/UNIVERSAL-COLOR-PIPELINE-PLAN.md` (pin
9b7ca8dbbadb91a0694fe9e3e13384f763899836) y
`docs/MOTION-MAPA-DIRECTOR.md`.

En EdiT no se incorporó código de HyperFrames: el parser
HTML/CSS, el layout, la timeline determinista, el seek por
fotograma y la composición HDR de
`crates/motion-graphics/src/html.rs` son implementación propia en
Rust inspirada en su lógica declarativa (composición con
`data-composition-id/data-width/data-height/data-fps/
data-duration`, elementos con `data-start/data-duration/
data-track-index`, animación direccionable por tiempo y patrón
HDR de aislar los gráficos SDR en el blanco de referencia del
maestro HDR). Esta nota conserva la atribución de la referencia.
