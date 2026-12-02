#!/usr/bin/env bash
set -euo pipefail

: "${BRIDGE_RELEASE_VERSION:?}" "${BRIDGE_UPDATE_PUBLIC_KEY:?}" "${GITHUB_SHA:?}" "${GITHUB_REPOSITORY:?}" "${GITHUB_SERVER_URL:?}"
[[ "${GITHUB_REF:?}" == refs/heads/main && "$(git rev-parse HEAD)" == "$GITHUB_SHA" ]]
version="$BRIDGE_RELEASE_VERSION"
[[ "$version" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]
repo="$GITHUB_REPOSITORY"
scratch="$(mktemp -d)"
trap 'rm -rf -- "$scratch"' EXIT

# Recheck the version under the release lock before making it public.
GITHUB_OUTPUT="$scratch/plan" node scripts/ci/release-version.mjs plan
if [[ ! -s "$scratch/plan" ]]; then
  echo "This main commit is already published or superseded."
  exit 0
fi
[[ "$(sed -n 's/^version=//p' "$scratch/plan")" == "$version" ]]
previous="$(sed -n 's/^previous=//p' "$scratch/plan")"

awk -v heading="## $version" '
  $0 == heading { found=1; next }
  found && /^## / { exit }
  found { print }
' CHANGELOG.md > "$scratch/notes.md"
if ! grep -q '[^[:space:]]' "$scratch/notes.md"; then
  [[ "$previous" =~ ^[0-9a-f]{40}$ ]]
  printf 'Changes in this release:\n\n' > "$scratch/notes.md"
  git log --format='- %s' --no-merges "$previous..$GITHUB_SHA" >> "$scratch/notes.md"
  printf '\n[Full diff](%s/%s/compare/%s...%s)\n' "$GITHUB_SERVER_URL" "$repo" "$previous" "$GITHUB_SHA" >> "$scratch/notes.md"
fi

assets=(
  Shtabium-Bridge-macos-arm64.dmg
  Shtabium-Bridge-windows-x64-setup.exe
  Shtabium-Bridge-linux-x64.deb
  Shtabium-Bridge-macos-arm64.app.tar.gz
  Shtabium-Bridge-macos-arm64.app.tar.gz.sig
  Shtabium-Bridge-windows-x64-setup.exe.sig
)
cd release-files
for asset in "${assets[@]}"; do test -s "$asset"; done
[[ "$(dpkg-deb -f Shtabium-Bridge-linux-x64.deb Version)" == "$version" ]]

# Tauri wraps minisign's text key and signatures in base64. Verify the actual
# bytes users will download with the same public key compiled into the manager.
printf '%s' "$BRIDGE_UPDATE_PUBLIC_KEY" | base64 --decode > "$scratch/updater.pub"
for asset in Shtabium-Bridge-windows-x64-setup.exe Shtabium-Bridge-macos-arm64.app.tar.gz; do
  base64 --decode "$asset.sig" > "$scratch/updater.sig"
  minisign -Vq -p "$scratch/updater.pub" -x "$scratch/updater.sig" -m "$asset"
  signed_version="$(awk -F '\t' '/^trusted comment:/ { for (i = 2; i <= NF; i++) if ($i ~ /^version:/) print substr($i, 9) }' "$scratch/updater.sig")"
  [[ "$signed_version" == "$version" ]]
done

BRIDGE_RELEASE_NOTES_PATH="$scratch/notes.md" node --input-type=module - "${assets[@]}" <<'JS'
import { readFileSync, writeFileSync } from "node:fs";
const {
  BRIDGE_RELEASE_VERSION: version, BRIDGE_RELEASE_NOTES_PATH: notesPath,
  GITHUB_SERVER_URL, GITHUB_REPOSITORY, GITHUB_SHA: commit, GITHUB_RUN_ID: run,
} = process.env;
const asset = (name) => ({
  url: `${GITHUB_SERVER_URL}/${GITHUB_REPOSITORY}/releases/download/${version}/${name}`,
  signature: readFileSync(`${name}.sig`, "utf8").trim(),
});
const windows = asset("Shtabium-Bridge-windows-x64-setup.exe");
const macos = asset("Shtabium-Bridge-macos-arm64.app.tar.gz");
const write = (path, value) => writeFileSync(path, JSON.stringify(value, null, 2) + "\n");
write("latest.json", {
  version, notes: readFileSync(notesPath, "utf8").trim(), pub_date: new Date().toISOString(),
  platforms: {
    "windows-x86_64-nsis": windows, "windows-x86_64": windows,
    "darwin-aarch64-app": macos, "darwin-aarch64": macos,
  },
});
write("build-manifest.json", {
  version, commit, run, updaterSigned: true, artifacts: process.argv.slice(2),
});
JS
assets+=(latest.json build-manifest.json)
sha256sum "${assets[@]}" > SHA256SUMS
assets+=(SHA256SUMS)

# An interrupted upload leaves only a draft. Resume it only for the same source.
release="$(gh api --paginate --slurp "repos/$repo/releases?per_page=100" |
  jq -c --arg version "$version" '[.[][] | select(.tag_name == $version)] | first // empty')"
if [[ -z "$release" ]]; then
  # Reserve the number at the source commit before creating its draft.
  # Read-only planners can see this ref even when they cannot see drafts.
  ref="refs/tags/$version"
  tagged="$(git ls-remote origin "$ref" | cut -f1)"
  if [[ -z "$tagged" ]]; then
    gh api -X POST "repos/$repo/git/refs" -f ref="$ref" -f sha="$GITHUB_SHA" --silent
  else
    [[ "$tagged" == "$GITHUB_SHA" ]]
  fi
  gh release create "$version" --draft --verify-tag --target "$GITHUB_SHA" --repo "$repo" \
    --title "Shtabium Bridge $version" --notes-file "$scratch/notes.md"
else
  jq -e --arg sha "$GITHUB_SHA" '.draft and (.prerelease | not) and .target_commitish == $sha' <<< "$release" >/dev/null
fi
gh release upload "$version" "${assets[@]}" --repo "$repo" --clobber
gh release edit "$version" --repo "$repo" --draft=false --latest
