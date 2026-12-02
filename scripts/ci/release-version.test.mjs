import assert from "node:assert/strict";
import test from "node:test";
import { planRelease } from "./release-version.mjs";

const [older, previous, current, unrelated] = ["a", "b", "c", "d"].map((c) => c.repeat(40));
const chain = [older, previous, current];
const isAncestor = (a, b) => a === b ||
  (chain.includes(a) && chain.includes(b) && chain.indexOf(a) < chain.indexOf(b));
const release = (version, source, draft = false, prerelease = false) => ({
  tag_name: version, target_commitish: source, draft, prerelease,
});
const tag = (version, source) => ({ version, source });
const plan = (overrides = {}) => planRelease({
  baseline: "0.1.0", sha: current, releases: [], tags: [], isAncestor, ...overrides,
});

test("the historical preview does not consume the first stable number", () => {
  assert.deepEqual(plan({
    releases: [release("bridge-main-67", previous, false, true)],
    tags: [tag("bridge-main-67", previous)],
  }), { version: "0.1.0", previous: undefined });
});

test("the next version uses numeric ordering and supports a higher committed floor", () => {
  const releases = [release("0.1.9", older), release("0.1.10", previous)];
  assert.deepEqual(plan({ releases }), { version: "0.1.11", previous });
  assert.deepEqual(plan({ releases, baseline: "0.2.0" }), { version: "0.2.0", previous });
});

test("retries keep a reserved tag whether or not the draft was created", () => {
  const tags = [tag("0.1.1", current)];
  const releases = [release("0.1.0", previous)];
  assert.deepEqual(plan({ tags, releases }), { version: "0.1.1", previous });
  assert.deepEqual(plan({ tags, releases: [...releases, release("0.1.1", current, true)] }),
    { version: "0.1.1", previous });
});

test("a published source or an older queued run cannot publish again", () => {
  const releases = [release("0.1.1", current)];
  assert.equal(plan({ releases }), null);
  assert.equal(plan({ releases, sha: previous }), null);
});

test("a rewrite or disagreement about a released tag refuses to publish", () => {
  assert.throws(() => plan({ releases: [release("0.1.0", unrelated)] }), /no longer descends/);
  assert.throws(() => plan({
    releases: [release("0.1.0", previous)],
    tags: [tag("0.1.0", older)],
  }), /disagree/);
});

test("stamping a Windows checkout updates local lock entries and preserves CRLF", async () => {
  const { execFileSync } = await import("node:child_process");
  const { mkdir, mkdtemp, readFile, readdir, rm, writeFile } = await import("node:fs/promises");
  const { tmpdir } = await import("node:os");
  const { dirname, join } = await import("node:path");
  const root = new URL("../../", import.meta.url);
  const scratch = await mkdtemp(join(tmpdir(), "bridge-version-"));
  const packages = ["bridge-contracts", "bridge-i18n", "bridge-inject", "bridge-ui"];
  const manager = "apps/bridge-manager/src-tauri";
  try {
    const crates = await readdir(new URL("crates/", root));
    for (const path of [
      "scripts/check-version.mjs", "package.json", "package-lock.json", "Cargo.toml", "Cargo.lock",
      "apps/bridge-helper/Cargo.toml", "apps/bridge-manager/package.json", `${manager}/Cargo.toml`,
      `${manager}/Cargo.lock`, `${manager}/tauri.conf.json`,
      ...crates.map((name) => `crates/${name}/Cargo.toml`),
      ...packages.map((name) => `packages/${name}/package.json`),
    ]) {
      const dest = join(scratch, path);
      const text = await readFile(new URL(path, root), "utf8");
      await mkdir(dirname(dest), { recursive: true });
      await writeFile(dest, text.replace(/\r?\n/g, "\r\n"));
    }
    const baseline = JSON.parse(await readFile(join(scratch, "package.json"), "utf8")).version;
    const [major, minor, patch] = baseline.split(".");
    const version = `${major}.${minor}.${BigInt(patch) + 1n}`;
    for (const args of [["--set", version], []]) {
      const output = execFileSync(process.execPath, ["scripts/check-version.mjs", ...args],
        { cwd: scratch, encoding: "utf8" });
      assert.ok(output.includes(version));
    }
    const lock = await readFile(join(scratch, manager, "Cargo.lock"), "utf8");
    assert.match(lock, /name = "byteorder-lite"\r\nversion = "0\.1\.0"\r\n/);
    assert.ok(lock.includes(`name = "bridge-manager"\r\nversion = "${version}"\r\n`));
    assert.doesNotMatch(lock, /(?<!\r)\n/);
  } finally {
    await rm(scratch, { recursive: true, force: true });
  }
});
