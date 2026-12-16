# EdiT Studio · Qué permite hacer el candidato 138

Revisión de producto del 14 de diciembre de 2026. Se partió de `43966cdf509d205a07f741e2c6159121e5de4223` en `fix/studio-product-recovery`. El destino del PR es `integration/studio-unico`. Esta evaluación corresponde a la revisión de este archivo. Las listas anteriores de 44 y 80 capacidades siguen teniendo su propia numeración.

## Suite R3.1 · Recibir comentarios de un corte

Esta iteración sigue a `4a267c0e222ca75342aa9b0d9affa2820719ae66` y mantiene el proyecto y el historial de R3. En Windows, el programa busca FFmpeg y FFprobe primero en la configuración explícita y luego en su carpeta `bin`, junto al ejecutable o en PATH. Al soltar medios sobre `douno-studio.exe` en el Explorador entra por el mismo flujo de importación de la ventana. Se respeta la comprobación de color de cada fuente.

1. Aplica tus ajustes y exporta el **MP4 completo**. Abre **Marcas → Crear revisión** y elige una ruta HTML nueva. Activa **Incluir marcas en la página** solo si quieres que se lean los textos de las marcas existentes.
2. Entrega a la otra persona ese HTML y el MP4 correspondiente. El HTML contiene el reproductor, la duración, la frecuencia de cuadros, un identificador y las marcas que hayas autorizado. Los medios y sus rutas quedan fuera. La página funciona sin conexión en un navegador compatible. El video debe tener una duración compatible con el corte. Un video distinto de igual duración puede pasar esta comprobación. Confirma visualmente la toma.
3. En la página abre el video, usa las flechas para localizar el cuadro, pulsa **M**, escribe y presiona **Intro**. Puedes guardar una referencia PNG, corregir un texto, deshacer y descargar una lista CSV. **Guardar notas** crea un archivo `.editmarks` con los comentarios nuevos. Se puede reabrir en la misma página. Cerrar sin guardar puede perder las notas.
4. En el escritorio abre el montaje que originó la revisión. Arrastra el archivo de notas o elige **Marcas → Recibir notas**. Revisa las coincidencias, desmarca las que quieras omitir y pulsa **Añadir marcas**. Usa **Mayús+M** para saltar entre ellas. **Ctrl+Z** y **Ctrl+Y** actúan sobre el lote entero.

Cada archivo admite hasta 64 notas nuevas, una por cuadro, de 160 bytes UTF-8 cada una. El escritorio comprueba la identidad del montaje, efectos y ajustes, además de la duración y la frecuencia racional. El identificador ignora las marcas para aceptar las respuestas independientes al mismo corte. Se conserva la marca existente si llega otro texto en el mismo cuadro. Si el montaje cambió vuelve a la versión revisada o solicita comentarios sobre una nueva exportación. El identificador permite detectar archivos incompatibles y no autentica a la persona que comenta. Esta función local no conecta con Frame.io.

El [intercambio de notas](../../crates/studio-runtime/src/desktop_sequence/review_file.rs), la [página de revisión](../../crates/studio-runtime/src/desktop_sequence/review.html) y la [entrada del Explorador](../../crates/studio-runtime/src/portable_entry.rs) se compilan dentro de la aplicación. El navegador interpreta el código de tiempo nominal sin descarte, igual que Programa. El PNG sale del decodificador del navegador.

## Suite R3 · Uso diario

Esta revisión continúa sobre `506a60af0b058bba871fc1fbf9a9b69ea2d26b90` del PR 138. El escritorio Rust mantiene un único documento y un único historial. Las vistas comparten el cabezal y la selección.

