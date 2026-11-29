import { buildOutput, writeIfChanged } from "../../scripts/build-output.mjs";
import { mkdir, readFile } from "node:fs/promises";
await mkdir("dist", { recursive: true });
await buildOutput({
  entryPoints: ["src/main.ts"],
  bundle: true,
  outfile: "dist/manager.js",
  platform: "browser",
  format: "esm",
});
await writeIfChanged("dist/index.html", await readFile("src/index.html"));
await writeIfChanged("dist/launcher.css", await readFile("src/launcher.css"));

await buildOutput({
  entryPoints: ["src/tray.ts"],
  bundle: true,
  outfile: "dist/tray.js",
  platform: "browser",
  format: "esm",
});
await writeIfChanged("dist/tray.html", await readFile("src/tray.html"));
