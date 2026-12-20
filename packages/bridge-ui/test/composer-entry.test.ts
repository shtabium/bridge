import test from "node:test";
import assert from "node:assert/strict";
import { Window } from "happy-dom";
import { findComposer } from "../src/composer.js";
import { mountBridgeUI } from "../src/index.js";
import { DevelopmentClient, MOCK_CONTEXT } from "../src/development.js";
const tick = () => new Promise((resolve) => setTimeout(resolve, 15));
test("ChatGPT reasoning is not a Codex composer; the navigation entry works without a composer", async () => {
  const w = new Window();
  const d = w.document as unknown as Document;
  Object.defineProperty(w.HTMLElement.prototype, "getClientRects", {
    configurable: true,
    value() {
      return this.closest("[hidden]") ? [] : [{ width: 600, height: 40 }];
    },
  });
  d.body.innerHTML = `<nav data-app-navigation-rail="true"><div><button data-sidebar-destination="builtin:home">Home</button></div></nav><div id="composer" data-composer-layout="single-line"><div contenteditable="true" role="textbox" aria-label="Ask ChatGPT"></div><button data-composer-navigation-target="reasoning" aria-haspopup="menu">Thinking</button></div>`;
  assert.equal(findComposer(d as unknown as Document), null);
  const client = new DevelopmentClient();
  Object.defineProperty(client, "developmentMode", { value: false });
  const ui = mountBridgeUI(
    d.body as unknown as HTMLElement,
    client,
    MOCK_CONTEXT,
  );
  try {
    await tick();
    const owned = d.querySelector<HTMLElement>("[data-shtabium-bridge]")!;
    assert.equal(owned.hidden, true);
    const entry = d.querySelector("[data-shtabium-bridge-navigation]")!;
    assert.ok(entry.closest("[data-app-navigation-rail]"));
    const button =
      entry.shadowRoot!.querySelector<HTMLButtonElement>("button")!;
    button.click();
    await tick();
    const panel = d.querySelector("[data-shtabium-bridge-panel]")!.shadowRoot!;
    assert.equal(
      panel.querySelector<HTMLButtonElement>(".route-switch")!.disabled,
      true,
    );
    assert.match(panel.textContent!, /Composer unavailable/);
    assert.equal(
      panel.querySelector(".route-switch")!.textContent,
      "Composer unavailable",
    );
    const contextMenuEvent = new w.MouseEvent("contextmenu", {
      bubbles: true,
      cancelable: true,
    });
    assert.equal(
      button.dispatchEvent(contextMenuEvent as unknown as Event),
      false,
    );
    const contextMenu = panel.querySelector<HTMLElement>('[role="menu"]');
    assert.ok(contextMenu);
    assert.equal(contextMenu.querySelectorAll('[role="menuitem"]').length, 2);
    const locked = panel.querySelectorAll<HTMLButtonElement>(
      ".route-switch,.routing-grid .picker-trigger,.routing-grid .model-settings-button",
    );
    assert.ok(locked.length >= 3);
    for (const control of Array.from(locked)) {
      assert.equal(
        control.disabled,
        true,
        control.className + " " + control.getAttribute("aria-label"),
      );
      assert.equal(
        control.getAttribute("aria-description"),
        "Open a Codex or Work chat to continue.",
      );
    }
    const composer = d.querySelector("#composer")!;
    composer.setAttribute("data-composer-surface-variant", "default");
    await tick();
    await tick();
    assert.ok(findComposer(d as unknown as Document));
    assert.equal(owned.hidden, false);
    assert.equal(owned.style.position, "");
    composer.setAttribute("hidden", "");
    await tick();
    await tick();
    assert.equal(
      owned.hidden,
      true,
      "voice/recording must not leave a floating composer launcher",
    );
    assert.equal(entry.isConnected, true, "navigation remains a backup entry");
    assert.equal(
      panel.querySelector<HTMLButtonElement>(".route-switch")!.disabled,
      true,
    );
    assert.equal(
      panel.querySelector<HTMLElement>(".popup")!.hidden,
      false,
      "composer disappearance does not dismiss a navigation popup",
    );
    composer.removeAttribute("hidden");
    await tick();
    await tick();
    assert.equal(owned.hidden, false);
  } finally {
    ui.dispose();
    assert.equal(d.querySelector("[data-shtabium-bridge-navigation]"), null);
    w.happyDOM.abort();
  }
});