| Tarea | Operación | Qué conserva |
|---|---|---|
| Ver dos tomas | En **Montaje**, selecciona una miniatura. A la izquierda aparece Origen y a la derecha Programa. **F8** cambia el modo. Si no caben, vuelve al visor con pestañas. | La tira inferior de Origen usa miniaturas de la fuente. Arrastra los extremos ámbar o pulsa **I** y **O** para delimitar el fragmento. La reproducción continua es de Programa. |
| Trabajar sin distracciones | **F6** amplía el visor. **F7** amplía las pistas. **Esc** devuelve la distribución. En F6 puedes usar las flechas horizontales para comparar fotogramas. | El foco es temporal. Cambiar de espacio tampoco crea otra copia de la secuencia. |
| Personalizar los paneles | Cambia la altura de las pistas, arrastra divisores y activa los paneles que uses. **Paneles → Guardar distribución** guarda los seis espacios. | Se conserva en `%LOCALAPPDATA%\BY-MAUCHRYS\studio-layout-v1.json`. **Restablecer este espacio** recupera sus valores iniciales. Guárdalos de nuevo si quieres que persistan. |
| Señalar un corte | Pulsa **M**. En **Marcas** puedes nombrar o borrar la nota. Usa **Mayús+M** para avanzar y **Ctrl+Mayús+M** para volver. Pulsa el rombo de la regla para ir al fotograma exacto. | Cada marca de secuencia es una acción del índice con deshacer y rehacer. **M** en el encabezado de audio es el botón de silencio. |
| Revisar en bucle | En Programa con un solo visor, marca **I** y **O**. También puedes elegir **Marcas → Usar clip**. Pulsa **B** y luego **Espacio**. **Marcas → Todo el montaje** limpia el intervalo. | El intervalo comparte los límites de audio. La salida visible es inclusiva y el motor usa un final exclusivo. El MP4 conserva toda la secuencia. En doble visor, I y O se destinan al origen. |
| Comparar con precisión | En pausa sobre un clip, ajusta **Color** o **Transformar**. Pulsa **Dividir** y arrastra el separador. Un doble clic lo centra. Usa **Guías** para activar tercios y márgenes. | Original y ajuste usan el mismo fotograma. Dividir el visor no corta el clip. Mover el separador no vuelve a decodificar la fuente. Las guías permanecen fuera del archivo exportado. |
| Medir la señal | **Color → Señal → Mosaico** enseña cuatro instrumentos de una sola captura. Pulsa cualquiera para verlo ampliado. Mantén **Alt** sobre la imagen para ver RGB de 8 bits de la previsualización y, si existe, del original. | Los instrumentos analizan el ajuste completo en SDR Rec.709 reconstruido, aunque solo se vea una parte. El muestreo es de la vista previa, no una medida física de la pantalla. |

La prueba de referencia usa **Paisajes**. En el cuadro 164 selecciona Bosque en V1 y abre **Color**. Prueba **B y N**, compara con **Dividir** y vuelve con **Descartar**. En **Edición** marca desde 164 hasta 208. El bucle debe abarcar 45 fotogramas. Si necesitas revisar el audio, ten presente que el dispositivo puede tardar en reabrir la salida al repetir el rango. El retorno de audio sin pausas sigue pendiente de medición física.

### Integración y pruebas

- [Distribución y navegación](../../crates/studio-runtime/src/desktop_sequence/suite.rs), [origen](../../crates/studio-runtime/src/desktop_sequence/source.rs) y [bandeja](../../crates/studio-runtime/src/desktop_sequence/library.rs). Un clic rápido al cambiar de panel ya no cuenta como doble clic sobre otra fuente.
- [Identidades de clips](../../crates/studio-runtime/src/cut_room.rs). Las inserciones comprueban también los identificadores de audio y grupos vinculados, incluso si un montaje por lotes creó varios clips en una sola revisión.
- [Marcas](../../crates/studio-runtime/src/desktop_sequence/review.rs), [transporte](../../crates/studio-runtime/src/desktop_sequence/transport.rs), [comparación](../../crates/studio-runtime/src/desktop_sequence/trial.rs) e [instrumentos](../../crates/studio-runtime/src/ui/instruments.rs). El visor suelta la referencia al buscar otro cuadro o cambiar la revisión.
- [Pruebas del escritorio](../../crates/studio-runtime/src/desktop_sequence/workflow_test.rs). Los casos de interfaz inyectan teclado, puntero y archivos en la aplicación egui. Usan FFmpeg y FFprobe en PATH. No abren el diálogo nativo de Windows ni certifican los tiempos de una GPU real.

