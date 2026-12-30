# Arquitectura de evolución profesional — 2026-12-30

Paquetes integrados sobre el cierre A–D, sin reconstrucción: cada pieza
profundiza motores existentes y entra con pruebas.

## Corrección CI Windows
- `a26ea6c`: la abstención VMAF depende del ffmpeg del sistema (libvmaf en
  Windows/Chocolatey) y `ejecutar_grafo` usa aritmética saturante tras el
  pánico detectado. Con ello Locked domain / windows-latest volvió a verde.

## Paquete 1 · IR unificado + timeline semántico (`02d1f2c`)
- IR tipado único (`ir` + `ir_optimizacion`) con hash de contenido y
  equivalencia preview/export verificable; presupuesto 4K60 16,67 ms.
- Timeline por intervalos racionales exactos, montaje semántico con
  puntuación explicable, edición por intención y ramas creativas sin
  duplicar proyecto; undo por eventos.

## Paquete 2 · Color cinematográfico + VFX nodal (`8c2ce8d`)
- Validación ACES/OCIO con ΔE2000 por etapa, presupuesto con abstención
  nombrada y equivalencia preview/export medida.
- VFX nodal tipado, tracking por correlación NCC con consenso de flujo
  piramidal e inpainting difusivo armónico reversible por parámetros.

## Paquete 3 · Motion/3D + motor web (`93072f5`)
- Foto → geometría editable y Gaussian Splatting multivista, superficies
  inferidas identificadas.
- Motor web DOM/SVG → IR → escena editable sin navegador, captura
  determinista; morphing por correspondencia de contornos/SDF/ARAP.

## Paquete 4 · UX Branch by Abstraction (`a1ef139`)
- Luma/DOUNO tras interfaz única, registro de capacidades por espacio con
  motivo de sitio y evaluación determinista de cambios de lugar
  (Fitts + frecuencia + errores − reaprendizaje, horizonte 50, umbral
  neto 60 s). 9 candidatos: mejorar acceso visible junto al timeline para
  cortar en el playhead (+907 s/50) y subtítulos (+539 s/50) conservando
  el sitio actual; no mover los otros 7. Nada aplicado en silencio:
  aplicar exige aprobación explícita.

## Evidencia
- Suite local integrada evolución: **1610 pasadas / 0 falladas / 82
  ignoradas** (Rust 1.95.0, `--locked -j 2`, exit 0), sobre la base
  1551/0/82 de A–D.

## Frontera honesta
- GPU física NVIDIA/AMD/Intel, HDR real y Windows/macOS físico:
  NOT_MEASURED hasta certificación en hardware.
- Gaussian Splatting y foto→geometría son reconstrucción determinista por
  señal, no evaluación idéntica a Blender.
