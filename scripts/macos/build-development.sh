#!/bin/bash
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"

if [[ "$(uname -s)" != Darwin || "$(uname -m)" != arm64 ]]; then
  echo "This internal package requires macOS Apple Silicon." >&2
  exit 1
fi
if [[ "$(node --version)" != v24.* ]]; then
  echo "Select Node 24 before building." >&2
  exit 1
fi

target="${CARGO_TARGET_DIR:-$root/target}"
export CARGO_TARGET_DIR="$target"
public_release="${BRIDGE_PUBLIC_RELEASE:-0}"
apple_platform_signed=0
if [[ "$public_release" == 1 ]]; then
  : "${BRIDGE_UPDATE_ENDPOINT:?Public macOS release requires BRIDGE_UPDATE_ENDPOINT}"
  : "${BRIDGE_UPDATE_PUBLIC_KEY:?Public macOS release requires BRIDGE_UPDATE_PUBLIC_KEY}"
  : "${TAURI_SIGNING_PRIVATE_KEY:?Public macOS release requires TAURI_SIGNING_PRIVATE_KEY}"
  mac_config="src-tauri/tauri.public-macos.conf.json"
  export BRIDGE_UPDATER_CONFIG="$(node -p 'JSON.stringify({plugins:{updater:{pubkey:process.env.BRIDGE_UPDATE_PUBLIC_KEY}}})')"
  if [[ -n "${APPLE_SIGNING_IDENTITY:-}${APPLE_CERTIFICATE:-}${APPLE_CERTIFICATE_PASSWORD:-}${APPLE_ID:-}${APPLE_PASSWORD:-}${APPLE_TEAM_ID:-}" ]]; then
    : "${APPLE_SIGNING_IDENTITY:?Apple signing requires all Apple variables, or none}"
    : "${APPLE_CERTIFICATE:?Apple signing requires all Apple variables, or none}"
    : "${APPLE_CERTIFICATE_PASSWORD:?Apple signing requires all Apple variables, or none}"
    : "${APPLE_ID:?Apple notarization requires all Apple variables, or none}"
    : "${APPLE_PASSWORD:?Apple notarization requires all Apple variables, or none}"
    : "${APPLE_TEAM_ID:?Apple signing requires all Apple variables, or none}"
    apple_platform_signed=1
    export BRIDGE_MAC_SIGNING_CONFIG="$(node -p 'JSON.stringify({bundle:{macOS:{signingIdentity:process.env.APPLE_SIGNING_IDENTITY}}})')"
  else
    echo 'Building without Developer ID signing or notarization. Gatekeeper may require Open Anyway.' >&2
    unset APPLE_SIGNING_IDENTITY APPLE_CERTIFICATE APPLE_CERTIFICATE_PASSWORD
    unset APPLE_ID APPLE_PASSWORD APPLE_TEAM_ID
    unset APPLE_API_KEY APPLE_API_ISSUER APPLE_API_KEY_PATH
  fi
else
  # Tauri treats even an empty APPLE_CERTIFICATE as a certificate to import.
  unset APPLE_SIGNING_IDENTITY APPLE_CERTIFICATE APPLE_CERTIFICATE_PASSWORD
  unset APPLE_ID APPLE_PASSWORD APPLE_TEAM_ID
  unset APPLE_API_KEY APPLE_API_ISSUER APPLE_API_KEY_PATH
  mac_config="src-tauri/tauri.macos.conf.json"
fi
export mac_config public_release apple_platform_signed
mkdir -p "$target"
lock="$target/.bridge-workspace-build.lock"
touch "$lock"
lockf -n "$lock" bash -c '
  set -euo pipefail
  npm ci --no-audit --no-fund
  npm run build --workspace @shtabium/bridge-ui
  npm run build --workspace @shtabium/bridge-inject
  npm run build --workspace @shtabium/bridge-manager
  mkdir -p apps/bridge-manager/src-tauri/resources
  cp packages/bridge-inject/dist/bridge-inject.js apps/bridge-manager/src-tauri/resources/bridge-inject.js
  cd apps/bridge-manager
  bundle_args=(--bundles app,dmg --config "$mac_config")
  if [[ "$public_release" == 1 ]]; then
    bundle_args+=(--config "$BRIDGE_UPDATER_CONFIG")
  fi
  if [[ "$apple_platform_signed" == 1 ]]; then
    bundle_args+=(--config "$BRIDGE_MAC_SIGNING_CONFIG")
  fi
  ../../node_modules/.bin/tauri build "${bundle_args[@]}"
'

bridge_plist="$target/release/bundle/macos/Shtabium Bridge.app/Contents/Info.plist"
if [[ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleURLTypes:0:CFBundleURLSchemes:0' "$bridge_plist")" != shtabium ]]; then
  echo "Packaged Bridge URL scheme is missing." >&2
  exit 1
fi
if [[ "$public_release" == 1 ]]; then
  codesign --verify --deep --strict "$target/release/bundle/macos/Shtabium Bridge.app"
  if [[ "$apple_platform_signed" == 1 ]]; then
    identity="$(codesign -dv --verbose=4 "$target/release/bundle/macos/Shtabium Bridge.app" 2>&1 | sed -n 's/^Authority=//p' | head -n 1)"
    [[ "$identity" == "Developer ID Application:"* ]] || { echo "Developer ID signing identity is missing." >&2; exit 1; }
    xcrun stapler validate "$target/release/bundle/macos/Shtabium Bridge.app"
  fi
  updater_bundle="$target/release/bundle/macos/Shtabium Bridge.app.tar.gz"
  updater_signature="$updater_bundle.sig"
  test -s "$updater_bundle"
  test -s "$updater_signature"
  mkdir -p release-files
  cp "$updater_bundle" release-files/Shtabium-Bridge-macos-arm64.app.tar.gz
  cp "$updater_signature" release-files/Shtabium-Bridge-macos-arm64.app.tar.gz.sig
fi
