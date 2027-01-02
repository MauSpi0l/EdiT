# Fase6 — Ruta de certificación física y material real

Preparada en fase5 para ejecutarse automática tras fase4→fase5.
Fase6 no es código nuevo de capacidades: es demostrar, con
insumos reales, lo que el código ya declara. Nada se declara
certificado sin parte medido con recibo; lo que no llegue se
declara `NOT_MEASURED` con su insumo exacto, nunca se maquilla.

## Orden de ejecución

1. **Integración previa**: aplicar el parche de contrato de
   `docs/FASE5-INTEGRACION.md` sobre el head final de fase4,
   retirar la excepción `PENDIENTES_CONTRATO_FASE5`, suite
   completa verde y CI del PR en verde. Sin esto, fase6 no
   certifica sobre una base divergente.
2. **Windows físico** (máquina de Mau): foto real de la shell y
   del editor egui por workspace (Montaje/Edición/Color/Audio/
   Motion/VFX/3D/Exportación) en completo/compacto/mínimo;
   detach/multimonitor real; instalador firmado con claves
   reales; harness GPU v2 (`edit-gpu-cert --features gpu`):
   4K60 p95/p99 ≤16,67 ms, VRAM ≤75 %, paridad ≤1e-4, HDR
   ≤1e-5, zero-copy D3D11/DXGI demostrado o abstención nombrada.
3. **macOS/Metal** si hay máquina: mismo harness, NEON/Metal,
   memoria disponible y validación física Metal.
4. **Material real de Mau**: edición completa dentro de EdiT
   (import→organización→montaje al ritmo→color→audio/voz→
   Motion/VFX/3D→cola de entrega→QC re-decodificado) con su
   veredicto de ritmo/escenas registrado; porcentaje dentro/
   fuera de EdiT declarado antes de entregar.
5. **Voz**: oído de Mau sobre el catálogo (R/rr mexicana,
   emociones centradas, graves/agudas) con muestras A/B;
   WER/MOS medidos; corpus autorizado si se entrena voz propia;
   Whisper español medido con modelo descargado.
6. **Formatos frontera con insumo**: RAW de cine con SDK del
   fabricante + material, Dolby Vision con material, AAF/
   FCPXML/OTIO con dialectos reales, codecs frontera con corpus
   y licencias por formato explicadas en llano.
7. **Cierre**: partes `CERTIFICADO` (no parcial) con
   `recibo_sha256` por plataforma en la caché de evidencias,
   matriz 1–15 actualizada apartado por apartado con
   denominador, y lista exacta de lo que siga `NOT_MEASURED`
   con el insumo que falta y cómo se certifica al llegar.

## Puertas (no se bajan)

- Suite completa + ignoradas ejecutadas o abstención nombrada.
- Preview = export demostrado en el material certificado.
- Ningún porcentaje sin denominador ni medición sin recibo.
- Sin publicar ni borrar originales sin Mau; sin subir su
  material/canción al repositorio.
