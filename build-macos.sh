#!/usr/bin/env bash
# SparkIn (星嵌) macOS Local Persistent-Signing Build & Hot-Update Script
# Uses a locally generated self-signed Code Signing certificate ("SparkIn Local Dev")
# stored in a dedicated user keychain so macOS TCC (Accessibility) anchors to
# (Bundle ID + Certificate Root) instead of an ephemeral per-build binary CDHash.
#
# Usage:
#   ./build-macos.sh              # Build .app + .dmg, sign, and update /Applications/SparkIn.app
#   ./build-macos.sh --app-only   # Fast dev build (.app only), sign, and hot-update
#   ./build-macos.sh --reset-tcc  # One-time migration: clear legacy ad-hoc TCC entry before re-granting

set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$HOME/.local/bin:$PATH"

APP_NAME="SparkIn"
BUNDLE_ID="io.sparkin.desktop"
INSTALL_APP="/Applications/${APP_NAME}.app"

SIGN_DIR="$HOME/Library/Application Support/SparkIn/signing"
LOGIN_KC="$HOME/Library/Keychains/login.keychain-db"
SIGN_KC="$HOME/Library/Keychains/sparkin-codesign.keychain-db"
KC_SECRET_FILE="$SIGN_DIR/.kc-secret"
P12_SECRET_FILE="$SIGN_DIR/.p12-secret"
CERT_CN="SparkIn Local Dev"

BUNDLES="app,dmg"
RESET_TCC=0
NO_LAUNCH=0

for arg in "$@"; do
  case "$arg" in
    --app-only|--fast)
      BUNDLES="app"
      ;;
    --reset-tcc)
      RESET_TCC=1
      ;;
    --no-launch)
      NO_LAUNCH=1
      ;;
  esac
done

load_or_init_local_secret() {
  local file="$1"
  if [[ ! -f "$file" ]]; then
    openssl rand -hex 24 > "$file"
    chmod 600 "$file"
  fi
  tr -d '\r\n' < "$file"
}

