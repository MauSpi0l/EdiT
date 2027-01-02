# Estilo por referencia — paquete nocturno G

**Corriente Geodésica componiendo con el resto de corrientes de EdiT como
un solo sistema.** Mau entrega un vídeo de referencia y EdiT toma su
*edición* para entregar algo muy similar con su propio material.
Implementación: crate `douno-style-reference` (`crates/style-reference`),
determinista, offline, sin IA en lo esencial, reversible y explicable.

## Qué se transfiere y qué no

Se transfiere **técnica/estilo**: ritmo y distribución de duraciones de
plano, mezcla de transiciones (corte/disolvencia/fundido), paleta y
estadísticas de color, loudness y dinámica, aspecto/cadencia, y estilo de
subtítulos por señal (posición/tamaño/contraste).

**No** se transfiere contenido, música ni identidad: ni un frame, ni una
muestra de audio, ni una palabra del vídeo de referencia entra en el
perfil. Sin IA no hay semántica de planos — el sistema no sabe qué se ve
en cada plano — así que la similitud es **estadística/estructural**
(distribuciones), no de significado. El orden del material propio se
respeta: no se reordena lo que no se entiende.

## Piezas

1. **Analizador por señal** (`analyze.rs`): frames RGB24 + PCM ya
   decodificados; sin dependencia de FFmpeg en el análisis ni en las
   pruebas. Cortes por diferencia media entre frames; disolvencias y
   fundidos por tramos graduales sostenidos (con evidencia: `frame_diffs`
   revisable). Paleta por cuantización ponderada, luma/saturación/
   contraste por plano, ritmo de cortes frente a energía de audio
   (ratio de energía en cortes, fracción sobre picos), loudness tipo
   BS.1770 (K-weighting + gating; pico de muestra, no true-peak
   intermuestra), cadencia (duplicados, patrón 2-3), subtítulos por señal
   en banda inferior sin OCR/ASR.
2. **Perfil de estilo** (`profile.rs`): archivo propio JSON
   `edit.style-profile` v1, legible y compartible, ida y vuelta exacta,
   validación de rangos al leer, digest SHA-256 del JSON canónico.
3. **Aplicador geodésico** (`apply.rs`): programación dinámica de coste
   mínimo que asigna clips propios, en orden, a los huecos rítmicos del
   perfil. Cada corte propuesto lleva coste desglosado (duración/color)
   y motivo en lenguaje claro. Color: LUT 3D extraída por igualación de
   media/desviación hacia la paleta, exportable a `.cube`, con intensidad
   regulable. Audio: ganancia hacia el LUFS de referencia con techo de
   pico y sugerencia de compresión si la dinámica excede la de referencia.
   La propuesta es dato puro: se aprueba firmando su digest exacto
   (patrón EXP-P2, sin invadir el paquete A de τ(t)) y revertir devuelve
   el montaje original intacto.
4. **Métrica de similitud** (`similarity.rs`): Wasserstein-1 y KS entre
   distribuciones de duración, distancia de paleta por transporte
   ponderado en ΔE76 (Lab), diferencias de LUFS/LRA, y score 0..=1 con
   los componentes siempre visibles por separado.

## Puntos de conexión con el resto de EdiT

- **Entrada**: media-io / linear-render decodifican y alimentan
  `VideoSignal`/`AudioSignal` (muestreo de frames para análisis basta;
  no hace falta resolución completa). Este crate no toca FFmpeg.
- **Salida**: `Proposal` para que timeline/session la conviertan en
  comandos validados tras aprobar el digest; LUT `.cube` para el paquete
  de color; ganancia/techo/ratio para el de audio; estilo de subtítulos
  como sugerencia geométrica para el de subtítulos.
- **τ(t)** (paquete A) puede remapear `timeline_start_s` sin tocar este
  crate: los huecos rítmicos son duraciones en tiempo de salida.
- No se modificaron archivos de los paquetes A–F; todo vive en el crate
  nuevo más esta doc y la entrada del crate en `Cargo.lock`.

## Límites honestos

- Una disolvencia muy rápida (<~4 frames) se clasifica como corte; un
  paneo/zoom violento o un flash pueden parecer corte (hay
  `min_shot_frames` configurable y evidencia por frame para revisar).
- El loudness es aproximación BS.1770: pesos de canal 1.0 (sin distinguir
  surround 1.41) y pico de muestra, no true-peak.
- Subtítulos por señal: detecta geometría de texto claro en banda
  inferior; texto oscuro, contornos o gráficos en esa banda pueden dar
  falsos positivos/negativos. No lee texto.
- La LUT iguala estadísticas globales por canal; no es coincidencia de
  color por plano ni corrección secundaria.
- La similitud mide distribuciones: dos montajes con igual ritmo/paleta/
  loudness puntúan alto aunque el contenido difiera — es lo prometido
  (técnica), ni más ni menos.

## Verificación

Pruebas con material sintético generado en el test (planos de colores y
duraciones conocidos, senos de amplitud conocida, telecine 2-3, bloque
de subtítulo geométrico) y valores esperados independientes:
`crates/style-reference/tests/synthetic.rs` y `profile_apply.rs`,
incluida la medición de similitud antes/después de aplicar.
