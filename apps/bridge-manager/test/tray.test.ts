import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { buildSync } from "esbuild";
import { Window, type HTMLButtonElement, type HTMLElement } from "happy-dom";

test("tray reports its first fit only after the initial snapshot settles", async () => {
  const window = new Window();
  window.document.write(
    readFileSync(new URL("../src/tray.html", import.meta.url), "utf8").replace(
      /<script[^>]*src="[^"]*"[^>]*><\/script>/g,
      "",
    ),
  );
  let releaseSnapshot!: () => void;
  const gate = new Promise<void>((resolve) => {
    releaseSnapshot = resolve;
  });
  const fitted: unknown[] = [];
  const main = window.document.querySelector("main")!;
  Object.defineProperty(main, "getBoundingClientRect", {
    value: () => {
      assert.match(
        main.querySelector("#status")!.textContent!,
        /runtime unavailable/i,
      );
      return { height: 397.2 };
    },
  });
  Object.assign(window, {
    __TAURI__: {
      core: {
        async invoke(name: string, args?: unknown) {
          if (name === "tray_snapshot") {
            await gate;
            throw Error("Disconnected");
          }
          if (name === "fit_window") fitted.push(structuredClone(args));
        },
      },
    },
  });
  const bundle = buildSync({
    entryPoints: [new URL("../src/tray.ts", import.meta.url).pathname],
    bundle: true,
    platform: "browser",
    format: "iife",
    write: false,
  });
  const tick = () => new Promise((resolve) => setTimeout(resolve, 15));
  try {
    window.eval(bundle.outputFiles[0].text);
    await tick();
    assert.deepEqual(fitted, []);
    releaseSnapshot();
    await tick();
    assert.deepEqual(fitted, [{ height: 398 }]);
  } finally {
    await window.happyDOM.close();
  }
});

test("signed-out tray Show opens the launcher and keeps the action available", async () => {
  const window = new Window();
  window.document.write(
    readFileSync(new URL("../src/tray.html", import.meta.url), "utf8").replace(
      /<script[^>]*src="[^\"]*"[^>]*><\/script>/g,
      "",
    ),
  );
  const actions: string[] = [];
  Object.assign(window, {
    __TAURI__: {
      core: {
        async invoke(name: string, args?: { action: string }) {
          if (name === "tray_snapshot")
            return {
              busy: false,
              attached: false,
              detach_pending: false,
              can_show: true,
              runtime_available: false,
              needs_sign_in: true,
              lifetime_tokens: null,
            };
          if (name === "tray_command") {
            actions.push(args!.action);
            return "launcher";
          }
        },
      },
    },
  });
  const bundle = buildSync({
    entryPoints: [new URL("../src/tray.ts", import.meta.url).pathname],
    bundle: true,
    platform: "browser",
    format: "iife",
    write: false,
  });
  window.eval(bundle.outputFiles[0].text);
  await new Promise((resolve) => setTimeout(resolve, 20));
  const button =
    window.document.querySelector<HTMLButtonElement>("#visibility")!;
  assert.equal(button.disabled, false);
  assert.match(
    window.document.querySelector("#status")!.textContent!,
    /Sign in to show/,
  );
  button.click();
  await new Promise((resolve) => setTimeout(resolve, 20));
  assert.deepEqual(actions, ["show"]);
  assert.match(button.textContent ?? "", /Continue in Bridge/);
  await window.happyDOM.close();
});