```text
cargo test --locked -p douno-studio --features desktop,native-audio --bin douno-studio -- --include-ignored --test-threads=2
cargo test --locked -p douno-studio --lib cut_room
cargo check --locked -p douno-studio --features desktop,native-audio,gpu --bin douno-studio --target x86_64-pc-windows-msvc
```

## Qué se abre al ejecutar Studio

| Entrada examinada | Qué hace | Qué se reutiliza |
|---|---|---|
| [Studio web](../../frontend/luma/studio/index.html) | Tiene su propia bandeja, tarjetas, gestos de montaje y transporte. Maneja un modelo de proyecto del navegador. | Referencia para organizar la pantalla, seleccionar y arrastrar. |
| [Sesión nativa web](../../frontend/luma/studio/native-session/index.html) | Conecta el navegador a una sesión local del motor mediante RPC. | Comparte operaciones del motor. El lanzador instalado la usa si recibe un montaje explícito. |
| [Ejecutable](../../crates/studio-runtime/src/desktop.rs) | Abre [la interfaz Rust](../../crates/studio-runtime/src/desktop_sequence.rs) con egui. La aplicación clásica conserva su acceso. | Aquí está la corrección. Cambiar el HTML por sí solo no habría arreglado la ventana de Windows. |
| [Índice](../../crates/studio-runtime/src/desktop_sequence/index.rs) | Recorre instancias en pistas, roles y marcadores. Su caché depende de la revisión del documento. | Se conservaron la búsqueda y los saltos. El índice también recupera el nombre original cuando hay un derivado. |
| [Medios](../../crates/studio-runtime/src/desktop_sequence/library.rs) | Recorre las fuentes, incluidas las que aún no aparecen en la secuencia. | La fuente se reutiliza en varias instancias. Los movimientos y recortes no modifican el original. |

En el punto de partida, arrastrar archivos solo los dejaba pendientes, hacía falta abrir un montaje y la ausencia de etiquetas de color podía detener la importación. Los accesos de la parte superior llevaban a secciones de una página larga. El monitor general no reproducía la secuencia SDR con controles de transporte. Las pistas mostraban principalmente bloques y texto.

## Primer montaje

1. Abre EdiT. Importa con **Ctrl+I** o suelta archivos. Sin proyecto abierto se crea un montaje 1920 × 1080 a 30 fps. **Nuevo** permite elegir 720p, vertical, cuadrado o 4K. Estos formatos definen el lienzo.
2. En **Medios**, el primer video o imagen entra con su audio cuando lo tiene. Si el lote es solo de sonido, se inicia en A1. Deshacer una vez retira la primera colocación. Deshacer otra vez retira el registro del lote. La opción **Solo en la bandeja** desactiva la colocación inicial.
3. Si falta información de color, revisa el nombre del archivo y confirma Rec.709 únicamente para material SDR conocido. La confirmación se aplica a las fuentes ambiguas de ese lote de un proyecto nativo nuevo. Elimina del lote cualquier archivo dudoso. Una señal conocida incompatible o HDR se rechaza. En proyectos migrados sigue vigente la política de color original.
4. Selecciona otra fuente y usa **Origen** para consultar la imagen o la onda de audio. Marca con **I** y **O**. El campo Salida indica el primer cuadro excluido. El botón Salida incluye el cuadro que estás viendo. Arrastra a una pista, haz doble clic para añadir al final o coloca en el cursor. Los solapamientos se rechazan. Las opciones de inserción y sustitución están en el inspector.
5. Usa **Espacio**, **J** atrás en silencio, **K** pausa y **L** adelante. Clic en la regla o el clip para buscar. **Ctrl** o **Mayús** más clic modifica la selección. Arrastra el cuerpo para mover, los extremos para recortar y pulsa el encabezado de una pista para bloquearla. **Ctrl+K** limita el corte al video seleccionado cuando hay selección. **Cortar** usa las pistas objetivo. **Supr** deja hueco. **Cerrar hueco** actúa sobre el intervalo libre común en el cursor y admite la cama musical continua.
6. **Exportar** o **Ctrl+E** abre Entrega y ofrece destino MP4, fotograma PNG de referencia SDR y controles HDR. Elige un archivo nuevo. El panel **Audio** incluye la mezcla y WAV. Cambiar o cerrar un proyecto puede perder borradores sin aplicar y ajustes de mezcla sin guardar. Guarda el perfil de mezcla por separado.
7. Cada operación confirmada crea una revisión local en `%LOCALAPPDATA%\BY-MAUCHRYS\Proyectos\Montaje-….edit`. Reabre los recientes o usa **Abrir** con el archivo `baseline.json` dentro de la carpeta. Para respaldar copia la carpeta completa y conserva los originales en sus rutas. El proyecto aún contiene referencias absolutas.

