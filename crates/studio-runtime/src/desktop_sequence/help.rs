//! Apartado de Ayuda de la GUI (HELP, F1): ventana de solo lectura
//! que explica cada cosa en lenguaje de edición y en el orden del
//! programa: primera instalación paso a paso, mapa
//! Importar → Montaje → Edición → Color/Audio/Gráficos → Entrega,
//! qué hace cada botón principal y dónde se conecta
//! (borrador → Aplicar → historial → vista previa → entrega),
//! edición por Ritmos, efectos frente a 3D, Luma/DOUNO, la
//! integración IA/MCP y los atajos.
//!
//! Jerarquía visual Dark Neo: cada rubro tiene su color (los tokens
//! de `ui/theme.rs`), título grande a la izquierda con su paso en el
//! orden del programa, y cada bloque vive en su tarjeta. El
//! contenido es datos (`SECCIONES`) para probarlo sin pintar:
//! títulos únicos, orden del programa, tutorial numerado y
//! cobertura de los temas prometidos. Abrir o cerrar la ayuda no
//! toca el historial, la selección ni el cursor.
use super::*;
use crate::desktop_ui::tokens;

/// Un bloque de texto dentro de una sección: título corto y líneas
/// en lenguaje de edición (sin plomería de motores). Las líneas que
/// empiezan «N. » se pintan como paso numerado; el resto, con viñeta.
pub(super) struct Bloque {
    pub titulo: &'static str,
    pub lineas: &'static [&'static str],
}

pub(super) struct Seccion {
    pub titulo: &'static str,
    /// Dónde cae este rubro en el orden del programa («Paso 2 de 6 ·
    /// Montaje»): la Ayuda se lee en el mismo orden en que se edita.
    pub paso: &'static str,
    /// Color del rubro (token Dark Neo): tiñe título, tarjetas y
    /// viñetas para reconocer el rubro de un vistazo.
    pub color: Color32,
    pub intro: &'static str,
    pub bloques: &'static [Bloque],
}

