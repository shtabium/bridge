import { build } from "esbuild";
import { readFile, writeFile, mkdir } from "node:fs/promises";
import { dirname } from "node:path";
export async function writeIfChanged(path, bytes) {
  const value = Buffer.from(bytes);
  try {
    if ((await readFile(path)).equals(value)) return;
  } catch (error) {
    if (error.code !== "ENOENT") throw error;
  }
  await mkdir(dirname(path), { recursive: true });
  await writeFile(path, value);
}
export async function buildOutput(options) {
  const result = await build({
    ...options,
    // Catalogs contain precompiled ICU ASTs; never ship the message parser.
    alias: {
      "@formatjs/icu-messageformat-parser":
        "@formatjs/icu-messageformat-parser/no-parser.js",
      ...options.alias,
    },
    write: false,
  });
  for (const output of result.outputFiles)
    await writeIfChanged(output.path, output.contents);
}
