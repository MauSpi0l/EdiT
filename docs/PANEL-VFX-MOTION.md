# Panel VFX · Motion Graphics experto (fase panel, 2026-12-28)

Sin IA esencial, determinista y reversible. El panel no rehace la UI:
ejecuta desde la superficie existente del editor (journal con preview de
motivos → aprobación por digest → commit → undo/redo exactos) y añade
solo las piezas que faltaban.

## Auditoría previa: qué ya existía

| Área | Ya existía y se reutiliza |
|---|---|
| Keying/despill | `keying::Keyer` journalado (`keying`), despill con cap en opaco |
| Máscaras/feather | `feather_mask` (feather físico en px), `tracked_mask` con evidencia |
| Tracking / estabilización | `tracking`, `stabilization` journalados, subpíxel |
| Transiciones | 32 tipos `dissolve::Kind` (incl. luma y geodésica), journaladas |
| Freeze/reverse/velocidad | `freeze_reverse` (Ramp τ) + retime de audio |
| Color | capas de ajuste `SetTimelineColor`, looks compartibles `.editlook` |
| Blend de clip | 12 modos del compositor expuestos en el panel Motion (`SetMotion`) |
| Texto/motion | tipografía cinética, `title_keyframes` en τ(t) del clip dueño |
| Easing | bezier por keyframe + presets del panel Motion |

## Huecos cerrados en esta fase

1. **Blend en capas motion** (`douno-motion-graphics::Blend`): normal,
   multiply, screen, overlay, add, difference, darken, lighten con la
   misma álgebra W3C del compositor de clip. Escenas viejas sin el campo
   cargan como Normal (serde default).
2. **`solid`**: sólido con color en milésimas, blend, opacidad por
   keyframes y easing propio; multi-instancia; compuesto en la escena
   motion de `sequence::prepare` (preview = export por construcción).
3. **`motion_template`** (precomp equivalente): plantilla compartible de
   capas forma/trayectoria con tiempos relativos, easing y expresiones
   opcionales por capa. JSON versionado firmado por digest: importar
   verifica el digest exacto; alterarla rechaza. Se instancia en un
   frame; fuera de la secuencia se abstiene, no recorta.
4. **`expression`**: expresión matemática segura que gobierna un
   parámetro (opacity/x/y/width/height/rotation) por frame en τ local.
   Variables `frame`, `tau`, `t`, `dur`, `pi`; funciones
   sin/cos/abs/sqrt/min/max/clamp/lerp/smoothstep y `wiggle(freq, amp,
   seed)` determinista (hash entero, mismo resultado en cada máquina).
   Presupuestos: 512 caracteres, 128 nodos, profundidad 32. El muestreo
   completo corre en validación: una expresión que explota en el frame
   900 se abstiene al aprobar, no a mitad del export.
5. **Easing propio**: lineal, suave, entrada, salida, `geodesica`
   (aproxima sinh(2t)/sinh(2), error máximo medido < 0.01) y su inversa.
6. **Catálogo del panel = inventario completo y derivado**
   (`panel::catalogo`, CLI `panel-catalogo`, sección «Todo lo que
   puedes hacer» en el inspector Motion; P-INT-02): una fila por
   clase del journal —corrientes y estilo por referencia incluidos—
   y por capacidad real de superficie (acabado de película, igualar
   cámaras, mezcla del plan, tipografía cinética, nodal,
   multicámara, medición, intercambio OTIO/EDL), derivadas de las
   enumeraciones canónicas de cada contrato (`CLASES_*` de
   `primitivas`, `registro()` de corrientes, `Operacion::TODAS`,
   `PresetNativo::TODOS`, `formatos::CAPACIDADES`,
   `FormatoSubtitulos::TODOS`, `Blend::TODOS`). La prueba de
   contrato `catalogo_contra_clases_reales` falla si una clase del
   journal o una capacidad de formatos/motor no tiene fila.
   Superficie principal en lenguaje de editor (nombre, parámetros,
   abstención, sin jerga de backend, también por prueba); clase y
   superficie técnica solo en `detalle_avanzado` de cada fila y en
   el desplegable «Detalle técnico avanzado» de la GUI.
   `panel-op SOLICITUD_JSON` construye la op firmada que consumen
   `primitivas-preview/commit`.
7. **Cómo se procesa tu material** (`panel_motor`, continuación
   2026-12-28): sección en el inspector con etiquetas de editor
   (Automático / El nuestro / Compatibilidad / Puente local; el
   nombre canónico `auto|nativo|ffmpeg|craft` queda en el detalle
   técnico), descripción y abstención de cada opción **derivadas
   del contrato** (entregas de `PresetNativo::TODOS`, operaciones de
   `Operacion::TODAS`: ya no hay texto fijo que derive), medición
   visible por material (duración, geometría/cuadros o canales y
   volumen LUFS/pico cuando es sonido en perfil, acotada y
   declarada; cabecera sola o material ausente se dicen) y filas
   por material y **todas** las operaciones del contrato decididas
   por `motor::decidir` + `Backend::decidir`, en el detalle técnico
   desplegable. Clase journalada única `motor`: reaplicar sustituye,
   undo/redo exactos, sin registro se muestra automático declarado.
   CLI `panel-op motor` / `panel-motor JOURNAL` (la vista incluye
   `medicion` y `operaciones` derivadas); E2E
   `tests/panel_motor_e2e.rs` selecciona cada motor y verifica
   abstención nativa sobre MP4 sin fallback silencioso.
8. **Armonía de diseño**: tokens únicos grafito (escala de superficies
   monótona) + iris (acento único 166,160,244: selección, gráficos,
   títulos y curvas) + marca «douno · BY MAUCHRYS» en `ui/theme`;
   contraste ≥ 4.5 verificado por prueba de contrato (texto, muted,
   iris y warning/abstención sobre grafito); la gráfica de easing del
   panel Motion consume tokens, sin colores sueltos.

## Batería E2E (`tests/panel_e2e.rs`)

Importar (fixture demo) → keying → sólido → plantilla (exportar/importar
verificado) → expresión wiggle → capa de ajuste de color → limpieza de
audio → pista de subtítulos SRT. Cada paso: preview con motivos, digest
alterado rechaza sin publicar, commit, undo restaura el hash exacto,
redo reaplica. Paridad preview/export medida sobre la misma escena
(160×90 vs 640×360, MAE impreso por la prueba). Gate ignorada con
FFmpeg: proof real del render antes/después del panel y undo que
restaura el proof byte a byte.

## Límites honestos

- La ruta de entrega con preset (`corrientes-exportar`) **se abstiene
  con motivos** si hay primitivas del panel journaladas: no las
  representa; la ruta que las compone es `sequence-render`/proof.
- Blend motion: 8 modos; hue/saturation/color/luminosity viven en el
  compositor de clip (12 modos), no en capas motion.
- Expresiones: τ local de la pieza (tiempo de secuencia), no τ del clip
  dueño; los keyframes de título sí usan τ del dueño. Sin referencias
  entre capas (pick-whip) ni funciones definidas por el usuario.
- Plantilla: capas forma/vectoriales; el texto entra como capas
  tipográficas del editor, no como texto editable dentro de la plantilla.
- Sólido: cubre aspectos hasta 4:1; piezas del panel ≤ 3600 frames.
- Validación con material sintético del fixture; material real y
  Windows/GPU físico siguen pendientes (gate del plan).
