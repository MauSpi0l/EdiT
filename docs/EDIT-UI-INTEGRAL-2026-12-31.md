# EdiT · Evolución integral UI/UX — 2026-12-31

Dirección de Mau: minimalismo funcional, modernismo suizo, diseño
editorial, brutalismo moderado y precisión tecnológica.
Müller-Brockmann, Tschichold, Vignelli, Rams y Norman como sistema
de decisiones, no como citas decorativas.

## Auditoría previa (superficies y componentes)

- GUI egui/eframe 0.31.1: cabecera por rubros, panel izquierdo,
  visor Programa/Origen, inspector contextual, timeline, Entrega,
  ventanas Ayuda/Controles/Grafo creativo y nodal separado.
- Ya existían y se conservaron: paleta Ink/Paper/Signal, grafito
  neutro, contraste ≥4.5 con tests, componentes por rol, iconos
  monolineales, inspector contextual con recomendada, Ayuda F1,
  journal reversible, mezcla/cues en journal y catálogo accionable.
- Hueco central: LUMA/DOUNO conmutaba, pero apenas cambiaba la
  superficie. LUMA no adelgazaba decisiones ni DOUNO densificaba
  de forma sistemática; faltaba flujo intención→resultado→revertir
  siempre visible y medición de interacción en la propia banda.
- Huecos HCI: sin AccessKit en eframe, foco de ventanas débil,
  movimiento reducido solo por variable de entorno, redo sin
  Ctrl+Mayús+Z y motivos de deshabilitado escasos.

## Sistema implementado

### Retícula, tipografía y color

- Retícula adaptable de 12 columnas (`ui/system.rs::ancho_columnas`)
  y escala espacial exacta 4/8/16/24/32/48/64.
- Jerarquía editorial: título, encabezado, cuerpo, etiqueta en
  mayúsculas espaciadas y cifras tabulares para cuadro/revisión.
- Paleta semántica: Ink `#142821`, Paper `#F5F5ED`, Signal Blue
  `#424AF2` acción principal, Signal Lime `#CCFA68` creativo/
  disponible, Coral `#FF755E` advertencias, Lilac `#D9CBFA`
  composición. Superficies grafito neutras; monitores neutros.
- Iconografía lineal uniforme por rubro y estado; radios 0–4,
  bordes mínimos, sin degradados ni tarjetas acumuladas.

### Componentes y arquitectura visual

- Nuevo `crates/studio-runtime/src/ui/system.rs`: perfiles de
  espacio, flujo editorial, banda de contexto, intenciones,
  Bézier funcional, presupuesto de acciones y RSS opcional.
- La banda devuelve intenciones; no posee documento ni comandos.
  El journal sigue siendo la única autoridad editorial.
- Agrupación semántica estable: identidad/propósito, flujo/feedback,
  contexto exacto y acciones reversibles siempre en el mismo sitio
  (memoria espacial, Gestalt por proximidad/continuidad).

### LUMA y DOUNO

- **LUMA**: asistido e intuitivo. Cinco decisiones visibles,
  objetivos de 40 px, más aire, intención y siguiente paso en
  lenguaje llano, biblioteca reducida a Medios/Efectos e inspector
  esencial sin Máscara/Todo. Divulgación progresiva real.
- **DOUNO**: estación profesional densa. Doce decisiones visibles,
  objetivos de 32 px, feedback exacto, revisión/cuadro tabulares,
  latencia UI p50/p95, biblioteca e inspector completos y toggle
  de movimiento reducido en la app.
- Ambos comparten proyecto, selección, cursor, página, formularios
  e historial. Conmutar no crea copia ni pierde estado.
  Arranque opcional: `EDIT_UI_ESPACIO=douno`.

### Flujo, feedback y reversibilidad

- Flujo continuo derivado del estado real:
  Explorar → Seleccionar → Editar → Comprobar → Exportar.
- La banda dice dónde estás, qué se modifica, revisión y cuadro.
- Deshacer/Rehacer siempre visibles con estado real del journal;
  Ctrl+Z, Ctrl+Y y Ctrl+Mayús+Z.
- Acción primaria contextual: Importar, Montaje, Comprobar o
  Entregar según el paso. Ayuda F1 y Esc cierra ventanas.

### Movimiento, teclado y accesibilidad

- Bézier funcional sin rebote para comunicar cambio de estado;
  resortes existentes en rubros/espacio; movimiento reducido con
  resultado final equivalente y toggle en DOUNO sin reiniciar.
- Alt+1..5 rubros en orden espacial fijo; Ctrl+Mayús+L conmuta
  LUMA/DOUNO; F1 Ayuda; foco visible 2 px; contraste ≥4.5.
- Frontera honesta: AccessKit no está en las features actuales de
  eframe; sin lector de pantalla la GUI sigue limitada. No se
  afirma accesibilidad completa.

### HCI

- Hick: LUMA limita decisiones simultáneas y revela por selección.
- Fitts: objetivos LUMA 40 px; acción primaria contextual grande.
- Gestalt: proximidad, continuidad del flujo y un solo acento activo.
- Reconocimiento: nombres llanos, iconos y estados; memoria
  espacial: controles recurrentes no cambian de sitio al conmutar.

## Medición

- Latencia de interacción: anillo de 120 muestras del update UI,
  p50/p95 visible en DOUNO. No mide GPU ni FPS físicos.
- RAM: RSS del proceso cuando `/proc/self/status` lo expone;
  en captura externa se registra VmRSS/VmHWM. Sin dato: NOT_MEASURED.
- Acciones por tarea: importar 2, cortar 2, deshacer 1,
  cambiar espacio 1, ayuda 1, exportar 3. Presupuesto visible,
  no tiempo humano prometido.
- Estabilidad/fluidez: tests dirigidos del binario desktop y
  capturas reales LUMA/DOUNO en Linux headless con demo.
  Windows/GPU/material real siguen NOT_MEASURED.

## Conservación

Motores nativos, procesamiento audiovisual, arquitectura local,
operaciones reversibles y capacidades previas intactos. Cambios
solo de presentación/interacción y divulgación; ningún token o
perfil toca journal, preview ni export.
