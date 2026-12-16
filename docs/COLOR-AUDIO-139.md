# EdiT Studio · Color y audio del candidato 139

El escritorio Rust usa el mismo proyecto, el mismo grafo PCM y la misma composición SDR que la entrega nativa. Este incremento parte de `9f71cd2` en la rama de trabajo de Rhythm Studio. Mantener como borrador hasta completar las pruebas de equipo.

## Probar el flujo en Studio

1. Abre un proyecto con dos tomas y una cama musical. Si el archivo musical entró como audio independiente, selecciona su clip en Audio y asígnalo a **Música** desde el mezclador. El comando de rol se puede deshacer. Una pista física puede contener varios roles.
2. En **Color** selecciona un plano. **Estilos** muestra Natural, Cine, Editorial, Cálido, Noir y Producto. Al cambiar de estilo en la misma prueba, la última receta provisional se sustituye. Se conservan los nodos y la LUT previos. Ajusta intensidad, ruedas y primarias, compara con **Ver original** o **Dividir** en Programa y confirma con **Aplicar color**.
3. Con Programa detenido, usa I y O. En **Color → Capas**, pulsa **+ Capa**. Puedes cambiar el nombre, la intensidad, el intervalo y las ruedas. **Todo** cubre el montaje. El último cuadro visible se incluye y se guarda como límite superior exclusivo. **Aplicar capa** registra una operación. Se puede desactivar, cambiar, quitar o deshacer. Las franjas de la regla representan los intervalos.
4. **Audio → Limpiar voz** conecta filtros de 60 y 120 Hz y una atenuación de 12 dB en pausas. En **Ajustes** puedes elegir 50 y 100 Hz, quitar el filtro y graduar las pausas. **Bajar música** reduce Música al detectar señal en Diálogo. El ajuste inicial es 12 dB, con umbral de −36 dB, ataque de 15 ms y retorno de 350 ms. La detección responde a la señal audible del bus, también si contiene sonidos que no sean voz.
5. **Igualar clips** mide las tomas del bus Diálogo y ajusta su ganancia antes de la envolvente del usuario. La meta inicial es −23 LUFS. Omite silencios, clips silenciados y tramos de menos de 400 ms. Limita la ganancia a 4× y reserva margen frente al pico estimado de la fuente. La suma puede saturar después de mezclar pistas. Comprueba el máster.
6. **Igualar máster** mide el montaje entero y vuelve a renderizar con el ajuste propuesto. Parte de −16 LUFS, admite metas de −36 a −10 y respeta un margen nominal de 1.05 dB respecto al pico interpolado. El resultado muestra la medida obtenida. Quita Solo y selecciona el máster completo. Si ya existe saturación, reduce el fader o usa el limitador. Puedes deshacer el igualado o quitar su ganancia. Repite la medición si editas el montaje, los efectos o la mezcla.
7. **Guardar mezcla** conserva una versión numerada sin sobrescribir las anteriores. Al reabrir el mismo montaje se carga la última versión. **Versiones** recupera una anterior. Solo y la exportación de un rol aislado son estados temporales. Cada huella de documento tiene historial independiente. Guarda de nuevo tras modificar la secuencia. Los perfiles reutilizables siguen disponibles para trasladar una mezcla compatible entre montajes.

## Límites y compatibilidad

- Hasta 16 capas SDR sobre la composición. El modo de escena CE2 y la entrega HDR exigen rutas separadas. Las capas se vinculan a cuadros de la secuencia. Al acortar el montaje primero ajusta los intervalos que excederían el final. Las capas de efectos arbitrarios quedan pendientes.
- La medición de máster admite entre 0.4 s y 20 min y queda sujeta al presupuesto de medios. Se verifica el PCM estéreo de 48 kHz antes del codificador. La sonoridad y el pico reconstruido pueden cambiar al codificar AAC. La estimación del pico y las pruebas sintéticas no constituyen una certificación EBU.
- La limpieza filtra frecuencias fijas y reduce el nivel en pausas. No separa personas ni estima el ruido bajo la voz. El bajo automático sigue los buses del corte actual sin crear claves editables. Un stem de música aislado pierde la señal de control del diálogo.
- Los perfiles anteriores cargan con los nuevos procesos desactivados. El estado DSP v2 registra filtros y envolventes. Los prefijos verificados de PCM evitan recalcular la historia cuando cambia solo el final del tramo de música. No se sobrescriben los estados v1. Los documentos nuevos deben abrirse con este candidato.
- La velocidad constante sigue limitada a SDR etiquetado, progresivo, 8 bits 4:2:0, hasta 1080p y 30 s. Se comprueban origen A/V, canales, muestras, campos y etiquetas BT.709 de la copia. Se rechazan orígenes distintos de cero en esta ruta. El tratamiento temporal de audio en Rust requiere `native-retime-audio`. La decodificación y la codificación del montaje de escritorio aún usan FFmpeg.
- La reproducción física en Windows, los FPS de Iris Xe, HDR y el recorrido completo mediante Media Foundation requieren comprobaciones independientes.

## Verificación reproducible

Con Rust 1.85, FFmpeg con libx264 y FFprobe disponibles, desde la raíz del proyecto

```powershell
cargo test --locked -p douno-studio --features desktop,native-audio,native-retime-audio --lib
cargo test --locked -p douno-studio --features desktop,native-audio,native-retime-audio --bin douno-studio -- --include-ignored --test-threads=2
cargo test --locked -p douno-studio --features native-retime-audio --test audio_dsp --test audio_graph --test audio_block_cache
cargo test --locked -p douno-studio --features native-retime-audio --test commands mastering_ -- --ignored --test-threads=2
cargo build --locked --release -p douno-studio --features desktop,native-audio,native-retime-audio
```

La prueba de entrega crea un video con un tono de 440 Hz, cambia velocidad a 1.25×, deshace y rehace, compara los cuadros 11, 12, 35 y 36 con una capa de desaturación, exporta dos segundos y vuelve a decodificar el sonido. El archivo original se compara byte por byte. Las pruebas de mezcla contrastan un segmento arbitrario con la misma porción del WAV y vuelven a abrir el perfil.

En la CLI, `sequence-match JOURNAL CACHE NEW_PROFILE LUFS [MIX]` crea un perfil con la identidad de la revisión medida. Se puede entregar con `sequence-render-mixed JOURNAL OUT CACHE BLOCKS NEW_PROFILE`. Si cambia la revisión, vuelve a medir.

Para volver al comportamiento anterior, desactiva los ajustes de diálogo y de igualado, quita las capas nuevas y abre una copia anterior del proyecto con la entrega previa. Los originales se conservan.