## Cómo editar con la nueva interfaz

En el inicio puedes crear un proyecto vacío con una de las cinco tarjetas de formato. También puedes abrir una carpeta de montaje desde la línea de comandos con `douno-studio gui RUTA` o pasar varios archivos para importarlos. El selector de Windows admite varios medios con espacios y acentos.

| Necesidad | Gesto o control | Resultado y límite |
|---|---|---|
| Añadir una toma | Pulsa **+** en la miniatura o haz doble clic. | Usa las marcas de la bandeja y el destino elegido. Para colocarla en otro punto, arrástrala. |
| Volver al original | Selecciona la instancia y pulsa **F** o usa **Ver en origen** con clic derecho. | Recupera el intervalo fuente y sitúa el visor en el cuadro equivalente. La posición se estima de forma proporcional si cambia la velocidad. Origen muestra cuadros y ondas. La reproducción continua es de Programa. |
| Seleccionar varios clips | Arrastra un rectángulo desde una zona vacía. Mantén Mayús o Ctrl para sumar. | El audio vinculado se cuenta con su video. El rectángulo excluye clips y pistas bloqueados y la cama musical. Se admiten hasta 64 instancias. |
| Localizar un cuadro | Haz clic en el tiempo de **Programa**, escribe `00:00:05:14` o `164` a 30 fps y confirma con Intro. | El contador usa cuadros nominales sin omisión de números. Rechaza campos inválidos o fuera del montaje. También puedes arrastrar el contador. |
| Ampliar un corte | **Z** muestra la selección. **Mayús+Z** ajusta todo el montaje. Los botones **−** y **+** cambian la escala en el cabezal. | Al desplazarte puedes seguir viendo los nombres, candados y controles de audio. Si avanzas fuera de la vista, la línea de tiempo sigue al cabezal. Al detenerte puedes desplazarte libremente. |
| Leer los bordes | En los clips anchos, a la derecha del nombre aparece la duración en minutos, segundos y cuadros. | Los tiradores marcan los extremos. Al arrastrar, un rótulo indica pista, desplazamiento y duración propuesta. El motor verifica el cambio al soltar. Un eslabón señala el compañero de audio o video del clip activo. |
| Desplazar con precisión | **Mayús + ← o →** | Mueve la selección un cuadro y valida las colisiones. Prueba **Ctrl+Z** para revertir el gesto. |
| Cortar o ajustar | Clic derecho sobre el cuadro deseado. | Divide, quita lo anterior o posterior, bloquea o borra la instancia. **Clip → Recorte avanzado** conserva Slip, Slide, Ripple y Roll. |
| Reencuadrar | Selecciona el video y abre **Clip**. | Cambia escala, posición, giro, opacidad y exposición. Doble clic en la etiqueta devuelve el valor neutro. Las propiedades animadas se ajustan en **Movimiento**. Puedes buscar dentro del mismo clip sin perder este borrador. **Descartar** recupera el ajuste guardado. Aplica los cambios antes de pasar a otro clip. |
| Graduar | **Color → Primarias** | Mueve Lift, Gamma o Gain y ajusta exposición, saturación y contraste. La pestaña Señal muestra histograma, luma, parade o vector del visor SDR. Las lecturas son relativas y muestreadas. Activa **Curvas, LUT y HDR** para controles avanzados. |
| Comparar | **Ver original / Ver cambio**, luego **Aplicar al clip** o **Aplicar color**. | El motor valida un ajuste provisional en una copia de la revisión. Al soltar, renderiza en segundo plano y conserva como máximo una solicitud pendiente. El cambio aplicado crea una revisión. |
| Escuchar una pista | El botón **M** silencia. El botón **S** aísla la pista. | Usa los controles de pista de la mezcla. Solo sirve para monitorizar. La exportación incluye el estado de silencio. Guarda el perfil de mezcla de forma independiente. |