pub(super) const SECCIONES: &[Seccion] = &[
    Seccion {
        titulo: "Empieza aquí",
        paso: "Primera vez · instalación y primera edición",
        color: tokens::NEON_CIAN,
        intro: "EdiT es un programa de escritorio en Rust: se compila una vez en tu equipo y luego se abre como cualquier editor. No necesita cuenta ni conexión para editar, y ninguna función central depende de IA.",
        bloques: &[
            Bloque {
                titulo: "Primera instalación, paso a paso (Windows)",
                lineas: &[
                    "1. Instala Rust (variante MSVC) y Visual Studio Build Tools. Sin eso, la compilación se detiene y te lo dice; no sigue a medias.",
                    "2. En la carpeta de EdiT ejecuta BUILD-STUDIO.cmd. Compila la versión de escritorio con audio nativo y GPU; la primera vez tarda, las siguientes aprovechan lo ya compilado.",
                    "3. Abre el editor con START-STUDIO.cmd. Si aún no compilaste, te recuerda el paso 2 en vez de fallar en silencio.",
                    "4. Crea tu primer montaje con Nuevo (elige Horizontal, Vertical, Cuadrado, 720p o 4K) o arrastra directamente tus videos a la ventana: el primer clip entra en la línea de tiempo.",
                    "5. Importa el resto con Importar (Ctrl+I) o arrastrando archivos: video, fotos y audio. Admite hasta 32 archivos por lote.",
                    "6. Edita en el orden del programa (siguiente sección) y entrega con Exportar (Ctrl+E). Todo lo demás de esta ayuda explica cada paso.",
                ],
            },
            Bloque {
                titulo: "Dónde vive tu trabajo",
                lineas: &[
                    "Cada montaje es una carpeta de proyecto con su historial (el journal): todo lo que haces se guarda ahí y Deshacer (Ctrl+Z) revierte exacto, también mezcla y subtítulos.",
                    "Los montajes nuevos se crean en la carpeta Proyectos junto a la caché del programa, y aparecen como recientes al abrir.",
                    "Conserva los archivos originales en su ubicación: el proyecto los referencia, no los copia ni los mueve. Si los mueves de carpeta, EdiT te lo dirá en vez de sustituirlos en silencio.",
                    "Si un video no trae etiquetas de color, EdiT pregunta antes de asumir: confirma Rec.709 solo si sabes que todo el lote es SDR Rec.709.",
                ],
            },
            Bloque {
                titulo: "Tu primera edición en 4 gestos",
                lineas: &[
                    "1. Importar: arrastra archivos o usa Ctrl+I.",
                    "2. Elegir la toma: clic en una miniatura de Medios y marca entrada y salida con I y O en el visor Origen.",
                    "3. Editar: arrastra a una pista, mueve los bordes para recortar o corta en el cursor con Ctrl+K.",
                    "4. Exportar: Ctrl+E abre la entrega para elegir destino y formato.",
                ],
            },
        ],
    },
    Seccion {
        titulo: "El orden del programa",
        paso: "El mapa completo · así se edita en EdiT",
        color: tokens::IRIS,
        intro: "EdiT se recorre en un orden, como una mesa de montaje: primero entra el material, luego se arma, se afina, se viste de color, sonido y gráficos, y al final se entrega. Puedes saltar entre rubros cuando quieras —comparten montaje, selección, cursor y Deshacer—, pero este es el camino pensado.",
        bloques: &[
            Bloque {
                titulo: "El mapa, de principio a fin",
                lineas: &[
                    "1. Importar → Montaje: entra el material (Ctrl+I o arrastrar) y se arma la estructura eligiendo tomas. Aquí también vive el ritmo: escenas que acompañan la música.",
                    "2. Montaje → Edición: el corte fino sobre las pistas —mover, recortar bordes, transiciones, velocidad— con el Inspector a la derecha.",
                    "3. Edición → Color / Audio / Motion / VFX / 3D: los espacios de acabado, en el orden que tu pieza pida. Color corrige y da el look; Audio mezcla y corta por Ritmos; Motion anima títulos; VFX aplica efectos y máscaras; 3D compone escena y cámara.",
                    "4. Acabado → Exportación: el espacio Exportación (Ctrl+E) genera los archivos con presets y el resumen de control de calidad (QC).",
                    "La barra superior es ese mapa: Montaje · Edición · Color · Audio · Motion · VFX · 3D · Exportación (Alt+1..8). Cada espacio recuerda su distribución; todos comparten montaje, selección, cursor e historial.",
                ],
            },
            Bloque {
                titulo: "Cómo se conecta todo: borrador → Aplicar → historial → vista previa → entrega",
                lineas: &[
                    "Borrador: al mover un control del Inspector (color, efecto, capa, texto) estás preparando un ajuste sobre el clip elegido. Todavía no forma parte del montaje y puedes descartarlo sin dejar rastro.",
                    "Aplicar: el botón Aplicar (Aplicar color, Aplicar al clip, Aplicar capa…) confirma el borrador. Hasta que lo pulsas, nada se ha guardado; por eso el botón solo se activa cuando hay cambios.",
                    "Historial: al aplicar, el cambio entra en el historial del proyecto (el journal), la única fuente de verdad del montaje. Ctrl+Z lo deshace exacto y Ctrl+Y lo rehace, igual para tus gestos, los de Ritmos, los de Conexiones y los de la IA por MCP.",
                    "Vista previa: el visor Programa pinta el historial aplicado en el cursor. Lo que ves es lo que hay guardado, no una aproximación aparte.",
                    "Entrega: Exportar lee ese mismo historial —incluidos mezcla y subtítulos— y genera los archivos. Lo entregado es exactamente lo que Deshacer puede revertir: vista previa y entrega no cuentan historias distintas.",
                    "Si algo no puede hacerse sin perder elementos, EdiT se abstiene y nombra el motivo antes de tocar nada: nunca sustituye ni pierde en silencio.",
                ],
            },
            Bloque {
                titulo: "Las tres zonas de la pantalla",
                lineas: &[
                    "Izquierda: Medios (tu bandeja de fuentes), Índice (buscar clip, rol o marcador y saltar a él), Proyecto (revisión, Deshacer/Rehacer, frecuencia de secuencia), Efectos (biblioteca visual) y Señal en Color (instrumentos).",
                    "Centro: los visores Origen y Programa y, debajo, la línea de tiempo con las pistas. Es donde se mira y se corta.",
                    "Derecha: el Inspector, los ajustes de lo seleccionado en pestañas Clip, Movimiento, Color, Texto, Máscara y Sonido; la recomendada según tu selección se marca sola.",
                    "Paneles (cabecera) cambia la distribución: ampliar visor (F6) o pistas (F7), doble visor (F8), mostrar u ocultar paneles, altura de pistas y guardar tu espacio para el próximo arranque.",
                ],
            },
        ],
    },
    Seccion {
        titulo: "Los espacios",
        paso: "Ocho espacios · un arreglo por trabajo",
        color: tokens::VIDEO,
        intro: "La barra superior cambia de espacio de trabajo. Todos comparten el mismo montaje, la misma selección, el mismo cursor y el mismo Deshacer: cambiar de espacio no pierde nada, y cada uno recuerda su distribución de paneles.",
        bloques: &[
            Bloque {
                titulo: "Montaje — armar la estructura",
                lineas: &[
                    "Bandeja de medios, visor Origen y Programa lado a lado: elige tomas con I/O y colócalas en la línea de tiempo.",
                    "Aquí vive también Montaje por voz y ritmo: pausas de la mezcla analizada para recortar silencios con criterio, y el estilo por referencia para montar como tu video de ejemplo sin copiar su contenido.",
                ],
            },
            Bloque {
                titulo: "Edición — el corte fino",
                lineas: &[
                    "Mover, recortar bordes, cortar en el cursor (Ctrl+K), transiciones, velocidad y selección múltiple sobre las pistas.",
                    "Clic derecho sobre un clip abre sus opciones; arrastrar en vacío selecciona por área; arrastrar un borde recorta con imán a cortes y marcas.",
                ],
            },
            Bloque {
                titulo: "Color — corrección y look",
                lineas: &[
                    "Por clip o por capas: ruedas Lift/Gamma/Gain, curvas, LUT y capas de ajuste, con instrumentos de señal (forma de onda, vectorscopio e histogramas) en la pestaña Señal.",
                    "Alt sobre el visor muestrea el RGB del punto; las guías de tercios y zonas seguras se activan desde Guías y solo se ven en el visor, nunca en la entrega.",
                    "Los ajustes se preparan como borrador y entran con Aplicar color: la vista previa y la entrega leen el mismo programa de color aplicado.",
                ],
            },
            Bloque {
                titulo: "Audio — mezcla y ritmo",
                lineas: &[
                    "Mezclador completo: Master, bus de diálogo y bus de música, ganancia y balance por pista, nivel/paneo/fundidos por clip y DSP de máster (EQ paramétrico, compresor, limitador).",
                    "También: montaje musical por Ritmos, detectar golpes, transcribir para subtítulos, separar por sonido y exportar WAV. La mezcla se guarda en el historial del proyecto, así que Deshacer también la revierte.",
                ],
            },
            Bloque {
                titulo: "Gráficos — Motion, VFX, 3D e IA",
                lineas: &[
                    "Cuatro espacios sobre el visor, mismo montaje y cursor: Motion (capas, propiedades, keyframes ◆, curvas de valor y velocidad con Bézier, expresiones y plantillas), VFX nodal (nodos por grupo —roto/tracking, croma/fusión, estabilización, luces/partículas, color, WASM— seleccionables, con preview en solo, bypass, orden e inspector solo del nodo activo), 3D (jerarquía, visor con asas, transformación, geometría, materiales, iluminación, animación ◆ y splats) e IA/MCP (estado real de conexión y snippets, sin ventana fingida).",
                    "Títulos y Motion Graphics editables: texto, estilo tipográfico animado, movimiento, máscaras y seguimiento sobre el clip elegido. El inspector cambia a Texto al seleccionar un gráfico; la biblioteca de efectos (pestaña Efectos) prepara el ajuste sobre el clip, no lo aplica hasta que confirmas.",
                    "Conectar dominios automáticamente enlaza el grafo creativo con la luz 3D en revisión y entrega; las conexiones vivas se nombran en VFX nodal.",
                ],
            },
            Bloque {
                titulo: "VFX — efectos y máscaras",
                lineas: &[
                    "Biblioteca de efectos a la izquierda e inspector de Movimiento/efectos a la derecha; la pestaña Máscara aísla y sigue sujetos. Preparar un efecto no lo aplica hasta que confirmas.",
                ],
            },
            Bloque {
                titulo: "3D — escena y cámara",
                lineas: &[
                    "Escena 3D con su viewport de autoría (Mover, Rotar, Escalar) sobre el visor de programa; el transporte sigue visible debajo. Efectos y escena 3D no son lo mismo: ver su sección.",
                ],
            },
            Bloque {
                titulo: "Exportación — la salida",
                lineas: &[
                    "El espacio Exportación (Ctrl+E) abre la entrega: presets, Entregar todo, subtítulos, estéreo o 5.1 y el resumen de control de calidad. Ver la sección Entrega y QC.",
                ],
            },
        ],
    },
    Seccion {
        titulo: "Botones de la cabecera",
        paso: "Siempre visibles · proyecto, ventanas y salida",
        color: tokens::AMBIENCE,
        intro: "De izquierda a derecha, tal como se ven arriba. Pasar el cursor sobre un botón muestra su atajo o su alcance. Ningún botón de cabecera edita por su cuenta: o abre una ventana, o prepara un borrador que tú confirmas con Aplicar.",
        bloques: &[
            Bloque {
                titulo: "Proyecto y medios",
                lineas: &[
                    "Nuevo: crea un montaje vacío en el formato que elijas (Horizontal 1080p, Vertical 1080p, Cuadrado, 720p o 4K).",
                    "Abrir (Ctrl+O): abre un montaje existente eligiendo su carpeta o baseline.json, o un proyecto .studio.json.",
                    "Importar (Ctrl+I): añade video, audio o imágenes al montaje abierto; si no hay ninguno, crea uno y coloca el primer clip. El inventario dice qué entra, qué cambia y qué no entra y por qué.",
                ],
            },
            Bloque {
                titulo: "Ventanas de trabajo",
                lineas: &[
                    "Conexiones: el grafo creativo del proyecto — señales que modulan otras (por ejemplo, el ritmo empuja la luz) con plantillas de acoplamiento; Guardar conexiones entra en el historial y se puede deshacer. Necesita un proyecto abierto.",
                    "Controles: ventana de operaciones por grupos — Montaje (importar EDL con informe de fidelidad), Sonido (banda sonora, voz y Foley generados), Relieve y 3D, Efectos y Buscar una operación por nombre en Luma o DOUNO. Cada operación se prepara en un formulario y entra con Aplicar; si falta un insumo, se abstiene nombrándolo.",
                    "Paneles: distribución de la pantalla (visor, pistas, doble visor, paneles, altura de pistas) y guardar o restablecer tu espacio.",
                    "Atajos: la lista de teclas y guardar tus atajos, voz y sensibilidad personalizados.",
                    "Ayuda (F1): esta ventana. Se puede abrir incluso mientras una tarea procesa; no interrumpe ni modifica el montaje.",
                ],
            },
            Bloque {
                titulo: "Espacio y salida",
                lineas: &[
                    "Luma / DOUNO: conmutador de espacio de trabajo. Mismo montaje y mismas herramientas; Luma muestra lo esencial y DOUNO revela lo experto. Ver su sección.",
                    "Exportación (Ctrl+E o Alt+8): espacio de entrega con presets y QC, el último de la barra superior.",
                    "Cancelar tarea: aparece solo mientras algo procesa (importar, analizar, exportar); cancela sin tocar lo ya guardado.",
                    "Barra inferior: proyecto abierto, formato y revisión, y el estado o aviso de la última operación. La × cierra el aviso, no el proyecto.",
                ],
            },
        ],
    },
    Seccion {
        titulo: "Edición por Ritmos",
        paso: "Rubro Audio · cortar a la música",
        color: tokens::DIALOGUE,
        intro: "Cortar a la música no es solo caer en el beat: la escena tiene que acompañar y sentirse que algo avanza. Ritmos detecta los pulsos reales de tu mezcla y corta los clips de imagen del rango elegido; la música, el diálogo protegido y los efectos no se modifican.",
        bloques: &[
            Bloque {
                titulo: "Montaje musical, paso a paso (rubro Audio)",
                lineas: &[
                    "1. Coloca primero tu música y tus clips de imagen en la línea de tiempo, en el orden en que quieres que avancen: Ritmos corta, no elige el orden por ti.",
                    "2. En Audio, elige el rango de mezcla (Desde cursor o Todo) que quieres cortar al ritmo.",
                    "3. Pulsa una densidad: Enérgico corta en cada pulso fiable (montaje rápido), Equilibrado alterna pulsos para conservar continuidad y Narrativo mantiene tomas más largas para un montaje pausado.",
                    "4. Cada botón analiza la mezcla actual, realiza los cortes y los guarda juntos en el historial: un solo Ctrl+Z deshace todo el montaje rítmico si no se siente.",
                    "No requiere subtítulos. Si el resultado cae en tiempo pero no se siente, prueba otra densidad: la escala del corte (pulso, compás o frase) cambia la sensación tanto como la precisión.",
                ],
            },
            Bloque {
                titulo: "Ver antes de cortar",
                lineas: &[
                    "Detectar golpes · hasta 10 min: solo muestra las marcas de pulso detectadas, sin editar nada. Úsalo para comprobar que la detección sigue tu música antes de cortar.",
                    "Buscar pausas · hasta 30 s y Montaje por voz y ritmo (en Montaje): marcan silencios de la mezcla para recortar diálogo sin comerse palabras.",
                    "Escuchar selección reproduce el rango con la mezcla actual para juzgar el corte con el oído, no solo con la vista.",
                ],
            },
            Bloque {
                titulo: "Voz y subtítulos al ritmo",
                lineas: &[
                    "Transcribir selección · hasta 10 min produce los subtítulos desde el audio (español, inglés o detección de idioma) y los guarda en el montaje para revisarlos en Subtítulos; tú no tienes que escribir el texto.",
                    "Si recortas el montaje después, las frases se reajustan en la misma operación: Deshacer restaura montaje y subtítulos exactos.",
                ],
            },
        ],
    },
    Seccion {
        titulo: "Efectos y 3D",
        paso: "Rubro Gráficos · dos cosas distintas",
        color: tokens::GRAPHICS,
        intro: "Un efecto transforma la imagen de un clip que ya existe; una escena 3D pone objetos con volumen y cámara dentro del cuadro. Se parecen en la pantalla, pero se editan distinto y viven en sitios distintos.",
        bloques: &[
            Bloque {
                titulo: "Efectos: sobre el clip, en pila",
                lineas: &[
                    "La biblioteca (pestaña Efectos) y el Inspector · Movimiento preparan el efecto sobre el clip elegido: Usar abre su formulario y Aplicar lo entra en el historial. Nada se aplica por solo mirarlo.",
                    "Los efectos de vídeo se apilan sobre el clip (hasta 16) y se leen en orden: cada uno transforma el resultado del anterior. Reordenar o quitar uno no toca los demás ni el clip original.",
                    "Transiciones, máscaras, seguimiento y estabilizar también son trabajo sobre el clip: viven en el Inspector y se deshacen igual, un gesto por entrada de historial.",
                ],
            },
            Bloque {
                titulo: "3D: objetos, cámara y asas",
                lineas: &[
                    "La escena 3D es un espacio con objetos y cámara: se abre su viewport, clic elige el objeto bajo el cursor y las asas lo mueven, rotan o escalan (modos Mover, Rotar, Escalar).",
                    "Arrastrar un asa escribe la clave del cuadro actual en el historial: el movimiento queda animado entre claves y Ctrl+Z lo revierte exacto. Sin escena en el cuadro, EdiT lo dice y ofrece crearla ahí; nunca sustituye nada en silencio.",
                    "Controles · Relieve y 3D reúne lo que nace como relieve o escena (por ejemplo, una página web capturada como capa con volumen) y lo coloca en el montaje con su entrada y duración.",
                    "El texto 3D y los títulos cinéticos viven en Gráficos/Inspector · Texto: son gráficos con volumen, no una escena aparte.",
                ],
            },
            Bloque {
                titulo: "Cuál usar",
                lineas: &[
                    "¿Quieres cambiar cómo se ve una toma (luz, desenfoque, deformación, fusión)? Efecto sobre el clip.",
                    "¿Quieres que algo exista dentro del cuadro y se mueva con cámara y perspectiva? Escena 3D.",
                    "Ambos se combinan: una escena 3D puede llevar efectos encima, y todo entra en el mismo historial y sale en la misma entrega.",
                ],
            },
        ],
    },
    Seccion {
        titulo: "Luma y DOUNO",
        paso: "Dos espacios · un solo editor",
        color: tokens::IRIS,
        intro: "Dos espacios, un solo editor. El conmutador está en la cabecera, junto a Controles, y también dentro de Controles · Buscar.",
        bloques: &[
            Bloque {
                titulo: "Qué cambia y qué no",
                lineas: &[
                    "Luma es el espacio rápido e intuitivo: lo esencial a la vista, lenguaje de edición y decisiones guiadas.",
                    "DOUNO es el espacio profesional: parámetros completos, detalle técnico y las abstenciones declaradas cuando algo no puede hacerse sin perder elementos.",
                    "Conmutar no pierde montaje, selección, cursor, página ni formularios abiertos: es el mismo proyecto, el mismo historial y las mismas herramientas con otra profundidad de superficie.",
                    "Buscar una operación respeta el espacio activo: en Luma sugiere lo esencial y en DOUNO revela el catálogo experto completo.",
                ],
            },
        ],
    },
    Seccion {
        titulo: "IA y MCP",
        paso: "Opcional y al borde · tu asistente dentro de EdiT",
        color: tokens::NEON_CIAN,
        intro: "EdiT no lleva IA dentro: edita determinista y sin conexión. La IA es una capa opcional al borde, para conectar tu asistente (Muse, Codex, Claude Code) a ayudar dentro del editor sin que tú programes.",
        bloques: &[
            Bloque {
                titulo: "Cómo se conecta",
                lineas: &[
                    "1. El programa expone un servidor MCP por stdio: douno-studio mcp-stdio. Sin proyecto vinculado, el asistente solo puede descubrir operaciones y previsualizar.",
                    "2. Con proyecto: douno-studio mcp-stdio <carpeta-del-montaje> le da lectura del estado y vista previa de color y de edición, sin aplicar nada.",
                    "3. Añadir --allow-edits activa, una sola vez al arrancar, el modo autónomo: el asistente desarrolla en profundidad desde tu prompt sin pedir aprobación operación por operación. Tú fijas el permiso al arrancar; ningún mensaje del asistente puede subirlo.",
                ],
            },
            Bloque {
                titulo: "Qué puede y qué nunca",
                lineas: &[
                    "Toda edición de la IA pasa por el mismo historial que la tuya: queda registrada qué entra, qué cambia y qué no entra y por qué, y Ctrl+Z la revierte exacta. Sin aprobación por operación no significa sin rastro.",
                    "La conexión no acepta rutas de archivos: el asistente trabaja sobre el montaje vinculado, no sobre tu disco.",
                    "Línea roja también en modo autónomo: nunca borrar tus originales y nunca publicar sin ti. Esas dos acciones se rechazan siempre, aunque el modo autónomo esté activo.",
                    "El asistente trabaja en tu espacio Luma o DOUNO y respeta el estilo, los cortes y las transiciones de la referencia que le des, con el nivel de fidelidad que elijas.",
                ],
            },
            Bloque {
                titulo: "Transcripción",
                lineas: &[
                    "La única pieza de IA opcional dentro del flujo es la transcripción offline para subtítulos (Audio → Transcribir selección): produce el texto desde la voz y tú lo revisas. Sin ella, todo lo demás sigue funcionando igual.",
                ],
            },
        ],
    },
    Seccion {
        titulo: "Entrega y QC",
        paso: "Paso final · Exportar (Ctrl+E)",
        color: tokens::GRAPHICS,
        intro: "Exportar (Ctrl+E) abre la entrega. Antes de crear ningún archivo, EdiT declara lo que no puede hacer tal como lo pediste (abstención) en vez de entregar algo distinto en silencio.",
        bloques: &[
            Bloque {
                titulo: "Preset de entrega",
                lineas: &[
                    "Elige un preset según destino; pasar el cursor explica para qué sirve cada uno y debajo se muestra el archivo destino exacto. Nunca sobrescribe: si el destino existe, la salida se deriva a un nombre nuevo.",
                    "Entregar todo genera todos los formatos del perfil en una carpeta nueva, cada uno verificado; lo que no aplica se declara antes de crear archivos.",
                    "Subtítulos: Sin subtítulos, Quemados en pantalla (van por el preset) o En pista / archivos junto al video.",
                    "Sonido: Estéreo o 5.1 (diálogo al centro, música y efectos a laterales). Fundido entre planos ajusta la transición suave entre cortes en cuadros.",
                    "Entregar con preset / Entregar todo ejecuta y deja el resumen en pantalla.",
                ],
            },
            Bloque {
                titulo: "Montaje completo",
                lineas: &[
                    "Exportar MP4 SDR Rec.709 entrega el montaje entero con tu mezcla nativa (sin Solo ni stem) y los subtítulos en pista.",
                    "HDR · PQ 10 bits / BT.2020 con pico, blanco y rodilla en nits; la rodilla debe quedar debajo del pico y el blanco no puede superarlo, y EdiT lo valida antes de exportar.",
                    "Compatibilidad SDR → Exportar con máster original conserva el máster del proyecto e ignora los ajustes del mezclador nativo.",
                ],
            },
            Bloque {
                titulo: "El resumen QC",
                lineas: &[
                    "Al terminar, el titular y las líneas de resumen dicen en lenguaje llano qué se entregó: cuadros, formato, subtítulos, sonido y ruta de salida.",
                    "Si algo se abstuvo (por ejemplo, una combinación que esa ruta no puede cumplir), el motivo aparece antes de entregar y también en el resumen: nada se pierde en silencio.",
                    "La mezcla y los subtítulos que exportas son los guardados en el historial: lo que entregas es exactamente lo que Deshacer puede revertir.",
                ],
            },
        ],
    },
    Seccion {
        titulo: "Atajos",
        paso: "Teclado · los mismos de cabecera → Atajos",
        color: tokens::MUTED,
        intro: "Los mismos de la cabecera → Atajos, donde además puedes guardar atajos, voz y sensibilidad personalizados.",
        bloques: &[
            Bloque {
                titulo: "Proyecto y salida",
                lineas: &[
                    "Ctrl+I  Importar · Ctrl+O  Abrir proyecto · Ctrl+E  Exportar · F1  Ayuda",
                    "Ctrl+Z  Deshacer · Ctrl+Y  Rehacer",
                ],
            },
            Bloque {
                titulo: "Reproducción y cursor",
                lineas: &[
                    "Espacio  Reproducir / pausar · J / K / L  Atrás sin audio / pausa / adelante",
                    "← / →  Un fotograma · Mayús + ← / →  Mover un cuadro · ↑ / ↓  Corte anterior o siguiente",
                    "Inicio / Fin  Extremos · I / O  Entrada y salida · B  Bucle · M  Añadir marca · Mayús+M  Siguiente marca",
                    "Tiempo: escribe HH:MM:SS:FF o un número de cuadro para saltar exacto.",
                ],
            },
            Bloque {
                titulo: "Edición y vista",
                lineas: &[
                    "Ctrl+K  Cortar en el cursor · Supr  Borrar la selección · Esc  Cancelar arrastre",
                    "Ctrl o Mayús + clic  Selección múltiple · Arrastrar en vacío  Selección por área · Clic derecho  Opciones del clip",
                    "F  Buscar la toma en Origen · Z  Ver la selección · Mayús+Z  Ver todo · − / +  Zoom en el cabezal",
                    "F6  Ampliar visor · F7  Ampliar pistas · F8  Doble visor · Esc  Restaurar espacio completo",
                ],
            },
        ],
    },
    Seccion {
        titulo: "Si algo no entra",
        paso: "Avisos y abstenciones · nada se pierde en silencio",
        color: tokens::WARNING,
        intro: "EdiT prefiere decirte que no a perder elementos en silencio. Estos son los avisos más comunes y qué hacer.",
        bloques: &[
            Bloque {
                titulo: "Avisos frecuentes",
                lineas: &[
                    "«Admite hasta 32 archivos por lote»: importa en tandas; los pendientes se pueden quitar uno a uno o vaciar el lote.",
                    "Confirmar Rec.709: el lote trae videos sin etiquetas de color; confirma solo si sabes que son SDR Rec.709, o importa por separado los que no lo sean.",
                    "Botones atenuados mientras procesa: una tarea (importar, analizar, exportar) está en curso; Cancelar tarea la detiene sin tocar lo guardado. La Ayuda sí se puede abrir.",
                    "Abstención en entrega: la combinación pedida no se puede cumplir en esa ruta; el motivo dice qué cambiar (preset, subtítulos o sonido) antes de crear archivos.",
                    "Archivo inaccesible o formato no admitido: revisa que el original siga en su carpeta; el proyecto referencia tus archivos, no los copia.",
                ],
            },
            Bloque {
                titulo: "Red de seguridad",
                lineas: &[
                    "Todo cambio —tuyo, de Ritmos, de Conexiones o de la IA por MCP— entra en el mismo historial: Ctrl+Z deshace y Ctrl+Y rehace, exacto.",
                    "Nada se publica ni se borra de tus originales desde el editor: entregar crea archivos nuevos y nunca sobrescribe el destino.",
                ],
            },
        ],
    },
];

