# Fase6 — Preparación de certificación (sin hardware)

Todo lo certificable sin hardware quedó preparado sobre la base
fase5 (`6b63314`). Fase6 no añade capacidades: demuestra, con
insumos reales, lo que el código ya declara. Nada se declara
certificado sin parte medido con recibo sha256; lo que no llegue
es `NOT_MEASURED` con su insumo exacto, nunca maquillado.

Ruta general: `docs/FASE6-RUTA-CERTIFICACION.md`. Registro vivo
de puertas, juicio fail-closed y mediciones puras:
`crates/estabilidad/src/fase6.rs` (binario `fase6-cert`).
Recogida de evidencia en la máquina objetivo:
`scripts/Fase6-Certificacion.ps1` (Windows) y
`scripts/fase6-certificacion.sh` (Linux/macOS). Ambos dejan
`parte.jsonl` + `manifiesto.sha256` y con `-Exigir`/`--exigir`
fallan cerrados (exit 2) si queda algún `NOT_MEASURED`.

## Denominador

21 puertas en el registro. Sin hardware ni insumos:
**0/21 certificadas, 21/21 NOT_MEASURED**, cada una con insumo
exacto, comando y criterio en el parte de `fase6-cert`. Una
puerta solo pasa a `CERTIFICADO` con evidencia cuyo
`recibo_sha256` sea válido (64 hex) y cuyo criterio se cumpla;
con recibo y criterio incumplido es `NO_CUMPLE` medido; sin
recibo vuelve a `NOT_MEASURED` aunque se afirme el criterio.

## Cómo se ejecuta en cada máquina

### Windows físico (máquina de Mau)

1. Compilar en esa máquina:
   `cargo build --release -p douno-estabilidad --bin fase6-cert`
   y `cargo build --release -p douno-linear-render --features gpu --bin edit-gpu-cert`.
2. Foto real de shell y editor egui por workspace
   (Montaje/Edición/Color/Audio/Motion/VFX/3D/Exportación) en
   completo/compacto/mínimo: 24 PNG etiquetados con commit y
   resolución (nunca maqueta como captura).
3. `scripts\Fase6-Certificacion.ps1 -Capturas <dir>`: enumera
   GPU (WARP/basico no certifica), monitores, corre el harness
   GPU v2, plan de firma, Whisper y RAW declarados, y deja la
   evidencia con manifiesto sha256.
4. Detach/multimonitor: desacoplar un panel al segundo monitor,
   cerrar y reabrir; el estado debe restaurarse sin perder el
   journal. Registrar el resultado en el parte.
5. Instalación limpia (checklist abajo) y firma (abajo).

### macOS / Metal

1. Mismos binarios compilados en el Mac (`--features gpu` usa
   Metal vía wgpu); memoria unificada presupuestada desde
   `vm_stat`/`sysctl`, no VRAM separada.
2. `scripts/fase6-certificacion.sh`: detecta chip/memoria,
   corre harness y plan de firma/notarización.
3. Instalación limpia y Gatekeeper con firma válida, o
   `sin_firmar` declarado.

### GPU / HDR / 4K60 (harness v2 ya existente)

`edit-gpu-cert` (esquema v2) juzga por puertas: paridad
GPU↔CPU ≤1e-4, paso HDR PQ/HLG por el grafo ≤1e-5, latencia
4K60 con ≥120 cuadros medidos a 3840×2160 (p99 ≤16,67 ms,
descartados ≤1 %), VRAM asignada ≤75 % de la total leída.
`CERTIFICADO` exige todas las puertas CUMPLE; muestra corta o
resolución menor baja a `CERTIFICADO_PARCIAL`; sin GPU física
es `NOT_MEASURED` con causa. Monitor HDR físico y zero-copy
D3D11/DXGI se declaran aparte: solo cuentan demostrados con
EDID/presentador y contadores de copias en la máquina real.

## Checklist: instalación limpia