La comparación funciona con el visor de Programa detenido sobre el clip, en modo Rápido o GPU Preview, sin solo de video ni otra previsualización de escena. La comparación presenta el ajuste de la pestaña activa. Aplica los cambios antes de pasar a otra toma. Los borradores pendientes no entran en la exportación. La actualización puede tardar mientras se validan los medios. El render del borrador usa los originales.

## Interpretación de las 53 entradas

El [candidato de color y audio del PR 139](../COLOR-AUDIO-139.md) actualiza las entradas 13, 19, 21, 22, 23, 26, 31 y 32. Las capturas y el paquete R3.1 corresponden a la entrega anterior.

**Probado** indica una operación recorrida en esta revisión con medios locales. **Interfaz** indica que hay controles conectados según el código y aún falta una prueba completa del alcance solicitado. **Parcial** indica una función de alcance menor o un motor que aún necesita integración. **Pendiente** indica que no se acreditó una ruta utilizable de extremo a extremo. Las referencias repetidas 14 y 43, y 16 y 42, describen dos funciones. El catálogo contiene 51 objetivos distintos. Se probaron dos salidas de entrega, ocho objetivos tienen interfaz conectada, 27 están parcialmente cubiertos y 14 siguen pendientes. La importación local y los recorridos de edición básicos se evalúan aparte porque la entrada 1 exige proveedores externos. Su tamaño y complejidad difieren demasiado para derivar un porcentaje competitivo.

