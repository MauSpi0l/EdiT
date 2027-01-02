#!/usr/bin/env bash
# Harness de certificación GPU/4K60/HDR reproducible.
# Detecta el hardware real de ESTA máquina, corre el banco 4K60
# existente (CPU/SIMD con p50/p95/p99 y checksum) y deja el parte
# en JSON-lines. GPU/zero-copy/HDR solo se marcan MEDIDO si el
# adaptador/monitor existen aquí; en caso contrario NOT_MEASURED
# nombrado. Nunca certifica desde CI ni desde emulación.
#
# Uso: scripts/certificacion-gpu.sh [--exigir] [repeticiones]
#   EDIT_CERT_SALIDA=ruta.jsonl  dónde dejar el parte (def. stdout)
set -uo pipefail
cd "$(dirname "$0")/.."

EXIGIR=0
REPS=30
for arg in "$@"; do
  case "$arg" in
    --exigir) EXIGIR=1 ;;
    [0-9]*) REPS="$arg" ;;
  esac
done

SALIDA="${EDIT_CERT_SALIDA:-}"
emitir() {
  if [ -n "$SALIDA" ]; then echo "$1" >>"$SALIDA"; else echo "$1"; fi
}
[ -n "$SALIDA" ] && : >"$SALIDA"

FALTAN=0
json_escape() { printf '%s' "$1" | sed 's/\\/\\\\/g; s/"/\\"/g'; }
fila() { # ruta estado detalle
  emitir "{\"ruta\":\"$(json_escape "$1")\",\"estado\":\"$2\",\"detalle\":\"$(json_escape "$3")\"}"
  [ "$2" = "NOT_MEASURED" ] && FALTAN=$((FALTAN + 1))
}

SO="$(uname -s)"
ARQ="$(uname -m)"
fila "entorno" "DETECTADO" "so=$SO arq=$ARQ host=$(hostname 2>/dev/null || echo desconocido)"

# Adaptador GPU real por plataforma.
GPU=""
if command -v nvidia-smi >/dev/null 2>&1; then
  GPU="$(nvidia-smi --query-gpu=name,driver_version --format=csv,noheader 2>/dev/null | head -1)"
fi
if [ -z "$GPU" ] && [ "$SO" = "Darwin" ] && command -v system_profiler >/dev/null 2>&1; then
  GPU="$(system_profiler SPDisplaysDataType 2>/dev/null | grep -m1 'Chipset Model' | sed 's/^ *//')"
fi
if [ -z "$GPU" ] && [ -e /dev/dri ]; then
  GPU="/dev/dri presente: $(ls /dev/dri 2>/dev/null | tr '\n' ' ')"
fi
if [ -n "$GPU" ]; then
  fila "gpu_fisica" "DETECTADO" "$GPU"
else
  fila "gpu_fisica" "NOT_MEASURED" "sin adaptador enumerado (nvidia-smi/system_profiler//dev/dri ausentes)"
fi

# API gráfica disponible.
if command -v vulkaninfo >/dev/null 2>&1; then
  DISP="$(vulkaninfo --summary 2>/dev/null | grep -m1 -i 'deviceName' | sed 's/^ *//')"
  case "$DISP" in
    *llvmpipe*|*SwiftShader*|*"")
      fila "api_vulkan" "NOT_MEASURED" "solo render por software (${DISP:-sin deviceName}); no certifica hardware" ;;
    *) fila "api_vulkan" "DETECTADO" "$DISP" ;;
  esac
elif [ "$SO" = "Darwin" ]; then
  fila "api_metal" "DETECTADO" "macOS: Metal del sistema; certificar con batería en este Mac"
else
  fila "api_vulkan" "NOT_MEASURED" "vulkaninfo no disponible"
fi
if [ "$SO" = "MINGW"* ] || [ "$SO" = "MSYS"* ] || [ "${OS:-}" = "Windows_NT" ]; then
  fila "api_dx12" "DETECTADO" "Windows: enumerar adaptador DX12 (WARP no certifica) en el parte"
else
  fila "api_dx12" "NOT_MEASURED" "DX12 exige Windows físico"
fi
fila "zero_copy" "NOT_MEASURED" "residencia sin copias CPU<->GPU solo se demuestra con contadores en el adaptador físico"

