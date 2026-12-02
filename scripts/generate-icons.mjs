// Development asset generator; dependencies are isolated from the product.
// npm install --prefix /tmp/bridge-icon-tools --no-save @resvg/resvg-js pngjs
// node scripts/generate-icons.mjs /tmp/bridge-icon-tools
import { createRequire } from "node:module";
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { resolve } from "node:path";
const require = createRequire(
  resolve(process.argv[2] ?? "/tmp/bridge-icon-tools", "package.json"),
);
const { Resvg } = require("@resvg/resvg-js");
const { PNG } = require("pngjs");
const directory = resolve("apps/bridge-manager/src-tauri/icons");
const source = readFileSync(resolve(directory, "icon.svg"), "utf8");
const viewBox = source.match(/viewBox="([^"]+)"/)?.[1];
if (!viewBox) throw Error("SVG viewBox required");
const [, , width, height] = viewBox.split(/\s+/).map(Number);
const body = source.replace(/<svg\b[^>]*>/, "").replace(/<\/svg>\s*$/, "");
// Keep the monochrome variant on exactly the same source paths/viewBox.
writeFileSync(
  resolve(directory, "white_icon.svg"),
  source
    .replace(/fill="url\([^"]+\)"/g, 'fill="white"')
    .replace(/<defs>[\s\S]*?<\/defs>/, ""),
);
function render(size, template = false, tray = false) {
  const padding = tray ? (size <= 24 ? 1 : 2) : size * 0.06;
  const scale = (size - 2 * padding) / Math.max(width, height);
  const h = height * scale;
  // Fit the original viewBox uniformly; square canvases use transparent padding.
  const w = width * scale;
  const art = template
    ? body.replace(/fill="url\([^"]+\)"/g, 'fill="#000000"')
    : body;
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}" viewBox="0 0 ${size} ${size}"><svg x="${(size - w) / 2}" y="${(size - h) / 2}" width="${w}" height="${h}" viewBox="${viewBox}" preserveAspectRatio="xMidYMid meet">${art}</svg></svg>`;
  const bytes = new Resvg(svg).render().asPng();
  const image = PNG.sync.read(bytes);
  if (image.data[3] !== 0) throw Error("Background is not transparent");
  let opaque = 0;
  for (let i = 3; i < image.data.length; i += 4) if (image.data[i]) opaque++;
  if (!opaque || opaque === size * size) throw Error("Empty or opaque icon");
  return bytes;
}
const sizes = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];
const frames = sizes.map((size) => ({ size, bytes: render(size) }));
const header = Buffer.alloc(6 + 16 * frames.length);
header.writeUInt16LE(1, 2);
header.writeUInt16LE(frames.length, 4);
let offset = header.length;
frames.forEach(({ size, bytes }, i) => {
  const p = 6 + 16 * i;
  header[p] = header[p + 1] = size === 256 ? 0 : size;
  header.writeUInt16LE(1, p + 4);
  header.writeUInt16LE(32, p + 6);
  header.writeUInt32LE(bytes.length, p + 8);
  header.writeUInt32LE(offset, p + 12);
  offset += bytes.length;
});
writeFileSync(
  resolve(directory, "icon.ico"),
  Buffer.concat([header, ...frames.map((f) => f.bytes)]),
);
for (const size of [32, 128, 256, 512, 1024])
  writeFileSync(resolve(directory, `${size}x${size}.png`), render(size));
writeFileSync(resolve(directory, "icon.png"), render(256));
const chunks = [
  [16, "icp4"],
  [32, "icp5"],
  [64, "icp6"],
  [128, "ic07"],
  [256, "ic08"],
  [512, "ic09"],
  [1024, "ic10"],
].map(([size, type]) => {
  const png = render(size),
    header = Buffer.alloc(8);
  header.write(type);
  header.writeUInt32BE(png.length + 8, 4);
  return Buffer.concat([header, png]);
});
const icns = Buffer.alloc(8);
icns.write("icns");
icns.writeUInt32BE(8 + chunks.reduce((n, c) => n + c.length, 0), 4);
writeFileSync(
  resolve(directory, "icon.icns"),
  Buffer.concat([icns, ...chunks]),
);
const trayDir = resolve(directory, "tray");
mkdirSync(trayDir, { recursive: true });
for (const size of [16, 20, 22, 24, 32, 40, 44, 48, 64]) {
  writeFileSync(
    resolve(trayDir, `windows-${size}.png`),
    render(size, false, true),
  );
  writeFileSync(
    resolve(trayDir, `macos-template-${size}.png`),
    render(size, true, true),
  );
}
// Preview small icons at actual size and at 3x, on both desktop backgrounds.
const preview = new PNG({ width: 720, height: 240 });
const previewSizes = [16, 20, 24, 32];
for (let y = 0; y < 240; y++)
  for (let x = 0; x < 720; x++) {
    const i = (y * 720 + x) * 4,
      v = y < 120 ? 245 : 30;
    preview.data[i] = preview.data[i + 1] = preview.data[i + 2] = v;
    preview.data[i + 3] = 255;
  }
for (const [column, size] of previewSizes.entries())
  for (const row of [0, 1]) {
    const png = PNG.sync.read(render(size, false, true));
    for (const zoom of [1, 3])
      for (let y = 0; y < size * zoom; y++)
        for (let x = 0; x < size * zoom; x++) {
          const src = (Math.floor(y / zoom) * size + Math.floor(x / zoom)) * 4;
          const dst =
            ((row * 120 + 8 + y) * 720 +
              column * 180 +
              (zoom === 1 ? 8 : 60) +
              x) *
            4;
          const a = png.data[src + 3] / 255;
          for (let c = 0; c < 3; c++)
            preview.data[dst + c] = Math.round(
              png.data[src + c] * a + preview.data[dst + c] * (1 - a),
            );
        }
  }
writeFileSync(resolve(directory, "preview.png"), PNG.sync.write(preview));
console.log(
  `Generated transparent ICO (${sizes.join(", ")} px), ICNS, application PNGs and Windows/macOS tray assets.`,
);
