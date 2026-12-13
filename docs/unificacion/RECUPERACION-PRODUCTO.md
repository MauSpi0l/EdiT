# Recuperación de producto — EdiT Studio
Base reproducida: 77905f13c337f9d0d359bdc01764f6f75d9ce69c (PR 137). Windows x64: el usuario informó compilación y apertura, pero el flujo de edición no cumplió. Captura: visor vacío con error unsupported color_primaries=unknown; conform source to SDR Rec.709 first; timeline elemental sin miniaturas ni formas de onda visibles; importación no intuitiva. No se acreditan como funcionales los motores por estar compilados.
 
## Puertas de aceptación (orden obligatorio)
- P0 Arranque: abrir directamente el editor, tema nuevo por defecto, compatibilidad reversible; probar ambos modos.
- P0 Demo y medios: demostrar primer fotograma del demo en Windows, política explícita de color desconocido (SDR solo cuando proceda, advertencia y confirmación para material ambiguo; no asumir SDR para HDR identificado). Importación mediante selector de archivos y arrastre, con estado, error recuperable y selección de clips. MP4/MOV, WAV/MP3, PNG/JPG. Preservar originales.
- P0 Visor: reproducción A/V sincronizada, pausa, seek, errores accionables, sin pantalla negra silenciosa. Medir frames y latencia; verificar hardware real separadamente.
- P0 Timeline: miniaturas y formas de onda cacheadas, zoom, selección, arrastre, corte, undo/redo; demostrar exportación de una secuencia creada desde la UI.
- P1 UX: espacio de trabajo profesional adaptable a 1280x720 y 1366x768, paneles ajustables, controles accesibles, biblioteca de medios, inspector contextual y mezcla.
- P1 Entrega: exportación SDR, revisión con ffprobe, abrir el archivo y verificar imagen/audio. Distribución Windows portable con licencias y dependencias.
- P2 Exponer y comprobar motores existentes, no iniciar experimentos nuevos mientras P0/P1 no se hayan verificado.

Cada intervención: SHA base y head, diff revisado, pruebas reproducibles, CI del SHA exacto, limitaciones, artefactos si existen; distinguir unitario, integración, UI y dispositivo físico. No sustituir una captura real por un mockup. No borrar ramas, no modificar main ni fusionar un candidato con fallos o pruebas pendientes. Mantener esta rama de recuperación como única línea de trabajo de producto; conciliación con main solo tras revisión de dependencias. No exigir al usuario recompilar candidatos intermedios.
 
## Desarrollo sobre el candidato 138

La [matriz del escritorio](ESTUDIO-53.md) documenta la nueva ruta de importación, el trabajo con fuentes y secuencias, las pruebas con medios y los límites pendientes. La línea de producto conserva el diario V2 y sus validaciones. Quedan abiertas la comprobación del selector de Windows, la reproducción en la Iris Xe, la salida física de audio, la CI del último commit y la revisión de distribución.

## Punto de partida anterior a esta revisión
Tema nuevo por defecto; EDIT_UI_RESTYLE=0 restaura tema anterior. Arranque de secuencia por defecto; EDIT_LEGACY_STARTUP=1 restaura arranque anterior. El demo sintético declara assume_sdr=true; comprobar que se propaga a la migración y al visor; no extender a medios externos por defecto. El flujo de importación y la UI completa siguen pendientes.
