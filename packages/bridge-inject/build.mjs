import { buildOutput } from "../../scripts/build-output.mjs";
import { readFile } from "node:fs/promises";
const qrNotices = await readFile(
  new URL("../bridge-ui/QR-NOTICES.txt", import.meta.url),
  "utf8",
);
await buildOutput({
  banner: { js: `/*!\n${qrNotices}\n*/` },
  entryPoints: ["src/index.ts"],
  bundle: true,
  minify: true,
  // The loader and CDP transport accept UTF-8; ASCII escapes triple Cyrillic catalogs.
  charset: "utf8",
  outfile: "dist/bridge-inject.js",
  platform: "browser",
  format: "iife",
  globalName: "ShtabiumBridgeInjection",
});

const source = await readFile("dist/bridge-inject.js");
if (source.length === 0)
  throw new Error("Injection bundle is empty. Packaging refused.");
new TextDecoder("utf-8", { fatal: true }).decode(source);
console.log(`Injection bundle: ${source.length} bytes.`);
