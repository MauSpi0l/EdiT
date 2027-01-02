# Fuentes propias de EdiT

## Investigación (2027-01-01)

- **Outfit** (Smartsheet Inc / Rodrigo Fuenzalida, geométrica de marca,
  variable 100–900) y **Inter** (Rasmus Andersson, humanista de
  pantalla) son **SIL Open Font License 1.1**: se pueden usar,
  empaquetar, modificar y redistribuir con su licencia y aviso de
  copyright; no se puede vender el archivo de fuente solo.
- Mau pidió crear unas propias en base a esas. Decisión: **no copiar
  glifos ni archivos** de Outfit/Inter. Se toman las ideas métricas
  públicas —geométrica de círculos plenos para identidad, x alta y
  aperturas abiertas para controles, cifras tabulares— y cada letra
  se dibuja desde un esqueleto original parametrizado en
  `generar_fuentes_edit.py` (reproducible, sin red).

## Familias

| Familia | Uso | Pesos | Métricas |
|---|---|---|---|
| EdiT Geo | identidad, encabezados, workspaces | Medium 500, Bold 700 | cap 700, x 500, avance ancho |
| EdiT UI | controles, parámetros, texto | Regular 400, SemiBold 600, Bold 700 | cap 700, x 532, cifras tabulares |
| EdiT Mono | timecodes, LUFS, mediciones | Regular 400, Bold 700 | avance fijo 600, cero con punto |

Juego: latino completo con español (áéíóúüñ¡¿ç), cifras, puntuación
y símbolos de interfaz (◆●○■▶✓✕→±×÷°•). Fuera de ese juego,
Outfit/Inter del sistema o el fallback de egui respaldan el glifo.

## Empaque

- Shell HTML: `@font-face` relativo a `fonts/*.woff2` (file:// y
  puente `/fonts/`), stacks `--f-d/--f-ui/--f-m` con las propias
  primero.
- Puente Rust: sirve este directorio por defecto en `/fonts/`
  (`EDIT_UI_FONT_DIR`/`--font-dir` lo sustituye), estado en
  `GET /api/fonts`. Sin directorio, sirve las woff2 propias
  embebidas como texto base64 en `puente-rust/src/fonts_b64/`
  (el snapshot de subida es UTF-8; el binario no viaja).
- Escritorio egui: TTF propias embebidas como texto base64 en
  `crates/studio-runtime/assets/fonts/*.ttf.b64` (Geo Bold, UI
  Regular, Mono Regular + OFL.txt), decodificadas al instalar.
- Los binarios .ttf/.woff2 no se versionan: se regeneran con
  `generar_fuentes_edit.py` para empaquetado file://.

Licencia de las fuentes propias: `OFL.txt` (SIL OFL 1.1,
Copyright 2027 The EdiT Project Authors — MauChrys). Como toda OFL:
úsalas y redistribúyelas con la licencia; no vendas el archivo solo.

Regenerar: `python3 generar_fuentes_edit.py` (fontTools + brotli).
Verificar: `python3 test_fuentes_edit.py`.
