# UX · Branch by Abstraction: Luma/DOUNO tras una interfaz única

Orden de Mau (2026-12-30): **solo mejorar y evaluar cambios de lugar; no
mover por mover**. Este documento evalúa nueve cambios de lugar candidatos
sobre la disposición actual y da un veredicto binario por candidato:
**mejorar** o **no mover**. Ningún cambio se ha aplicado: la evaluación
recomienda, y aplicar exige aprobación explícita con motivo.

Código: `crates/estabilidad/src/ux_abstraccion.rs` (registrado en
`crates/estabilidad/src/lib.rs`). Tests:
`cargo test -p douno-estabilidad --lib ux_abstraccion`.

## La abstracción (Branch by Abstraction)

Los dos espacios del editor final viven tras una única interfaz,
`Superficie` (`espacio`, `capacidades`, `ubicacion`, `contiene`):

- `SuperficieLuma`: asistentes (corrientes, estilo por referencia, anuncio,
  morphing, forma rápida) y lo compartido. Ningún panel experto se filtra.
- `SuperficieDouno`: material a la izquierda, visor en el centro, paneles
  expertos en pestañas a la derecha (efectos, movimiento, color, sonido, 3D,
  en el orden de sus atajos Alt+1..5), timeline abajo y lo compartido.
- Compartido en ambos, en el mismo sitio: conmutador Luma/DOUNO y ventana
  de conexión oculta. Moverlos en un solo espacio rompería el gesto.

Quién usa la superficie depende de la interfaz, no de la disposición
concreta. Una disposición nueva entra como implementación **candidata**
detrás de la misma interfaz (`RamaAbstraccion`): proponerla y evaluarla no
cambia nada visible; solo `aplicar_candidata` con una
`AprobacionExplicita` (motivo de la persona, no vacío) la sustituye, y el
cambio queda en el historial. No hay aplicación en silencio.

## Registro de capacidades por espacio

`RegistroCapacidades` es la única fuente de dónde vive cada cosa: cada
capacidad declara id, nombre, tipo (panel/acción/asistente), alcance
(Luma/DOUNO/ambos), posición normalizada con su zona y **motivo de sitio**.
Sin motivo no entra en el registro; duplicados se rechazan;
`problemas_cobertura()` nombra cualquier espacio vacío o capacidad sin
motivo. `registro_actual()` refleja la superficie real
(`superficie_profesional`: `ModoEspacio`, `DominioExperto`, `LayoutDouno`,
atajos Alt+1..5 / Alt+Tab / Ctrl+K / Ctrl+Z). Las posiciones son el modelo
normalizado de esa disposición (material izquierda, visor centro, paneles
derecha, timeline abajo) para medir recorridos, no una medición píxel a
píxel de la ventana real.

## Método de evaluación (determinista y medible)

`evaluar_cambio(registro, cambio)` es pura: no muta el registro ni ninguna
superficie, el mismo cambio da siempre la misma evaluación, y el resultado
nunca viene aplicado (`aplicada = false`,
`requiere_aprobacion_explicita = true`), con el desglose y las razones en
lenguaje de editor.

Para cada candidato se mide, desde el ancla habitual (donde están la mano y
la vista: timeline, visor o asistentes):

- **Distancia**: recorrido del ratón en píxeles de una ventana de
  referencia 1920×1080, hoy y en el destino.
- **Tiempo de apuntamiento**: ley de Fitts `t = 0,10 + 0,15·log2(D/W + 1)`
  segundos, con `W` el ancho del objetivo.
- **Frecuencia**: usos **de ratón** por sesión. Si el gesto dominante es un
  atajo (Ctrl+Z, Ctrl+K), la frecuencia que cuenta para mover el botón es
  la del botón, no la de la acción.
- **Errores**: tasa de error hoy y en el destino, a 20 s supuestos por
  error (deshacer, reorientarse y repetir).
- **Reaprendizaje**: coste único en segundos, amortizado en un horizonte
  de 50 sesiones. Conservar el sitio actual (acceso visible nuevo sin
  quitar el de siempre) lo reduce: nadie pierde su gesto.

Beneficio por sesión = frecuencia × (ahorro Fitts + ahorro de errores).
**Veredicto mejorar** solo si el beneficio por sesión es positivo, el neto
en 50 sesiones supera **+60 s** y el reaprendizaje se recupera en la
primera mitad del horizonte. En cualquier otro caso, **no mover**: el
elemento se queda donde está, aunque el destino esté más cerca.

Honestidad de los supuestos: frecuencias, tasas de error y reaprendizajes
de los candidatos son **estimaciones declaradas para decidir, no
telemetría de Mau**. Fitts tampoco captura búsqueda visual ni memoria
muscular más allá del coste de reaprendizaje declarado. Cuando haya uso
real medido, se sustituyen los supuestos y se reevalúa con el mismo método;
si el veredicto cambia, cambia con números a la vista.

## Candidatos evaluados

Distancia en px (hoy→destino), frecuencia de ratón/sesión, error
(hoy→destino), beneficios en s/sesión, reaprendizaje en s, neto en 50
sesiones en s y sesiones para recuperar el reaprendizaje.