ensure_persistent_signing_identity() {
  mkdir -p "$SIGN_DIR"
  chmod 700 "$SIGN_DIR"

  local kc_secret
  local p12_secret
  kc_secret="$(load_or_init_local_secret "$KC_SECRET_FILE")"
  p12_secret="$(load_or_init_local_secret "$P12_SECRET_FILE")"

  if [[ ! -f "$SIGN_KC" ]]; then
    security create-keychain -p "$kc_secret" "$SIGN_KC"
  fi
  security set-keychain-settings "$SIGN_KC"
  security unlock-keychain -p "$kc_secret" "$SIGN_KC"

  local existing_kcs=()
  while IFS= read -r line; do
    local cleaned
    cleaned="$(echo "$line" | sed -E 's/^[[:space:]]*"(.*)"[[:space:]]*$/\1/')"
    if [[ -n "$cleaned" && "$cleaned" != "$SIGN_KC" ]]; then
      existing_kcs+=("$cleaned")
    fi
  done < <(security list-keychains -d user)
  if [[ ${#existing_kcs[@]} -eq 0 ]]; then
    existing_kcs=("$LOGIN_KC")
  fi
  security list-keychains -d user -s "$SIGN_KC" "${existing_kcs[@]}"

  local cert_hash
  cert_hash="$(security find-identity -p codesigning "$SIGN_KC" 2>/dev/null | awk -v cn="\"$CERT_CN\"" '$0 ~ cn {print $2; exit}')"

  if [[ -z "$cert_hash" ]]; then
    if [[ ! -f "$SIGN_DIR/sparkin-dev.p12" ]]; then
      echo "Initializing 10-year local code signing certificate ($CERT_CN)..." >&2
      cat > "$SIGN_DIR/cert.cnf" <<EOF
[ req ]
default_bits       = 2048
distinguished_name = req_dn
x509_extensions    = codesign_ext
prompt             = no

[ req_dn ]
CN = ${CERT_CN}
O  = SparkIn Local Development

[ codesign_ext ]
basicConstraints       = critical,CA:FALSE
keyUsage               = critical,digitalSignature
extendedKeyUsage       = critical,codeSigning
subjectKeyIdentifier   = hash
authorityKeyIdentifier = keyid:always
EOF
      openssl req -x509 -newkey rsa:2048 -nodes \
        -keyout "$SIGN_DIR/sparkin-dev.key" \
        -out "$SIGN_DIR/sparkin-dev.crt" \
        -days 3650 \
        -config "$SIGN_DIR/cert.cnf" >/dev/null 2>&1

      if openssl pkcs12 -help 2>&1 | grep -q -- '-legacy'; then
        openssl pkcs12 -export -legacy \
          -inkey "$SIGN_DIR/sparkin-dev.key" \
          -in "$SIGN_DIR/sparkin-dev.crt" \
          -out "$SIGN_DIR/sparkin-dev.p12" \
          -name "$CERT_CN" \
          -passout "pass:${p12_secret}" >/dev/null 2>&1
      else
        openssl pkcs12 -export \
          -inkey "$SIGN_DIR/sparkin-dev.key" \
          -in "$SIGN_DIR/sparkin-dev.crt" \
          -out "$SIGN_DIR/sparkin-dev.p12" \
          -name "$CERT_CN" \
          -passout "pass:${p12_secret}" >/dev/null 2>&1
      fi
      chmod 600 "$SIGN_DIR"/sparkin-dev.*
    fi

    security import "$SIGN_DIR/sparkin-dev.p12" \
      -k "$SIGN_KC" \
      -P "$p12_secret" \
      -T /usr/bin/codesign \
      -T /usr/bin/security >/dev/null

    security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$kc_secret" "$SIGN_KC" >/dev/null
    cert_hash="$(security find-identity -p codesigning "$SIGN_KC" 2>/dev/null | awk -v cn="\"$CERT_CN\"" '$0 ~ cn {print $2; exit}')"
  fi

  if [[ -z "$cert_hash" ]]; then
    echo "Failed to locate code signing identity: $CERT_CN" >&2
    exit 1
  fi
  echo "$cert_hash"
}

CERT_HASH="$(ensure_persistent_signing_identity)"
echo "Using persistent signing certificate: $CERT_CN (SHA-1: $CERT_HASH)"

echo "Building SparkIn ($BUNDLES)..."
cd "$ROOT_DIR"
npx @tauri-apps/cli build --bundles "$BUNDLES"

BUILT_APP="$ROOT_DIR/src-tauri/target/release/bundle/macos/${APP_NAME}.app"
if [[ ! -d "$BUILT_APP" ]]; then
  echo "Build artifact not found: $BUILT_APP" >&2
  exit 1
fi

echo "Signing app bundle with persistent certificate..."
xattr -cr "$BUILT_APP"
codesign --keychain "$SIGN_KC" --force --deep --sign "$CERT_HASH" "$BUILT_APP"
codesign --verify --deep --strict "$BUILT_APP"

pkill -f "${INSTALL_APP}/Contents/MacOS/sparkin" 2>/dev/null || true
for _ in {1..20}; do
  if ! pgrep -f "${INSTALL_APP}/Contents/MacOS/sparkin" >/dev/null 2>&1; then
    break
  fi
  sleep 0.1
done

echo "Updating ${INSTALL_APP} in-place..."
mkdir -p "$INSTALL_APP"
rsync -a --delete "$BUILT_APP/" "$INSTALL_APP/"
codesign --verify --deep --strict "$INSTALL_APP"

if [[ "$RESET_TCC" -eq 1 ]]; then
  echo "Resetting legacy Accessibility TCC entry for $BUNDLE_ID..."
  tccutil reset Accessibility "$BUNDLE_ID" || true
fi

if [[ "$NO_LAUNCH" -eq 0 ]]; then
  echo "Launching ${INSTALL_APP}..."
  open -a "$INSTALL_APP"
fi
