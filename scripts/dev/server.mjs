import { brotliCompress, constants as zlibConstants } from "node:zlib";
import { promisify } from "node:util";
import { createCatalogReader, configCandidates } from "./byok-catalog.mjs";
import { context } from "esbuild";
import {
  previewPort,
  previewOwner,
  saveOwner,
  removeOwner,
} from "./lifecycle.mjs";
import { codexWindowSize } from "./codex-window.mjs";
import { createServer } from "node:http";
import { readFile, readdir } from "node:fs/promises";
import { createHash } from "node:crypto";
import { fileURLToPath } from "node:url";
import { resolve } from "node:path";

const root = fileURLToPath(new URL("../../", import.meta.url));
const readByokCatalog = await createCatalogReader(root);
const port = previewPort();
const owner = previewOwner(root, port);
const surfaces = ["launcher", "tray", "injected"];
const files = new Map();
const versions = Object.fromEntries(surfaces.map((name) => [name, 0]));
const clients = new Set();
const compressBrotli = promisify(brotliCompress),
  encodedBodies = new Map();
const contexts = [];
let buildError = "";
const buildErrors = Object.fromEntries(surfaces.map((name) => [name, ""]));
let workbenchVersion = 0;
const currentState = () => ({
  versions,
  error: buildError,
  errors: buildErrors,
  workbench: workbenchVersion,
  instance: owner.instance,
});
let stopping = false;
let timer;
let server;
const sendState = () => {
  for (const client of clients)
    client.write(
      "event: state\ndata: " + JSON.stringify(currentState()) + "\n\n",
    );
};
const read = (path) => readFile(resolve(root, path), "utf8");
const clientScript = `
import { subscribePreview } from '/__live.js';
let version;
subscribePreview(window, { state(state) {
  const versionName = location.pathname.startsWith('/byok/') ? 'injected' : location.pathname.split('/')[1];
  const error = state.errors ? state.errors[versionName] || '' : state.error;
  const next = state.instance + ':' + state.versions[versionName];
  let notice = document.querySelector('#dev-build-error');
  if (error) {
    if (!notice) { notice = document.createElement('pre'); notice.id = 'dev-build-error';
      notice.style.cssText = 'position:fixed;inset:12px;z-index:2147483647;padding:24px;background:#321c21;color:#ffe2e7;overflow:auto;white-space:pre-wrap;font:13px monospace';
      document.body.append(notice); }
    notice.textContent = 'Preview build failed. Fix the source and save to retry.\\n\\n' + error;
  } else { notice?.remove(); }
  if (version !== undefined && next !== version) location.reload();
  version = next;
}});
if (parent !== window && !['/injected/','/byok/'].some(p => location.pathname.startsWith(p))) {
  let lastHeight = 0, pending = false;
  const surface = document.querySelector('.shell, body > main') ?? document.body;
  const reportSize = () => {
    if (pending) return;
    pending = true;
    requestAnimationFrame(() => {
      pending = false;
      const height = Math.ceil(surface.getBoundingClientRect().height);
      if (!Number.isFinite(height) || height < 160 || Math.abs(height-lastHeight) < 2) return;
      lastHeight = height;
      parent.postMessage({type:'bridge-preview-size',height},location.origin);
    });
  };
  const observer = new ResizeObserver(reportSize);
  observer.observe(surface);
  window.addEventListener('load',reportSize);
  window.addEventListener('pagehide',()=>observer.disconnect(),{once:true});
}
`;

async function snapshot() {
  const result = new Map();
  async function walk(directory) {
    for (const entry of await readdir(resolve(root, directory), {
      withFileTypes: true,
    })) {
      const path = directory + "/" + entry.name;
      if (entry.isDirectory()) await walk(path);
      else if (entry.isFile()) {
        const content = await readFile(resolve(root, path));
        result.set(path, createHash("sha1").update(content).digest("hex"));
      }
    }
  }
  // Content polling handles atomic editor saves and Windows/WSL shares.
  for (const path of [
    "apps/bridge-manager/src",
    "packages/bridge-ui/src",
    "packages/bridge-i18n/src",
    "packages/bridge-contracts/src",
    "scripts/dev",
  ])
    await walk(path);
  for (const path of configCandidates(root)) {
    try {
      result.set(
        path,
        createHash("sha1")
          .update(await readFile(path))
          .digest("hex"),
      );
    } catch (error) {
      if (error.code !== "ENOENT") result.set(path, "unreadable");
    }
  }
  result.set(
    "package.json",
    createHash("sha1")
      .update(await read("package.json"))
      .digest("hex"),
  );
  return result;
}

async function rebuild(names = surfaces) {
  const start = performance.now();
  const results = await Promise.allSettled(
    names.map(async (name) => {
      const result = await contexts[surfaces.indexOf(name)].rebuild();
      return result.outputFiles[0].contents;
    }),
  );
  const updated = [];
  for (const [index, result] of results.entries()) {
    const name = names[index];
    if (result.status === "rejected") buildErrors[name] = String(result.reason);
    else {
      buildErrors[name] = "";
      files.set(name, result.value);
      versions[name]++;
      updated.push(name);
    }
  }
  buildError = Object.entries(buildErrors)
    .filter(([, error]) => error)
    .map(([name, error]) => name + ": " + error)
    .join("\n");
  if (buildError)
    console.error(
      "[preview] Build failed. Fix the source and save to retry.\n" +
        buildError,
    );
  if (updated.length)
    console.log(
      "[preview] Updated " +
        updated.join(", ") +
        " in " +
        Math.round(performance.now() - start) +
        " ms. Browsers reload automatically.",
    );
  sendState();
}