# HDR físico por EDID.
HDR=0
for edid in /sys/class/drm/*/edid; do [ -s "$edid" ] && HDR=1; done
if [ "$HDR" = 1 ]; then
  fila "hdr_fisico" "DETECTADO" "EDID presente; medir PQ/HLG con presentador y colorímetro"
else
  fila "hdr_fisico" "NOT_MEASURED" "sin EDID de monitor HDR en este entorno"
fi

# Banco 4K60 reproducible existente (CPU/SIMD). En la máquina
# objetivo es la línea base contra la que la GPU debe dar paridad.
if command -v cargo >/dev/null 2>&1; then
  echo "== banco_4k60 (${REPS} repeticiones, release, --locked) ==" >&2
  if BANCO="$(cargo run --release --locked -j2 -p douno-performance --example banco_4k60 -- "$REPS" 2>/tmp/banco-4k60.err)"; then
    while IFS= read -r linea; do emitir "$linea"; done <<EOF
$BANCO
EOF
    fila "banco_4k60_cpu" "MEDIDO" "p50/p95/p99 y checksum en las líneas anteriores; GPU sigue NOT_MEASURED hasta batería residente"
  else
    fila "banco_4k60_cpu" "NOT_MEASURED" "el banco falló: $(tail -1 /tmp/banco-4k60.err 2>/dev/null)"
  fi
else
  fila "banco_4k60_cpu" "NOT_MEASURED" "cargo no disponible en PATH"
fi

# Harness residente edit-gpu-cert (esquema v2): puertas por criterio
# (paridad/HDR/latencia 4K60 con >=120 cuadros/VRAM vs presupuesto),
# veredicto CERTIFICADO/CERTIFICADO_PARCIAL/NO_CUMPLE/NOT_MEASURED y
# recibo sha256. Se ejecuta si el binario existe (EDIT_GPU_CERT_BIN o
# target/release); compilarlo exige feature gpu en la maquina fisica.
GPU_CERT_BIN="${EDIT_GPU_CERT_BIN:-target/release/edit-gpu-cert}"
if [ -x "$GPU_CERT_BIN" ]; then
  if CERT="$("$GPU_CERT_BIN" 2>/tmp/edit-gpu-cert.err)"; then CERT_RC=0; else CERT_RC=$?; fi
  emitir "$(printf '%s' "$CERT" | tr '\n' ' ')"
  case "$CERT" in
    *'"veredicto": "CERTIFICADO"'*) fila "edit_gpu_cert" "MEDIDO" "CERTIFICADO: todas las puertas CUMPLE (ver recibo_sha256 en la linea anterior)" ;;
    *'"veredicto": "CERTIFICADO_PARCIAL"'*) fila "edit_gpu_cert" "NOT_MEASURED" "CERTIFICADO_PARCIAL: medido sin afirmar 4K60 completo; puertas en la linea anterior" ;;
    *'"veredicto": "NO_CUMPLE"'*) fila "edit_gpu_cert" "MEDIDO" "NO_CUMPLE medido en hardware (rc=$CERT_RC); puertas en la linea anterior" ;;
    *) fila "edit_gpu_cert" "NOT_MEASURED" "sin GPU fisica utilizable en este entorno; causa y como_certificar en la linea anterior" ;;
  esac
else
  fila "edit_gpu_cert" "NOT_MEASURED" "binario no presente ($GPU_CERT_BIN); compilar en la maquina fisica: cargo build --release -p douno-linear-render --features gpu --bin edit-gpu-cert"
fi

fila "criterios" "DECLARADO" "paridad GPU/CPU <=1e-4, paso HDR PQ/HLG <=1e-5, p99 4K <=16.667ms con >=120 cuadros y descartados <=1%, VRAM asignada <=75% de la total leida, cero copias no contadas, monitor HDR/zero-copy solo demostrados"
echo "resumen|not_measured=$FALTAN" >&2
if [ "$EXIGIR" = 1 ] && [ "$FALTAN" -gt 0 ]; then
  echo "FALLO CERRADO: certificación incompleta en este entorno ($FALTAN NOT_MEASURED)" >&2
  exit 2
fi
exit 0
