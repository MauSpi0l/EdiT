#!/usr/bin/env bash
# Paquete 3 — CI listo (sin subir workflows: este script es el paso
# que un workflow ubuntu/windows invoca cuando Mau lo autorice).
#
#   scripts/ci-fuzz-bancos.sh [mutaciones_fuzz] [repeticiones_banco]
#
# Entorno:
#   BANCO_BASE=ruta.json   base anterior; si existe, gate G4 bloquea
#                          con regresión p95/RSS >10%.
#   BANCO_SALIDA=ruta.json dónde dejar el JSON crudo (def. banco-p95.json)
#   CARGO_TARGET_DIR       se respeta (target compartido del proyecto).
set -euo pipefail
cd "$(dirname "$0")/.."

MUTACIONES="${1:-2000}"
REPS="${2:-100}"
SALIDA="${BANCO_SALIDA:-banco-p95.json}"

echo "== G2 fuzz dirigido (tests, --locked) =="
cargo test --locked -p douno-media-io --test fuzz_hostil -- --nocapture

echo "== G2 fuzz largo: ${MUTACIONES} mutaciones/semilla (release) =="
cargo run --release --locked -p douno-media-io --example banco_p95 -- fuzz "${MUTACIONES}"

echo "== G4 banco p95/p99+RSS: ${REPS} repeticiones (release) =="
if [ -n "${BANCO_BASE:-}" ] && [ -f "${BANCO_BASE}" ]; then
  cargo run --release --locked -p douno-media-io --example banco_p95 -- \
    banco --reps "${REPS}" --salida "${SALIDA}" --base "${BANCO_BASE}"
else
  echo "sin BANCO_BASE: se emite ${SALIDA} como futura base, gate no comparable esta vez"
  cargo run --release --locked -p douno-media-io --example banco_p95 -- \
    banco --reps "${REPS}" --salida "${SALIDA}"
fi
echo "OK fuzz+bancos; JSON crudo en ${SALIDA}"
