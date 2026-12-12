# E11 · Integración editorial y color

Se integraron los árboles de #77 (2546b922), #79 (07f440ce) y #80 (c58b2cdc). La resolución de commands.rs conserva la validación de la escena al cambiar la frecuencia y añade Splice como transacción independiente. La corrección de C6 aplica señalización Rec.709 limitada desde el filtro hasta el contenedor y mantiene la comprobación final. El flujo CE2 ejecuta el corpus digital también al abrir o actualizar la solicitud de integración.

## Resultados locales Linux x86_64, Rust 1.85.0

- Studio integrado con E11. Biblioteca 120 pruebas, comandos 27 con pruebas opcionales incluidas, interfaz sin pantalla 4 y medios nativos 1. Todas aprobadas. Se usó un directorio de compilación aislado tras detectar artefactos antiguos entre ramas.
- Color Studio y exportación de mezcla con metadatos. Se reprodujeron con éxito las pruebas color_studio_visual_roundtrip y multitrack_visual_and_audio_proof en la integración de color con E10. La segunda también pasó con E11. La primera pasó además en la reparación aislada de C6.
- En la rama CE2 con la corrección pasaron 75 pruebas de color y 275 del renderizador. Se omitió el benchmark opcional de rendimiento de scopes a 1080p.
- El [informe digital](evidence/ce2-2546b92-linux-cpu.json) corresponde exactamente a #77 antes de integrar. En nueve secuencias sintéticas, el mayor P99 escalado por caso fue 1.602 × 10⁻⁷ redondeado hacia arriba. No es una medición de hardware HDR, un perfil de cámara ni una comparación humana. El flujo de integración debe generar evidencia propia para su SHA.

## Pendientes

Esperar resultados de Windows, Linux, Vulkan de software y rutas nativas para este candidato. El control de reproducción física requiere pantalla HDR, temporización de presentación y captura de audio en hardware identificado. Ninguna prueba sin pantalla sustituye este requisito. El [mapa E12–E21](EDITORIAL-E5-E11.md) conserva los pendientes, incluyendo el ensayo emparejado con Premiere.
