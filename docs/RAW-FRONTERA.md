# RAW foto y RAW de cine — frontera (paquete 3)

## Qué entra en el editor

- **RAW foto**: Canon CR2/CR3, Nikon NEF, Sony ARW, Fujifilm RAF
  (Bayer y X-Trans), Panasonic RW2 y DNG. Se reconoce por
  contenido, se decodifica el contenedor en la frontera aislada
  `crates/raw-frontera` y el demosaic es propio: Bayer
  Malvar-He-Cutler 5×5, X-Trans ponderado por distancia 7×7
  (declarado), lineal RGB y monocromo declarado. Niveles
  negro/blanco, balance de blancos, recorte activo/recomendado y
  orientación EXIF se aplican en casa. Salida: RGB16 lineal de
  cámara con QC medido (saturados, negros, medias, huella) e
  inventario firmado (conserva/transforma/abstiene). La superficie
  del editor (probe, gris, RGB, proxy) trabaja sobre sRGB
  declarado desde ese RGB16; importar la foto queda journalado
  como clase `raw_frontera` con motivos, digest y undo/redo
  exactos, sin hornear píxeles ni tocar el original.
- **RAW de cine**: Blackmagic RAW, RED R3D y Canon Cinema RAW
  Light se reconocen por contenido (BRAW: contenedor wide+mdat
  con cabecera bmdf/códec br**; R3D: átomo RED1/RED2; CRM:
  contenedor crx con CNCV CanonCRM, distinto del CR3 foto). La
  decodificación exige el SDK propietario instalado por la
  persona (`EDIT_BRAW_SDK_DIR`, `EDIT_R3D_SDK_DIR`,
  `EDIT_CANON_CRM_SDK_DIR`); EdiT lo inventaría por huella sin
  copiar ni redistribuir nada y se abstiene nombrando el estado
  (`sdk_ausente` / `sdk_sin_puente_certificado`). Ver
  `third_party/raw-video-sdk/NOTICE.md`.

## Licencias exactas

- rawler 0.8.0 (contenedor RAW foto, solo dentro de
  `crates/raw-frontera/src/puente_rawler.rs`): **LGPL-2.1**.
  Aviso, texto literal, pin, checksum y vía de reenlace en
  `third_party/rawler/NOTICE.md`. Ningún tipo de rawler cruza la
  frontera y no se ha copiado su código.
- LibRaw: **no incorporado**. Doble licencia LGPL-2.1 o CDDL-1.0
  a elegir, C++, packs de demosaic GPL separados; no aporta
  sobre rawler en estos formatos. Solo entraría si un formato
  futuro lo exigiera, por esta frontera y eligiendo licencia por
  escrito.
- SDK de cine: propietarios de Blackmagic Design, RED Digital
  Cinema y Canon Inc.; no copiados ni redistribuidos.
- Código propio de la frontera: MIT OR Apache-2.0.

## Abstenciones nombradas (modos nuevos y límites)

`modo_no_cubierto` (cámara/modo fuera de la base medida, con
marca, modelo y modo en el motivo: C-RAW, NEF HE/HE*, ARW/RAF
comprimidos de modelos nuevos…), `patron_no_cubierto` (Quad
Bayer, RGBE/CYGM, patrón sin verde en diagonal),
`sensor_rotado` (Fuji 45°), `contenedor_no_legible`,
`geometria_invalida`, `frontera_no_compilada`, `sdk_ausente`,
`sdk_sin_puente_certificado`. Nunca se usa la vista previa
incrustada en silencio ni se cae a FFmpeg como si fuera el motor
propio: en `auto`, salir de casa es excepción declarada.

## Límites declarados

- La matriz de color de cámara a espacio de trabajo aún no se
  aplica: el RGB16 es lineal de cámara y el inventario lo dice.
- Sin reducción de ruido ni enfoque de captura silenciosos.
- X-Trans ponderado es calidad declarada menor que un demosaic
  X-Trans dedicado; se mide antes de prometer más.
- El puente de decodificación de cada SDK de cine se certifica
  por plataforma con el SDK real y material de cámara; hoy la
  frontera de cine es reconocimiento + inventario + abstención.
- Sin IA, sin red, sin compras. Reconocer lee cabeza y cola
  acotadas (512 KiB); decodificar foto lee el archivo.

## Superficie

- Catálogo del panel: fila `raw_frontera` e inventario `raw`
  derivado del contrato (formatos, modos, licencias).
- CLI: `raw-inspeccionar SOURCE`, `raw-op ID SOURCE`,
  `panel-op` con clase `raw_frontera`.
- Backend oculto: la persona ve foto, cámara, demosaic y
  calidad; el nombre del decodificador de contenedor solo vive
  en el detalle técnico del inventario y en `third_party/`.
