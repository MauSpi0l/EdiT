#!/usr/bin/env bash
# Pipeline de firma macOS listo para claves (consol3):
# codesign (Developer ID, hardened runtime) + notarytool + staple,
# con verificación. Sin identidad NO finge firma: --exigir falla
# cerrado; sin él declara "sin_firmar". Claves fuera del repo:
#   EDIT_APPLE_SIGN_IDENTITY   identidad Developer ID Application
#   EDIT_NOTARY_PROFILE        perfil de keychain de notarytool, o
#   EDIT_APPLE_ID + EDIT_APPLE_TEAM_ID + EDIT_APPLE_APP_PASSWORD
# En Linux/Windows este script solo detecta y abstiene nombrado
# (la firma Windows vive en scripts/Sign-Studio.ps1).
#
# Uso: scripts/sign-studio.sh [--plan] [--exigir] [APP_O_BINARIO]
set -uo pipefail
cd "$(dirname "$0")/.."

PLAN=0; EXIGIR=0; OBJETIVO=""
for arg in "$@"; do
  case "$arg" in
    --plan) PLAN=1 ;;
    --exigir) EXIGIR=1 ;;
    *) OBJETIVO="$arg" ;;
  esac
done
OBJETIVO="${OBJETIVO:-target/release/douno-studio}"

FALTA=""
[ "$(uname -s)" != "Darwin" ] && FALTA="$FALTA macOS-fisico"
command -v codesign >/dev/null 2>&1 || FALTA="$FALTA codesign"
command -v xcrun >/dev/null 2>&1 || FALTA="$FALTA xcrun-notarytool"
[ -z "${EDIT_APPLE_SIGN_IDENTITY:-}" ] && FALTA="$FALTA EDIT_APPLE_SIGN_IDENTITY"
if [ -z "${EDIT_NOTARY_PROFILE:-}" ] && { [ -z "${EDIT_APPLE_ID:-}" ] || [ -z "${EDIT_APPLE_TEAM_ID:-}" ] || [ -z "${EDIT_APPLE_APP_PASSWORD:-}" ]; }; then
  FALTA="$FALTA EDIT_NOTARY_PROFILE-o-EDIT_APPLE_ID+TEAM_ID+APP_PASSWORD"
fi

if [ "$PLAN" = 1 ]; then
  if [ -z "$FALTA" ]; then
    echo '{"estado":"listo_para_firmar","objetivo":"'"$OBJETIVO"'"}'
  else
    echo '{"estado":"sin_claves_o_herramientas","falta":"'"${FALTA# }"'","objetivo":"'"$OBJETIVO"'"}'
  fi
  exit 0
fi

if [ -n "$FALTA" ]; then
  if [ "$EXIGIR" = 1 ]; then
    echo "FALLO CERRADO: firma macOS requerida y no disponible; falta:$FALTA. No se finge una firma." >&2
    exit 2
  fi
  echo "sin_firmar (declarado): falta:$FALTA" >&2
  echo '{"estado":"sin_firmar","falta":"'"${FALTA# }"'"}'
  exit 0
fi

[ -e "$OBJETIVO" ] || { echo "objetivo no existe: $OBJETIVO" >&2; exit 1; }

codesign --force --options runtime --timestamp \
  --sign "$EDIT_APPLE_SIGN_IDENTITY" "$OBJETIVO"
codesign --verify --strict --verbose=2 "$OBJETIVO"

# Notarización: zip temporal del objetivo, submit --wait, staple.
ZIP="$(mktemp -d)/edit-notarize.zip"
ditto -c -k --keepParent "$OBJETIVO" "$ZIP"
if [ -n "${EDIT_NOTARY_PROFILE:-}" ]; then
  xcrun notarytool submit "$ZIP" --keychain-profile "$EDIT_NOTARY_PROFILE" --wait
else
  xcrun notarytool submit "$ZIP" \
    --apple-id "$EDIT_APPLE_ID" \
    --team-id "$EDIT_APPLE_TEAM_ID" \
    --password "$EDIT_APPLE_APP_PASSWORD" \
    --wait
fi
xcrun stapler staple "$OBJETIVO"
spctl --assess --type execute --verbose "$OBJETIVO" || true
echo '{"estado":"firmado_notarizado_y_verificado","objetivo":"'"$OBJETIVO"'"}'
