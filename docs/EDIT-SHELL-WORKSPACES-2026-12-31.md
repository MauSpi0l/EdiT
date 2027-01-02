# EdiT · Shell y espacios de trabajo — 2026-12-31

Alcance: solo shell/workspaces sobre la base `a55ac2a`
(`diseno/dark-neo-2026`). Journal, motores, preview y export intactos:
ningún arreglo espacial posee documento ni comandos.

## Barra superior compacta

- 88 px en dos filas: marca + ocho espacios iguales; acciones y
  LUMA/DOUNO + utilidades en la segunda. Exportación es un espacio
  más, no un botón duplicado.
- Jerarquía tipográfica: Outfit para marca/títulos de espacio,
  Inter para cuerpo/controles, mono tabular para cifras.
  **Sin descargar ni empaquetar fuentes**: solo se usan Outfit/Inter
  ya instaladas en el sistema (o en `EDIT_UI_FONT_DIR` si el usuario
  lo apunta), con recorrido y lectura acotados. Fallback documentado
  si no están: la fuente proporcional que egui ya trae, con la misma
  escala de tamaños. La jerarquía se lee igual; cambia el dibujo.
- Banda de contexto compacta bajo la barra: LUMA 64 px (objetivos
  de 40), DOUNO 52 px (objetivos de 32). Misma identidad y mismos
  sitios; cambia la densidad y la divulgación, no el estado.

## Ocho espacios, lógica espacial propia

Montaje · Edición · Color · Audio · Motion · VFX · 3D · Exportación
(Alt+1..8, Ctrl+E sigue abriendo Exportación). Todos comparten el
mismo proyecto, selección, cursor, formularios e historial: navegar
no copia el documento ni sustituye una selección existente. Cada
espacio recuerda su distribución (biblioteca, inspector, doble
visor, fracciones y altura de pistas) en el archivo de layout del
equipo; un archivo anterior a Motion/VFX/3D carga lo guardado y los
espacios nuevos entran con su preset.

- **Montaje**: biblioteca protagonista y doble visor Origen/Programa.
- **Edición**: timeline protagonista, inspector de clip.
- **Color**: visor alto, panel de señal e inspector de grado,
  pistas bajas.
- **Audio**: fila superior baja y pistas altas para la mezcla.
- **Motion**: página de gráficos con inspector de Texto.
- **VFX**: biblioteca de efectos + inspector de Movimiento/efectos
  sobre Edición; Máscara a un clic en su pestaña.
- **3D**: página de gráficos con el viewport de escena abierto e
  inspector de Movimiento.
- **Exportación**: salida a la izquierda, entrega/QC en el centro.

Motion/VFX/3D comparten motores con Gráficos/Edición a propósito:
lo propio es el arreglo espacial y el punto de entrada, no una
copia del motor.

## Inspector directo

- Pestañas compactas (36 px LUMA / 32 px DOUNO) con icono y color
  de rubro; la recomendada por selección se marca sin robar la
  pestaña.
- Sin tarjeta descriptiva grande: una línea compacta (icono, nombre
  y para qué sirve truncado, completo al pasar el cursor).
- Grupos desplegables: el grupo de la sección activa nace abierto
  (controles directos); en «Todo» nace agrupado/plegado. La
  elección del usuario se recuerda por grupo.

## Timeline

- Barra agrupada con separadores e iconografía monolineal:
  historial (Deshacer/Rehacer) | selección (Borrar) | hueco
  (Cerrar hueco) | recorte/corte | navegación entre cortes |
  cuadro/zoom | imán/revisión/pistas. El texto se queda junto al
  icono: reconocer sin adivinar.
- Separador de grupo de pistas entre gráficos, video y audio;
  icono de rol en la cabecera de pista de imagen (marco/T), M/S en
  audio y candado de bloqueo.

## Visor y transporte

- Alto de visor estable: sale del ancho útil y del aspecto del
  proyecto, cuantizado a 8 px y con el mismo cromo reservado en
  todo espacio. Cambiar de espacio o de selección no lo mueve;
  solo un cambio real de ventana o de aspecto lo hace.
- Transporte siempre visible: fijado bajo el visor fuera del scroll
  de herramientas en layout ancho; tras el visor en layout compacto;
  y pintado deshabilitado, en el mismo sitio, incluso sin proyecto.
- Contraste azul: el Signal Blue exacto `#424AF2` solo rellena y
  marca gráficamente (primario con Paper encima, subrayado activo,
  cabezal, selección). Todo texto/icono azul usa la variante clara
  `#868CF2`, con contraste ≥ 4.5 sobre grafito (tests existentes).

## LUMA / DOUNO

Misma identidad, mismo proyecto y mismos sitios. LUMA espacioso:
objetivos de 40 px, más aire, divulgación progresiva (biblioteca e
inspector esenciales). DOUNO denso: objetivos de 32 px, repertorio
completo, telemetría editorial y de latencia en la banda.

## Limitaciones honestas

- El viewport de autoría 3D, al abrirse, crece sobre el visor de
  programa dentro del scroll: el tamaño del visor y el transporte
  no se mueven, pero la posición del programa sí baja.
- Outfit/Inter dependen de lo instalado en cada equipo; sin ellas
  se ve el fallback de egui. No se afirma la tipografía en equipos
  donde no se comprobó.
- Sin AccessKit en eframe (frontera ya documentada): la navegación
  por teclado existe, el lector de pantalla sigue limitado.
- Verificación en este frente: tests dirigidos del binario desktop
  13/13 (shell, cabecera, fuentes, LUMA/DOUNO, ayuda) y binario
  desktop completo 76 pasados / 0 fallados / 16 ignorados (esos 16
  requieren FFmpeg/ffprobe externos). Windows/GPU/material real de
  Mau: NOT_MEASURED aquí.
