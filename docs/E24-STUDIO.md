# E24 · Estudio integrado

En Secuencia, abre Atajos para ver los controles. Las flechas izquierda y derecha avanzan un cuadro en cada dirección. Arriba y abajo buscan cortes. Inicio y Fin van a los extremos. Ctrl + Mayús + K corta las pistas elegibles con diálogo vinculado. Ctrl + Z deshace y Ctrl + Y rehace. Estos atajos se suspenden al editar texto.

En el mezclador selecciona Inicio y Fin. Separar por sonido exporta cuatro componentes espectrales de hasta 30 minutos. Reducir reverberación exporta diálogo y residuo de hasta 30 segundos con intensidad media. Cada operación crea una carpeta al lado del proyecto, conserva la mezcla original y utiliza la revisión abierta. Son copias para revisar, sin reinserción automática ni identificación garantizada de instrumentos.

## Decisiones de integración

- Base #117 (incluye #116 y main f7e3d28). Segundo padre #99, con E13, E14, E15 y reparación del instalador. Conservar evaluación estéreo de #117 y la ruta de borrador HDR. Recuperar de #103 únicamente controles y pruebas compatibles. No incluir las ramas de identidad #82–84 y #100.
- Auditoría de 117 cabeceras anterior a este PR. 78 ancestros de main. Se cerraron #2–5, #38 y #72–77 tras verificar las cabeceras. El propio #116 y otros 19 abiertos se encuentran en #117. Mantener historia y ramas hasta validar integración.
- #16 y #53 coinciden por contenido. #54 conserva motor y benchmark y la validación temporal en el compositor. #28 conserva paralelismo pero ahora usa reloj racional y planificación adaptativa. No volver a muestras fijas por cuadro. #6 no aporta diferencia desde el ancestro común.
- Requerir validación de Windows, Linux, salida gráfica a resolución completa, color, audio y pruebas físicas antes de certificar las respectivas capacidades. Mantener MOT17 en evaluación separada. La cobertura estéreo no se extrapola a material arbitrario.
