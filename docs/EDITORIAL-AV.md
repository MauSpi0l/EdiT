# EdiT · Prueba del montaje audiovisual V2

La rama amplía el montaje del PR #134. Conserva el formato de los proyectos anteriores omitiendo campos vacíos al serializar. Trabaja sobre una copia del proyecto para evaluar los cambios de formato.

## Recorrido de prueba

1. Abre un montaje SDR. Selecciona dos planos consecutivos de una pista de vídeo sin bloqueo, con algunos cuadros disponibles antes y después del corte. En el primero abre **Transición al siguiente clip**. Prueba disolución centrada, cortinilla y Morph. Verifica los extremos, el audio vinculado, deshacer y el nuevo límite al recortar. Para una duración de 10 cuadros centrada se reservan 5 de cada lado.
2. En movimiento abre **Efectos de vídeo**, añade una viñeta y grano. Aplica, vuelve a abrir el montaje y prueba el orden inverso. Una mezcla de cero omite ese efecto. Datamosh ocupa la primera posición y guarda el último punto de recuperación múltiplo de 24 cuadros. Un salto anterior puede reconstruir desde el origen.
3. En el mezclador selecciona un diálogo, ajusta ganancia, paneo y forma de entrada y salida. El balance conserva la amplitud estéreo al centro. Las otras leyes atenúan el centro. Guarda el perfil y usa la exportación con esa mezcla. El ecualizador muestra la respuesta de las tres bandas y el pasa altos adicional.
4. Con audio nativo, prepara un intervalo de hasta 60 segundos para escuchar al arrastrar. Cambiar el montaje o el perfil invalida la escucha. La reproducción física requiere una salida estéreo de 48 kHz en float32.
5. En subtítulos importa un SRT o usa el reconocimiento local de la mezcla editada con Whisper instalado. En **Guion** elige una línea para localizar y seleccionar sus coincidencias. El porcentaje expresa una puntuación de alineación de texto. Los saltos y la selección usan tiempos de frase. Los formatos de salida son SRT, WebVTT y TTML.
6. En la bandeja de medios, **Narración local** importa una voz predefinida. La voz del sistema usa System.Speech en Windows. Las voces inglesas requieren FFmpeg con Flite. El WAV y su JSON contienen o acompañan datos de procedencia. El JSON conserva el texto en claro, la voz y la velocidad. Protege ambos archivos al compartir proyectos.
7. En el visor pulsa **Proxies 480**. Se procesan los originales de vídeo utilizados, con PTS y huellas por cuadro. El trabajo es cancelable y ocupa el único trabajador de tareas del panel. Activa Rápido a resolución reducida. La salida final y la vista nativa usan originales. El índice de uso de la bandeja agrupa intervalos del medio por identidad, versiones y subclips.
8. En intercambio escribe una ruta nueva terminada en .edl. La primera pista usa esa ruta. Las siguientes añaden V2, V3 y así sucesivamente. Conserva el informe .edl.json con los identificadores de carrete y las pérdidas. El origen de fuente es cero, las entradas se redondean al cuadro y sólo se traducen disoluciones de hasta 999 cuadros. Se rechazan listas de más de 999 eventos por pista o tiempos a partir de 24 horas.

## Límites técnicos

- 38 entradas de efectos y generadores y 30 tipos de transición, incluidas variantes. Las recetas son implementaciones iniciales de calidad desigual. Hay aproximaciones 2D para fracturas y mosaicos, flujo por bloques y hasta ocho muestras temporales. Quedan mallas independientes, control completo de parámetros, sincronización al pulso y retiming de audio en las rampas.
- La cadena nueva usa CPU, lienzo completo SDR lineal premultiplicado y fusión normal. La máscara de mezcla es radial. La reserva considera las superficies adicionales y puede rechazar resoluciones altas. Falta paridad GPU y HDR, ejecución por regiones y certificación visual en hardware. El desplazamiento toma los canales de la propia imagen.
- El perfil de audio se guarda aparte del documento. El cambio a SPSC corresponde al callback de A/V nativo. Quedan automatización de faders, mezcla multicanal completa, extensión de sync y deriva, y pruebas en dispositivo físico. El scrub usa velocidad variable con cambio de tono.
- La búsqueda de guion usa hasta 128 palabras por frase y devuelve hasta 32 coincidencias. Falta alineación acústica por palabra y montaje automático desde las coincidencias. El ajuste de líneas es orientativo. No se implementó clonación.
- El índice de uso no mueve ni elimina originales. Quedan consolidación física, vigilancia y reconexión automática de archivos, importación CMX, FCPXML y AAF. La disponibilidad de OTIO se limita al adaptador de imagen existente.

## Controles de coste

Los efectos puntuales contiguos recorren el lienzo una vez. Los remapeos contiguos componen coordenadas antes de muestrear. Una textura estática de revelado utiliza dos bytes por píxel. La cola A/V reserva 32 768 pares de muestras, equivalentes a 256 KiB de datos. El máximo de audio preparado para scrub es de 23 040 000 bytes de PCM. Estas cifras son tamaños de datos y excluyen el proceso completo, el decodificador y los costes de dispositivo.

### Comparación de los núcleos de transición

Ejecuta `bash docs/bench-av/run.sh` desde la raíz con el commit de referencia disponible. Se comparan las funciones antes y después de sacar del bucle por píxel la posición de las burbujas y la distribución de muestras del disco. Cuando el factor de mezcla es exactamente 0 o 1 sólo se consulta una fuente.

Una corrida local usó un degradado 320 × 180 y su reverso, cuadro 4 de 10, parámetros predeterminados, dos repeticiones de calentamiento y doce medidas alternando orden. El código de transición se compiló con rustc -O y las dependencias compartidas en perfil dev. Son medianas de CPU sin decodificar, mostrar ni codificar. El entorno compartido y el perfil mixto impiden proyectar estos números a reproducción, otros editores o hardware físico.

| Transición | Base 820a827 (ms) | Actual (ms) | Diferencia RGB máxima |
| --- | ---: | ---: | ---: |
| Metaballs | 19.22 | 6.95 | 0 |
| Niebla | 512.86 | 257.48 | 0 |
| Panel | 52.58 | 51.85 | 0 |
| Bokeh | 512.69 | 261.88 | 0.002746 |

En Bokeh cambió la ponderación de las luces de verde a luminancia Rec.709. El alfa coincidió en los cuatro ejemplos. La diferencia del panel es demasiado pequeña para concluir una mejora estable.

Una segunda corrida mediante el script dio 15.67 → 7.09 ms en Metaballs, 493.86 → 246.61 en Niebla, 52.28 → 50.21 en Panel y 505.06 → 257.92 en Bokeh. Las diferencias máximas de salida se repitieron.
