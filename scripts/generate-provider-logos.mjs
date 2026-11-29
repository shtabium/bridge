import { readFile, writeFile } from "node:fs/promises";
const source = new URL(
  "../apps/bridge-manager/src-tauri/icons/ai_providers_icons/",
  import.meta.url,
);
const names = [
  "openai",
  "anthropic",
  "gemini",
  "deepseek",
  "xai",
  "qwen",
  "zai",
  "minimax",
  "openrouter",
  "kimi",
];
const logos = {};
for (const name of names) {
  logos[name] = {};
  for (const [variant, path] of [
    ["color", `${name}.svg`],
    ["white", `white/${name}.svg`],
    ["black", `black/${name}.svg`],
  ]) {
    logos[name][variant] = (
      await readFile(new URL(path, source), "utf8")
    ).trim();
  }
}
await writeFile(
  new URL("../packages/bridge-ui/src/provider-logos.json", import.meta.url),
  JSON.stringify(logos, null, 2) + "\n",
);
