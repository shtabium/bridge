import { readdir, readFile, writeFile } from "node:fs/promises";

const root = new URL("../", import.meta.url);
const read = (path) => readFile(new URL(path, root), "utf8");
const write = (path, value) => writeFile(new URL(path, root), value);
const update = async (path, transform) => {
  const source = await read(path);
  const normalized = source.replaceAll("\r\n", "\n");
  const next = transform(normalized);
  if (normalized !== next)
    await write(path, source === normalized ? next : next.replaceAll("\n", "\r\n"));
};

const packages = [
  "packages/bridge-ui",
  "packages/bridge-contracts",
  "packages/bridge-inject",
  "packages/bridge-i18n",
  "apps/bridge-manager",
];
const jsonPaths = [
  "package.json",
  ...packages.map((path) => `${path}/package.json`),
  "apps/bridge-manager/src-tauri/tauri.conf.json",
];
const manager = "apps/bridge-manager/src-tauri";
const tomlPaths = ["Cargo.toml", `${manager}/Cargo.toml`];
const packageVersion = /(\[(?:workspace\.)?package\]\n[^[]*?^version\s*=\s*")([^"]+)(")/m;
const stableVersion = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/;
const baseline = JSON.parse(await read("package.json")).version;
const [command, requested] = process.argv.slice(2);
if (command !== undefined && (command !== "--set" || !stableVersion.test(requested ?? "")))
  throw new Error("Use --set with a numeric version such as 0.1.1");
const expected = requested ?? baseline;
if (!stableVersion.test(expected)) throw new Error(`Invalid package version: ${expected}`);

async function localRustPackages() {
  const dirs = await readdir(new URL("crates/", root), { withFileTypes: true });
  const manifests = [
    "apps/bridge-helper/Cargo.toml",
    ...dirs.filter((dir) => dir.isDirectory()).map((dir) => `crates/${dir.name}/Cargo.toml`),
  ];
  return Promise.all(manifests.map(async (path) => {
    const source = await read(path);
    const name = source.match(/^name\s*=\s*"([^"]+)"/m)?.[1];
    if (!name || !/^version\.workspace\s*=\s*true$/m.test(source))
      throw new Error(`Missing inherited workspace package in ${path}`);
    return name;
  }));
}

const rustWorkspace = await localRustPackages();
function mapCargoLock(source, names, visit) {
  const seen = new Set();
  const next = source.replace(/(\[\[package\]\]\nname = "([^"]+)"\nversion = ")([^"]+)(")([\s\S]*?)(?=\n\[\[package\]\]|$)/g,
    (section, start, name, version, end, body) => {
      if (!names.includes(name) || /^source = /m.test(body)) return section;
      if (seen.has(name)) throw new Error(`Duplicate local package ${name}`);
      seen.add(name);
      return start + visit(name, version) + end + body;
    });
  for (const name of names) {
    if (!seen.has(name)) throw new Error(`Missing local package ${name} in Cargo.lock`);
  }
  return next;
}

const locks = [
  ["Cargo.lock", rustWorkspace],
  [`${manager}/Cargo.lock`, [...rustWorkspace, "bridge-manager"]],
];
const mismatches = [];
function verify(path, actual) {
  if (actual !== expected) mismatches.push(`${path}: ${actual ?? "missing"}`);
}
function packageJsonVersion(path, source) {
  const json = JSON.parse(source);
  if (requested && json.version !== expected) {
    json.version = expected;
    return JSON.stringify(json, null, 2) + "\n";
  }
  verify(path, json.version);
  return source;
}
for (const path of jsonPaths) await update(path, (source) => packageJsonVersion(path, source));
for (const path of tomlPaths) await update(path, (source) => {
  if (!source.match(packageVersion)) throw new Error(`Missing package version in ${path}`);
  return source.replace(packageVersion, (_, start, version, end) => {
    if (requested) return start + expected + end;
    verify(path, version);
    return start + version + end;
  });
});
await update("package-lock.json", (source) => {
  const lock = JSON.parse(source);
  let changed = false;
  for (const [name, metadata] of [
    ["package-lock.json", lock],
    ...["", ...packages].map((path) => [`package-lock.json packages[${path}]`, lock.packages[path]]),
  ]) {
    if (!metadata) throw new Error(`Missing ${name}`);
    if (requested && metadata.version !== expected) {
      metadata.version = expected;
      changed = true;
    }
    verify(name, metadata.version);
  }
  return changed ? JSON.stringify(lock, null, 2) + "\n" : source;
});
for (const [path, names] of locks) await update(path, (source) =>
  mapCargoLock(source, names, (name, version) => {
    if (requested) return expected;
    verify(`${path} (${name})`, version);
    return version;
  }));
if (mismatches.length) throw new Error(`Expected ${expected}, found:\n${mismatches.join("\n")}`);
console.log(`All Bridge package and lockfile versions are ${expected}.`);