| Candidato | Distancia | Frec. | Error | Dist. | Errores | Reapr. | Neto 50 | Recupera |
|---|---|---|---|---|---|---|---|---|
| Cortar en el playhead → acceso junto al timeline* | 1098→162 | 20 | 4%→1% | +7,34 | +12,00 | 60 | **+907** | 3,1 |
| Pista de subtítulos → acceso junto al timeline* | 804→282 | 15 | 5%→2% | +2,99 | +9,00 | 60 | **+539** | 5,0 |
| Panel de color → acercar paneles al visor | 692→462 | 25 | 3%→2% | +1,80 | +5,00 | 300 | +40 | 44,1 |
| Entregar → centro de la barra | 1201→884 | 2 | 1%→1% | +0,12 | +0,00 | 180 | −174 | 1441,7 |
| Deshacer → junto al timeline | 1214→282 | 5 | 2%→2% | +1,47 | +0,00 | 240 | −166 | 163,0 |
| Conmutador Luma/DOUNO → esquina | 497→980 | 6 | 1%→4% | −0,77 | −3,60 | 180 | −399 | nunca |
| Importar → barra superior | 1077→936 | 3 | 2%→2% | +0,09 | +0,00 | 120 | −116 | 1401,3 |
| Estilo por referencia → paneles DOUNO | 54→715 | 4 | 2%→6% | −1,22 | −3,20 | 300 | −521 | nunca |
| Material → derecha sobre paneles | 955→955 | 30 | 2%→5% | +0,00 | −18,00 | 600 | −1500 | nunca |

\* Conserva el sitio actual: es un acceso visible nuevo, no un traslado.

## Veredictos

### Mejorar (2) — recomendar, aplicar solo con aprobación explícita

1. **Cortar en el playhead: acceso visible junto al timeline.**
   Es la acción de montaje más repetida y su botón visible vive lejos del
   timeline (1098 px desde el ancla). Un acceso junto a la barra del
   timeline (162 px), conservando Ctrl+K y el sitio actual, ahorra
   +19,34 s/sesión entre distancia y errores, se recupera en 3,1 sesiones
   y neta +907 s en 50. Mejora sin mover nada de sitio: nadie reaprende
   un gesto, se gana uno visible donde ya está la mano.
2. **Pista de subtítulos: acceso visible junto al timeline.**
   Su acceso vive dentro del panel de sonido, pero los subtítulos se
   trabajan sobre la pista del timeline. Acercar el acceso (804→282 px)
   conservando su sitio en Sonido ahorra +11,99 s/sesión, se recupera en
   5,0 sesiones y neta +539 s. Mismo patrón: mejorar añadiendo acceso
   donde ocurre el trabajo, sin quitar el de siempre.

### No mover (7) — se quedan donde están

3. **Panel de color acercando la zona de paneles al visor: no mover.**
   El caso límite instructivo: ahorra +6,80 s/sesión, pero mover la zona
   rompe la memoria de las pestañas y de Alt+3 (300 s de reaprendizaje),
   el neto en 50 sesiones es +40 s —por debajo del umbral de +60 s— y
   tardaría 44,1 sesiones en recuperarse. Más cerca no basta.
4. **Entregar al centro de la barra: no mover.** Se usa unas 2 veces por
   sesión y es el último gesto: su esquina es predecible y el ahorro
   (+0,12 s/sesión) nunca paga reaprender dónde está.
5. **Deshacer junto al timeline: no mover.** El recorrido bajaría mucho,
   pero el gesto dominante es Ctrl+Z; el botón se usa ~5 veces por sesión
   y el ahorro (+1,47 s/sesión) no compensa mover un botón que todo el
   mundo busca en la barra superior.
6. **Conmutador Luma/DOUNO a la esquina: no mover.** Empeora todo:
   más lejos del centro (497→980 px), más errores y se pierde el mismo
   gesto centrado en ambos espacios. Cambiar de espacio sin perder estado
   merece el sitio más encontrable, no una esquina.
7. **Importar a la barra superior: no mover.** La puerta única de entrada
   vive junto al material, que es donde aterriza lo importado; se usa
   ~3 veces por sesión y alejarla de su destino no ahorra nada.
8. **Estilo por referencia a los paneles de DOUNO: no mover.** Es un
   asistente de Luma, no una herramienta experta: en DOUNO estaría lejos
   de su ancla, con más errores y rompiendo la separación de espacios
   (Luma rápido e intuitivo, DOUNO profesional).
9. **Material a la derecha sobre los paneles: no mover.** Mismo recorrido
   desde el timeline, más errores y se rompe el flujo de arrastre
   material (izquierda) → visor (centro) → timeline (abajo), además de
   tapar los paneles expertos.

## Qué queda y qué no se ha hecho

- Hecho: interfaz única Luma/DOUNO, registro de capacidades por espacio
  con motivo de sitio, evaluación determinista con coste/beneficio
  medible y recomendación explicable, y esta evaluación de candidatos.
- No hecho, a propósito: **ningún panel ni acción ha cambiado de lugar**.
  Los dos veredictos «mejorar» son recomendaciones de acceso visible
  nuevo conservando el sitio actual; llevarlos a la superficie real es un
  paquete posterior con aprobación explícita de Mau, tras la interfaz
  `Superficie` y sin tocar el registro en silencio.
- Reevaluar cuando haya medición real de uso (frecuencias y errores de
  Mau en su material): los supuestos declarados se sustituyen y los
  veredictos se recalculan igual, incluido el caso límite del panel de
  color.