Validable con `fase6::validar_instalacion_limpia` (devuelve los
pasos que faltan, por nombre):

- [ ] `sin_instalacion_previa` — máquina o perfil sin EdiT.
- [ ] `sin_admin` — instala sin privilegios de administrador.
- [ ] `sin_descargas` — no descarga nada durante la instalación.
- [ ] `sin_tocar_path_global` — PATH global intacto.
- [ ] `hashes_contra_recibo` — ejecutables y `Cargo.lock`
      verificados contra `BUILD-RECEIPT.json` (la persona no
      teclea hashes: `scripts/Install-Studio.ps1` lo hace solo).
- [ ] `arranca` — el editor abre y crea/abre un proyecto demo.
- [ ] `reinstalar_no_sobrescribe` — reinstalar la misma versión
      se niega a sobrescribir.
- [ ] `desinstala_sin_residuos` — al borrar su carpeta no queda
      nada fuera de ella (salvo proyectos de la persona).

## Checklist: material real de Mau

Validable con `fase6::validar_material_real` (pasos +
porcentaje dentro/fuera que suma 100 + veredicto registrado).
Su material y su canción no se suben al repositorio.

- [ ] `import` — material real importado y reconocido.
- [ ] `organizacion` — bins/subclips/versiones usados de verdad.
- [ ] `montaje_al_ritmo` — escenas elegidas que acompañan la
      música, escala de corte (beat/compás/frase/sección)
      elegida por corte, progreso visual que se siente.
- [ ] `color` — color por plano dentro de EdiT.
- [ ] `audio_voz` — mezcla/voz dentro de EdiT.
- [ ] `motion_vfx_3d` — título/Motion/VFX/3D dentro de EdiT.
- [ ] `cola_entrega` — entrega por la cola nativa.
- [ ] `qc_redecodificado` — QC sobre el archivo re-decodificado.
- [ ] `preview_igual_export` — preview = export demostrado en
      ese material.
- [ ] `porcentaje_declarado_antes` — % dentro/fuera de EdiT
      declarado antes de entregar; todo lo usado fuera entra
      como capacidad propia o excepción declarada.
- [ ] `material_no_subido_al_repo`.
- [ ] Veredicto de Mau (ritmo/escenas) registrado literal.

## Voz: oído, WER y MOS (tres cosas distintas)

- **Oído de Mau (`voz_oido_ab`)**: muestras A/B cortas por
  voz/modo (R/rr mexicana, emociones centradas, graves/agudas
  en margen natural); su elección y correcciones quedan
  registradas. Ninguna métrica declara una voz natural antes
  que su oído.
- **WER/CER (`voz_wer`)**: `fase6::medir_wer` (o
  `corpus::medir_inteligibilidad` con manifiesto legal) sobre
  pares (referencia, hipótesis de transcripción humana o ASR
  declarado). Sale con denominador (pares y palabras) y el
  sesgo del transcriptor declarado. No es MOS ni naturalidad.
- **MOS (`voz_mos`)**: `fase6::agregar_mos` exige ≥5 oyentes
  distintos calificando 1–5 por muestra identificada por
  sha256; devuelve media, desviación e IC95. Con menos oyentes
  se niega a dar número: una persona es veredicto, no MOS.
- Corpus para voz propia: solo datos autorizados (p. ej. Common
  Voice español CC0 con revisión real); sin corpus legal no se
  entrena ni se promete calidad.

## Whisper español medido

Insumo: paquete de voz local instalado (`whisper-cli` + modelo
multilingüe) con el sha256 del modelo verificado, y audio
español con transcripción de referencia legal. Medición:
`fase6::medir_whisper(modelo, sha256, pares, audio_s, proceso_s)`
→ WER/CER con denominador + RTF (proceso/audio; <1 = más
rápido que tiempo real). Sin modelo identificado por hash la
puerta es `NOT_MEASURED`. Los scripts detectan el paquete vía
`EDIT_WHISPER_DIR` y registran nombre + sha256 del modelo.
Whisper es la excepción offline de borde ya decidida: EdiT
produce el texto desde el audio, la persona no lo aporta.

