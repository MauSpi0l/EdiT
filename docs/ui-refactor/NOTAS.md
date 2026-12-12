# Notas de UI — Fase 1

Mapa de zonas aprobado el 12-12-2026. Prioridad escritorio nativo; ámbar #F2B134. Se conserva la ruta LUMA sin cambios hasta su fase correspondiente.

- Opt-in explícito EDIT_UI_RESTYLE=1, leído una vez por proceso; ausente o cualquier otro valor conserva la UI anterior. No modifica preferencias, journal, estado editorial ni API. Para alternar, reiniciar el proceso. Nodal Studio hereda la variable de entorno si se abre desde Studio.
- Paleta central en crates/studio-runtime/src/ui/theme.rs. eframe/egui existente: no instalar fuentes ni iconos. Se usa la tipografía proporcional disponible y se conserva monospace. La escala completa de radios, espaciados y colores de datos queda como tokens; todavía no cambia el layout ni se recolorean scopes, imágenes, diagnósticos o pistas no seleccionadas.
- Se aplica una vez durante creación del contexto. No se añaden bucles de animación ni repaint; 140 ms es el parámetro de animación incorporado de egui, no una nueva animación de todos los controles. Accesibilidad completa, contraste de foco, movimiento reducido y captura Windows pendientes de fases posteriores.
- Mapa de componentes en esta fase: Visuals::dark + colores locales -> tema opt-in central; encabezados Studio/Sequence y selección de timeline -> accent(); Nodal -> mismo tema al crear contexto. Los demás componentes conservan identidad y API.
- Pruebas nuevas: flag estricto, no-op legacy, tokens aplicados y contraste matemático de pares de texto. Se incluyen en el filtro desktop_sequence del workflow editorial. Revisión visual manual pendiente. No confundir contraste de tokens con auditoría WCAG completa.
