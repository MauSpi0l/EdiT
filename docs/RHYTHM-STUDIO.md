# Rhythm Studio R0 — laboratorio local de montaje musical

Base: PR #138 R3.1, e6e22ce4aa37967e55be8b69e3116bc563a50e4e. Candidato separado; no cambiar main ni promover sin validación. No hay dependencias nuevas ni servicios pagados.

## Uso
Servir el directorio frontend/luma mediante un servidor estático local existente (no publicar ni subir medios). Abrir /rhythm-studio/index.html. Elegir audio y hasta 64 vídeos/fotos compatibles con el navegador, seleccionar densidad y transiciones, generar, reproducir y revisar cada segmento, guardar propuesta JSON. La salida no es un documento de montaje EdiT ni un render MP4. Los vídeos se reutilizan desde su comienzo; no hay selección de toma por contenido ni compensación de velocidad.

El estimador experimental usa bloques de 20 ms, energía y diferencias de muestras por canal, cambio positivo logarítmico y umbral local mediana/MAD. Los ataques candidatos NO constituyen un beat grid robusto ni una detección de compases; el tempo se aproxima por intervalos plausibles. Se proponen grupos de cuatro ataques, no frases musicales semánticas. Transiciones y duraciones se derivan del pulso y energía; el visor es una aproximación Canvas al tiempo del audio, no render determinista. No hay evidencia de GPU física ni reproducción sin pérdida. La decodificación Web Audio ocurre en memoria; se limita entrada a 100 MB y análisis a 10 minutos, pero falta limitar memoria antes de decodificar y mover análisis a worker.

## Pruebas
Desde raíz: node --test frontend/luma/rhythm-studio/rhythm.test.mjs
Prueba inicial ejecutada sobre funciones aisladas en JS: 15 impulsos a 120 BPM, 9 segmentos, silencio sin ataques; los casos adicionales del archivo requieren ejecución independiente. Falta prueba navegador y dispositivos físicos.

## Ruta de integración (no duplicar E31–E40)
- R1: adaptar el flujo espectral estéreo y reloj racional de los motores existentes de Studio al contrato de propuesta, detectar tempo variable con confianza, cuantización y anclas de usuario; implementar mapa de compás y sección cuando haya evidencia. Corpus anotado con sincopación, cambios de BPM, voz, ruido, silencio y distintos géneros.
- R2: workspace Ritmo del escritorio Rust con bandeja, waveform, mapa musical, densidad, transiciones con previsualización, bloqueo de clips, selector de fragmentos y controles por sección. Un único journal V2; revisión previa y una transacción reversible. Proteger diálogo y audio vinculado; comprobar handles, colisiones, límites y revisión obsoleta.
- R3: usar compositor de transiciones existente y keyframes, aplicar duración en unidades de pulso, limitar por handles y proteger original. Adaptador a composiciones HTML/Chromium inspirado en HyperFrames (Apache-2.0), sin importar código sin auditoría de licencias. Comparar preview y render con reloj exacto. Preservar HDR nativo.
- R4: exportación y pruebas E2E Windows, Iris Xe, audio físico, rendimiento, métricas F1 de beat/downbeat con tolerancia declarada, error temporal, coherencia de transiciones, tiempo y acciones de usuario; corpus independiente y comparación reproducible. No declarar superioridad antes de medir.

Referencia conceptual: https://github.com/heygen-com/hyperframes — composiciones programables, animación direccionable por tiempo, preview y render. Este R0 no integra su código.
