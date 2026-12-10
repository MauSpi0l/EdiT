# BY MAUCHRYS — Tiempo 2 / 0.9.3 R2

**Windows x64 · aplicación Rust compilada en GitHub Actions.** Este paquete contiene el binario real de la ejecución 47898446038, no un instalador ni un mockup. El binario incluye escritorio y CPAL; no incluye la característica GPU. No requiere Rust, Cargo, Python, Docker ni servidor para ejecutarse. Requiere Windows compatible con el visor OpenGL/Glow, controlador gráfico y FFmpeg externo (ffmpeg y ffprobe; ffplay opcional para revisión externa). No se distribuyen fuentes tipográficas ni modelos.

## Inicio
1. Extrae la carpeta completa a una ubicación donde tengas permisos de escritura. No ejecutes desde dentro del ZIP.
2. Usa FFmpeg ya instalado o coloca su distribución completa en `providers/ffmpeg/bin`. No se instala software ni se modifica PATH globalmente. La validación usa binarios directos (evita los shims Chocolatey que causaron problemas de cierre de procesos).
3. Abre `INICIAR.cmd`. En Studio pulsa **Abrir JSON**. El proyecto predeterminado es `demo/production.studio.json`: nativo, SDR conocido y 320×180 para una prueba ligera. Puedes cambiarlo a 720p o 16:9 y pulsar Aplicar. Usa Fast para trabajar y Proof para verificar. Pulsa Generar revisión y luego Exportar revisión aprobada.
4. Para comprobar un flujo de extremo a extremo en tu PC, ejecuta `VALIDAR.cmd`. Guarda los resultados en `%LOCALAPPDATA%/BY-MAUCHRYS/acceptance-<id>` sin sobrescribir el material. Produce fotograma, PCM, MP4, copia aprobada y recibo JSON. El script es auxiliar PowerShell, el editor sigue siendo Rust. El tiempo de validación no es un benchmark de scrubbing. Usa un disco local NTFS con espacio suficiente.

## Comprobación manual de reproducción
En el demo selecciona Rust / PTS (ya es predeterminado) y pulsa Reproducir A/V. El dispositivo necesita estéreo f32 a 48 kHz. Comprueba pausa, cambio de posición, reinicio y fin. El flujo de audio se prepara previamente, el video no. No se ha medido la latencia física, el reloj acústico ni la fluidez de la interfaz en el equipo del usuario.

## Alcance comprobado
GitHub: https://github.com/MauSpi0l/EdiT/actions/runs/47898446038 (workspace, 6/6 pruebas de producción y build release Windows) y https://github.com/MauSpi0l/EdiT/actions/runs/47898446422 (opciones). Los 90 archivos de código/manifiestos coinciden con los archivos recompuestos del commit 06d7432339b814b7517cf518df8cd01329b4d2c0. Las pruebas de Windows se ejecutaron en CI con medios sintéticos. El paquete portátil y sus scripts no han sido ejecutados físicamente en Windows aquí. `VALIDACION.json` contiene resultados y pendientes.

GPU integral, timeline HDR, aislamiento neuronal, edición multipista completa en Studio, rendimiento 1080p y certificación física A/V no están completados. La ruta de conformación HDR de una fuente existe en el CLI; no es HDR integral. No se declara producto final 1.0. La rama de cierre contiene una comprobación adicional de GPU y HDR de una fuente: https://github.com/MauSpi0l/EdiT/actions/runs/47911442234 .

Los medios de demo proceden de la producción sintética ya incluida en el workspace. `compatible.studio.json` conserva el ejemplo anterior. El demo nativo asume SDR únicamente porque son medios sintéticos conocidos con matriz BT.709; no habilites esa opción a ciegas con material ajeno.