#[derive(Default)]
pub(super) struct Panel {
    pub abierto: bool,
    seccion: usize,
}

/// Tarjeta de un bloque: superficie con borde del color del rubro,
/// todo justificado a la izquierda. Solo presentación.
fn tarjeta(ui: &mut egui::Ui, color: Color32, bloque: &Bloque) {
    egui::Frame::new()
        .fill(tokens::FIELD)
        .stroke(Stroke::new(1.0, tokens::BORDER))
        .corner_radius(tokens::PANEL_RADIUS)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                ui.label(
                    RichText::new(bloque.titulo)
                        .size(16.0)
                        .strong()
                        .color(color),
                );
                ui.add_space(4.0);
                for linea in bloque.lineas {
                    linea_ayuda(ui, color, linea);
                }
            });
        });
}

/// Una línea de ayuda: paso numerado («N. …») con el número en el
/// color del rubro, o viñeta del mismo color. Texto siempre a la
/// izquierda y con ajuste de línea a la tarjeta.
fn linea_ayuda(ui: &mut egui::Ui, color: Color32, linea: &str) {
    let (marca, texto) = match linea.split_once(". ") {
        Some((numero, resto))
            if !numero.is_empty()
                && numero.len() <= 2
                && numero.bytes().all(|b| b.is_ascii_digit()) =>
        {
            (format!("{numero}."), resto)
        }
        _ => ("•".to_string(), linea),
    };
    ui.horizontal_top(|ui| {
        ui.label(RichText::new(marca).strong().color(color));
        ui.add(egui::Label::new(RichText::new(texto).size(13.5).color(tokens::TEXT)).wrap());
    });
    ui.add_space(2.0);
}

