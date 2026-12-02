#!/usr/bin/env bash
set -euo pipefail

node scripts/check-version.mjs
version="$(node -p "require('./package.json').version")"
assets=(
  Shtabium-Bridge-macos-arm64.dmg
  Shtabium-Bridge-windows-x64-setup.exe
  Shtabium-Bridge-linux-x64.deb
)
case "${GITHUB_REF:?}" in
  refs/heads/main)
    tag="bridge-main-${GITHUB_RUN_NUMBER:?}"
    release_flags=(--prerelease --latest=false --target "${GITHUB_SHA:?}")
    ;;
  "refs/tags/v$version")
    tag="v$version"
    release_flags=(--verify-tag --latest)
    assets+=(
      Shtabium-Bridge-macos-arm64.app.tar.gz
      Shtabium-Bridge-macos-arm64.app.tar.gz.sig
      Shtabium-Bridge-windows-x64-setup.exe.sig
    )
    ;;
  *)
    echo "Release requires main or a tag matching v$version" >&2
    exit 1
    ;;
esac

scratch="$(mktemp -d)"
trap 'rm -f -- "$scratch/notes.md"; rmdir -- "$scratch"' EXIT
cd release-files
for asset in "${assets[@]}"; do
  test -s "$asset" || { echo "Missing release asset: $asset" >&2; exit 1; }
done

export BRIDGE_RELEASE_VERSION="$version" BRIDGE_RELEASE_TAG="$tag"
if [[ "$tag" == "v$version" ]]; then
  BRIDGE_RELEASE_NOTES_PATH="$scratch/notes.md" node --input-type=module - > latest.json <<'JS'
import { readFileSync, writeFileSync } from "node:fs";

const { BRIDGE_RELEASE_VERSION: version, GITHUB_SERVER_URL, GITHUB_REPOSITORY, BRIDGE_RELEASE_TAG: tag } = process.env;
const base = `${GITHUB_SERVER_URL}/${GITHUB_REPOSITORY}/releases/download/${tag}`;
const changelog = readFileSync("../CHANGELOG.md", "utf8");
const header = changelog.match(new RegExp(`^## (?:\\[v?${version.replaceAll(".", "\\.")}\\]|v?${version.replaceAll(".", "\\.")})(?=\\s|$)[^\\n]*\\n`, "m"));
const notes = header && changelog.slice(header.index + header[0].length).split(/^## /m, 1)[0].trim();
if (!notes) throw new Error(`Add release notes under "## ${version}" in CHANGELOG.md before tagging`);

const artifact = (name) => {
  const signature = readFileSync(`${name}.sig`, "utf8").trim();
  if (!signature) throw new Error(`Missing updater signature for ${name}`);
  return { url: `${base}/${name}`, signature };
};
const windows = artifact("Shtabium-Bridge-windows-x64-setup.exe");
const macos = artifact("Shtabium-Bridge-macos-arm64.app.tar.gz");
writeFileSync(process.env.BRIDGE_RELEASE_NOTES_PATH, `${notes}\n`);
console.log(JSON.stringify({
  version,
  notes,
  pub_date: new Date().toISOString(),
  platforms: {
    "windows-x86_64-nsis": windows,
    "windows-x86_64": windows,
    "darwin-aarch64-app": macos,
    "darwin-aarch64": macos,
  },
}, null, 2));
JS
  assets+=(latest.json)
else
  node --input-type=module - "${assets[@]}" > build-manifest.json <<'JS'
const { GITHUB_SHA: commit, GITHUB_RUN_NUMBER: run, BRIDGE_RELEASE_VERSION: version } = process.env;
console.log(JSON.stringify({
  channel: "main",
  commit,
  run: Number(run),
  version,
  signed: false,
  artifacts: process.argv.slice(2),
}, null, 2));
JS
  assets+=(build-manifest.json)
  cat > "$scratch/notes.md" <<NOTES
Built from \`${GITHUB_SHA:?}\` by [GitHub Actions](${GITHUB_SERVER_URL:?}/${GITHUB_REPOSITORY:?}/actions/runs/${GITHUB_RUN_ID:?}).

This candidate includes an unsigned Windows x64 NSIS installer, an ad hoc signed Apple Silicon DMG and a Ubuntu x64 command line helper package. Automatic updates are disabled in candidate builds.
NOTES
fi

sha256sum "${assets[@]}" > SHA256SUMS
assets+=(SHA256SUMS)

# GitHub CLI uploads all assets to a draft before it publishes the release.
gh release create "$tag" "${assets[@]}" "${release_flags[@]}" \
  --repo "${GITHUB_REPOSITORY:?}" \
  --title "Shtabium Bridge $tag" \
  --notes-file "$scratch/notes.md"