## RAW de cine: adaptador sin copiar SDK

Patrón ya existente en `crates/raw-frontera` (runtime): EdiT
define el protocolo `edit-raw` ABI 1 y lanza como proceso
aislado un helper construido por la persona —o el fabricante—
contra el SDK que instaló bajo su licencia. EdiT no copia, no
redistribuye y no descarga ningún SDK propietario.

| Formato | SDK (licencia del fabricante) | Variable del helper |
|---|---|---|
| Blackmagic RAW `.braw` | Blackmagic RAW SDK | `EDIT_RAW_RUNTIME_BRAW` |
| RED R3D `.R3D` | RED R3D SDK | `EDIT_RAW_RUNTIME_R3D` |
| Canon Cinema RAW Light `.crm` | Canon Cinema RAW Development SDK | `EDIT_RAW_RUNTIME_CRM` |

Certificación por formato: helper declarado + `capabilities`
con SDK identificado y ABI 1 + cuadro de material real
decodificado con paridad de color declarada + recibo.
`fase6::validar_adaptador_raw` nombra el faltante exacto en
cada caso; sin SDK/helper/material la puerta es
`NOT_MEASURED`, nunca imagen fingida. Alternativa declarada:
`EDIT_RAW_RUNTIME_DIR` con `edit-raw-braw/r3d/crm`.

## Firma fail-closed

- Windows: `scripts/Sign-Studio.ps1 -RequireSignature`.
  Claves fuera del repo: `EDIT_SIGN_CERT_THUMBPRINT` (almacén)
  o `EDIT_SIGN_PFX_PATH` + `EDIT_SIGN_PFX_PASSWORD` (entorno,
  nunca impreso). Tras firmar verifica
  `Get-AuthenticodeSignature = Valid`. Sin clave o sin
  signtool: con `-RequireSignature` falla cerrado; sin él
  declara `sin_firmar`. `-Plan` dice qué falta sin firmar nada.
- macOS: `scripts/sign-studio.sh --exigir <app>` (codesign
  Developer ID + hardened runtime + notarytool + staple +
  verificación). Sin identidad/herramientas falla cerrado con
  `--exigir`; sin él declara `sin_firmar`. `--plan` lista el
  faltante exacto.
- Espejo puro y testeado: `fase6::evaluar_firma`.

## Formatos frontera e intercambio

- Dolby Vision: RPU con crate `dolby_vision` (MIT, con
  avisos); material real para certificar lectura/aplicación.
  La certificación Dolby como tal no se declara sin Dolby.
- AAF/FCPXML/OTIO: dialectos reales exportados por
  Premiere/Final Cut/Resolve con versión declarada; ida y
  vuelta con informe de fidelidad por elemento, sin pérdida
  silenciosa.
- Codecs frontera: corpus por codec/cámara con procedencia;
  `scripts/certificacion-formatos.sh` + licencia de cada
  formato explicada en llano en el parte (qué se puede usar,
  bajo qué licencia y qué no se copia).

## Evidencia y cierre

Cada corrida en la máquina objetivo deja una carpeta con
`parte.jsonl`, los JSON del harness y `manifiesto.sha256`
(recibo de la evidencia). El cierre de fase6 exige, por
plataforma, partes `CERTIFICADO` (no parcial) con recibo en la
caché de evidencias, la matriz 1–15 actualizada apartado por
apartado con denominador, y la lista exacta de lo que siga
`NOT_MEASURED` con el insumo que falta. Puertas que no se
bajan: suite completa + ignoradas ejecutadas o abstención
nombrada, preview = export en el material certificado, ningún
porcentaje sin denominador ni medición sin recibo, sin
publicar ni borrar originales sin Mau.
