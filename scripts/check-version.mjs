import { readFile } from "node:fs/promises";

const root = new URL("../", import.meta.url);

async function readJson(path) {
  return JSON.parse(await readFile(new URL(path, root), "utf8"));
}

async function readTomlVersion(path) {
  const source = await readFile(new URL(path, root), "utf8");
  const match = source.match(
    /\[(?:workspace\.)?package\][\s\S]*?^version\s*=\s*"([^"]+)"/m,
  );
  if (!match) throw new Error(`Missing package version in ${path}`);
  return match[1];
}

const packageJson = await readJson("package.json");
const expected = packageJson.version;
const jsonPaths = [
  "packages/bridge-ui/package.json",
  "packages/bridge-contracts/package.json",
  "packages/bridge-inject/package.json",
  "packages/bridge-i18n/package.json",
  "apps/bridge-manager/package.json",
  "apps/bridge-manager/src-tauri/tauri.conf.json",
];
const tomlPaths = ["Cargo.toml", "apps/bridge-manager/src-tauri/Cargo.toml"];

const mismatches = [];
for (const path of jsonPaths) {
  const actual = (await readJson(path)).version;
  if (actual !== expected) mismatches.push(`${path}: ${actual ?? "missing"}`);
}
for (const path of tomlPaths) {
  const actual = await readTomlVersion(path);
  if (actual !== expected) mismatches.push(`${path}: ${actual}`);
}

if (mismatches.length > 0) {
  console.error(`Version mismatch. Expected ${expected}.`);
  for (const mismatch of mismatches) console.error(`- ${mismatch}`);
  process.exit(1);
}

console.log(`All Bridge package versions are ${expected}.`);
