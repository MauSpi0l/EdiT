# RAW de cine — SDK propietarios no copiados (paquete 3)

Blackmagic RAW (`.braw`), RED R3D y Canon Cinema RAW Light
(`.crm`) se decodifican con el SDK propietario de cada
fabricante. EdiT **no copia, no redistribuye, no descarga y no
incluye** ningún SDK, biblioteca, cabecera ni muestra de estos
formatos:

| Formato | SDK | Licencia | Cómo lo declara la persona |
|---|---|---|---|
| Blackmagic RAW | Blackmagic RAW SDK | propietaria de Blackmagic Design (Developer License Agreement; ese acuerdo permite distribuir sus bibliotecas API en código objeto con el software licenciado, pero EdiT no ejerce esa vía: no las copia ni las redistribuye) | `EDIT_BRAW_SDK_DIR` = carpeta de su SDK instalado |
| RED R3D | RED R3D SDK | propietaria de RED Digital Cinema | `EDIT_R3D_SDK_DIR` |
| Canon Cinema RAW Light | Canon Cinema RAW Development SDK | propietaria de Canon Inc. | `EDIT_CANON_CRM_SDK_DIR` |

Qué hace EdiT hoy, declarado sin humo:

1. Reconoce el clip por contenido (contenedor y evidencia, nunca
   solo por extensión) y lo describe en lenguaje de editor.
2. Inventaría el SDK instalado por la persona en la carpeta
   declarada: nombre, tamaño y huella SHA-256 de cada biblioteca
   runtime esperada en su plataforma. No copia nada, no carga
   código propietario en el proceso de reconocimiento y no sigue
   la carpeta fuera de un nivel de subcarpetas del propio SDK.
3. Se abstiene de decodificar con código nombrado:
   `sdk_ausente` si no hay SDK declarado/presente, y
   `sdk_sin_puente_certificado` si está presente pero el puente
   contra ese SDK aún no se ha certificado en esa plataforma con
   el SDK real y material de cámara. Nunca se finge el cuadro ni
   se cae a otro motor en silencio.

Ruta de cierre: certificar cada puente por plataforma con el SDK
instalado por la persona (o, en el caso Blackmagic, valorar por
escrito ejercer la distribución de bibliotecas API que su
acuerdo permite, con sus avisos obligatorios). Hasta entonces,
la frontera es reconocimiento + inventario + abstención exacta.
Las marcas Blackmagic RAW, RED/R3D/REDCODE y Canon Cinema RAW
son de sus propietarios; EdiT no está afiliado ni respaldado por
ellos.