test("tray refreshes confirmed totals, million transitions and incomplete usage without losing recovery", async () => {
  const window = new Window();
  window.document.write(
    readFileSync(new URL("../src/tray.html", import.meta.url), "utf8").replace(
      /<script[^>]*src="[^\"]*"[^>]*><\/script>/g,
      "",
    ),
  );
  const state = {
    busy: false,
    attached: false,
    detach_pending: false,
    can_show: true,
    balance: { amount: { decimal: "1250000", currency: "USD" }, stale: false },
    lifetime_tokens: 999900 as number | null,
    lifetime_known_tokens: 999900,
    lifetime_unknown_requests: 0,
  };
  let fail = false;
  Object.assign(window, {
    __TAURI__: {
      core: {
        async invoke(name: string) {
          if (name === "tray_snapshot") {
            if (fail) throw Error("Disconnected");
            return structuredClone(state);
          }
        },
      },
    },
  });
  const bundle = buildSync({
    entryPoints: [new URL("../src/tray.ts", import.meta.url).pathname],
    bundle: true,
    platform: "browser",
    format: "iife",
    write: false,
  });
  window.eval(bundle.outputFiles[0].text);
  const tick = () => new Promise((resolve) => setTimeout(resolve, 15));
  const refresh = async () => {
    window.dispatchEvent(new window.Event("focus"));
    await tick();
  };
  try {
    await tick();
    const usage = window.document.querySelector("#usage")!;
    assert.equal(usage.textContent, "999.9K");
    assert.equal(
      window.document.querySelector("#balance")!.textContent,
      "$1.3M",
    );
    state.lifetime_tokens = 1000000;
    await refresh();
    assert.equal(usage.textContent, "1M");
    assert.equal(usage.getAttribute("data-previous-number"), "999.9K");
    assert.equal(usage.classList.contains("is-changing"), true);
    state.lifetime_tokens = null;
    state.lifetime_known_tokens = 1250000;
    state.lifetime_unknown_requests = 3;
    await refresh();
    assert.equal(usage.textContent, "1.3M+");
    assert.match(
      window.document.querySelector("#usage-note")!.textContent!,
      /3 requests missing usage/,
    );
    fail = true;
    await refresh();
    assert.equal(usage.textContent, "—");
    fail = false;
    await refresh();
    assert.equal(usage.textContent, "1.3M+");
    assert.match(usage.getAttribute("aria-label")!, /1,250,000 recorded/);
  } finally {
    await window.happyDOM.close();
  }
});

test("tray Hide/Show remains reversible without a cached port or focus refresh, and feedback never locks it", async () => {
  const window = new Window();
  window.localStorage.setItem("bridge-auto-restart", "true");
  window.document.write(
    readFileSync(new URL("../src/tray.html", import.meta.url), "utf8").replace(
      /<script[^>]*src="[^\"]*"[^>]*><\/script>/g,
      "",
    ),
  );
  const state = {
    busy: false,
    attached: true,
    detach_pending: false,
    can_show: true,
    debug_port: 9222 as number | null,
    balance: { amount: null, stale: false },
    lifetime_tokens: 0,
  };
  const actions: string[] = [];
  let failShow = false;
  let delayedSnapshot: ((value: typeof state) => void) | undefined;
  let delaySnapshot = false;
  let releaseCommand: (() => void) | undefined;
  let holdCommand = false;
  const feedbackDelays: number[] = [];
  const nativeTimeout = window.setTimeout.bind(window);
  window.setTimeout = ((handler: () => void, delay?: number) => {
    if (delay === 800) feedbackDelays.push(delay);
    return nativeTimeout(handler, delay === 800 ? 40 : delay);
  }) as typeof window.setTimeout;
  Object.assign(window, {
    __TAURI__: {
      core: {
        async invoke(
          name: string,
          args?: { action: string; options?: Record<string, unknown> },
        ) {
          if (name === "tray_snapshot") {
            if (delaySnapshot) {
              delaySnapshot = false;
              return new Promise<typeof state>((resolve) => {
                delayedSnapshot = resolve;
              });
            }
            return structuredClone(state);
          }
          if (name !== "tray_command") return;
          assert.equal(args?.options?.auto_restart, undefined);
          const action = args!.action;
          actions.push(action);
          if (holdCommand)
            await new Promise<void>((resolve) => {
              releaseCommand = resolve;
            });
          if (action === "show" && failShow)
            throw "Existing Codex listener unavailable";
          state.attached = action === "show";
          state.debug_port = state.attached ? 9222 : null;
        },
      },
    },
  });
  const bundle = buildSync({
    entryPoints: [new URL("../src/tray.ts", import.meta.url).pathname],
    bundle: true,
    platform: "browser",
    format: "iife",
    write: false,
  });
  window.eval(bundle.outputFiles[0].text);
  const tick = (ms = 15) => new Promise((resolve) => setTimeout(resolve, ms));
  const button =
    window.document.querySelector<HTMLButtonElement>("#visibility")!;
  try {
    await tick();
    // A pre-Hide snapshot must never overwrite the post-Hide state, even if
    // it arrives after the command has completed.
    delaySnapshot = true;
    window.dispatchEvent(new window.Event("focus"));
    await tick();
    const stale = structuredClone(state);
    button.click();
    button.click();
    await tick();
    assert.deepEqual(actions, ["hide"]);
    delayedSnapshot!(stale);
    await tick();
    assert.equal(state.debug_port, null);
    assert.equal(button.dataset.action, "show");
    assert.equal(button.dataset.phase, "success");
    assert.equal(button.disabled, false);
    assert.ok(button.querySelector(".result-core"));
    assert.doesNotMatch(button.textContent!, /✓|⊕|⊖/);
    // Success feedback can be interrupted by the reverse action immediately.
    holdCommand = true;
    button.click();
    await tick();
    assert.equal(button.dataset.phase, "pending");
    assert.equal(button.disabled, true);
    assert.equal(button.getAttribute("aria-busy"), "true");
    button.click();
    releaseCommand!();
    holdCommand = false;
    await tick();
    assert.deepEqual(actions, ["hide", "show"]);
    assert.equal(button.disabled, false);
    assert.equal(button.dataset.action, "hide");
    await tick(60);
    assert.equal(button.dataset.phase, "idle");
    assert.equal(
      button.querySelector(".action-label")!.textContent,
      "Hide Shtabium in Codex",
    );
    button.click();
    await tick(60);
    assert.equal(button.disabled, false);
    state.detach_pending = true;
    window.dispatchEvent(new window.Event("focus"));
    await tick();
    assert.equal(button.dataset.action, "show");
    assert.equal(
      button.disabled,
      false,
      "Show can request reconnection during cleanup",
    );
    state.detach_pending = false;
    failShow = true;
    button.click();
    await tick();
    assert.equal(button.disabled, false);
    assert.equal(button.dataset.phase, "error");
    assert.match(
      window.document.querySelector("#error")!.textContent!,
      /listener unavailable/,
    );
    failShow = false;
    button.click();
    await tick(60);
    assert.equal(button.disabled, false);
    assert.equal(button.dataset.action, "hide");
    assert.equal(
      window.document.querySelector<HTMLElement>("#error")!.hidden,
      true,
    );
    assert.equal(feedbackDelays.length, 4);
    assert.deepEqual(actions, ["hide", "show", "hide", "show", "show"]);
  } finally {
    await window.happyDOM.close();
  }
});

