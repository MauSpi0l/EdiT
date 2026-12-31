# Formatos y rutas de certificación (consol3, 2026-12-30 noche)

Patrón RAW aplicado a todo lo que depende de fuera: pipeline listo,
detector + abstención nombrada + checklist ejecutable. Nada se finge:
lo no medido en hardware/programa/corpus/claves reales queda
`FALTA`/`NOT_MEASURED` con qué falta exactamente.

## AAF: de inventario CFB a semántica acotada verificable

`timeline_interchange::semantica_aaf` (vía `aaf-inventario`):
lector CFB completo y acotado (FAT/DIFAT extendido/miniFAT/árbol de
directorio/extracción de flujos, presupuestos y guarda de ciclos) +
modelo de objetos acotado (objeto = almacenamiento con CLSID = AUID
de clase y flujo `properties`; referencias fuertes y colecciones
vector/conjunto con índice). Detalla CompositionMob →
TimelineMobSlot (slot, edit rate racional, origen) → Sequence →
SourceClip (offset/duración/inicio de fuente/fuente MobID+slot/
datadef) y Filler, con tiempos en unidades de edición y segundos
racionales exactos. Transiciones, OperationGroup, esencia,
descriptores y diccionario abstienen nombrados conservando su
duración. **Certificación Avid no afirmada**: falta medir contra
Avid Media Composer real.

## FCPXML: escritor/lector ampliados con roundtrip probado

Modelo puro `ModeloFcpxml` → `escribir_fcpxml` → `leer_fcpxml`
(roundtrip probado en tests, y roundtrip interno antes de publicar
desde el journal): vídeo en spine/conectado (lane >0), diálogo/
música como audio conectado (lane <0, `audioRole`), huecos `gap`,
formatos/recursos/secuencia declarados, `enabled`, roles, tiempos
racionales exactos a cualquier fps racional, inventario
conserva/transforma/abstiene. Títulos/transiciones/efectos
abstienen nombrados. **Importación en Final Cut no certificada**:
falta importar en Final Cut real y reexportar comparando.

## RAW cine: adaptadores por marca con carga dinámica

`raw-frontera::sdk::AdaptadorSdk` (BRAW/R3D/Canon Cinema RAW):
detección por variable de entorno declarada por la persona,
inventario por hash sin copiar nada, y carga dinámica real
(dlopen/LoadLibrary) solo cuando el llamador lo pide, resolviendo
los símbolos de entrada verificados (BRAW:
`CreateBlackmagicRawFactoryInstance`; R3D/Canon: símbolo no
verificado aquí, abstención nombrada en vez de inventarlo). Sin
SDK: `sdk_ausente`. Con SDK cargado: el puente de decodificación
sigue sin certificar hasta medirlo con SDK y material reales.
RAW foto sigue con rawler LGPL-2.1 aislado en su crate.

## Códecs frontera

VC-1/DVCPRO HD/DTS/TrueHD/HE-AAC: reconocidos y nombrados en
`media-io::camara` con su razón de derechos/conformidad. Cierre:
licencia verificada + corpus de conformidad medido, o SDK
autorizado del dueño con el mismo patrón que RAW cine.

## EdiT Voice: pipeline listo para corpus real

`gen-audio::pipeline_voz`: ingesta WAV (PCM16/24, float32) con
SHA-256 verificado contra el manifiesto de corpus autorizado
(licencia/consentimiento por entrada), alineación monotónica
fonema-audio por DP con confianza, entrenamiento base real
(duración/energía por fonema, F0 mediano) solo con entradas que
verifican, pesos INT8/INT4 por campo con huella de corpus
(carga sin huella válida = abstención), síntesis por formantes
con duraciones aprendidas y latencia medida; inteligibilidad
WER/CER con pares legales. El modelo neuronal 15–40 M sigue
absteniendo hasta corpus autorizado suficiente + cómputo
declarado (`corpus::plan_entrenamiento`). Formantes mientras tanto.

## Instalador firmado: pipeline listo para claves

- Windows: `scripts/Sign-Studio.ps1` (signtool, timestamp,
  verificación Authenticode; claves por entorno
  `EDIT_SIGN_CERT_THUMBPRINT` o PFX, nunca en repo).
  `Install-Studio.ps1 -RequireSignature` falla cerrado sin firma
  válida; sin la bandera declara «sin firmar».
- macOS: `scripts/sign-studio.sh` (codesign hardened runtime +
  notarytool + staple + verificación; `--exigir` falla cerrado).

## GPU / zero-copy / 4K60 / HDR: harness reproducible

`scripts/certificacion-gpu.sh` detecta adaptador/API/EDID reales
de la máquina, corre el banco 4K60 existente (p50/p95/p99,
checksum) y emite el parte; GPU/zero-copy/HDR solo `MEDIDO` con
hardware presente. Criterios: paridad GPU/CPU ≤1e-5, p99 4K
≤16,667 ms, cero copias no contadas, VRAM estable, PQ/HLG medido.

## Checklist ejecutable

```sh
scripts/certificacion-formatos.sh           # estado por ruta
scripts/certificacion-formatos.sh --exigir  # fallo cerrado (exit 2)
douno-studio certificacion-formatos         # la misma verdad en JSON
```