async function close() {
  if (stopping) return;
  stopping = true;
  clearTimeout(timer);
  for (const client of clients) {
    client.write("event: stopped\ndata: {}\n\n");
    client.end();
  }
  const closed = server
    ? new Promise((resolve) => server.close(resolve))
    : Promise.resolve();
  server?.closeAllConnections();
  await Promise.all([closed, ...contexts.map((item) => item.dispose())]);
  await removeOwner(root, owner);
  console.log("\n[preview] Server stopped.");
}
process.on("SIGINT", () => void close());
process.on("SIGTERM", () => void close());

try {
  const notice = await read("packages/bridge-ui/QR-NOTICES.txt");
  for (const name of surfaces) {
    contexts.push(
      await context({
        absWorkingDir: root,
        entryPoints: [
          name === "injected"
            ? "scripts/dev/injected.ts"
            : "scripts/dev/native.ts",
        ],
        bundle: true,
        write: false,
        outfile: name + ".js",
        platform: "browser",
        format: "esm",
        sourcemap: "inline",
        banner: { js: "/*!\n" + notice + "\n*/" },
        logLevel: "silent",
      }),
    );
  }
  await rebuild();
  let previous = await snapshot();
  server = createServer(async (request, response) => {
    response.setHeader("Cache-Control", "no-store");
    response.setHeader("X-Content-Type-Options", "nosniff");
    response.setHeader("Content-Security-Policy", "frame-ancestors 'self'");
    const hosts = ["localhost:" + port, "127.0.0.1:" + port];
    if (!hosts.includes(request.headers.host)) {
      response.writeHead(403).end();
      return;
    }
    const path = new URL(request.url, "http://localhost").pathname;
    if (path === "/__stop" && request.method === "POST") {
      if (
        (request.headers.origin &&
          !hosts
            .map((host) => "http://" + host)
            .includes(request.headers.origin)) ||
        request.headers["x-bridge-dev-token"] !== owner.token
      ) {
        response
          .writeHead(403)
          .end("Shutdown is restricted to this project owner.");
        return;
      }
      response
        .writeHead(200, { "Content-Type": "application/json" })
        .end(JSON.stringify({ stopping: true }));
      response.once("finish", () => setImmediate(() => void close()));
      return;
    }
    if (request.method !== "GET") {
      response.writeHead(405).end();
      return;
    }
    if (path === "/__byok-catalog") {
      response
        .writeHead(200, { "Content-Type": "application/json" })
        .end(JSON.stringify(await readByokCatalog()));
      return;
    }
    if (path === "/__state") {
      response
        .writeHead(200, { "Content-Type": "application/json" })
        .end(JSON.stringify(currentState()));
      return;
    }
    if (path === "/__identity") {
      const { product, workspace, instance } = owner;
      response
        .writeHead(200, { "Content-Type": "application/json" })
        .end(JSON.stringify({ product, workspace, instance }));
      return;
    }
    if (path === "/__codex-window") {
      const size = await codexWindowSize();
      response.writeHead(200, { "Content-Type": "application/json" });
      response.end(JSON.stringify(size));
      return;
    }
    if (path === "/__events") {
      response.writeHead(200, {
        "Content-Type": "text/event-stream",
        Connection: "keep-alive",
      });
      response.write(
        "retry: 1000\nevent: state\ndata: " +
          JSON.stringify({ versions, error: buildError }) +
          "\n\n",
      );
      clients.add(response);
      request.on("close", () => clients.delete(response));
      return;
    }
    try {
      let content;
      let type = "text/html";
      if (path === "/") content = await read("scripts/dev/workbench.html");
      else if (/^\/standalone\/(launcher|tray|injected|byok)\/$/.test(path))
        content = await read("scripts/dev/standalone.html");
      else if (path === "/__live.js") {
        content = await read("scripts/dev/live.mjs");
        type = "text/javascript";
      } else if (path === "/__sidebar.js") {
        content = await read("scripts/dev/sidebar.mjs");
        type = "text/javascript";
      } else if (path === "/__client.js") {
        content = clientScript;
        type = "text/javascript";
      } else if (path === "/launcher/launcher.css") {
        content = await read("apps/bridge-manager/src/launcher.css");
        type = "text/css";
      } else {
        const match = /^\/(launcher|tray|injected|byok)\/(app\.js)?$/.exec(
          path,
        );
        if (!match) {
          response.writeHead(404).end("Preview route not found.");
          return;
        }
        const name = match[1] === "byok" ? "injected" : match[1];
        if (match[2]) {
          content = files.get(name);
          type = "text/javascript";
        } else {
          const source =
            name === "injected"
              ? "packages/bridge-ui/src/preview.html"
              : "apps/bridge-manager/src/" +
                (name === "tray" ? "tray" : "index") +
                ".html";
          content = (await read(source))
            .replace(
              /src="(?:\.\/|\/)(?:manager|tray|preview)\.js"/,
              'src="./app.js"',
            )
            .replace('href="/launcher.css"', 'href="./launcher.css"')
            .replace(
              "</body>",
              '<script type="module" src="/__client.js"></script></body>',
            );
        }
      }
      if (
        content !== undefined &&
        type.startsWith("text/") &&
        String(request.headers["accept-encoding"]).includes("br") &&
        Buffer.byteLength(content) > 1024
      ) {
        const key = createHash("sha1").update(content).digest("hex");
        if (!encodedBodies.has(key)) {
          if (encodedBodies.size > 24)
            encodedBodies.delete(encodedBodies.keys().next().value);
          encodedBodies.set(
            key,
            compressBrotli(content, {
              params: { [zlibConstants.BROTLI_PARAM_QUALITY]: 4 },
            }),
          );
        }
        content = await encodedBodies.get(key);
        response.setHeader("Content-Encoding", "br");
        response.setHeader("Vary", "Accept-Encoding");
      }
      response.writeHead(content === undefined ? 503 : 200, {
        "Content-Type":
          type +
          (type.startsWith("text/") || type === "image/svg+xml"
            ? "; charset=utf-8"
            : ""),
      });
      response.end(
        content ??
          "Preview is waiting for a successful build. Check the terminal.",
      );
    } catch (error) {
      console.error("[preview] Request failed:", error);
      response
        .writeHead(500)
        .end("Preview request failed. Check the terminal.");
    }
  });
  await new Promise((accept, reject) => {
    server.once("error", reject);
    server.listen(port, "127.0.0.1", accept);
  });
  await saveOwner(root, owner);
  console.log(
    [
      "",
      "Shtabium Bridge · Development Preview",
      "",
      "  Workbench     http://localhost:" + port + "/",
      "  Launcher      http://localhost:" + port + "/standalone/launcher/",
      "  Tray          http://localhost:" + port + "/standalone/tray/",
      "  Injected UI   http://localhost:" + port + "/standalone/injected/",
      "  BYOK          http://localhost:" + port + "/standalone/byok/",
      "",
      "Open the workbench and switch between the four surfaces.",
      "Use its theme, scenario and viewport controls to check layout and states.",
      "Injected UI: choose Like in Codex to measure the open official Windows main window.",
      "Edit apps/bridge-manager/src for Launcher / Tray.",
      "Edit packages/bridge-ui/src for Injected UI and shared components.",
      "Save a file: all previews rebuild in memory and reload automatically.",
      "TypeScript, CSS and HTML changes are checked every 350 ms, including on WSL shares.",
      "Syntax errors appear in the terminal and preview; save a fix to recover.",
      "These are isolated fixtures. No Codex connection, credentials or Rust build is used.",
      "Reload resets transient UI interactions. Keep this terminal open; Ctrl+C stops it.",
      "From another terminal: npm run dev:stop -- --port " + port,
      "The collapsible sidebar holds all controls; only the preview canvas scrolls.",
      "Use npm run dev -- --port 5176 if this port is occupied.",
      "Changes to the dev server itself require restarting npm run dev.",
      "",
    ].join("\n"),
  );
  async function poll() {
    try {
      const next = await snapshot();
      const changed = [...new Set([...previous.keys(), ...next.keys()])].filter(
        (key) => previous.get(key) !== next.get(key),
      );
      previous = next;
      const relevant = changed.filter(
        (path) => path !== "scripts/dev/server.mjs",
      );
      if (changed.includes("scripts/dev/server.mjs"))
        console.log(
          "[preview] Server source changed. Restart npm run dev to apply it.",
        );
      if (relevant.length) {
        console.log("[preview] Source changed: " + relevant.join(", "));
        await rebuild();
        if (changed.includes("scripts/dev/live.mjs")) {
          for (const name of Object.keys(versions)) versions[name]++;
          sendState();
        }
        if (
          changed.includes("scripts/dev/workbench.html") ||
          changed.includes("scripts/dev/standalone.html") ||
          changed.includes("scripts/dev/sidebar.mjs") ||
          changed.includes("scripts/dev/live.mjs")
        ) {
          workbenchVersion++;
          for (const client of clients)
            client.write("event: workbench\ndata: {}\n\n");
        }
      }
    } catch (error) {
      console.error("[preview] Watch failed; retrying:", error);
    }
    if (!stopping) timer = setTimeout(poll, 350);
  }
  timer = setTimeout(poll, 350);
} catch (error) {
  console.error("[preview] Could not start:", error.message);
  if (error.code === "EADDRINUSE")
    console.error(
      "Run npm run dev:stop -- --port " +
        port +
        " for this project, or choose a different --port. No existing process was killed.",
    );
  else
    console.error(
      "Use Node 24 and install dependencies in the same OS as the terminal (npm ci). Do not share node_modules between Windows and WSL.",
    );
  await close();
  process.exitCode = 1;
}
