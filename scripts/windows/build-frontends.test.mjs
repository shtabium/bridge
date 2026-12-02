import test from "node:test";
import assert from "node:assert/strict";
import {
  mkdtemp,
  mkdir,
  writeFile,
  readFile,
  stat,
  rm,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { buildFrontends } from "./build-frontends.mjs";
import { writeIfChanged } from "../build-output.mjs";
async function fixture() {
  const root = await mkdtemp(join(tmpdir(), "bridge-frontend-cache-"));
  const task = {
    name: "sample",
    directory: "app",
    inputs: ["app/src"],
    outputs: ["app/dist/bundle.js"],
  };
  await mkdir(join(root, "app/src"), { recursive: true });
  await writeFile(join(root, "app/src/main.ts"), "first");
  let builds = 0,
    fail = false;
  const run = async () => {
    builds++;
    if (fail) throw Error("build failed");
    await writeIfChanged(
      join(root, task.outputs[0]),
      await readFile(join(root, "app/src/main.ts")),
    );
  };
  const build = () =>
    buildFrontends({
      root,
      cacheFile: join(root, "cache.json"),
      tasks: [task],
      run,
      log: () => {},
    });
  return {
    root,
    task,
    build,
    get builds() {
      return builds;
    },
    set fail(value) {
      fail = value;
    },
    close: () => rm(root, { recursive: true, force: true }),
  };
}
test("unchanged source and verified outputs skip work without touching artifact timestamps", async () => {
  const f = await fixture();
  try {
    assert.equal((await f.build())[0].cached, false);
    const before = (await stat(join(f.root, f.task.outputs[0]))).mtimeMs;
    assert.equal((await f.build())[0].cached, true);
    assert.equal(f.builds, 1);
    assert.equal((await stat(join(f.root, f.task.outputs[0]))).mtimeMs, before);
  } finally {
    await f.close();
  }
});
test("changed/deleted inputs, tampered/missing outputs and shared package changes rebuild", async () => {
  const f = await fixture();
  try {
    await f.build();
    for (const action of [
      () => writeFile(join(f.root, "app/src/main.ts"), "second"),
      () => writeFile(join(f.root, f.task.outputs[0]), "tampered"),
      () => rm(join(f.root, f.task.outputs[0])),
      async () => {
        await mkdir(join(f.root, "packages/shared/src"), { recursive: true });
        await writeFile(
          join(f.root, "packages/shared/src/model.ts"),
          "changed",
        );
      },
      () => rm(join(f.root, "packages/shared/src/model.ts")),
    ]) {
      await action();
      assert.equal((await f.build())[0].cached, false);
    }
    assert.equal(f.builds, 6);
  } finally {
    await f.close();
  }
});
test("a failed rebuild is never marked successful or hidden on retry", async () => {
  const f = await fixture();
  try {
    await f.build();
    await writeFile(join(f.root, "app/src/main.ts"), "new input");
    f.fail = true;
    await assert.rejects(f.build(), /build failed/);
    await assert.rejects(f.build(), /build failed/);
    f.fail = false;
    assert.equal((await f.build())[0].cached, false);
    assert.equal((await f.build())[0].cached, true);
    assert.equal(f.builds, 4);
  } finally {
    await f.close();
  }
});