test("Quit remains available during a stuck visibility command, busy snapshots and IPC failure", async () => {
  const window = new Window();
  window.document.write(
    readFileSync(new URL("../src/tray.html", import.meta.url), "utf8").replace(
      /<script[^>]*src="[^\"]*"[^>]*><\/script>/g,
      "",
    ),
  );
  let fail = false;
  let attached = true;
  let busy = false;
  let release!: () => void;
  const actions: string[] = [];
  Object.assign(window, {
    __TAURI__: {
      core: {
        async invoke(name: string, args?: { action: string }) {
          if (name === "tray_snapshot") {
            if (fail) throw Error("IPC unavailable");
            return {
              busy,
              attached,
              desktop_open: attached,
              detach_pending: false,
              can_show: true,
              lifetime_tokens: 0,
            };
          }
          if (name !== "tray_command") return;
          actions.push(args!.action);
          if (args!.action === "hide")
            await new Promise<void>((resolve) => {
              release = resolve;
            });
        },
      },
    },
  });
  const bundle = buildSync({
    entryPoints: [new URL("../src/tray.ts", import.meta.url).pathname],
    bundle: true,
    platform: "browser",
    format: "iife",
    write: false,
  });
  window.eval(bundle.outputFiles[0].text);
  const tick = () => new Promise((resolve) => setTimeout(resolve, 15));
  try {
    await tick();
    const quit = window.document.querySelector<HTMLButtonElement>(
      '[data-action="quit"]',
    )!;
    window.document.querySelector<HTMLButtonElement>("#visibility")!.click();
    await tick();
    assert.equal(quit.disabled, false);
    attached = false;
    busy = true;
    window.dispatchEvent(new window.Event("focus"));
    await tick();
    assert.equal(
      window.document.querySelector("#status")!.textContent,
      "Codex is closed",
    );
    assert.equal(quit.disabled, false);
    quit.click();
    await tick();
    assert.deepEqual(actions, ["hide", "quit"]);
    fail = true;
    window.dispatchEvent(new window.Event("focus"));
    await tick();
    assert.equal(quit.disabled, false);
    release();
    await tick();
    quit.click();
    await tick();
    assert.deepEqual(actions, ["hide", "quit", "quit"]);
  } finally {
    release?.();
    await window.happyDOM.close();
  }
});

