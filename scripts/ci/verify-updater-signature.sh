#!/usr/bin/env bash
set -euo pipefail
: "${BRIDGE_UPDATE_PUBLIC_KEY:?Missing Tauri public key}"
: "${BRIDGE_RELEASE_VERSION:?Missing release version}"
scratch="$(mktemp -d)"
trap 'rm -f -- "$scratch/updater.pub" "$scratch/updater.sig"; rmdir -- "$scratch"' EXIT
printf '%s' "$BRIDGE_UPDATE_PUBLIC_KEY" | base64 --decode > "$scratch/updater.pub"
for asset in "$@"; do
  base64 --decode "$asset.sig" > "$scratch/updater.sig"
  minisign -Vq -p "$scratch/updater.pub" -x "$scratch/updater.sig" -m "$asset"
  signed_version="$(awk -F '\t' '/^trusted comment:/ { for (i = 2; i <= NF; i++) if ($i ~ /^version:/) print substr($i, 9) }' "$scratch/updater.sig")"
  if [[ "$signed_version" != "$BRIDGE_RELEASE_VERSION" ]]; then
    echo "Signature does not bind $asset to $BRIDGE_RELEASE_VERSION" >&2
    exit 1
  fi
done
