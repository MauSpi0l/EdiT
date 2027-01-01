# Fuentes UI empaquetadas (Outfit / Inter)

Directorio de empaquetado de la tipografía de EdiT. Aquí van los
archivos OFL de **Outfit** (títulos/marca) e **Inter** (cuerpo),
junto a su licencia, y el puente y el escritorio los cargan solos:

- Puente/shell: sin `EDIT_UI_FONT_DIR`/`--font-dir`, el puente sirve
  este directorio en `/fonts/<archivo>` y la shell inyecta
  `@font-face` locales desde `GET /api/fonts` (sin nube).
- Escritorio (egui): `directorios_fuentes()` busca primero
  `EDIT_UI_FONT_DIR`, luego `assets/fonts` junto al ejecutable o al
  cwd, y después las fuentes del sistema.
- Si faltan archivos, el fallback del sistema se declara en
  `GET /api/fonts` (`fallback:true`, `faltantes:[...]`), nunca en
  silencio.

## Qué dejar aquí

```
assets/fonts/
  Outfit.woff2        (o Outfit-*.ttf/.otf para egui)
  Inter.woff2         (o Inter-*.ttf/.otf)
  JetBrainsMono.woff2 (opcional, mono de medición)
  LICENSE-OFL.txt     (licencia SIL OFL 1.1 de las fuentes)
```

Outfit e Inter se distribuyen bajo SIL Open Font License 1.1, que
permite empaquetarlas con la licencia incluida. No se descargan
automáticamente: los archivos se obtienen de su distribución
oficial y se dejan aquí con su licencia.

## Verificación

```bash
python3 scripts/verificar-fuentes-ui.py            # este directorio
python3 scripts/verificar-fuentes-ui.py --dir DIR  # otro directorio
python3 scripts/verificar-fuentes-ui.py --instalar-desde DIR
```

Sale `0` si Outfit+Inter+licencia OFL están y los archivos son
fuentes válidas (magic wOF2/wOFF/TTF/OTF), `2` si faltan (fallback
declarado) y `1` si hay archivos inválidos o sin licencia.
`--instalar-desde` copia solo fuentes permitidas + licencia desde un
directorio que ya las trae con su OFL; sin licencia no copia nada.
