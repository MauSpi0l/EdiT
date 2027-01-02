# Noche 6 · Motores conectados sobre material real (2026-12-29)

Integración de `noche6/motores` (8 commits sobre `d089313`) en
`feat/integracion-final-141` por fast-forward, sin conflictos.

## Qué cerró

- `ec88ff2` — `corrientes-medir` ya no se abstiene en HEVC+AAC negando su
  pista de audio: la sonda propaga el probe nativo completo.
- `b744f5e` — Preset vertical 720×1280 sin upscale en el catálogo de
  entrega (el material vertical de cámara ya no se abstiene por geometría).
- `29d9e49` — Beats y frases reales en corrientes: transitorios, tempo y
  programación dinámica de cortes.
- `5b33238` — Journal multi-clip HEVC + encoder propio de principio a fin
  (`entrega-propia`), con E2E propio.
- `2c4c4f3` — Humo/título difuso Motion journalado con capas difusas
  deterministas.
- `2e377df` — Color por plano en la entrega propia y jerarquía de ritmo
  con secciones.
- `5501f7a`, `3bbfebf` — Ajustes de pruebas E2E/CLI a las capacidades ya
  compuestas (balance por tramo, catálogo de 5 presets).

## Validación

Suite completa serializada en la rama integrada:
`cargo test --workspace --locked -- --test-threads=1`, Rust 1.95.0,
un solo `CARGO_TARGET_DIR` compartido:
**1314 pasadas / 0 falladas / 80 ignoradas**, exit 0.
Sin límites bajados y sin correcciones adicionales: la integración
fast-forward pasó tal cual.

## Frontera honesta

Probado en suite (material sintético determinista + E2E HEVC propio).
Pendiente de certificación: material real completo re-entregado sin
excepción, Windows/GPU físico, corpus de cámaras y hablantes reales.
El parte completo de la noche vive fuera del repo, en los informes de
auditoría del proyecto.