test("Work composer retains an owned root while its toolbar mounts", async () => {
  const w = new Window();
  const d = w.document as unknown as Document;
  Object.defineProperty(w.HTMLElement.prototype, "getClientRects", {
    configurable: true,
    value() {
      return this.closest("[hidden]") ? [] : [{ width: 600, height: 40 }];
    },
  });
  d.body.innerHTML =
    '<nav data-app-navigation-rail="true"><button data-sidebar-destination="builtin:home">Home</button></nav><div id="work"><div data-composer-layout="multiline" data-composer-surface-variant="default"><div contenteditable="true" data-codex-composer="true" aria-label="Work with ChatGPT">retained draft</div></div></div>';
  const client = new DevelopmentClient();
  Object.defineProperty(client, "developmentMode", { value: false });
  const ui = mountBridgeUI(d.body, client, MOCK_CONTEXT);
  try {
    const owned = d.querySelector<HTMLElement>("[data-shtabium-bridge]")!;
    assert.ok(
      owned?.isConnected,
      "no toolbar must not leave the root detached",
    );
    assert.equal(
      owned.style.display,
      "none",
      "no floating launcher before toolbar",
    );
    assert.ok(d.querySelector("[data-shtabium-bridge-navigation]"));
    const button = d.createElement("button");
    button.setAttribute("data-composer-navigation-target", "reasoning");
    button.setAttribute("aria-haspopup", "menu");
    d.querySelector("[data-composer-surface-variant]")!.append(button);
    await tick();
    await tick();
    assert.equal(d.querySelector("[data-shtabium-bridge]"), owned);
    assert.equal(owned.hidden, false);
    assert.equal(
      d.querySelector("[contenteditable]")!.textContent,
      "retained draft",
    );
  } finally {
    ui.dispose();
    w.happyDOM.abort();
  }
});

test("toolbar hydration preserves a visible pill and removal still hides it", async () => {
  const w = new Window();
  const d = w.document as unknown as Document;
  Object.defineProperty(w.HTMLElement.prototype, "getClientRects", {
    configurable: true,
    value() {
      return this.isConnected && !this.closest("[hidden]")
        ? [{ width: 600, height: 40 }]
        : [];
    },
  });
  d.body.innerHTML =
    '<div id="work"><div data-composer-layout="multiline" data-composer-surface-variant="default"><div contenteditable="true" data-codex-composer="true"></div><div id="toolbar" style="display:flex"><button data-composer-navigation-target="reasoning" aria-haspopup="menu">Model</button></div></div></div>';
  const client = new DevelopmentClient();
  Object.defineProperty(client, "developmentMode", { value: false });
  const ui = mountBridgeUI(d.body, client, MOCK_CONTEXT);
  try {
    await tick();
    const owned = d.querySelector<HTMLElement>("[data-shtabium-bridge]")!;
    const launcher = owned.shadowRoot!.querySelector(".launcher");
    const changes: string[] = [];
    const observer = new w.MutationObserver((rs) =>
      changes.push(...rs.map((r) => r.attributeName!)),
    );
    observer.observe(owned as never, {
      attributes: true,
      attributeFilter: ["hidden", "style"],
    });
    const button = d.querySelector("#toolbar button")!;
    button.remove();
    await tick();
    assert.equal(
      owned.hidden,
      false,
      "temporary missing selector is not a removed composer",
    );
    assert.equal(owned.style.display, "inline-flex");
    assert.deepEqual(
      changes,
      [],
      "toolbar hydration must not toggle pill visibility",
    );
    d.querySelector("#toolbar")!.append(button);
    await tick();
    assert.equal(owned.shadowRoot!.querySelector(".launcher"), launcher);
    d.querySelector("[data-composer-surface-variant]")!.setAttribute(
      "hidden",
      "",
    );
    await tick();
    assert.equal(
      owned.hidden,
      true,
      "actual hidden editor must release the entry",
    );
    observer.disconnect();
  } finally {
    ui.dispose();
    w.happyDOM.abort();
  }
});

test("transcript updates skip composer placement and retain the Codex theme", async () => {
  const w = new Window();
  const d = w.document as unknown as Document;
  d.documentElement.dataset.theme = "dark";
  Object.defineProperty(w.HTMLElement.prototype, "getClientRects", {
    configurable: true,
    value() {
      return [{ width: 600, height: 40 }];
    },
  });
  d.body.innerHTML =
    '<article></article><div data-composer-layout data-composer-surface-variant="default"><div data-codex-composer contenteditable="true"></div><div style="display:flex"><button data-composer-navigation-target="reasoning" aria-haspopup="menu">Model</button></div></div>';
  const composer = d.querySelector<HTMLElement>("[data-composer-layout]")!;
  const client = new DevelopmentClient();
  Object.defineProperty(client, "developmentMode", { value: false });
  const nativeQueries = d.querySelectorAll.bind(d);
  let scans = 0;
  d.querySelectorAll = ((selector: string) => {
    if (selector.includes('[data-codex-composer][contenteditable="false"]'))
      scans++;
    return nativeQueries(selector);
  }) as typeof d.querySelectorAll;
  const ui = mountBridgeUI(d.body, client, MOCK_CONTEXT);
  try {
    await tick();
    const owned = d.querySelector<HTMLElement>("[data-shtabium-bridge]")!;
    const panel = d.querySelector<HTMLElement>("[data-shtabium-bridge-panel]")!;
    const nativeModel = composer.querySelector("button")!;
    assert.equal(panel.dataset.theme, "dark");
    assert.equal(owned.dataset.theme, "dark");
    const transcript = d.querySelector("article")!;
    scans = 0;
    for (let index = 0; index < 25; index++) {
      const chunk = d.createElement("p");
      chunk.textContent = "Streamed output";
      transcript.append(chunk);
      chunk.firstChild!.nodeValue = "Updated output";
      await Promise.resolve();
    }
    await tick();
    assert.equal(scans, 0);

    // The replacement toolbar can use a different foreground color.
    const replacement = nativeModel.cloneNode(true) as HTMLElement;
    replacement.style.color = "rgb(0, 0, 0)";
    nativeModel.replaceWith(replacement);
    await tick();
    assert.ok(scans > 0);
    assert.ok(owned.nextElementSibling === replacement);
    assert.equal(panel.dataset.theme, "dark");
    d.documentElement.dataset.theme = "light";
    await tick();
    assert.equal(panel.dataset.theme, "light");
    assert.equal(owned.dataset.theme, "light");
    w.localStorage.setItem("shtabium.theme", "dark");
    w.dispatchEvent(new w.StorageEvent("storage", { key: "shtabium.theme" }));
    assert.equal(panel.dataset.theme, "dark");
    assert.equal(owned.dataset.theme, "dark");
    assert.equal(d.documentElement.dataset.theme, "light");
  } finally {
    ui.dispose();
    await w.happyDOM.close();
  }
});