| N.º | Objetivo | Estado | Evidencia y alcance |
|---:|---|---|---|
| 1 | Stock y Frame.io | Pendiente | Importación local por selector y arrastre. Faltan proveedores, autenticación y permisos. |
| 2 | Proxies automáticos | Parcial | Programa → Calidad → Proxies 480. Preparación manual para la secuencia y vinculación a su revisión. |
| 3 | Carpetas inteligentes | Parcial | Medios filtra por video, foto, audio y sin usar. Faltan reglas guardadas por el usuario. |
| 4 | Etiquetas y metadatos | Parcial | Índice permite roles y colores de instancias. Falta un catálogo de etiquetas libres por fuente. |
| 5 | Búsqueda semántica | Pendiente | Búsqueda literal de nombres, roles y marcas. |
| 6 | Tomas visualmente similares | Pendiente | La huella SHA-256 evita duplicados exactos. No mide similitud visual. |
| 7 | Tres y cuatro puntos | Interfaz | Origen y destino, edición con marcas en Inspector, validación de duración en editorial_tools. El caso de rango de origen arrastrado a V2 se probó. |
| 8 | Slip, Slide, Ripple y Roll | Interfaz | Inspector → Clip. Usa márgenes del material, vecinos y bloqueos. El motor protege grupos vinculados. Hay límites en clips con efectos temporales. |
| 9 | Cerrar hueco | Interfaz | Acción sobre el hueco común en el cursor. Usa Assembly y reajusta las marcas de subtítulos compatibles. |
| 10 | Multicámara | Parcial | Sincronización por forma de onda o código de tiempo y cortes de programa. Falta comprobar la reproducción simultánea de ángulos y su mezcla. |
| 11 | Anidamiento | Parcial | Hay catálogo, duplicación y activación de secuencias. Falta la fuente de secuencia recursiva con composición y audio propios. |
| 12 | Editar por texto | Parcial | Subtítulos, pausas, frases y remapeo de tiempos. Falta una edición completa mediante portapapeles de texto. |
| 13 | Curvas de velocidad | Parcial | Cambio de velocidad constante con fuente derivada, prueba 1.25×, deshacer y rehacer con audio. Falta una curva de velocidad variable. |
| 14 | Detectar cortes de escena | Pendiente | No se acreditó un detector visual que divida una toma en el escritorio. Los cortes por ritmo tienen otra función. |
| 15 | Más de 100 efectos y transiciones | Parcial | Hay transiciones entre cortes y efectos con parámetros. Falta verificar un catálogo de ese tamaño con previsualización por fuente. |
| 16 | Máscara de objeto por IA | Parcial | Seguimiento, semillas y borradores de rotoscopia revisables. Falta acreditar segmentación automática robusta de contornos finos. |
| 17 | Máscara geométrica seguida | Parcial | Máscaras, curvas y seguimiento tienen límites de aplicación y de movimiento. |
| 18 | Animar cualquier parámetro | Parcial | Existen claves de movimiento, estilo y color. No se cubre cada parámetro de cada módulo. |
| 19 | Capas de ajuste | Parcial | Capas temporales sobre la composición para corrección SDR. Quedan pendientes efectos arbitrarios por capa. |
| 20 | Estabilización | Interfaz | Estimación de cámara, revisión y aplicación mediante movimiento. Sin comparativa con Warp Stabilizer. |
| 21 | Clasificación de audio | Parcial | En Audio, el clip se puede enviar a Diálogo, Música o Efectos. La asignación es manual. |
| 22 | Igualar volumen | Probado | Igualar clips analiza las tomas de Diálogo. Igualar máster mide y verifica la suma PCM. Hay límites por pico y ganancia. |
| 23 | Ruido y zumbido | Probado | Limpiar voz aplica rechazo de red a 50 o 60 Hz, segundo armónico y atenuación del fondo en pausas. No elimina todo el ruido durante el habla. |
| 24 | Mejorar voz | Parcial | Análisis, recomendaciones y comparación de audio. Pendiente comprobar inteligibilidad en un corpus de voces. |
| 25 | Separar hablantes | Pendiente | La separación de componentes de audio no acredita voces simultáneas por persona. |
| 26 | Ducking automático | Probado | El bus Diálogo controla la ganancia de Música. Se verifican ataque, retorno, silencio, caché y exportación por intervalo. |
| 27 | Música y efectos por texto | Pendiente | Existe narración con proveedores locales. Falta síntesis musical por instrucciones. |
| 28 | Exposición y balance | Interfaz | Ruedas, exposición, saturación y contraste en el inspector. Se comprobó el cambio de saturación A/B. Pendiente evaluar balance de blancos y monitor físico. |
| 29 | Curvas y ruedas | Interfaz | grade_controls y wheels conectados al programa de color. La profundidad de la ruta depende del modo. |
| 30 | Scopes | Interfaz | Histograma, forma de onda, parade RGB y vectorscopio simultáneos en Mosaico. El análisis de la previsualización SDR no certifica HDR. |
| 31 | Estilos de color | Probado | Seis recetas SDR editables, comparación de estilos sobre el mismo plano y una confirmación en el historial. |
| 32 | Gradación global | Probado | Color → Capas en SDR. Intervalos con entrada y salida, intensidad, ruedas, activación, comparación y entrega. Incompatible con el modo de escena CE2 y HDR. |
| 33 | Plantillas de títulos | Parcial | Plantillas internas y tipografía cinética. No se acreditó importación de MOGRT. |
| 34 | Estilo de texto | Interfaz | Estilo, contorno, sombra, degradado y animación de títulos. Hay requisitos de fuente y composición. |
| 35 | Alineación y guías | Parcial | Ancla, transformación y selección en el monitor. Falta distribución inteligente entre varias capas y formatos. |
| 36 | Subtítulos automáticos | Parcial | SRT y revisión de transcripciones con proveedor local. El paquete de escritorio no incluye un modelo de voz. |
| 37 | Traducción multilingüe | Pendiente | No se acreditó traductor integrado de más de 20 idiomas. |
| 38 | Agente conversacional | Parcial | Contratos, operaciones y lotes locales. No hay asistente conversacional completo conectado a toda la interfaz. |
| 39 | Medios generativos | Pendiente | Sin generación de imagen, música y ambiente por indicaciones en una región. |
| 40 | Extensión generativa | Pendiente | Ampliar el recorte exige material disponible en la fuente. |
| 41 | Ambiente por análisis de video | Pendiente | Sin síntesis automática de paisajes sonoros a partir de escenas. |
| 42 | Máscara de objeto | Repetida | Ver 16. |
| 43 | Detección de escena | Repetida | Ver 14. |
| 44 | Exportación directa | Probado | Desde Entrega se generó MP4 H.264 con audio AAC y se decodificó. Se comprobó también una mezcla WAV independiente. |
| 45 | Cola externa | Parcial | automation.rs admite dependencias. Falta una cola de exportación desacoplada que permita editar en paralelo y la integración con Media Encoder. |
| 46 | Presets de entrega | Parcial | Formatos horizontal, vertical, cuadrado, 720p y 4K al crear. Faltan presets certificados por plataforma y emisión. |
| 47 | Guardar un cuadro | Probado | Entrega genera un PNG SDR de referencia de hasta 1280 px. JPEG, TIFF y resolución completa quedan pendientes. |
| 48 | Secuencia de imágenes | Pendiente | No se acreditó exportación por rango numerada desde la interfaz. |
| 49 | Intercambio | Parcial | OTIO y EDL con restricciones. XML FCP7 estructural bajo condiciones estrictas en la CLI. Falta AAF y retorno certificado en otros editores. |
| 50 | RAW, ProRes y DNxHD | Parcial | El proveedor instalado determina la detección y decodificación. Faltan pruebas por códec y profundidad en el flujo de edición nativo. |
| 51 | Revisión Frame.io | Pendiente | Revisión local por HTML y marcas. Faltan la conexión con Frame.io y las aprobaciones sincronizadas. |
| 52 | Dynamic Link | Pendiente | Sin sesión enlazada con After Effects. |
| 53 | Extensiones de terceros | Pendiente | Módulos internos y proveedores específicos. Falta un anfitrión general VST3, AU o efectos de terceros. |