test("tray follows shared Bridge appearance across focus refreshes and helper outages", async () => {
  const window = new Window();
  window.document.write(
    readFileSync(new URL("../src/tray.html", import.meta.url), "utf8").replace(
      /<script[^>]*src="[^\"]*"[^>]*><\/script>/g,
      "",
    ),
  );
  window.localStorage.setItem("shtabium.theme", "light");
  let appearance: { preference: string; resolved: string } | null = null;
  let appearanceFails = false;
  let runtimeFails = false;
  Object.assign(window, {
    __TAURI__: {
      core: {
        async invoke(name: string) {
          if (name === "appearance_get") {
            if (appearanceFails) throw Error("Read failed");
            return appearance;
          }
          if (name === "tray_snapshot") {
            if (runtimeFails) throw Error("Disconnected");
            return { attached: false, can_show: true, lifetime_tokens: null };
          }
        },
      },
    },
  });
  const bundle = buildSync({
    entryPoints: [new URL("../src/tray.ts", import.meta.url).pathname],
    bundle: true,
    platform: "browser",
    format: "iife",
    write: false,
  });
  window.eval(bundle.outputFiles[0].text);
  const refresh = async () => {
    window.dispatchEvent(new window.Event("focus"));
    await new Promise((resolve) => setTimeout(resolve, 15));
  };
  try {
    await refresh();
    assert.equal(window.document.documentElement.dataset.theme, "light");
    // Fresh probes avoid happy-dom caching descendant styles across an html attribute change.
    const background = () => {
      const probe = window.document.createElement("main");
      window.document.body.append(probe);
      const value = window.getComputedStyle(probe).backgroundColor;
      probe.remove();
      return value;
    };
    assert.equal(background(), "#f7f6f3");
    appearance = { preference: "dark", resolved: "dark" };
    await refresh();
    assert.equal(window.document.documentElement.dataset.theme, "dark");
    assert.equal(background(), "#292929");
    runtimeFails = true;
    appearance = { preference: "auto", resolved: "light" };
    await refresh();
    assert.equal(window.document.documentElement.dataset.theme, "light");
    assert.equal(background(), "#f7f6f3");
    assert.equal(
      window.getComputedStyle(window.document.querySelector("#error")!).color,
      "#b4232f",
    );
    assert.equal(
      window.getComputedStyle(window.document.querySelector(".stats em")!)
        .color,
      "#64615c",
    );
    appearanceFails = true;
    await refresh();
    assert.equal(window.document.documentElement.dataset.theme, "light");
  } finally {
    await window.happyDOM.close();
  }
});

test("tray language changes while a status snapshot is stuck, without duplicate labels", async () => {
  const window = new Window();
  window.document.write(
    readFileSync(new URL("../src/tray.html", import.meta.url), "utf8").replace(
      /<script[^>]*src="[^\"]*"[^>]*><\/script>/g,
      "",
    ),
  );
  let preference = "en",
    revision = 1,
    stuck = false;
  Object.assign(window, {
    structuredClone,
    __TAURI__: {
      core: {
        async invoke(name: string) {
          if (name === "language_get")
            return { preference, revision, system_languages: ["en"] };
          if (name === "tray_snapshot") {
            if (stuck) return new Promise(() => {});
            return {
              busy: false,
              attached: true,
              desktop_open: true,
              detach_pending: false,
              can_show: true,
              lifetime_tokens: 12,
            };
          }
        },
      },
    },
  });
  const bundle = buildSync({
    entryPoints: [new URL("../src/tray.ts", import.meta.url).pathname],
    bundle: true,
    platform: "browser",
    format: "iife",
    write: false,
  });
  window.eval(bundle.outputFiles[0].text);
  try {
    await new Promise((resolve) => setTimeout(resolve, 25));
    assert.equal(
      window.document.querySelector(".action-label")!.textContent,
      "Hide Shtabium in Codex",
    );
    stuck = true;
    window.dispatchEvent(new window.Event("focus"));
    preference = "fr";
    revision++;
    await new Promise((resolve) => setTimeout(resolve, 220));
    const fr = JSON.parse(
      readFileSync(
        new URL(
          "../../../packages/bridge-i18n/src/locales/fr.json",
          import.meta.url,
        ),
        "utf8",
      ),
    );
    assert.equal(window.document.documentElement.lang, "fr");
    assert.equal(
      window.document.querySelector(".action-label")!.textContent,
      fr["message.hide.shtabium.in.codex"],
    );
    assert.equal(
      window.document.querySelector("#status")!.textContent,
      fr["message.shown.in.codex"],
    );
  } finally {
    window.dispatchEvent(new window.Event("pagehide"));
    await window.happyDOM.close();
  }
});
