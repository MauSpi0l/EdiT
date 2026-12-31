#!/usr/bin/env bash
# Checklist ejecutable de rutas de certificación (consol3 formatos).
# Detector + abstención nombrada por ruta: dice qué hay y qué falta
# en ESTE entorno, nunca finge éxito. No imprime valores de secretos,
# solo si las variables de claves/SDK están declaradas.
#
# Uso: scripts/certificacion-formatos.sh [--exigir]
#   --exigir  sale 2 si alguna ruta queda FALTA/NOT_MEASURED
#             (fallo cerrado para pipelines de release).
set -uo pipefail
cd "$(dirname "$0")/.."

EXIGIR=0
[ "${1:-}" = "--exigir" ] && EXIGIR=1
FALTAN=0
ABSTIENEN=0

fila() { # estado ruta detalle que_falta
  printf '%s|%s|%s|%s\n' "$1" "$2" "$3" "$4"
  case "$1" in
    FALTA|NOT_MEASURED) FALTAN=$((FALTAN + 1)) ;;
    ABSTIENE) ABSTIENEN=$((ABSTIENEN + 1)) ;;
  esac
}

echo "estado|ruta|detalle_en_este_entorno|que_falta_para_certificar"

# --- AAF / FCPXML: semántica acotada en el binario, certificación
# --- contra el programa dueño exige la máquina del dueño.
if grep -q 'pub fn semantica_aaf' crates/studio-runtime/src/timeline_interchange.rs; then
  fila LISTO "AAF semántica acotada" "CompositionMob/slots/clips/tiempos con inventario (aaf-inventario)" "medir contra Avid Media Composer real con AAF de Avid y de EdiT"
else
  fila FALTA "AAF semántica acotada" "semantica_aaf no encontrada" "implementar lector acotado"
fi
if grep -q 'pub fn escribir_fcpxml' crates/studio-runtime/src/timeline_interchange.rs; then
  fila LISTO "FCPXML escritor/lector" "roundtrip interno probado, audio conectado, inventario" "importar en Final Cut real y reexportar comparando clips/tiempos"
else
  fila FALTA "FCPXML escritor/lector" "escribir_fcpxml no encontrado" "implementar escritor/lector acotado"
fi

# --- RAW cine: runtime SDK opcional instalado por la persona.
for par in "EDIT_BRAW_SDK_DIR:Blackmagic RAW" "EDIT_R3D_SDK_DIR:RED R3D" "EDIT_CANON_CRM_SDK_DIR:Canon Cinema RAW"; do
  var="${par%%:*}"; nombre="${par#*:}"
  dir="${!var:-}"
  if [ -n "$dir" ] && [ -d "$dir" ] && [ -n "$(ls -A "$dir" 2>/dev/null)" ]; then
    fila PRESENTE "RAW cine $nombre" "$var declarada y carpeta con contenido (inventario+hash en raw-frontera::sdk)" "certificar puente de decodificación con SDK y material de cámara reales"
  elif [ -n "$dir" ] && [ -d "$dir" ]; then
    fila FALTA "RAW cine $nombre" "$var declarada pero la carpeta está vacía: no hay SDK que inventariar" "instalar el SDK del fabricante en esa carpeta"
  elif [ -n "$dir" ]; then
    fila FALTA "RAW cine $nombre" "$var declarada pero la carpeta no existe" "instalar el SDK del fabricante y declarar su carpeta real en $var"
  else
    fila FALTA "RAW cine $nombre" "$var no declarada; abstención sdk_ausente" "instalar el SDK del fabricante (EdiT no lo copia) y declarar $var"
  fi
done

# --- Códecs frontera: detector + abstención nombrada en camara.rs.
for codec in "VC-1" "DVCPRO HD" "DTS" "Dolby TrueHD" "HE-AAC"; do
  if grep -q "$codec" crates/media-io/src/camara.rs; then
    fila ABSTIENE "Códec $codec" "reconocido y nombrado en media-io::camara, sin decodificador fingido" "licencia verificada + corpus de conformidad medido, o SDK autorizado del dueño"
  else
    fila FALTA "Códec $codec" "ni detector ni abstención encontrados" "añadir detector+abstención nombrada"
  fi
done

