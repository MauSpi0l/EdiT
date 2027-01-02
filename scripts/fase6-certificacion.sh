#!/usr/bin/env bash
# Fase6 — recogida de evidencia de certificación (Linux/macOS).
#
# Prepara y, en la máquina objetivo, recoge todo lo certificable:
# entorno, GPU/Metal, HDR por EDID, firma (plan fail-closed),
# Whisper (modelo identificado por hash), adaptadores RAW de
# cine declarados, harness GPU v2 si el binario existe y el
# registro de puertas fase6-cert. Lo que no exista aquí se
# declara NOT_MEASURED con su insumo exacto: nunca se certifica
# desde emulación ni se maquilla un verde.
#
# Uso: scripts/fase6-certificacion.sh [--exigir] [--salida DIR]
#   EDIT_FASE6_SALIDA=DIR   carpeta de evidencia (def. fase6-evidencia/)
#   EDIT_GPU_CERT_BIN=ruta  binario edit-gpu-cert (def. target/release/)
#   EDIT_WHISPER_DIR=dir    paquete de voz local (whisper-cli + modelo)
# Salida: DIR/parte.jsonl + DIR/manifiesto.sha256 (recibo de la
# evidencia). Con --exigir, exit 2 si queda algún NOT_MEASURED.
set -uo pipefail
cd "$(dirname "$0")/.."

EXIGIR=0
SALIDA="${EDIT_FASE6_SALIDA:-fase6-evidencia}"
while [ $# -gt 0 ]; do
  case "$1" in
    --exigir) EXIGIR=1 ;;
    --salida) shift; SALIDA="${1:?--salida necesita carpeta}" ;;
    *) echo "argumento desconocido: $1" >&2; exit 64 ;;
  esac
  shift
done
mkdir -p "$SALIDA"
PARTE="$SALIDA/parte.jsonl"
: >"$PARTE"

FALTAN=0
json_escape() { printf '%s' "$1" | sed 's/\\/\\\\/g; s/"/\\"/g'; }
fila() { # puerta estado detalle
  printf '{"puerta":"%s","estado":"%s","detalle":"%s"}\n' \
    "$(json_escape "$1")" "$2" "$(json_escape "$3")" >>"$PARTE"
  [ "$2" = "NOT_MEASURED" ] && FALTAN=$((FALTAN + 1))
  echo "$1: $2 — $3"
}
sha256_de() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1
  elif command -v shasum >/dev/null 2>&1; then shasum -a 256 "$1" | cut -d' ' -f1
  else echo "sin-herramienta-sha256"; fi
}

SO="$(uname -s)"; ARQ="$(uname -m)"
COMMIT="$(git rev-parse HEAD 2>/dev/null || echo desconocido)"
fila "entorno" "DETECTADO" "so=$SO arq=$ARQ commit=$COMMIT host=$(hostname 2>/dev/null || echo desconocido)"

# --- Registro de puertas fase6 (denominador y estado honesto) ---
FASE6_BIN="${EDIT_FASE6_BIN:-target/release/fase6-cert}"
if [ -x "$FASE6_BIN" ]; then
  "$FASE6_BIN" >"$SALIDA/fase6-puertas.json" 2>/dev/null || true
  fila "registro_puertas" "DETECTADO" "fase6-puertas.json sha256=$(sha256_de "$SALIDA/fase6-puertas.json")"
else
  fila "registro_puertas" "NOT_MEASURED" "binario no presente ($FASE6_BIN); compilar: cargo build --release -p douno-estabilidad --bin fase6-cert"
fi

# --- GPU / Metal / HDR físico ---
if [ "$SO" = "Darwin" ]; then
  CHIP="$(sysctl -n machdep.cpu.brand_string 2>/dev/null || echo desconocido)"
  MEM="$(sysctl -n hw.memsize 2>/dev/null || echo 0)"
  fila "metal_macos" "DETECTADO" "macOS físico: $CHIP mem_bytes=$MEM; certificar con edit-gpu-cert --features gpu en este Mac"
else
  fila "metal_macos" "NOT_MEASURED" "Metal exige Mac físico Apple Silicon; este entorno es $SO"
fi
GPU=""
command -v nvidia-smi >/dev/null 2>&1 && \
  GPU="$(nvidia-smi --query-gpu=name,driver_version,memory.total --format=csv,noheader 2>/dev/null | head -1)"
[ -z "$GPU" ] && [ -e /dev/dri ] && GPU="/dev/dri presente: $(ls /dev/dri 2>/dev/null | tr '\n' ' ')"
if [ -n "$GPU" ]; then
  fila "gpu_fisica" "DETECTADO" "$GPU"
else
  fila "gpu_fisica" "NOT_MEASURED" "sin adaptador GPU enumerado en este entorno (nvidia-smi//dev/dri ausentes)"