test("the external pill replaces responsive selectors in its own composer only", async () => {
  const w = new Window();
  const d = w.document as unknown as Document;
  Object.defineProperty(w.HTMLElement.prototype, "getClientRects", {
    configurable: true,
    value() {
      return this.isConnected &&
        !this.closest('[hidden], [style*="display: none"]')
        ? [{ width: 600, height: 40 }]
        : [];
    },
  });
  d.documentElement.dataset.shtabiumRoute = "external";
  d.body.innerHTML = `<div>
    <div hidden data-composer-layout data-composer-surface-variant><button id="background" data-composer-navigation-target="reasoning">Background</button></div>
    <div data-composer-layout data-composer-surface-variant>
      <div data-codex-composer contenteditable="true"></div>
      <div id="wide" style="display:flex"><div style="display:contents"><button id="model" data-composer-navigation-target="reasoning" aria-haspopup="menu">Model</button></div></div>
      <div id="narrow" style="display:flex" hidden><button id="compact">Compact model</button></div>
    </div>
  </div>
  <button id="outside" data-composer-navigation-target="reasoning" aria-haspopup="menu">ChatGPT</button>`;
  const client = new DevelopmentClient();
  Object.defineProperty(client, "developmentMode", { value: false });
  const ui = mountBridgeUI(d.body, client, MOCK_CONTEXT);
  try {
    const owned = d.querySelector<HTMLElement>("[data-shtabium-bridge]")!;
    const model = d.querySelector<HTMLButtonElement>("#model")!;
    const compact = d.querySelector<HTMLButtonElement>("#compact")!;
    const outside = d.querySelector<HTMLButtonElement>("#outside")!;
    assert.equal(owned.parentElement?.id, "wide");
    assert.equal(model.style.display, "none");
    assert.equal(outside.style.display, "");
    assert.equal(
      d.querySelector<HTMLElement>("#background")!.style.display,
      "",
    );
    const pill = owned.shadowRoot!.querySelector(".shtabium-mode-label");

    // The responsive branch can become visible before React adds its menu
    // attributes and before the wide branch unmounts.
    compact.setAttribute("data-composer-navigation-target", "reasoning");
    d.getElementById("narrow")!.hidden = false;
    await tick();
    assert.equal(compact.style.display, "none");
    d.getElementById("wide")!.hidden = true;
    await tick();
    assert.equal(owned.parentElement?.id, "narrow");
    assert.equal(owned.nextElementSibling, compact);
    assert.equal(owned.shadowRoot!.querySelector(".shtabium-mode-label"), pill);

    d.documentElement.dataset.shtabiumRoute = "pending";
    await tick();
    assert.equal(compact.style.display, "");
    assert.equal(compact.hasAttribute("aria-hidden"), false);
    assert.equal(model.style.display, "");
  } finally {
    ui.dispose();
    await w.happyDOM.close();
  }
});

test("navigation bursts share one in-flight snapshot and one follow-up", async () => {
  const w = new Window();
  const client = new DevelopmentClient();
  const snapshot = client.snapshot.bind(client);
  let notify: Parameters<DevelopmentClient["subscribe"]>[0] | undefined;
  client.subscribe = (listener) => {
    notify = listener;
    return () => {
      const subscribed = notify !== undefined;
      notify = undefined;
      return subscribed;
    };
  };
  const ui = mountBridgeUI(
    w.document.body as unknown as HTMLElement,
    client,
    MOCK_CONTEXT,
  );
  let release!: () => void;
  try {
    await tick();
    let calls = 0;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    client.snapshot = async (context) => {
      if (++calls === 1) await gate;
      return snapshot(context);
    };
    for (let n = 0; n < 100; n++) {
      notify!({
        event_id: `navigation-${n}`,
        context: MOCK_CONTEXT,
        revision: 1,
        timestamp: String(Date.now()),
        operation_id: null,
      });
    }
    assert.equal(calls, 1);
    release();
    await tick();
    assert.equal(calls, 2);
  } finally {
    release?.();
    ui.dispose();
    await w.happyDOM.close();
  }
});
