# Migración de pantallas reales — plan y criterios
Base dependiente 5c154f2 (PR #121). No integrar hasta certificar el padre y el candidato. Prioridad desktop Rust/egui; no cambios a la UI web en esta etapa.

| Pantalla existente | Zona / operación | Invariante | Prueba de salida |
|---|---|---|---|
| Sequence Studio | Biblioteca, inspector, monitor arriba; timeline ancho abajo | Un solo Workspace y journal; orden de handlers, busy, selección, frame, zoom, drag, atajos, undo/redo y exportación | Headless con fixture y corte + comprobación manual 900x600, 1280x760, 1920x1080; comparar revisión, intervalos, audio vinculado y captura antes/después |
| Inspector/mezclador Sequence | Instrumentos existentes, futura área inferior derecha | No duplicar mixer, no cambiar ganancias ni perfil; cambios revision-bound | Medición, escucha, separación e inserción; verificar undo y estado |
| Production Studio | Proyecto y medios izquierda, revisión central, ajustes y entrega derecha | V1 conserva copia, plan automático, preview, publicación con recibo | Abrir fixture, preparar plan, revisar, aplicar/descartar y exportar con pruebas actuales |
| Nodal Studio | Visor y grafo en centro, inspector derecho | Journal fijado por revisión/digest, grafo de prueba y guardado de copia, no mutación | Render antes/después y paridad RGB en ajustes idénticos; selección, cancelación, guarda copia |
| LUMA native-session | Ruta posterior separada, mismos tokens y navegación existente | IDs, RPC, CSP y journal intactos; no asumir paridad de funciones | LUMA CI, Playwright y capturas reales |

## Orden y control de riesgos
1. Sequence: implementación inicial de dos filas anidadas en egui 0.31.1; función de cálculo de altura, fallback compacto, mismo flujo de acciones. No alterar coordenadas temporales ni el algoritmo de drag.
2. Medir con capturas de ejecución real sobre el mismo fixture y tamaño, flag off/on. Registrar clip rects, accesibilidad por teclado, desplazamiento, ausencia de doble acción y revisión del journal. No usar mockup como evidencia. No usar snapshots para ocultar regresiones.
3. Extraer instrumentos reales al nuevo panel inferior sin duplicarlos; requiere verificar orden de evaluación y visibilidad de controles mientras hay tareas. Después migrar las otras pantallas una a una.
4. Cada pantalla: CI build/test/check, lint (registrar deuda anterior si existe), revisión de accesibilidad, evidencia antes/después y comparación de efectos sobre el journal. No fusionar si hay fallos o verificación necesaria ausente.

## Evidencia disponible
Esta intervención no ejecuta Rust local ni abre Windows. El candidato contiene pruebas para CI; confirmar su resultado antes de promocionar. La referencia es conceptual y el layout puede necesitar correcciones de geometría. No afirmar paridad visual ni de rendimiento.