fi
HDR=0
for edid in /sys/class/drm/*/edid; do [ -s "$edid" ] && HDR=1; done
if [ "$HDR" = 1 ]; then
  fila "hdr_fisico" "DETECTADO" "EDID presente; medir PQ/HLG con presentador y, si hay, colorímetro"
else
  fila "hdr_fisico" "NOT_MEASURED" "sin EDID de monitor HDR en este entorno; exige monitor HDR físico"
fi
fila "zero_copy_d3d11_dxgi" "NOT_MEASURED" "zero-copy D3D11/DXGI solo se demuestra con contadores en Windows físico con GPU"

# --- Harness GPU v2 (4K60/HDR/paridad/VRAM con recibo) ---
GPU_CERT_BIN="${EDIT_GPU_CERT_BIN:-target/release/edit-gpu-cert}"
if [ -x "$GPU_CERT_BIN" ]; then
  if "$GPU_CERT_BIN" >"$SALIDA/edit-gpu-cert.json" 2>"$SALIDA/edit-gpu-cert.err"; then RC=0; else RC=$?; fi
  VEREDICTO="$(grep -o '"veredicto": "[A-Z_]*"' "$SALIDA/edit-gpu-cert.json" | head -1)"
  case "$VEREDICTO" in
    *CERTIFICADO\"*) fila "gpu_4k60" "MEDIDO" "CERTIFICADO rc=$RC sha256=$(sha256_de "$SALIDA/edit-gpu-cert.json")" ;;
    *NO_CUMPLE*) fila "gpu_4k60" "MEDIDO" "NO_CUMPLE medido rc=$RC; puertas en edit-gpu-cert.json" ;;
    *) fila "gpu_4k60" "NOT_MEASURED" "harness sin GPU física utilizable ($VEREDICTO); causa en edit-gpu-cert.json" ;;
  esac
else
  fila "gpu_4k60" "NOT_MEASURED" "binario no presente ($GPU_CERT_BIN); compilar en la máquina física: cargo build --release -p douno-linear-render --features gpu --bin edit-gpu-cert"
fi

# --- Firma macOS (plan fail-closed; en Linux abstiene nombrado) ---
if [ -x scripts/sign-studio.sh ]; then
  PLAN="$(scripts/sign-studio.sh --plan 2>/dev/null || echo '{}')"
  case "$PLAN" in
    *listo_para_firmar*) fila "firma_macos_notarizacion" "DETECTADO" "listo para firmar: $PLAN" ;;
    *) fila "firma_macos_notarizacion" "NOT_MEASURED" "sin claves/herramientas: $PLAN" ;;
  esac
fi
fila "firma_windows" "NOT_MEASURED" "Authenticode exige Windows físico + signtool + clave (scripts/Sign-Studio.ps1 -RequireSignature)"

# --- Whisper español: modelo identificado por hash o nada ---
WHISPER_DIR="${EDIT_WHISPER_DIR:-}"
if [ -n "$WHISPER_DIR" ] && [ -d "$WHISPER_DIR" ]; then
  MODELO="$(ls "$WHISPER_DIR"/ggml*.bin "$WHISPER_DIR"/*.bin 2>/dev/null | head -1)"
  if [ -n "$MODELO" ] && [ -x "$WHISPER_DIR/whisper-cli" ]; then
    fila "whisper_espanol" "DETECTADO" "modelo=$(basename "$MODELO") sha256=$(sha256_de "$MODELO"); medir WER/RTF con pares de referencia (medir_whisper)"
  else
    fila "whisper_espanol" "NOT_MEASURED" "paquete de voz incompleto en $WHISPER_DIR (falta whisper-cli ejecutable o modelo .bin)"
  fi
else
  fila "whisper_espanol" "NOT_MEASURED" "sin paquete de voz local; declara EDIT_WHISPER_DIR con whisper-cli + modelo multilingüe verificado por sha256"
fi

# --- Adaptadores RAW de cine declarados (SDK del fabricante) ---
for par in "raw_cine_braw:EDIT_RAW_RUNTIME_BRAW" "raw_cine_r3d:EDIT_RAW_RUNTIME_R3D" "raw_cine_canon:EDIT_RAW_RUNTIME_CRM"; do
  PUERTA="${par%%:*}"; VAR="${par##*:}"
  VALOR="$(eval "printf '%s' \"\${$VAR:-}\"")"
  if [ -n "$VALOR" ] && [ -x "$VALOR" ]; then
    fila "$PUERTA" "DETECTADO" "helper declarado en $VAR ($VALOR); certificar capabilities ABI + cuadro de material real"
  else
    fila "$PUERTA" "NOT_MEASURED" "sin helper declarado en $VAR; instala el SDK del fabricante bajo su licencia y construye edit-raw contra él (EdiT no copia el SDK)"
  fi
done

# --- Puertas que solo cierra una persona con su insumo ---
fila "material_real_mau" "NOT_MEASURED" "exige material real de Mau + su veredicto de ritmo/escenas (checklist en docs/FASE6-PREPARACION.md); su material no se sube al repo"
fila "voz_oido_ab" "NOT_MEASURED" "exige el oído de Mau sobre muestras A/B del catálogo; ninguna métrica lo sustituye"
fila "voz_mos" "NOT_MEASURED" "exige ≥5 oyentes distintos calificando 1-5 por muestra (agregar_mos)"
fila "instalacion_limpia" "NOT_MEASURED" "exige máquina/perfil sin instalación previa y el checklist de instalación limpia completado"

# --- Manifiesto de evidencia (recibo sha256 del parte) ---
( cd "$SALIDA" && for f in *; do
    [ "$f" = "manifiesto.sha256" ] && continue
    printf '%s  %s\n' "$(sha256_de "$f")" "$f"
  done ) >"$SALIDA/manifiesto.sha256"
echo "evidencia en $SALIDA/ (parte.jsonl + manifiesto.sha256); NOT_MEASURED=$FALTAN"
if [ "$EXIGIR" = 1 ] && [ "$FALTAN" -gt 0 ]; then
  echo "FALLO CERRADO: certificación fase6 incompleta en este entorno ($FALTAN NOT_MEASURED)" >&2
  exit 2
fi
exit 0
