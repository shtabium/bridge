#!/usr/bin/env bash
set -euo pipefail

version="$(node -p "require('./package.json').version")"
binary="$PWD/target/release/bridge-helper"
output="$PWD/release-files/Shtabium-Bridge-linux-x64.deb"
scratch="$(mktemp -d)"
trap 'rm -rf -- "$scratch"' EXIT

# Resolve dependencies against the Debian 12 build sysroot, including libc's minimum version.
mkdir -p "$scratch/debian"
cat > "$scratch/debian/control" <<'CONTROL'
Source: shtabium-bridge
Section: utils
Priority: optional
Maintainer: Shtabium <support@shtabium.com>

Package: shtabium-bridge
Architecture: amd64
Description: Shtabium Bridge command line helper
CONTROL
package="$scratch/debian/shtabium-bridge"
install -Dm755 "$binary" "$package/usr/bin/bridge-helper"
depends="$(cd "$scratch" && dpkg-shlibdeps -O "$package/usr/bin/bridge-helper")"
depends="${depends#shlibs:Depends=}"

install -Dm644 scripts/ci/README-linux.txt "$package/usr/share/doc/shtabium-bridge/README"
install -Dm644 LICENSE "$package/usr/share/doc/shtabium-bridge/copyright"
mkdir -p "$package/DEBIAN" release-files
cat > "$package/DEBIAN/control" <<CONTROL
Package: shtabium-bridge
Version: $version
Architecture: amd64
Maintainer: Shtabium <support@shtabium.com>
Section: utils
Priority: optional
Depends: $depends, ca-certificates
Description: Shtabium Bridge command line helper
 Includes the local helper and diagnostics for Linux x86-64.
CONTROL
dpkg-deb --root-owner-group --build "$package" "$output"