## Código que conecta cada gesto

- [Operaciones de montaje](../../crates/studio-runtime/src/cut_room.rs) y [comandos](../../crates/studio-runtime/src/commands.rs) usan revisión esperada, validación y registro de eventos. El estado inicial vacío conserva un reloj positivo de un cuadro y cero cuadros ocupados. El último elemento determina el fin. La entrega de video exige imagen.
- [Entrada local](../../crates/studio-runtime/src/media_ingestion.rs), [selector](../../crates/studio-runtime/src/desktop_sequence/picker.rs), [bandeja](../../crates/studio-runtime/src/desktop_sequence/library.rs) y [caché](../../crates/studio-runtime/src/desktop_sequence/visuals.rs). Los videos compatibles se referencian. Fotos y audio independiente usan derivados locales. Hasta 32 archivos por lote y 256 registros. Un error conserva la cola. Se pueden quitar archivos y reintentar. Los derivados preparados pueden permanecer en disco para rehacer.
- [Origen](../../crates/studio-runtime/src/desktop_sequence/source.rs), [gestos](../../crates/studio-runtime/src/desktop_sequence/timeline.rs) y [transporte](../../crates/studio-runtime/src/desktop_sequence/transport.rs). Las tiras reutilizan hasta tres imágenes por fuente. La onda es una envolvente de origen reducida, previa a efectos y mezcla. La revisión de origen es por posición. En Programa el audio se prepara en tramos de hasta 30 segundos, con posible espera al arrancar y en los límites. El reloj usa las muestras enviadas y la latencia que esté disponible. Si no hay dispositivo, se avisa y se continúa en silencio.
- [Color](../../crates/studio-runtime/src/desktop_sequence/grade_controls.rs), [instrumentos](../../crates/studio-runtime/src/ui/instruments.rs), [mezcla](../../crates/studio-runtime/src/sequence_audio.rs), [gráficos](../../crates/studio-runtime/src/desktop_sequence/inspector.rs), [sincronización](../../crates/studio-runtime/src/organization/sync.rs) e [intercambio](../../crates/studio-runtime/src/timeline_interchange.rs) conservan sus motores.

