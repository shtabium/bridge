import { createHash } from "node:crypto";
import { readFile, writeFile, readdir, mkdir } from "node:fs/promises";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { spawnSync } from "node:child_process";
const hash = (value) => createHash("sha256").update(value).digest("hex");
const excluded = new Set([
  "node_modules",
  "dist",
  "target",
  "test",
  "tests",
  ".git",
]);
async function files(root, name) {
  const path = resolve(root, name);
  let entries;
  try {
    entries = await readdir(path, { withFileTypes: true });
  } catch (error) {
    if (error.code === "ENOENT") return [[name, "missing"]];
    if (error.code === "ENOTDIR") return [[name, hash(await readFile(path))]];
    throw error;
  }
  const result = [];
  for (const entry of entries.sort((a, b) => a.name.localeCompare(b.name))) {
    if (excluded.has(entry.name)) continue;
    if (entry.isSymbolicLink())
      throw Error(`Unsupported frontend source symlink: ${name}/${entry.name}`);
    result.push(...(await files(root, `${name}/${entry.name}`)));
  }
  return result;
}
async function inputs(root, job) {
  const entries = [];
  for (const path of [
    "package.json",
    "package-lock.json",
    "tsconfig.json",
    "packages",
    "scripts/build-output.mjs",
    "scripts/windows/build-frontends.mjs",
    ...job.inputs,
  ])
    entries.push(...(await files(root, path)));
  return hash(
    JSON.stringify({
      entries,
      node: process.version,
      platform: process.platform,
      arch: process.arch,
      nodeEnv: process.env.NODE_ENV,
      esbuild: process.env.ESBUILD_BINARY_PATH,
    }),
  );
}
async function outputs(root, job) {
  const result = {};
  for (const path of job.outputs) {
    try {
      result[path] = hash(await readFile(resolve(root, path)));
    } catch (error) {
      if (error.code === "ENOENT") return null;
      throw error;
    }
  }
  return result;
}
export const jobs = [
  {
    name: "injection",
    directory: "packages/bridge-inject",
    inputs: [],
    outputs: ["packages/bridge-inject/dist/bridge-inject.js"],
  },
  {
    name: "manager",
    directory: "apps/bridge-manager",
    inputs: [
      "apps/bridge-manager/src",
      "apps/bridge-manager/build.mjs",
      "apps/bridge-manager/package.json",
      "apps/bridge-manager/tsconfig.json",
    ],
    outputs: [
      "apps/bridge-manager/dist/manager.js",
      "apps/bridge-manager/dist/tray.js",
      "apps/bridge-manager/dist/index.html",
      "apps/bridge-manager/dist/tray.html",
      "apps/bridge-manager/dist/launcher.css",
    ],
  },
];
export async function buildFrontends({
  root,
  cacheFile,
  tasks = jobs,
  run,
  log = console.log,
}) {
  let cache;
  try {
    cache = JSON.parse(await readFile(cacheFile, "utf8"));
  } catch {
    cache = {};
  }
  const reports = [];
  for (const job of tasks) {
    const start = performance.now();
    const key = await inputs(root, job);
    const old = cache[job.name];
    const existing = await outputs(root, job);
    const hit =
      old?.input === key &&
      existing &&
      JSON.stringify(old.outputs) === JSON.stringify(existing);
    if (!hit) {
      delete cache[job.name];
      if (run) await run(job);
      else {
        const result = spawnSync(
          process.execPath,
          [resolve(root, job.directory, "build.mjs")],
          { cwd: resolve(root, job.directory), stdio: "inherit" },
        );
        if (result.error || result.status !== 0)
          throw Error(`Frontend ${job.name} build failed`, {
            cause: result.error,
          });
      }
      const built = await outputs(root, job);
      if (!built) throw Error(`Frontend ${job.name} output missing`);
      if ((await inputs(root, job)) !== key)
        throw Error("Frontend source changed during build; packaging refused");
      cache[job.name] = { input: key, outputs: built };
    }
    reports.push({
      name: job.name,
      cached: Boolean(hit),
      milliseconds: Math.round(performance.now() - start),
    });
    log(
      `Frontend ${job.name}: ${hit ? "unchanged, reused" : "built"} (${reports.at(-1).milliseconds} ms).`,
    );
  }
  await mkdir(dirname(cacheFile), { recursive: true });
  await writeFile(cacheFile, JSON.stringify(cache));
  return reports;
}
if (
  process.argv[1] &&
  resolve(process.argv[1]) === fileURLToPath(import.meta.url)
) {
  const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
  const cacheFile =
    process.argv[2] ||
    resolve(
      root,
      process.env.CARGO_TARGET_DIR || "target",
      ".bridge-native-frontends.json",
    );
  try {
    await buildFrontends({ root, cacheFile });
    const source = await readFile(resolve(root, jobs[0].outputs[0]));
    if (source.length === 0) throw Error("Packaged injection is empty");
    new TextDecoder("utf-8", { fatal: true }).decode(source);
    console.log(`Validated injection: ${source.length} bytes.`);
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
