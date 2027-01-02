# Escritorio fluido — mediciones reproducibles (2026-12-28)

Distancia motores↔escritorio cerrada en paquetes verdes desde la
superficie del editor, backend oculto, journal/undo donde aplica.
Cada cifra lleva denominador y el comando que la reproduce
(`cargo` = toolchain 1.95.0 del repo).

## Planificador predictivo CPU/GPU + Roofline

- Estimación desglosada por clase de operación: cómputo,
  transferencia (ancho de banda efectivo), despacho, memoria
  residente CPU/VRAM, intensidad aritmética y cuello Roofline
  (cómputo/memoria/latencia: techo = mín(pico, BW × intensidad)).
- Presupuesto explícito: plazo de fotograma, memoria máxima por
  ruta y frontera declarada (copia contada por defecto; zero-copy
  D3D11/DXGI solo si la plataforma lo declara, nombrado en el
  motivo). Si ninguna ruta cumple el plazo se declara la escala
  de vista que sí lo cumpliría; nunca se baja calidad en silencio.
- Aprendizaje EWMA de cómputo CPU/GPU y de transferencia; error
  predicho-vs-real registrado (MAPE + P95, ventana 128).
- Predictor Holt (nivel+tendencia) en el panel: anticipa la
  siguiente vista y aligera antes de encadenar tres cuadros
  lentos; la superficie muestra predicción y error medido.

Reproduce: `cargo test -p douno-performance` (13 pruebas).

## Timeline fluido / manipulación directa

Antes: cada repintado examinaba todos los clips de cada pista y
cada arrastre escaneaba todos los bordes para el imán — O(N) por
fotograma de interfaz. Después: índice espacial por pista
(construido una vez por revisión, clave digest) + bordes
indexados; resolutor de arrastre puro probado contra fuerza bruta
con solapes y desempate idéntico al escaneo anterior.

- Ventana de 10 clips sobre 20 000: examinados ≤12 de 20 000.
- Imán sobre 40 000 bordes: examinados ≤8 de 40 000.

Reproduce: `cargo test -p douno-studio --features desktop,native-audio --bin douno-studio fluidez -- --nocapture`

## Reproducción que no se congela + caché/prefetch

Antes: si la decodificación tardaba, el cursor se congelaba tras
el cuadro en vuelo y luego saltaba. Después: el cursor sigue al
reloj (audio/monotónico), se pide el fotograma actual sin encolar
viejos y los saltados se cuentan y se muestran en el transporte.
Caché de vista acotada (4 fotogramas / 96 MiB) con prefetch
predictivo del siguiente fotograma; la petición real siempre
tiene prioridad y cancela el prefetch por generación. El pick de
gráficos viaja en `Arc`, así el acierto de caché no pierde la
geometría de selección.

Reproduce: pruebas `tick_no_congela_cursor_tras_decodificacion_lenta`
y `prefetch_llena_cache_y_real_acierta_sin_recalcular`.

## Estabilidad: recuperación, memoria, sincronización

Antes: el journal rechazaba ediciones al llegar a 256 eventos
("checkpoint support is planned"), el historial >32 MiB rechazaba
la edición, y un lock huérfano bloqueaba el proyecto hasta
recuperación manual. Después:

- Checkpoint automático a los 192 eventos del segmento: documento
  actual + pilas undo/redo + recibos archivados (ventana de
  idempotencia 1024), publicación atómica temporal→renombrado→
  retirada de eventos; un cierre en cualquier punto deja un
  journal legible (replay ignora eventos ya archivados).
- 300 ediciones seguidas cruzan el checkpoint; deshacer/rehacer
  lo cruzan con digest exacto; repetir una petición archivada
  devuelve su recibo original.
- Historial acotado por memoria (32 MiB, profundidad ≤512)
  retirando lo más antiguo, nunca rechazando la edición.
- Lock huérfano (proceso muerto) recuperado por renombrado
  atómico; lock vivo respetado. Publicación con fsync de archivo
  y de directorio (Unix).

Reproduce: `cargo test -p douno-studio --lib checkpoint_tests`

## Composición residente FP16/FP32 + ACES + DAG incremental

- Nodo ACES (curva fílmica ajustada) puntual fusionable en el
  grafo residente; precisión nodal elegida por el planificador
  (FP16 en HDR, FP32 cuando el error se compone) y ejecutada con
  cuantización half real: error máximo medido y devuelto
  (≤0,001 en [0,4] en la prueba de anclas).
- DAG incremental: la huella de cada nodo encadena la anterior;
  cambiar el último nodo de 3 recalcula 1 y reutiliza 2, con
  paridad exacta contra la ejecución completa; caché acotada en
  bytes con informe recalculados/reutilizados sobre totales.

Reproduce: `cargo test -p douno-linear-render residencia -- --nocapture`

## Monitorización color/HDR

- Scopes SDR: falso color por bandas de luma declaradas + IRE
  medio y % de recorte alto/negro sobre la muestra (denominador
  visible), del mismo análisis acotado fuera del hilo de interfaz.
- Instrumentos HDR: bandas >100/>400/>1000 nits también en % de
  la muestra.

## Fronteras que siguen fuera (declaradas, no afirmadas)

- Certificación en GPU/Windows físico (zero-copy DXGI se declara
  solo cuando la plataforma lo probe; aquí no hay GPU física).
- Idempotencia archivada acotada a los últimos 1024 recibos.
- La caché de vista copia el RGB al guardar (≤96 MiB acotados);
  el acierto evita decodificar y componer, no la copia de subida.