impl Panel {
    /// Pinta la ventana de Ayuda si está abierta. Solo lectura:
    /// no devuelve operaciones ni toca el estado del montaje.
    pub(super) fn mostrar(&mut self, ctx: &egui::Context) {
        if !self.abierto {
            return;
        }
        self.seccion = self.seccion.min(SECCIONES.len() - 1);
        let mut abierto = self.abierto;
        egui::Window::new("Ayuda · EdiT")
            .open(&mut abierto)
            .default_width(820.0)
            .default_height(600.0)
            .resizable(true)
            .show(ctx, |ui| {
                // Navegación por rubros en el orden del programa:
                // cada chip lleva el color de su rubro.
                ui.horizontal_wrapped(|ui| {
                    for (i, seccion) in SECCIONES.iter().enumerate() {
                        let activa = self.seccion == i;
                        let mut boton = egui::Button::new(
                            RichText::new(seccion.titulo).strong().color(if activa {
                                seccion.color
                            } else {
                                tokens::MUTED
                            }),
                        );
                        if activa {
                            boton = boton
                                .fill(tokens::ACCENT_SURFACE)
                                .stroke(Stroke::new(1.0, seccion.color));
                        }
                        if ui.add(boton).clicked() {
                            self.seccion = i;
                        }
                    }
                });
                ui.add_space(6.0);
                let seccion = &SECCIONES[self.seccion];
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                            // Cabecera del rubro: paso en el orden
                            // del programa, título grande de su
                            // color y la idea en una frase.
                            ui.label(
                                RichText::new(seccion.paso.to_uppercase())
                                    .size(11.0)
                                    .strong()
                                    .color(seccion.color),
                            );
                            ui.label(
                                RichText::new(seccion.titulo)
                                    .size(28.0)
                                    .strong()
                                    .color(seccion.color),
                            );
                            let ancho = ui.available_width();
                            let (rect, _) =
                                ui.allocate_exact_size(Vec2::new(ancho, 3.0), egui::Sense::hover());
                            ui.painter().rect_filled(rect, 1.5, seccion.color);
                            ui.add_space(6.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(seccion.intro).size(14.0).color(tokens::TEXT),
                                )
                                .wrap(),
                            );
                            for bloque in seccion.bloques {
                                ui.add_space(10.0);
                                tarjeta(ui, seccion.color, bloque);
                            }
                            ui.add_space(10.0);
                            ui.small("EdiT Studio · BY MAUCHRYS — F1 abre y cierra esta ayuda.");
                        });
                    });
            });
        self.abierto = abierto;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn todo_el_texto() -> String {
        let mut todo = String::new();
        for seccion in SECCIONES {
            todo.push_str(seccion.titulo);
            todo.push_str(seccion.paso);
            todo.push_str(seccion.intro);
            for bloque in seccion.bloques {
                todo.push_str(bloque.titulo);
                for linea in bloque.lineas {
                    todo.push_str(linea);
                }
            }
        }
        todo
    }

    #[test]
    fn ayuda_en_el_orden_del_programa() {
        let titulos: Vec<&str> = SECCIONES.iter().map(|s| s.titulo).collect();
        // La Ayuda se lee como se edita: empieza, mapa, rubros,
        // botones, Ritmos, efectos/3D, espacios, IA, entrega…
        assert_eq!(
            titulos,
            [
                "Empieza aquí",
                "El orden del programa",
                "Los espacios",
                "Botones de la cabecera",
                "Edición por Ritmos",
                "Efectos y 3D",
                "Luma y DOUNO",
                "IA y MCP",
                "Entrega y QC",
                "Atajos",
                "Si algo no entra",
            ]
        );
        // El mapa nombra la cadena completa en orden.
        let mapa = todo_el_texto();
        let cadena = [
            "Importar → Montaje",
            "Montaje → Edición",
            "Edición → Color / Audio / Motion / VFX / 3D",
            "Acabado → Exportación",
        ];
        let mut desde = 0;
        for eslabon in cadena {
            let pos = mapa[desde..]
                .find(eslabon)
                .unwrap_or_else(|| panic!("el mapa no trae {eslabon} en orden"));
            desde += pos + eslabon.len();
        }
    }

    #[test]
    fn ayuda_sin_textos_vacios_y_con_claves() {
        for seccion in SECCIONES {
            assert!(!seccion.paso.trim().is_empty(), "{}", seccion.titulo);
            assert!(!seccion.intro.trim().is_empty(), "{}", seccion.titulo);
            assert!(!seccion.bloques.is_empty(), "{}", seccion.titulo);
            for bloque in seccion.bloques {
                assert!(!bloque.titulo.trim().is_empty());
                assert!(!bloque.lineas.is_empty(), "{}", bloque.titulo);
                for linea in bloque.lineas {
                    assert!(!linea.trim().is_empty(), "{}", bloque.titulo);
                }
            }
        }
        let todo = todo_el_texto();
        for clave in [
            // Instalación y mapa.
            "BUILD-STUDIO.cmd",
            "START-STUDIO.cmd",
            "Montaje",
            "Edición",
            "Color",
            "Audio",
            "Motion",
            "VFX",
            "3D",
            "Exportación",
            // Conexión borrador → Aplicar → historial → previa → entrega.
            "Borrador",
            "Aplicar",
            "historial",
            "Vista previa",
            "Entrega",
            // Ritmos.
            "Enérgico",
            "Equilibrado",
            "Narrativo",
            // Efectos frente a 3D.
            "Efectos y 3D",
            "escena 3D",
            "Mover, Rotar, Escalar",
            // Espacios e IA.
            "Luma",
            "DOUNO",
            "mcp-stdio",
            "--allow-edits",
            "sin pedir aprobación operación por operación",
            "Línea roja",
            "nunca borrar tus originales",
            "nunca publicar sin ti",
            // Entrega y atajos.
            "Entregar todo",
            "QC",
            "Ctrl+E",
            "Ctrl+K",
            "F1",
        ] {
            assert!(todo.contains(clave), "la ayuda no menciona {clave}");
        }
    }

    #[test]
    fn tutorial_y_ritmos_numerados() {
        // Primera instalación y montaje musical son paso a paso
        // numerado desde 1, sin saltos: se sigue con el dedo.
        for (seccion, bloque) in [
            ("Empieza aquí", "Primera instalación, paso a paso (Windows)"),
            (
                "Edición por Ritmos",
                "Montaje musical, paso a paso (rubro Audio)",
            ),
            ("IA y MCP", "Cómo se conecta"),
        ] {
            let bloque = SECCIONES
                .iter()
                .find(|s| s.titulo == seccion)
                .and_then(|s| s.bloques.iter().find(|b| b.titulo == bloque))
                .unwrap_or_else(|| panic!("falta {seccion} · {bloque}"));
            let numeradas: Vec<&str> = bloque
                .lineas
                .iter()
                .take_while(|l| {
                    l.split_once(". ").is_some_and(|(n, _)| {
                        !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
                    })
                })
                .copied()
                .collect();
            assert!(numeradas.len() >= 3, "{seccion}: tutorial corto");
            for (i, linea) in numeradas.iter().enumerate() {
                assert!(
                    linea.starts_with(&format!("{}. ", i + 1)),
                    "{seccion}: paso fuera de orden en «{linea}»"
                );
            }
        }
    }

    #[test]
    fn cada_rubro_con_su_color() {
        // Paleta por rol: acento principal + secundarios creativo/
        // composición/advertencia; no un color saturado por rubro.
        for seccion in SECCIONES {
            assert_ne!(seccion.color, Color32::TRANSPARENT, "{}", seccion.titulo);
        }
        let principales = [
            "El orden del programa",
            "Los espacios",
            "Edición por Ritmos",
            "Efectos y 3D",
            "Si algo no entra",
        ];
        let colores: Vec<Color32> = principales
            .iter()
            .map(|t| SECCIONES.iter().find(|s| s.titulo == *t).unwrap().color)
            .collect();
        let mut unicos = colores.clone();
        unicos.sort_by_key(|c| c.to_array());
        unicos.dedup();
        assert!(unicos.len() >= 4, "roles de color insuficientes: {}", unicos.len());
    }

    #[test]
    fn panel_de_ayuda_arranca_cerrado() {
        let panel = Panel::default();
        assert!(!panel.abierto);
        assert_eq!(panel.seccion, 0);
    }
}
