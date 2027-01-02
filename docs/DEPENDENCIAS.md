# Dependencias: inventario y decisión por dependencia

Medido el 2026-12-28 (cuarta ola) sobre `feat/geodesica-noche-1`.
`Cargo.lock`: 429 paquetes. Todas las dependencias directas están
fijadas con `=` (versión exacta) o por revisión git: nada flota.
Decisión de la noche: **no se actualiza ninguna** — sin CI Windows ni
material real, subir versiones a ciegas rompería `--locked` y la
evidencia acumulada sin aporte demostrado. Este documento deja el
orden y el criterio para hacerlo una a una cuando haya CI.

## Directas del workspace

| Dependencia | Versión | Dónde | Decisión |
|---|---|---|---|
| serde | =1.0.228 | todo el workspace | Mantener. Superficie estable; subir solo con changelog que aporte y suite verde. |
| serde_json | =1.0.145 | workspace, `float_roundtrip` en style-reference | Mantener. La ida/vuelta f64 exacta del perfil depende de la feature: cualquier subida exige re-verificar digest del perfil. |
| sha2 | =0.10.9 | media-io, corrientes | Mantener. Digest de aprobación/perfil: cambio exige vectores conocidos verdes. |
| toml | =0.8.23 | workspace | Mantener. Carga de proyecto con tope de tamaño ya aplicada encima. |
| memmap2 | =0.9.12 | media-io | Mantener. Revisar advisories al subir; uso acotado a lectura mapeada. |
| kurbo | =0.11.3 | motion-graphics | Mantener. Geometría de títulos; subir con pruebas de keyframes verdes. |
| rustybuzz / ttf-parser | =0.20.1 / =0.25.1 | motion-graphics | Mantener en pareja: shaping de texto; subir juntas y re-medir títulos. |
| unicode-bidi / unicode-script | =0.3.18 / =0.5.7 | motion-graphics | Mantener. Acompañan a rustybuzz. |
| same-file | =1.0.6 | utilidades | Mantener. |
| getrandom | =0.4.4 | utilidades | Mantener. Nada esencial depende de aleatoriedad (determinismo). |

## Opcionales por feature (fuera del camino por defecto)

| Dependencia | Versión | Feature | Decisión |
|---|---|---|---|
| eframe | =0.31.1 | desktop | Mantener hasta CI Windows: la GUI no se certifica en esta VM; subir eframe sin probar la superficie desktop es riesgo sin evidencia. Primera candidata tras CI verde, una a una. |
| wgpu | =0.19.4 | gpu | Mantener hasta GPU físico/CI. Es la más atrasada del árbol; su subida es proyecto propio con paridad preview/export medida, no un bump. |
| cpal | =0.15.3 | native-audio | Mantener hasta audio físico Windows. |
| windows / windows-sys | =0.58.0 / =0.59.0 | native-mf / desktop | Mantener hasta CI Windows MSVC; subir junto con la certificación Windows. |
| ort | =2.0.0-rc.10 | provider semántico (fuera del workspace esencial) | Fuera de lo esencial por doctrina (IA opcional etiquetada). No entra en la distribución base; no se actualiza en la cadena principal. |

## Git fijadas por revisión

`craft-libs` (storytold) rev `3509e578…`: craft-audio, craft-frame,
craft-media, craft-media-source, craft-time, craft-video, en
`tools/craft-media-bridge` y providers. Decisión: mantener la
revisión exacta; es el puente de media nativa en cuarentena (WP11),
no bloquea el producto con FFmpeg declarado. Subir de revisión exige
re-correr la calificación de media nativa completa.

`craft-libs` rev `cdc0c31a0585ae0f2d9fe5b9409499134720c44f`
(FilmCraft 0.21.1, pin `ac0624e`): craft-media/craft-video/
craft-audio en `douno-media-io` para material de cámara, MIT OR
Apache-2.0, sin symphonia (MPL-2.0 fuera por feature
`decode-native`). Adoptado 2026-12-28 con autorización de Mau y
conformidad medida contra FFmpeg (H.264/HEVC bit-exactos 8/10-bit
4:2:0 y 4:2:2, ProRes ±1 LSB, AAC-LC, MKV/MXF); avisos en
`third_party/filmcraft/`. Subir de revisión exige re-medir la tabla
de conformidad completa.

## Criterio para subir (cuando haya CI)

1. Una dependencia por commit, con la suite completa y el conteo
   exacto antes/después; `--locked` siempre verde.
2. Orden: primero las de superficie estable (serde, toml, sha2),
   después texto (rustybuzz+ttf-parser+unicode), al final las de
   plataforma (eframe, wgpu, cpal, windows) con CI Windows y
   hardware en la puerta.
3. Ninguna subida entra si exige red en tiempo de ejecución, cuenta
   o modelos: independencia de la Corriente Geodésica.
4. Cada subida declara qué aporta (corrección, seguridad,
   rendimiento medido); «es más nueva» no es aporte suficiente.
