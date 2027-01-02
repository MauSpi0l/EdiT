# Efectos especiales deterministas (paquete nocturno E, 2026-12-28)

Sin IA, sin modelos, sin red: algoritmos clásicos reproducibles. Cada
efecto es una operación reversible con parámetros serializables (enteros en
milésimas/milipíxeles, como el resto del motor); quitar el efecto restaura
la fuente exacta, nada se hornea en el medio.

## Auditoría previa: qué ya existía y qué hueco cierra cada pieza

| Área | Ya existía | Hueco cerrado aquí |
|---|---|---|
| Chroma/luma key | `layer_fx::Matte` (distancia CbCr, luma unilateral, despill ∝ `1−alpha`), `vfx::Chroma` | El despill ∝ `1−alpha` es **cero** en el fleco verde opaco junto al borde de pantalla (alpha=1): el spill más visible no se tocaba. `keying::Keyer` añade despill con cap también en opaco, unmixing de semitransparentes contra el color de pantalla, banda de luma bilateral, choke y feather de matte en píxeles. |
| Máscaras con feather | `compositor::Mask`, `vfx::Roto`/`BezierMask`, `layer_fx::PathMask` (Add/Subtract/Intersect), feather en unidades normalizadas | Feather normalizado = anisotrópico (en 1920×1080, 0.04 son 76.8 px en horizontal y 43.2 px en vertical) y dependiente de resolución. `mask_fx::FeatherMask` evalúa distancia con signo en píxeles de salida sobre las mismas keyframes `Roto`: mismo feather físico en cada lado, aspecto y resolución. |
| Tracking | `tracking::locate`/`consensus`/`clip` (NCC media-cero), `manual_clip` similitud/afín, `object_tracking` | Solo píxel entero: una máscara/efecto anclado salta de 1 px en 1 px. `tracking::locate_subpixel` refina el pico NCC por interpolación parabólica; `track_sequence` añade predicción por velocidad, verificación adelante-atrás y rechazo explícito con posición retenida (nunca salto inventado). |
| Estabilización | `tracking::camera_path` (votos NCC enteros, búsqueda 6 px), suavizado caja inline en studio-runtime, `layer_fx::Stabilizer` (offsets que consume el renderer) | Movimiento entero, sin métrica de jitter ni confianza reutilizables. `stabilize` estima movimiento global subpíxel por rejilla NCC con rechazo robusto mediana/MAD, suaviza la trayectoria con gaussiana (la panorámica lineal es punto fijo), mide jitter RMS antes/después, calcula zoom de recorte y emite el `layer_fx::Stabilizer` existente. |
| Transiciones | 30 tipos en `dissolve::Kind` (disolución, cortinilla espacial, etc.) | Faltaban barrido por luminancia y un barrido propio de la Corriente Geodésica. `Kind::LumaWipe` revela ordenado por luminancia de la saliente (sombras primero; espejado = luces primero). `Kind::Geodesic` es el frente de nivel `τ = progreso` de la distancia geodésica hiperbólica (disco de Poincaré) desde el centro: velocidad propia constante, acelera hacia los bordes en coordenadas de frame. |
| Efectos de tiempo | `retime::Ramp` integra tasas −8..8 (reverse/freeze como tasas −1/0) | Una rampa de tasa no expresa un escalón: freeze en un frame exacto obliga a que la tasa caiga linealmente entre claves y la posición deriva. `time_fx::TimeMap` es la primitiva por segmentos (Normal/Freeze/Reverse/Speed racional) con aritmética exacta de frame. |

`providers/tracking` y `providers/spatial` son Python (SAM2/YOLOX/ONNX):
fuera del camino esencial sin IA, no se tocaron. `motion-analysis` es un
detector de diferencia/escena de 2 líneas; `motion-graphics` ya tenía
reveal con feather para gráficos. No se duplicó nada de eso.

## Conexión con τ(t)

`TimeMap::source_time(frame)` es la coordenada de tiempo propio τ de cada
frame de salida y `tau_samples()` entrega la curva completa. El paquete
τ(t) puede consumirla como mapa muestreado (o componerla con su τ
continua) sin que este módulo dependa de sus tipos. `render_through`
demuestra la primitiva de píxel: freeze/reverse/lento con frame blending
sobre frames premultiplicados.

## Mediciones (fixtures sintéticos generados en los tests)

Corrida `--nocapture` de los tests de esta rama; cada número está además
protegido por una aserción en el test correspondiente.

| Efecto | Antes | Después |
|---|---|---|
| Keying: MAE de alpha vs verdad (rectángulo cálido sobre pantalla verde, rampa analítica 2 px, spill en fleco opaco; mismos threshold/softness 50/100) | `layer_fx::Matte`: 0.015538 | `keying::Keyer` (rampa lineal en distancia CbCr): 0.012431 |
| Keying: MAE de composición sobre fondo nuevo | 0.011942 | 0.005494 |
| Keying: spill residual medio en fleco opaco | 0.067429 | 0.000000 |
| Máscara: alpha a 10 px fuera del borde, izquierda vs arriba (1920×1080) | feather normalizado 0.04: 0.309103 vs 0.177585 (anisotrópico) | feather 32 px: 0.092285 vs 0.092285 (idéntico) |
| Máscara: error de área, borde fraccionario x=50.3 | umbral duro: 15.00 px² | feather 6 px: 6.34 px² |
| Tracking: error en un paso subpíxel (+2.4, −1.3 px) | entero: 0.500 px | subpíxel: 0.026 px |
| Tracking: secuencia 16 frames a 1.37 px/frame | plantilla encadenada frame a frame: RMS 1.201 px, máx 2.084 px (deriva acumulada) | plantilla anclada al seed: RMS 0.106 px, máx 0.202 px |
| Estabilización: desplazamiento global (verdad 3.4, −2.3 px) | entero (camera_path) | estimado (3.393, −2.274), 24/24 inliers |
| Estabilización: primer plano moviéndose al contrario | — | estimado (2.018, −0.022) para verdad (2, 0), 19/21 inliers |
| Estabilización: panorámica + jitter ±1.6 px, 24 frames | jitter RMS 7.140 px/frame² | 0.060 px/frame²; error de trayectoria RMS 0.146 px; zoom de recorte 1.049 |
| Barrido geodésico: campo a mitad de camino a la esquina | euclídeo: 0.5 | geodésico: 0.2790 (el frente acelera hacia fuera) |
| Tiempo: freeze/reverse/lento | rampa de tasa: deriva al congelar | τ exacta `[3,3,5,4,3,0,0.5,1]` en el fixture mixto

## Pendientes honestos

- Integración en journal/UI: `Keyer`, `FeatherMask`, `TrackParams`,
  `StabilizeParams` y `TimeMap` son primitivas del motor con parámetros
  serializables; exponerlas como comandos del editor (con undo) es el
  siguiente paso, no incluido aquí para no invadir los paquetes paralelos.
  Las transiciones nuevas sí quedan en el menú y la ayuda de la UI.
- Keying/estabilización validados con fixtures sintéticos con verdad de
  terreno; falta validación con material real grabado (gate del plan).
- La estabilización es traslacional (sin rotación/escala); el tracking
  afín existente cubre máscaras, no la cámara.
