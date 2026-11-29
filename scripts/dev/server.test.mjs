import test from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, mkdir, writeFile, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { pathToFileURL } from "node:url";
import { createRequire } from "node:module";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { createServer } from "node:net";

test(
  "preview serves all surfaces, reloads source edits, retains good bundles on errors and recovers",
  { timeout: 30000 },
  async () => {
    const directory = await mkdtemp(join(tmpdir(), "bridge-preview-"));
    const write = async (path, text) => {
      await mkdir(dirname(join(directory, path)), { recursive: true });
      await writeFile(join(directory, path), text);
    };
    const require = createRequire(import.meta.url);
    const serverSource = (
      await readFile(new URL("./server.mjs", import.meta.url), "utf8")
    ).replace(
      'from "esbuild"',
      "from " + JSON.stringify(pathToFileURL(require.resolve("esbuild")).href),
    );
    const reserve = createServer();
    reserve.listen(0, "127.0.0.1");
    await once(reserve, "listening");
    const port = reserve.address().port;
    await new Promise((resolve) => reserve.close(resolve));
    let child;
    let reader;
    let exited;
    try {
      await write("scripts/dev/server.mjs", serverSource);
      await write(
        "scripts/dev/byok-catalog.mjs",
        'export function configCandidates(){return [];} export async function createCatalogReader(){return async()=>({source:"bundled"});}',
      );
      for (const file of [
        "lifecycle.mjs",
        "stop.mjs",
        "standalone.html",
        "sidebar.mjs",
        "live.mjs",
      ])
        await write(
          "scripts/dev/" + file,
          await readFile(new URL("./" + file, import.meta.url), "utf8"),
        );
      await write(
        "scripts/dev/codex-window.mjs",
        'export async function codexWindowSize(){return {available:false,reason:"fixture"};}',
      );
      await write("scripts/dev/native.ts", 'console.log("native-v1");');
      await write(
        "scripts/dev/injected.ts",
        'import messages from "../../packages/bridge-i18n/src/compiled.json"; console.log(messages.label);',
      );
      await write(
        "packages/bridge-i18n/src/compiled.json",
        '{"label":"injected-locale-v1"}',
      );
      await write("scripts/dev/workbench.html", "<h1>Studio</h1>");
      await write("package.json", '{"type":"module"}');
      await write("packages/bridge-contracts/src/fixture.ts", "export {};");
      await write("packages/bridge-ui/QR-NOTICES.txt", "fixture notice");
      await write(
        "packages/bridge-ui/src/preview.html",
        '<body><script src="./preview.js"></script></body>',
      );
      await write(
        "apps/bridge-manager/src/index.html",
        '<body><link href="/launcher.css"><script src="/manager.js"></script></body>',
      );
      await write(
        "apps/bridge-manager/src/tray.html",
        '<body><script src="/tray.js"></script></body>',
      );
      await write("apps/bridge-manager/src/launcher.css", "body{color:red}");
      child = spawn(
        process.execPath,
        [join(directory, "scripts/dev/server.mjs"), "--port", String(port)],
        { stdio: ["ignore", "pipe", "pipe"] },
      );
      exited = once(child, "exit");
      let output = "";
      child.stdout.on("data", (data) => {
        output += data;
      });
      child.stderr.on("data", (data) => {
        output += data;
      });
      const until = async (predicate) => {
        for (let attempt = 0; attempt < 150; attempt++) {
          if (await predicate()) return;
          if (child.exitCode !== null) throw Error(output);
          await new Promise((resolve) => setTimeout(resolve, 50));
        }
        throw Error("Timed out. Server output:\n" + output);
      };
      await until(() => output.includes("Workbench"));
      const url = "http://127.0.0.1:" + port;
      const get = async (path) => {
        const response = await fetch(url + path);
        assert.equal(response.status, 200, path);
        assert.equal(response.headers.get("cache-control"), "no-store");
        return response.text();
      };
      assert.match(await get("/"), /Studio/);
      assert.match(await get("/__sidebar.js"), /enhanceSelects/);
      assert.match(await get("/__live.js"), /subscribePreview/);
      const states = await Promise.all(
        Array.from({ length: 12 }, () => get("/__state")),
      );
      assert.ok(
        states.every((state) => JSON.parse(state).versions.launcher === 1),
      );
      assert.match(await get("/standalone/launcher/"), /Back to studio/);
      assert.equal((await fetch(url + "/landing/")).status, 404);
      assert.equal(
        (await fetch(url + "/__stop", { method: "POST" })).status,
        403,
      );
      const owner = JSON.parse(
        await readFile(join(directory, ".bridge-dev", port + ".json"), "utf8"),
      );
      assert.equal(
        (
          await fetch(url + "/__stop", {
            method: "POST",
            headers: {
              "X-Bridge-Dev-Token": owner.token,
              Origin: "https://unrelated.example",
            },
          })
        ).status,
        403,
      );
      assert.equal(JSON.parse(await get("/__codex-window")).available, false);
      for (const surface of ["launcher", "tray", "injected"]) {
        const html = await get("/" + surface + "/");
        assert.match(html, /src="\.\/app.js"/);
        assert.match(html, /__client\.js/);
        assert.match(await get("/" + surface + "/app.js"), /v1/);
      }
      assert.equal((await fetch(url + "/private-file")).status, 404);
      assert.equal((await fetch(url + "/", { method: "POST" })).status, 405);
      const response = await fetch(url + "/__events");
      reader = response.body.getReader();
      let buffer = "",
        state,
        workbenchEvents = 0;
      const consume = (async () => {
        while (true) {
          const { value, done } = await reader.read();
          if (done) return;
          buffer += new TextDecoder().decode(value);
          let boundary;
          while ((boundary = buffer.indexOf("\n\n")) >= 0) {
            const event = buffer.slice(0, boundary);
            buffer = buffer.slice(boundary + 2);
            if (event.includes("event: state"))
              state = JSON.parse(event.split("data: ")[1]);
            if (event.includes("event: workbench")) workbenchEvents++;
          }
        }
      })();
      await until(() => state);
      let version = state.versions.launcher;
      for (const [path, content] of [
        ["scripts/dev/native.ts", 'console.log("native-v2");'],
        ["apps/bridge-manager/src/launcher.css", "body{color:blue}"],
        [
          "apps/bridge-manager/src/index.html",
          '<body>updated<script src="/manager.js"></script></body>',
        ],
        [
          "packages/bridge-contracts/src/fixture.ts",
          "export const changed = true;",
        ],
        [
          "packages/bridge-i18n/src/compiled.json",
          '{"label":"injected-locale-v2"}',
        ],
      ]) {
        await write(path, content);
        await until(() => state.versions.launcher > version);
        for (const name of ["launcher", "tray", "injected"])
          assert.ok(state.versions[name] > version);
        version = state.versions.launcher;
      }
      assert.match(await get("/launcher/app.js"), /native-v2/);
      assert.match(await get("/injected/app.js"), /injected-locale-v2/);
      assert.match(await get("/launcher/launcher.css"), /blue/);
      assert.match(await get("/launcher/"), /updated/);
      const goodBundle = await get("/launcher/app.js");
      await write("scripts/dev/native.ts", "const broken = ;");
      await until(() => Boolean(state.error));
      assert.equal(state.versions.launcher, version);
      assert.equal(await get("/launcher/app.js"), goodBundle);
      await write("scripts/dev/native.ts", 'console.log("recovered");');
      await until(() => !state.error && state.versions.launcher > version);
      assert.match(await get("/launcher/app.js"), /recovered/);
      await write("scripts/dev/workbench.html", "<h1>Updated studio</h1>");
      await until(() => workbenchEvents > 0);
      assert.match(await get("/"), /Updated studio/);
      await reader.cancel();
      await consume;
      const stop = spawn(
        process.execPath,
        [join(directory, "scripts/dev/stop.mjs"), "--port", String(port)],
        { stdio: ["ignore", "pipe", "pipe"] },
      );
      let stopOutput = "";
      stop.stdout.on("data", (data) => (stopOutput += data));
      stop.stderr.on("data", (data) => (stopOutput += data));
      const [stopCode] = await once(stop, "exit");
      assert.equal(stopCode, 0, stopOutput);
      assert.match(stopOutput, /Development Studio stopped/);
      const [code] = await exited;
      assert.equal(code, 0, output);
    } finally {
      await reader?.cancel().catch(() => {});
      if (child && child.exitCode === null) {
        child.kill("SIGTERM");
        await exited;
      }
      await rm(directory, { recursive: true, force: true });
    }
  },
);
