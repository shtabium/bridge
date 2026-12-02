import { build } from "esbuild";
import { mkdir, copyFile, readFile } from "node:fs/promises";
await mkdir("dist", { recursive: true });
const qrNotices = await readFile(
  new URL("./QR-NOTICES.txt", import.meta.url),
  "utf8",
);
await build({
  banner: { js: `/*!\n${qrNotices}\n*/` },
  entryPoints: ["src/preview.ts"],
  bundle: true,
  outfile: "dist/preview.js",
  platform: "browser",
  format: "esm",
});
await copyFile("src/preview.html", "dist/index.html");