- [Inspector y acciones directas](../../crates/studio-runtime/src/desktop_sequence/direct.rs), [selección y pistas](../../crates/studio-runtime/src/desktop_sequence/timeline.rs), [comparación de borradores](../../crates/studio-runtime/src/desktop_sequence/trial.rs) y [visor](../../crates/studio-runtime/src/preview.rs) reutilizan las mismas operaciones de proyecto.

## Cómo repetir la comprobación

Con Rust 1.85 y FFmpeg con ffprobe, libx264 y codificación MP3 en PATH. Los ensayos de escritorio envían eventos a egui, usan archivos reales y leen la salida con FFmpeg. En Linux, la compilación de audio requiere cabeceras ALSA.

```sh
cargo test --locked -p douno-core
cargo test --locked -p douno-studio --features desktop,native-audio --lib --test commands
cargo test --locked -p douno-studio --features desktop,native-audio --bin douno-studio -- --include-ignored --test-threads=2
cargo test --locked -p douno-studio --features desktop,native-audio --test commands -- e37_batch_ingest_and_levels studio_unified_reopen_export --ignored
cargo check --locked -p douno-studio --features desktop,native-audio,gpu --bin douno-studio --target x86_64-pc-windows-msvc
```

[Pruebas de recorrido](../../crates/studio-runtime/src/desktop_sequence/workflow_test.rs) cubren arranque vacío, error de color y reintento, MP4/WAV/JPG, proyecto de audio, desplazamiento de A1 a A2, MOV/PNG/MP3 con espacios y acentos, entrada/salida, arrastre a V2, multiselección, borrado, deshacer, rehacer, reapertura, PNG y entrega MP4. Comprueban las huellas de los originales en el último recorrido. Los ensayos de reproducción visual usan silencio.

El recorrido de color prueba que el resultado en blanco y negro coincide píxel por píxel con el borrador, persiste al reabrir y recupera la imagen original al deshacer. Otros ensayos ejercitan el formato vertical desde el inicio, el menú contextual, la vuelta a Origen, la selección por rectángulo, el borrado sin duplicar el audio vinculado, los botones M/S y el desplazamiento por cuadro. Las pruebas de M/S comprueban los valores de mezcla. No reproducen en una tarjeta de sonido física.

Las [pruebas de navegación](../../crates/studio-runtime/src/desktop_sequence/viewport.rs) comprueban límites de la regla, seguimiento del cabezal y conservación del desplazamiento en pausa. En la ventana se ensaya el zoom de selección, el acceso a M con desplazamiento horizontal y el regreso al montaje completo. Solo el corte intencionado cambia la revisión. El recorrido del inspector mueve el cabezal antes de descartar y comprueba que se recuperan los mismos píxeles. El contador se comprueba a 24, 25, 29.97, 30 y 60 fps.

La certificación de Windows requiere abrir el selector en el sistema, reproducir con salida física, comprobar la sincronización tras saltos y en el límite de 30 segundos, y medir FPS efectivos, cuadros perdidos y latencia P99 en la Iris Xe. El objetivo de 60 fps y respuesta inferior a 50 ms permanece pendiente. La ejecución de las pruebas locales no sustituye la CI del commit publicado.

### Continuidad de producto · monitor de origen

La identidad de la lectura de origen incluye medio, ruta efectiva, cuadro y frecuencia del proyecto. Un resultado de una solicitud anterior no debe pintarse mientras se espera el cuadro actual; se conserva un único lector en vuelo. Un lector desconectado registra el fallo en vez de relanzarse indefinidamente. Los atajos I/O no alteran marcas durante una tarea activa. Se añade una prueba unitaria de identidad de lectura; queda pendiente el recorrido interactivo con cambios de fuente, frecuencia y proyecto, así como la certificación de Windows.