# --- EdiT Voice: pipeline listo, corpus autorizado real pendiente.
if [ -n "${EDIT_VOICE_CORPUS_MANIFEST:-}" ] && [ -f "${EDIT_VOICE_CORPUS_MANIFEST}" ]; then
  fila PRESENTE "EdiT Voice corpus" "manifiesto declarado en EDIT_VOICE_CORPUS_MANIFEST" "validar licencia/consentimiento, entrenar y medir WER/CER+latencia"
else
  fila FALTA "EdiT Voice corpus" "sin EDIT_VOICE_CORPUS_MANIFEST; formantes disponibles, neuronal abstiene" "corpus abierto/consentido con manifiesto licencia/consentimiento y hashes"
fi

# --- Instalador firmado: pipeline listo para claves, sin claves aquí.
if [ -n "${EDIT_SIGN_CERT_THUMBPRINT:-}" ] || { [ -n "${EDIT_SIGN_PFX_PATH:-}" ] && [ -f "${EDIT_SIGN_PFX_PATH}" ]; }; then
  fila PRESENTE "Firma Windows (Authenticode)" "clave declarada por entorno (valor no impreso)" "ejecutar scripts/Sign-Studio.ps1 -RequireSignature y verificar firma"
else
  fila FALTA "Firma Windows (Authenticode)" "sin clave utilizable (thumbprint ausente o PFX inexistente); instalador sin firmar, declarado" "certificado de firma de código en almacén/PFX + signtool (Sign-Studio.ps1)"
fi
if [ -n "${EDIT_APPLE_SIGN_IDENTITY:-}" ]; then
  fila PRESENTE "Firma macOS (codesign/notary)" "identidad declarada por entorno (valor no impreso)" "ejecutar scripts/sign-studio.sh --exigir en un Mac y notarizar"
else
  fila FALTA "Firma macOS (codesign/notary)" "sin EDIT_APPLE_SIGN_IDENTITY" "cuenta Apple Developer + identidad Developer ID + perfil notarytool"
fi

# --- GPU / zero-copy / 4K60 / HDR: harness reproducible, hardware real.
if [ -e /dev/dri ] || command -v nvidia-smi >/dev/null 2>&1 || [ "$(uname -s)" = "Darwin" ]; then
  fila PRESENTE "GPU física" "dispositivo/herramienta GPU detectados en este entorno" "ejecutar scripts/certificacion-gpu.sh y registrar adaptador/driver/paridad/p99"
else
  fila NOT_MEASURED "GPU física" "sin /dev/dri ni nvidia-smi en este entorno" "máquina física NVIDIA/AMD/Intel/Apple con driver registrado"
fi
if command -v vulkaninfo >/dev/null 2>&1; then
  fila PRESENTE "API Vulkan" "vulkaninfo disponible" "enumerar adaptador físico (no llvmpipe) y correr la batería"
else
  fila NOT_MEASURED "API Vulkan" "vulkaninfo no disponible" "driver Vulkan físico + vulkaninfo"
fi
fila NOT_MEASURED "Zero-copy D3D11/DXGI" "ningún adaptador lo ha demostrado; copia cobrada en Roofline" "Windows físico: demostrar residencia sin copias contadas"
if [ -f crates/performance/examples/banco_4k60.rs ]; then
  fila LISTO "Banco 4K60 reproducible" "cargo run --release -p douno-performance --example banco_4k60 (CPU/SIMD, p50/p95/p99, checksum)" "repetir en hardware objetivo y con GPU residente para certificar 4K60 real"
else
  fila FALTA "Banco 4K60 reproducible" "banco_4k60 no encontrado" "crear harness reproducible"
fi
HDR_DETECTADO=0
for edid in /sys/class/drm/*/edid; do
  [ -s "$edid" ] && HDR_DETECTADO=1
done
if [ "$HDR_DETECTADO" = 1 ]; then
  fila PRESENTE "HDR físico" "EDID presente en /sys/class/drm" "monitor HDR físico: PQ/HLG medidos con presentador y colorímetro"
else
  fila NOT_MEASURED "HDR físico" "sin EDID de monitor en este entorno" "monitor HDR físico + medición PQ/HLG"
fi

echo "resumen|faltan_o_not_measured=$FALTAN|abstienen_nombrados=$ABSTIENEN"
if [ "$EXIGIR" = 1 ] && [ "$FALTAN" -gt 0 ]; then
  echo "FALLO CERRADO: $FALTAN ruta(s) sin certificar en este entorno" >&2
  exit 2
fi
exit 0
