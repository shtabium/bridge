# Application and tray icons

Source: owner-supplied `icon.svg`, preserved unchanged. Generated assets replace the temporary geometric development icon. Ownership/licensing of the supplied artwork must be established before public distribution.

All raster assets have transparent RGBA backgrounds. Application and tray icons preserve the original 944:1062 aspect ratio using uniform scaling, centered on square transparent canvases. No horizontal expansion, vertical compression or cropping is applied. Each size is rendered directly from SVG, rather than enlarged from a small PNG.

- `white_icon.svg`: white silhouette generated from the original SVG paths and viewBox, with no geometry changes.
- `icon.ico`: PNG-backed 32-bit Windows frames at 16, 20, 24, 32, 40, 48, 64, 96, 128 and 256 pixels. Used for the executable and window/taskbar icon on rebuild.
- `icon.icns`: macOS application/Dock artwork at 16, 32, 64, 128, 256, 512 and 1024 pixels. Assets only; macOS packaging/runtime remains unverified.
- `icon.png` and square size-named PNGs: transparent application artwork; `icon.png` is 256 pixels.
- `tray/windows-{size}.png`: gradient artwork with tighter tray padding at common Windows DPI sizes.
- `tray/macos-template-{size}.png`: black silhouette with original alpha/geometry for macOS menu-bar template rendering. Use 22 pixels at normal scale and 44 pixels for Retina, with Tauri's tray `icon_as_template(true)` on macOS. Other sizes are provided for layout/DPI choices.
- `preview.png`: small Windows tray artwork at actual size and 3x pixel enlargement, on light/dark backgrounds. This diagnostic preview has backgrounds; the actual icon files do not.

The Windows source now implements a tray icon using its embedded application artwork, with connection status, diagnostics, detach and quit actions. The earlier r2 package predates that integration and must not be used to validate current source. Current Windows package evidence is in the local implementation status file; rebuilding uses [BUILD.md](../../../../docs/implementation/BUILD.md). The dedicated tray PNGs remain available for future DPI/style tuning. macOS menu-bar behavior and packaging remain unverified. App bundle icon configuration does not enable an installer. Windows may cache old pinned shortcut icons; unpin/re-pin after rebuilding if needed.

The bright original gradient has lower contrast on light backgrounds. Transparency and clean rendering are verified; visual acceptance on actual Windows/macOS taskbars and menu bars remains a hand test. Tiny icons are limited by their pixel grid; the artwork is preserved rather than silently redesigned.

Regenerate from the repository root using isolated development dependencies:

```sh
npm install --prefix /tmp/bridge-icon-tools --no-save @resvg/resvg-js@2.6.2 pngjs@7.0.0
node scripts/generate-icons.mjs /tmp/bridge-icon-tools
```

The generator lives at `scripts/generate-icons.mjs`; tools are outside the product dependency graph. It writes ICO, ICNS, PNG and preview assets and checks transparent corners/nonempty artwork. It regenerates the derived white SVG and does not alter the source `icon.svg`.
