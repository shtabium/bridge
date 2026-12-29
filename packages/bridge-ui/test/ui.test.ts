import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { Window } from "happy-dom";
import { mountBridgeUI, findQuotaActionAnchor } from "../src/index.js";
import type {
  Command,
  HostedModel,
  BridgeEvent,
  SupportRequest,
  SupportReply,
  BridgeClient,
  ReferralResult,
  FeedResult,
} from "../../bridge-contracts/src/index.js";
import { DevelopmentClient, MOCK_CONTEXT } from "../src/development.js";
const tick = () => new Promise((resolve) => setTimeout(resolve, 10));
const demoRoutingScope = `shtabium.routing.v1:${JSON.stringify([MOCK_CONTEXT.installation_id, "demo", "local"])}`;
function routingPreferenceKey(d: Window["document"]) {
  return d.documentElement.dataset.shtabiumRoutingScope ?? demoRoutingScope;
}
function setScopedRoutePreference(
  d: Window["document"],
  route: "native" | "development",
) {
  const storage = d.defaultView!.localStorage;
  const key = routingPreferenceKey(d);
  storage.setItem(
    key,
    JSON.stringify({
      provider: null,
      model: null,
      route: null,
      unit: 1000000,
      ...JSON.parse(storage.getItem(key) ?? "{}"),
      defaultRoute: route,
    }),
  );
}
function getScopedRoutePreference(d: Window["document"]) {
  return JSON.parse(
    d.defaultView!.localStorage.getItem(routingPreferenceKey(d)) ?? "{}",
  ).defaultRoute;
}
test("unverified native adapter leaves the Codex route and draft untouched", async () => {
  const w = new Window();
  const d = w.document;
  d.body.innerHTML =
    '<div id="composer"><div contenteditable="true">Keep draft</div><button data-bridge-preview-model>Native model</button></div>';
  const anchor = d.querySelector("#composer")! as unknown as HTMLElement;
  const client = new DevelopmentClient();
  client.nativeRouteAvailable = false;
  client.state.capabilities.verified_build = false;
  client.state.visible = {
    thread_id: null,
    composer_id: "fresh-unverified",
    context_tokens: 0,
    context_limit: null,
  };
  setScopedRoutePreference(d, "development");
  const calls: string[] = [];
  const invoke = client.invoke.bind(client);
  client.invoke = async (request) => {
    calls.push(request.command.command);
    return invoke(request);
  };
  const ui = mountBridgeUI(anchor, client, MOCK_CONTEXT);
  try {
    await tick();
    await tick();
    const launcher = anchor
      .querySelector("[data-shtabium-bridge]")!
      .shadowRoot!.querySelector(".launcher") as HTMLButtonElement;
    launcher.click();
    const panel = d.querySelector("[data-shtabium-bridge-panel]")!.shadowRoot!;
    assert.equal(
      (panel.querySelector(".route-switch") as unknown as HTMLButtonElement)
        .disabled,
      true,
    );
    assert.match(panel.textContent!, /Native routing is unavailable/);
    assert.deepEqual(calls, []);
    assert.equal(
      d.querySelector("[contenteditable]")!.textContent,
      "Keep draft",
    );
    assert.equal(
      (d.querySelector("[data-bridge-preview-model]") as unknown as HTMLElement)
        .style.display,
      "",
    );
  } finally {
    ui.dispose();
    w.happyDOM.abort();
  }
});
test("a fresh route retries a temporary failure for the same draft", async () => {
  const w = new Window();
  const d = w.document;
  const anchor = d.createElement("div");
  d.body.append(anchor);
  const client = new DevelopmentClient();
  client.state.visible = {
    thread_id: null,
    composer_id: "fresh-retry",
    context_tokens: 0,
    context_limit: null,
  };
  setScopedRoutePreference(d, "development");
  const invoke = client.invoke.bind(client);
  let attempts = 0;
  let recovered!: () => void;
  const committed = new Promise<void>((resolve) => {
    recovered = resolve;
  });
  client.invoke = async (request) => {
    if (request.command.command === "route_prepare") {
      assert.equal(request.expected_visible_composer, "fresh-retry");
      if (++attempts === 1) {
        return {
          api_version: 1,
          operation_id: request.operation_id,
          context: request.context,
          revision: client.state.revision,
          state: "failed",
          snapshot: structuredClone(client.state),
          preview: null,
          checkout_id: null,
          payment: null,
          error: {
            code: "UPSTREAM_UNAVAILABLE",
            message: "Unavailable",
            retryable: true,
            recovery: [],
          },
        };
      }
    }
    const result = await invoke(request);
    if (request.command.command === "route_commit") recovered();
    return result;
  };
  const ui = mountBridgeUI(anchor as unknown as Element, client, MOCK_CONTEXT);
  try {
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      await Promise.race([
        committed,
        new Promise((_, reject) => {
          timer = setTimeout(
            () => reject(Error("Fresh route did not retry")),
            2000,
          );
        }),
      ]);
    } finally {
      clearTimeout(timer);
    }
    assert.equal(attempts, 2);
    assert.equal(client.state.selected.route, "shtabium");
  } finally {
    ui.dispose();
    w.happyDOM.abort();
  }
});

test("fresh composer routes without a dialog and existing native chat does not inherit the fresh-composer preference", async () => {
  const w = new Window();
  const d = w.document;
  d.body.innerHTML =
    '<div id="composer"><div contenteditable="true">Editable draft</div><button data-bridge-preview-model>Native model</button></div>';
  const anchor = d.querySelector("#composer")! as unknown as HTMLElement;
  const native = d.querySelector("button")!;
  const client = new DevelopmentClient();
  client.state.visible = {
    thread_id: null,
    composer_id: "fresh-1",
    context_tokens: 0,
    context_limit: null,
  };
  setScopedRoutePreference(d, "development");
  const calls: string[] = [];
  const invoke = client.invoke.bind(client);
  client.invoke = async (request) => {
    if (request.command.command !== "appearance_set")
      calls.push(request.command.command);
    return invoke(request);
  };
  const ui = mountBridgeUI(anchor, client, MOCK_CONTEXT);
  try {
    await tick();
    await tick();
    assert.deepEqual(calls, ["route_prepare", "route_commit"]);
    assert.equal(client.state.selected.route, "shtabium");
    assert.equal(native.style.display, "none");
    assert.equal(
      d.querySelector("[contenteditable]")!.textContent,
      "Editable draft",
    );
    assert.equal(
      d
        .querySelector("[data-shtabium-bridge-panel]")!
        .shadowRoot!.querySelector(".dialog"),
      null,
    );
    client.state.visible = {
      thread_id: "existing-native",
      composer_id: null,
      context_tokens: 3000,
      context_limit: 100000,
    };
    client.state.selected = { route: "native", model: null, policy: null };
    client.state.revision++;
    await ui.refresh();
    assert.equal(native.style.display, "");
    assert.equal(calls.length, 2);
    assert.equal(getScopedRoutePreference(d), "development");
    client.state.visible = {
      thread_id: null,
      composer_id: "fresh-2",
      context_tokens: 0,
      context_limit: null,
    };
    client.state.revision++;
    await ui.refresh();
    await tick();
    await tick();
    assert.deepEqual(calls, [
      "route_prepare",
      "route_commit",
      "route_prepare",
      "route_commit",
    ]);
  } finally {
    ui.dispose();
    w.happyDOM.abort();
  }
});
test("fresh external preparation retains a pending pill and hides native controls until native arming completes", async () => {
  const w = new Window();
  const d = w.document;
  d.body.innerHTML =
    '<div id="composer"><button data-bridge-preview-model>Native model</button></div>';
  const anchor = d.querySelector("#composer")! as unknown as HTMLElement;
  const native = d.querySelector("button")!;
  const client = new DevelopmentClient();
  client.state.visible = {
    thread_id: null,
    composer_id: "next-composer",
    context_tokens: 0,
    context_limit: null,
  };
  client.state.selected = { route: "native", model: null, policy: null };
  setScopedRoutePreference(d, "development");
  d.documentElement.dataset.shtabiumRoute = "pending";
  let release!: () => void;
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  const invoke = client.invoke.bind(client);
  client.invoke = async (request) => {
    if (request.command.command === "route_commit") await gate;
    return invoke(request);
  };
  const ui = mountBridgeUI(anchor, client, MOCK_CONTEXT);
  try {
    await tick();
    await tick();
    const shadow = anchor.querySelector("[data-shtabium-bridge]")!.shadowRoot!;
    assert.equal(
      shadow.querySelector(".shtabium-mode-label .context-pill-spend")
        ?.textContent,
      "—",
    );
    assert.equal(d.defaultView!.getComputedStyle(native).display, "none");
    release();
    await tick();
    await tick();
    const retainedPill = shadow.querySelector(".shtabium-mode-label");
    d.documentElement.dataset.shtabiumRoute = "external";
    await tick();
    assert.equal(shadow.querySelector(".shtabium-mode-label"), retainedPill);

    assert.equal(
      shadow.querySelector(".shtabium-mode-label .context-pill-spend")
        ?.textContent,
      "—",
    );
    assert.equal(d.defaultView!.getComputedStyle(native).display, "none");
  } finally {
    release();
    ui.dispose();
    w.happyDOM.abort();
  }
});
test("usage panels show confirmed zeros, K/M totals, context capacity, inherited history and unavailable counters", async () => {
  const x = setup();
  try {
    x.client.state.metrics = {
      lifetime_tokens: 2500000,
      chat_tokens: 24500,
      inherited: true,
    };
    x.client.state.visible.context_tokens = 50000;
    x.client.state.visible.context_limit = 100000;
    await x.ui.refresh();
    assert.match(x.root.querySelector(".lifetime-usage")!.textContent!, /2.5M/);
    assert.equal(
      x.root
        .querySelector(".chat-usage-heading")!
        .getAttribute("aria-description"),
      "Includes fork history",
    );
    assert.match(x.root.querySelector(".chat-metrics")!.textContent!, /24.5K/);
    assert.equal(x.root.querySelector("progress")!.value, 50000);
    x.client.state.metrics = {
      lifetime_tokens: 0,
      chat_tokens: 0,
      inherited: false,
    };
    x.client.state.visible.context_tokens = 0;
    await x.ui.refresh();
    assert.equal(
      x.root.querySelector(".lifetime-usage strong")!.textContent,
      "0",
    );
    assert.match(
      x.root.querySelector(".chat-metrics")!.textContent!,
      /Tokens0/,
    );
    x.client.state.metrics = {
      lifetime_tokens: null,
      chat_tokens: null,
      inherited: true,
    };
    x.client.state.visible.context_tokens = null;
    x.client.state.usage.cost = null;
    await x.ui.refresh();
    assert.match(
      x.root.querySelector(".lifetime-usage")!.textContent!,
      /Unavailable/,
    );
    assert.match(
      x.root.querySelector(".chat-metrics")!.textContent!,
      /Tokens—/,
    );
    assert.match(
      x.root.querySelector(".chat-metrics")!.textContent!,
      /Context—/,
    );
    assert.match(x.root.querySelector(".chat-metrics")!.textContent!, /Spend—/);
    assert.equal(x.client.state.metrics.chat_tokens, null);
    assert.equal(x.client.state.usage.cost, null);
    assert.equal(x.root.querySelector("progress"), null);
  } finally {
    x.ui.dispose();
  }
});
function setup(
  scenario = "ready",
  composerHTML = "",
  hosted = false,
  open = true,
) {
  const window = new Window();
  const d = window.document;
  const anchor = d.createElement("div");
  anchor.setAttribute("data-bridge-preview-composer", "");
  anchor.innerHTML =
    composerHTML ||
    '<div contenteditable="true" data-codex-composer="true"></div><button data-bridge-preview-model>Native model</button>';
  // DOM-only fixture has no layout engine; qualify this explicit Codex editor.
  const fixtureEditor = anchor.querySelector(
    "[contenteditable]",
  ) as unknown as HTMLElement | null;
  if (fixtureEditor)
    fixtureEditor.getClientRects = () =>
      [{ width: 300, height: 60 }] as unknown as DOMRectList;
  d.body.append(anchor);
  const quota = d.createElement("p");
  quota.textContent = "Original quota";
  const upgrade = d.createElement("button");
  upgrade.textContent = "Upgrade";
  quota.append(upgrade);
  d.body.append(quota);
  const client = new DevelopmentClient(scenario);
  if (hosted) {
    Object.defineProperty(client, "developmentMode", { value: false });
    Object.defineProperty(client, "referrals", { value: undefined });
  }
  let emit!: (event: BridgeEvent) => void;
  const subscribe = client.subscribe.bind(client);
  client.subscribe = (listener) => {
    emit = listener;
    return subscribe(listener);
  };
  const ui = mountBridgeUI(
    anchor as unknown as Element,
    client,
    MOCK_CONTEXT,
    quota as unknown as Element,
  );
  const launcher = anchor
    .querySelector("[data-shtabium-bridge]")!
    .shadowRoot!.querySelector(".launcher") as unknown as HTMLButtonElement;
  if (open) launcher.click();
  return {
    window,
    d,
    anchor,
    quota,
    client,
    ui,
    emit: (event: BridgeEvent) => emit(event),
    root: d.querySelector("[data-shtabium-bridge-panel]")!
      .shadowRoot! as unknown as ShadowRoot,
  };
}
test("utility navigation follows observed profile changes and preserves same-profile identity", async () => {
  const x = setup();
  try {
    await tick();
    const labels = () =>
      Array.from(x.root.querySelectorAll(".utilities .morph-button"), (b) =>
        b.getAttribute("aria-label"),
      );
    assert.deepEqual(labels(), [
      "Settings",
      "Top up",
      "Invite & Earn",
      "Support",
    ]);
    const initial = x.root.querySelector(".utilities");
    await x.ui.refresh();
    assert.equal(x.root.querySelector(".utilities"), initial);
    x.client.state.connection_profile = "byok";
    x.client.state.selected.route = "native";
    await x.ui.refresh();
    assert.deepEqual(labels(), ["Settings", "Models"]);
    const byok = x.root.querySelector(".utilities");
    click(x.root, "Models");
    assert.ok(x.root.querySelector(".byok-models-view"));
    await x.ui.refresh();
    assert.equal(x.root.querySelector(".utilities"), byok);
    click(x.root, "Back");
    x.client.state.connection_profile = "shtabium";
    await x.ui.refresh();
    assert.deepEqual(labels(), [
      "Settings",
      "Top up",
      "Invite & Earn",
      "Support",
    ]);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("translated utility labels reserve their full width on pointer and keyboard focus", async () => {
  const { applyLanguage } = await import("../../bridge-i18n/src/index.js");
  const { styles } = await import("../src/styles.js");
  const x = setup();
  try {
    applyLanguage({ preference: "ru", system_languages: ["en"] });
    await x.ui.refresh();
    const controls = Array.from(
      x.root.querySelectorAll<HTMLButtonElement>(".utilities .morph-button"),
    );
    const longest = controls.reduce((best, current) =>
      (current.getAttribute("aria-label")?.length ?? 0) >
      (best.getAttribute("aria-label")?.length ?? 0)
        ? current
        : best,
    );
    const caption = longest.querySelector<HTMLElement>(".morph-label")!;
    Object.defineProperty(caption, "scrollWidth", {
      configurable: true,
      value: 176,
    });
    longest.dispatchEvent(
      new x.window.Event("pointerenter") as unknown as Event,
    );
    assert.equal(longest.style.getPropertyValue("--nav-label"), "200px");
    longest.dispatchEvent(
      new x.window.Event("focusin", { bubbles: true }) as unknown as Event,
    );
    assert.equal(longest.style.getPropertyValue("--nav-label"), "200px");
    assert.ok(
      Number.parseFloat(
        x.root
          .querySelector<HTMLElement>(".utilities")!
          .style.getPropertyValue("--nav-reserved"),
      ) >= 308,
    );
    assert.match(styles, /transition:flex-basis 460ms/);
    assert.match(
      styles,
      /\.utilities\{min-width:min\(100%,var\(--nav-reserved,0px\)\);flex-wrap:nowrap\}/,
    );
  } finally {
    applyLanguage({ preference: "en", system_languages: ["en"] });
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("quota label follows language changes while detached", async () => {
  const { applyLanguage, t } = await import("../../bridge-i18n/src/index.js");
  const x = setup();
  const quotaCta = () => {
    const row = x.quota.childNodes.item(2);
    const button = row?.childNodes.item(0) as Element | undefined;
    return button?.getAttribute("data-shtabium-quota") === "owned"
      ? button
      : undefined;
  };
  try {
    await tick();
    applyLanguage({ preference: "zh-Hans", system_languages: ["en"] });
    x.client.state.selected.route = "shtabium";
    x.client.state.engine_acknowledged = true;
    await x.ui.refresh();
    assert.equal(quotaCta(), undefined);
    applyLanguage({ preference: "ru", system_languages: ["en"] });
    x.client.state.selected.route = "native";
    await x.ui.refresh();
    const cta = quotaCta()!;
    assert.ok(cta);
    assert.equal(cta.textContent, t("message.continue.with.shtabium"));
    assert.equal(
      cta.getAttribute("aria-label"),
      t("message.continue.with.shtabium"),
    );
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
    applyLanguage({ preference: "en", system_languages: ["en"] });
  }
});

function click(root: ShadowRoot, text: string) {
  const button = Array.from(
    (root.querySelector(".overlay") ?? root).querySelectorAll("button"),
  ).find(
    (b) =>
      b.textContent === text ||
      (text === "Back" && b.getAttribute("aria-label") === "Back to Shtabium"),
  );
  assert.ok(button, `Missing ${text}`);
  button.click();
  return button;
}
test("hosted account shows dynamic models and real wallet without demo rewards or commerce", async () => {
  const x = setup("ready", "", true);
  x.client.state.balance = {
    amount: {
      decimal: "12.123456789",
      currency: "USD",
      scale: 9,
      rounding: "half_even",
    },
    observed_at: new Date().toISOString(),
    stale: false,
    authority: "server_authoritative",
  };
  x.client.state.catalog = [];
  x.client.state.hosted_catalog = {
    accessId: "2f51529d-9152-43d7-8fdd-8eed5a13a29c",
    customerId: "customer",
    revision: 2,
    usable: true,
    restriction: null,
    accessRevision: "a".repeat(64),
    catalogRevision: "b".repeat(64),
    observedAt: new Date().toISOString(),
    validUntil: new Date(Date.now() + 60000).toISOString(),
    limitations: [],
    routes: [
      {
        id: "group:new_route",
        displayName: "New route from server",
        description: "New route description",
        models: [
          {
            id: "new-dynamic-model",
            protocols: ["openai-response"],
            parameters: [],
            contextLimit: null,
            outputLimit: null,
            limitations: [],
            price: {
              state: "known",
              currency: "USD",
              unit: "per_million_tokens",
              billingModel: "new-dynamic-model",
              groupMultiplier: "0.5",
              components: {
                input: "0.123456789",
                output: "0.987654321",
                cached_input: "0.012345678",
              },
              conditions: [],
              limitations: [],
            },
          },
        ],
      },
    ],
  };
  x.client.state.hosted_referral = {
    customerId: "customer",
    linkCode: "A".repeat(32),
    link: "https://core.shtabium.com/invite/" + "A".repeat(32),
    invitedCount: 2,
    earnedUsd: "0.000000000000000123",
    availableUsd: "12.50",
    revision: 4n,
    observedAt: new Date().toISOString(),
    stale: false,
  };
  const referralCalls: string[] = [];
  Object.defineProperty(x.client, "support", {
    configurable: true,
    value: async (request: SupportRequest): Promise<SupportReply> => {
      if (request.action.action === "referral_copy")
        return {
          customer_id: request.customer_id,
          request_id: request.request_id,
          result: {
            kind: "referral_copy",
            value: {
              description: { en: "Configured rate: 32.5%." },
              rules: { en: "Configured eligibility rules." },
            },
          },
        };
      if (request.action.action !== "referral")
        throw Error("Unexpected action");
      const action = request.action.request;
      referralCalls.push(action.action);
      let value: ReferralResult;
      switch (action.action) {
        case "session":
          value = { kind: "session", scope: "core-" + "a".repeat(32) };
          break;
        case "overview":
          value = {
            kind: "overview",
            value: {
              linkCode: "A".repeat(32),
              link: "https://core.shtabium.com/invite/" + "A".repeat(32),
              invitedCount: 2,
              earnedUsd: "0.000000000000000123",
              availableUsd: "12.50",
              reservedUsd: "0",
              revision: 4,
              paidTopupCap: 7,
              rateSchedule: {
                timezone: "Europe/Moscow",
                cutoff_local: "2027-02-01T00:00:00",
                before_fraction: "0.25",
                at_or_after_fraction: "0.15",
              },
              withdrawal: {
                minimumUsd: "5",
                maximumUsd: null,
                mode: "manual_support",
                chainId: "56",
                assetId: "bsc_usdt",
              },
              policyRevision: "policy-1",
            },
          };
          break;
        case "limits":
          value = {
            kind: "limits",
            value: {
              minimumUsd: "1",
              maximumUsd: "12.50",
              incrementUsd: "0.01",
              canTransfer: true,
              revision: 4,
              conversionRevision: "conversion-1",
            },
          };
          break;
        case "transfers":
          value = { kind: "transfers", items: [], next_cursor: null };
          break;
        case "withdrawals":
          value = { kind: "withdrawals", items: [], next_cursor: null };
          break;
        case "invitees":
          value = { kind: "invitees", items: [], next_cursor: null };
          break;
        default:
          throw Error("Unexpected financial mutation");
      }
      return {
        customer_id: request.customer_id,
        request_id: request.request_id,
        result: { kind: "referral", value },
      };
    },
  });
  try {
    await x.ui.refresh();
    await tick();
    const catalog = x.root.querySelector(".routing-grid")!;
    assert.match(catalog.textContent!, /New route from server/);
    assert.match(catalog.textContent!, /new-dynamic-model/);
    assert.ok(catalog.querySelector(".model-column"));
    assert.ok(catalog.querySelector(".shtabium-route-side"));
    assert.ok(catalog.querySelector(".model-column .price-breakdown"));
    const apiLink =
      catalog.querySelector<HTMLAnchorElement>(".shtabium-api-link");
    assert.ok(apiLink);
    assert.equal(apiLink.href, "https://api.shtabium.com/dashboard/overview");
    assert.match(catalog.textContent!, /Shtabium API/);
    assert.match(catalog.textContent!, /Open Dashboard/);
    assert.doesNotMatch(
      catalog.textContent!,
      /Auto fallback|Managed by service/,
    );
    assert.equal(catalog.querySelector(".fallback-field"), null);
    assert.equal(
      catalog.querySelector(".model-column .savings-pill")?.textContent,
      "−50%",
    );
    assert.equal(
      catalog.querySelector(".shtabium-route-side .savings-pill")?.textContent,
      "−50%",
    );
    assert.equal(x.root.querySelector(".byok-provider-card"), null);
    click(x.root, "Invite & Earn");
    await tick();
    assert.match(
      x.root.querySelector(".referral-content")!.textContent!,
      /Your invite link/,
    );
    assert.match(
      x.root.querySelector<HTMLInputElement>(
        '[aria-label="Your referral link"]',
      )!.value,
      /core[.]shtabium[.]com/,
    );
    assert.match(
      x.root.querySelector(".referral-content")!.textContent!,
      /[$]12[.]50Available rewards/,
    );
    assert.match(
      x.root.querySelector(".referral-content")!.textContent!,
      /Total earned/,
    );
    assert.doesNotMatch(
      x.root.querySelector(".referral-content")!.textContent!,
      /Invited member|42[.]50/,
    );
    assert.ok(referralCalls.includes("overview"));
    assert.equal(
      x.root.querySelector(".referral-description")?.textContent,
      "Configured rate: 32.5%.",
    );
    assert.equal(
      x.root.querySelector(".referral-rules")?.textContent,
      "Configured eligibility rules.",
    );
    Reflect.deleteProperty(x.client, "support");
    click(x.root, "Back");
    assert.equal(
      x.root.querySelector<HTMLButtonElement>(".notification-button")!.disabled,
      true,
    );
    click(x.root, "Top up");
    assert.match(
      x.root.querySelector(".dialog")!.textContent!,
      /Sign in to Shtabium to check payment availability/,
    );
    assert.equal(x.root.querySelector(".topup-currency"), null);
    assert.doesNotMatch(
      x.root.querySelector(".dialog")!.textContent!,
      /USDT|BEP-20|BNB Smart Chain/,
    );
    assert.equal(x.root.querySelectorAll(".topup-presets > button").length, 8);
    click(x.root, "Back");
    x.client.state.visible = {
      thread_id: null,
      composer_id: "hosted-fresh",
      context_tokens: 0,
      context_limit: null,
    };
    x.client.state.selected = { route: "native", model: null, policy: null };
    x.client.state.revision++;
    const destinations: unknown[] = [];
    const invoke = x.client.invoke.bind(x.client);
    x.client.invoke = async (request) => {
      if (request.command.command === "route_prepare") {
        destinations.push(request.command.payload.destination);
      }
      return invoke(request);
    };
    await x.ui.refresh();
    click(x.root, "Switch to Shtabium");
    await tick();
    assert.deepEqual(destinations, [
      {
        route: "shtabium",
        model: null,
        policy: null,
        model_parameters: {},
        model_ref: { provider_id: "shtabium", model_id: "new-dynamic-model" },
        hosted_selection: {
          accessId: "2f51529d-9152-43d7-8fdd-8eed5a13a29c",
          routeId: "group:new_route",
          catalogRevision: "b".repeat(64),
        },
      },
    ]);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});
test("composer context menu receives pointer input, dismisses accessibly and permits Quit during an uncertain switch", async () => {
  const x = setup();
  try {
    await tick();
    x.client.state.visible = {
      thread_id: null,
      composer_id: "pending-menu",
      context_tokens: 0,
      context_limit: null,
    };
    await x.ui.refresh();
    const original = x.client.invoke.bind(x.client);
    const calls: string[] = [];
    x.client.invoke = async (request) => {
      if (request.command.command !== "appearance_set")
        calls.push(request.command.command);
      if (["route_commit", "operation_get"].includes(request.command.command))
        throw Error("unconfirmed switch");
      return original(request);
    };
    click(x.root, "Switch to Shtabium");
    await tick();
    const launcher = x.anchor
      .querySelector("[data-shtabium-bridge]")!
      .shadowRoot!.querySelector(".launcher") as unknown as HTMLButtonElement;
    const open = () =>
      launcher.dispatchEvent(
        new x.window.MouseEvent("contextmenu", {
          bubbles: true,
          cancelable: true,
        }) as unknown as Event,
      );
    open();
    let menu = x.root.querySelector<HTMLElement>('[role="menu"]')!;
    assert.ok(menu);
    assert.equal(
      x.window.getComputedStyle(menu as never).pointerEvents,
      "auto",
      "body portal must not swallow menu pointer input",
    );
    menu.dispatchEvent(
      new x.window.KeyboardEvent("keydown", {
        key: "End",
        bubbles: true,
      }) as unknown as Event,
    );
    assert.equal(
      x.root.activeElement?.textContent,
      "Quit ShtabiumClose Bridge; leave Codex open",
    );
    x.d.dispatchEvent(
      new x.window.KeyboardEvent("keydown", {
        key: "Escape",
        bubbles: true,
      }),
    );
    assert.equal(x.root.querySelector('[role="menu"]'), null);
    open();
    x.d.body.dispatchEvent(
      new x.window.Event("pointerdown", { bubbles: true }),
    );
    assert.equal(x.root.querySelector('[role="menu"]'), null);
    open();
    menu = x.root.querySelector<HTMLElement>('[role="menu"]')!;
    menu.querySelectorAll<HTMLButtonElement>("button")[1].click();
    await tick();
    assert.equal(
      calls.at(-1),
      "bridge_quit",
      "an unresolved route must not block lifecycle actions",
    );
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});
test("hosted settings use the reference controls and emit only scoped catalog parameter IDs", async () => {
  const x = setup("ready", "", true);
  const commands: Command[] = [];
  const catalog = {
    accessId: "2f51529d-9152-43d7-8fdd-8eed5a13a29c",
    customerId: "customer",
    revision: 1,
    usable: true,
    restriction: null,
    accessRevision: "a".repeat(64),
    catalogRevision: "b".repeat(64),
    observedAt: new Date().toISOString(),
    validUntil: new Date(Date.now() + 60000).toISOString(),
    limitations: [],
    routes: [
      {
        id: "group:owned",
        displayName: "Cheaper",
        description: "Customer route",
        models: [
          {
            id: "gpt-6.1-sol",
            protocols: ["openai-response"],
            price: {
              state: "conditional",
              currency: "USD",
              unit: "expression",
              billingModel: "gpt-6.1-sol",
              components: {},
              expression: 'tier("standard", p * 1 + c * 2 + cr * 0.1)',
              expressionSemantics: "newapi_token_expression_v1",
              groupMultiplier: "1",
              conditions: [],
              limitations: [],
            },
            contextLimit: null,
            outputLimit: null,
            limitations: [],
            parameters: [
              {
                id: "reasoning_effort",
                displayName: "Thinking",
                kind: "enum",
                wirePaths: { "openai-response": "reasoning.effort" },
                values: ["low", "high"],
                minimum: null,
                maximum: null,
                step: null,
                defaultValue: "low",
              },
              {
                id: "temperature",
                displayName: "Temperature",
                kind: "number",
                wirePaths: { "openai-response": "temperature" },
                values: [],
                minimum: "0",
                maximum: "2",
                step: "0.1",
                defaultValue: "1",
              },
            ],
          },
        ],
      },
    ],
  };
  catalog.routes[0].models.push({
    ...catalog.routes[0].models[0],
    id: "grok-4.3",
    parameters: [],
    price: {
      ...catalog.routes[0].models[0].price,
      billingModel: "grok-4.3",
    },
  });
  catalog.routes.push({
    id: "group:astra",
    displayName: "Astra only",
    description: "A different route for another model of the same provider",
    models: [
      {
        ...catalog.routes[0].models[0],
        id: "gpt-6-astra",
        parameters: [],
        price: {
          ...catalog.routes[0].models[0].price,
          billingModel: "gpt-6-astra",
        },
      },
    ],
  });
  catalog.routes.push({
    id: "group:gemini",
    displayName: "Gemini · Official",
    description: "Separate provider route",
    models: [
      {
        ...catalog.routes[0].models[0],
        id: "gemini-4-argon",
        parameters: [],
        price: {
          ...catalog.routes[0].models[0].price,
          billingModel: "gemini-4-argon",
        },
      },
    ],
  });
  const astraModel = catalog.routes[1].models[0];
  // The same model can exist on a route without supporting Desktop Responses.
  catalog.routes[0].models.push({ ...astraModel, protocols: ["openai"] });
  for (const route of catalog.routes.slice(0, 2)) {
    route.models.push({
      ...astraModel,
      id: "gpt-6-luna",
      price: { ...astraModel.price, billingModel: "gpt-6-luna" },
    });
  }
  x.client.state.catalog = [];
  x.client.state.hosted_catalog = catalog;
  x.client.state.selected = {
    route: "shtabium",
    model: null,
    policy: null,
    model_ref: { provider_id: "shtabium", model_id: "gpt-6.1-sol" },
    hosted_selection: {
      accessId: catalog.accessId,
      routeId: "group:owned",
      catalogRevision: catalog.catalogRevision,
    },
    model_parameters: { reasoning_effort: "high", temperature: "0.5" },
  };
  x.client.state.revision++;
  const invoke = x.client.invoke.bind(x.client);
  x.client.invoke = async (request) => {
    commands.push(request.command);
    return invoke(request);
  };
  try {
    await x.ui.refresh();
    await tick();
    const provider = x.root.querySelector<HTMLButtonElement>(
      '.shtabium-provider-column > .picker-trigger[aria-label="Provider"]',
    )!;
    assert.equal(
      provider.querySelector(".picker-selection")?.textContent,
      "openai",
    );
    assert.match(
      x.root.querySelector(".model-column > .picker-trigger")!.textContent!,
      /GPT-6\.1 Sol/,
    );
    x.root
      .querySelector<HTMLButtonElement>('[aria-label="Model"].picker-trigger')!
      .click();
    const astra = x.root.querySelector<HTMLButtonElement>(
      '[role="listbox"][aria-label="Model"] [data-value="gpt-6-astra"]',
    )!;
    assert.match(astra.textContent!, /Route: Astra only/);
    assert.equal(astra.querySelector(".price-breakdown"), null);
    astra.click();
    assert.match(
      x.root.querySelector('[aria-label="Route"].picker-trigger')!.textContent!,
      /Astra only/,
    );
    x.root
      .querySelector<HTMLButtonElement>('[aria-label="Route"].picker-trigger')!
      .click();
    assert.deepEqual(
      Array.from(
        x.root.querySelectorAll(
          '[role="listbox"][aria-label="Route"] [role="option"]',
        ),
      ).map((node) => (node as HTMLElement).dataset.value),
      ["group:astra"],
    );
    x.root
      .querySelector<HTMLButtonElement>('[aria-label="Route"].picker-trigger')!
      .click();
    x.root
      .querySelector<HTMLButtonElement>('[aria-label="Model"].picker-trigger')!
      .click();
    x.root
      .querySelector<HTMLButtonElement>(
        '[role="listbox"][aria-label="Model"] [data-value="gpt-6-luna"]',
      )!
      .click();
    assert.match(
      x.root.querySelector('[aria-label="Route"].picker-trigger')!.textContent!,
      /Astra only/,
    );
    x.root
      .querySelector<HTMLButtonElement>('[aria-label="Route"].picker-trigger')!
      .click();
    assert.deepEqual(
      Array.from(
        x.root.querySelectorAll(
          '[role="listbox"][aria-label="Route"] [role="option"]',
        ),
      ).map((node) => (node as HTMLElement).dataset.value),
      ["group:owned", "group:astra"],
    );
    x.root
      .querySelector<HTMLButtonElement>('[aria-label="Route"].picker-trigger')!
      .click();
    x.root
      .querySelector<HTMLButtonElement>('[aria-label="Model"].picker-trigger')!
      .click();
    x.root
      .querySelector<HTMLButtonElement>(
        '[role="listbox"][aria-label="Model"] [data-value="gpt-6.1-sol"]',
      )!
      .click();
    assert.match(
      x.root.querySelector('[aria-label="Route"].picker-trigger')!.textContent!,
      /Cheaper/,
    );
    provider.click();
    assert.equal(
      x.root.querySelector(
        '[role="listbox"][aria-label="Provider"] [role="option"] strong',
      )?.textContent,
      "openai",
    );
    const xai = x.root.querySelector<HTMLButtonElement>(
      '[role="listbox"][aria-label="Provider"] [data-value="xai"]',
    )!;
    assert.equal(xai.querySelector("strong")?.textContent, "xai");
    assert.ok(
      x.root.querySelector(
        '[role="listbox"][aria-label="Provider"] [data-value="google-gemini"]',
      ),
    );
    xai.click();
    assert.match(
      x.root.querySelector(".model-column > .picker-trigger")!.textContent!,
      /grok-4\.3/,
    );
    assert.equal(
      x.root.querySelector(".shtabium-provider-column .picker-selection")!
        .textContent,
      "xai",
    );
    x.root
      .querySelector<HTMLButtonElement>(
        ".shtabium-provider-column > .picker-trigger",
      )!
      .click();
    x.root
      .querySelector<HTMLButtonElement>(
        '[role="listbox"][aria-label="Provider"] [data-value="google-gemini"]',
      )!
      .click();
    assert.match(
      x.root.querySelector(".model-column > .picker-trigger")!.textContent!,
      /Gemini 4 Argon/,
    );
    assert.match(
      x.root.querySelector('[aria-label="Route"].picker-trigger')!.textContent!,
      /Gemini · Official/,
    );
    x.root
      .querySelector<HTMLButtonElement>(
        ".shtabium-provider-column > .picker-trigger",
      )!
      .click();
    x.root
      .querySelector<HTMLButtonElement>(
        '[role="listbox"][aria-label="Provider"] [data-value="openai"]',
      )!
      .click();
    x.root
      .querySelector<HTMLButtonElement>('[aria-label="Model"].picker-trigger')!
      .click();
    x.root
      .querySelector<HTMLButtonElement>(
        '[role="listbox"][aria-label="Model"] [data-value="gpt-6.1-sol"]',
      )!
      .click();
    assert.ok(x.root.querySelector(".model-column .price-breakdown"));
    assert.ok(x.root.querySelector(".model-column .reasoning-controls"));
    (
      x.root.querySelector(
        '[aria-label="Advanced model settings"]',
      ) as HTMLButtonElement
    ).click();
    const input = x.root.querySelector<HTMLInputElement>(
      '[data-parameter="temperature"]',
    )!;
    assert.equal(input.value, "0.5");
    input.value = "0.7";
    input.dispatchEvent(new x.window.Event("input") as unknown as Event);
    click(x.root, "Apply settings");
    await tick();
    const change = commands.find((c) => c.command === "hosted_preferences_set");
    assert.ok(change && change.command === "hosted_preferences_set");
    assert.deepEqual(change.payload.parameters, {
      reasoning_effort: "high",
      temperature: "0.7",
    });
    assert.equal(change.payload.thread_id, x.client.state.visible.thread_id);
    assert.equal(
      commands.some((c) =>
        ["route_prepare", "fork_prepare", "reasoning_set"].includes(c.command),
      ),
      false,
    );
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("hosted notifications show server receipts and plain text news without inventing read acknowledgements", async () => {
  const x = setup("ready", "", true);
  x.client.state.hosted_feed = {
    customerId: "owner",
    lastSequence: "1",
    moreNotices: false,
    moreNews: false,
    observedAt: new Date().toISOString(),
    stale: false,
    newsStale: false,
    notices: [
      {
        id: "receipt",
        sequence: "1",
        noticeType: "credit.completed",
        sourceOutcome: "credited",
        createdAt: "2026-11-23T12:27:53Z",
        readAt: null,
        credit: { amountUsd: "20.40", topup: true },
      },
    ],
    news: [
      {
        id: "news",
        title: "Server announcement",
        text: "<script>plain text only</script>",
        publishedAt: new Date().toISOString(),
        readAt: null,
      },
    ],
  };
  try {
    await x.ui.refresh();
    await tick();
    const button = x.root.querySelector<HTMLButtonElement>(
      ".notification-button",
    )!;
    assert.equal(button.disabled, false);
    button.click();
    let panel = x.root.querySelector<HTMLElement>(".notifications-panel")!;
    assert.match(panel.textContent!, /Your balance has been topped up/);
    assert.match(
      panel.textContent!,
      /20\.40 USD added to your Shtabium balance/,
    );
    assert.equal(panel.querySelector("time")?.dateTime, "2026-11-23T12:27:53Z");
    assert.match(panel.textContent!, /Server announcement/);
    assert.doesNotMatch(panel.textContent!, /You got $5/);
    assert.equal(panel.querySelector("script"), null);
    const row = Array.from(
      panel.querySelectorAll<HTMLButtonElement>(".notification-item"),
    ).find((item) => item.textContent?.includes("Server announcement"))!;
    row.click();
    panel = x.root.querySelector<HTMLElement>(".notifications-panel")!;
    assert.ok(
      panel
        .querySelector(".notification-detail")!
        .textContent!.includes("<script>plain text only</script>"),
    );
    assert.equal(panel.querySelector("script"), null);
    assert.equal(x.client.state.hosted_feed.news[0].readAt, null);
    x.client.state.hosted_feed.stale = true;
    await x.ui.refresh();
    assert.equal(x.client.state.hosted_feed.stale, true);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});
test("hosted bell loads the full original announcement and retries only the original explicit read acknowledgement", async () => {
  const x = setup("ready", "", true);
  const id = "22222222-2222-4222-8222-222222222222",
    owner = "11111111-1111-4111-8111-111111111111";
  const at = "2026-10-23T00:00:00Z",
    full =
      "<script>plain announcement</script> " +
      "Full announcement text. ".repeat(60);
  let read = false,
    drop = true;
  const calls: SupportRequest[] = [];
  x.client.state.hosted_feed = {
    customerId: owner,
    summary: { serviceUnread: "0", newsUnread: "1", newsSourceStale: false },
    lastSequence: "0",
    moreNotices: false,
    moreNews: false,
    observedAt: at,
    stale: false,
    newsStale: false,
    notices: [],
    news: [
      {
        id,
        title: "Original announcement",
        text: "Snapshot excerpt",
        publishedAt: at,
        readAt: null,
      },
    ],
  };
  Object.defineProperty(x.client, "support", {
    value: async (request: SupportRequest): Promise<SupportReply> => {
      calls.push(structuredClone(request));
      if (request.action.action !== "feed")
        throw Error("Support conversation must not be acknowledged");
      const action = request.action.request;
      let value: FeedResult;
      switch (action.action) {
        case "session":
          value = { kind: "session", scope: "core-" + "a".repeat(32) };
          break;
        case "news_item":
          value = {
            kind: "news_item",
            value: {
              id,
              current: true,
              currentItemId: id,
              title: "Original announcement",
              text: full,
              format: "plain_text",
              category: "default",
              link: null,
              publishedAt: at,
              readAt: read ? at : null,
            },
          };
          break;
        case "summary":
          value = {
            kind: "summary",
            value: {
              serviceUnread: "0",
              newsUnread: read ? "0" : "1",
              newsSourceStale: false,
            },
          };
          break;
        case "read":
          read = true;
          if (drop) {
            drop = false;
            throw Error("lost read reply");
          }
          value = {
            kind: "acknowledged",
            operation_id: owner,
            resource: action.resource,
            ids: action.ids,
          };
          break;
        default:
          throw Error("Unexpected feed request");
      }
      return {
        customer_id: request.customer_id,
        request_id: request.request_id,
        result: { kind: "feed", value },
      };
    },
  });
  const wait = async (predicate: () => boolean) => {
    for (let i = 0; i < 250 && !predicate(); i++) await tick();
    assert.ok(predicate());
  };
  const button = (label: string) =>
    Array.from(x.root.querySelectorAll<HTMLButtonElement>("button")).find(
      (b) => b.textContent === label,
    );
  try {
    await x.ui.refresh();
    await tick();
    x.root.querySelector<HTMLButtonElement>(".notification-button")!.click();
    x.root.querySelector<HTMLButtonElement>(".notification-item")!.click();
    await wait(() =>
      calls.some(
        (r) => r.action.action === "feed" && r.action.request.action === "read",
      ),
    );
    await wait(
      () =>
        x.root
          .querySelector(".notification-detail")
          ?.textContent?.includes("Full announcement text") ?? false,
    );
    assert.match(
      x.root.querySelector(".notification-detail")!.textContent!,
      /Full announcement text/,
    );
    assert.equal(x.root.querySelector("script"), null);
    assert.doesNotMatch(
      x.root.querySelector(".notification-detail")!.textContent!,
      /Core|acknowledgement/,
    );
    assert.equal(!!x.root.querySelector(".notification-dot"), false);
    const original = calls.filter(
      (r) => r.action.action === "feed" && r.action.request.action === "read",
    )[0]!;
    x.root
      .querySelector<HTMLButtonElement>('[aria-label="Close notification"]')!
      .click();
    x.root.querySelector<HTMLButtonElement>(".notification-item")!.click();
    await wait(
      () =>
        calls.filter(
          (r) =>
            r.action.action === "feed" && r.action.request.action === "read",
        ).length === 2,
    );
    assert.equal(!!x.root.querySelector(".notification-dot"), false);
    const retries = calls.filter(
      (r) => r.action.action === "feed" && r.action.request.action === "read",
    );
    assert.equal(retries.length, 2);
    assert.equal(retries[1]?.request_id, original.request_id);
    assert.deepEqual(retries[1]?.action, original.action);
    assert.equal(!!x.root.querySelector(".notification-dot"), false);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});
test("a notification opened and immediately closed stays locally read and synchronizes without waiting for details", async () => {
  const x = setup("ready", "", true);
  const owner = "11111111-1111-4111-8111-111111111111",
    id = "22222222-2222-4222-8222-222222222222";
  let reads = 0;
  x.client.state.hosted_feed = {
    customerId: owner,
    summary: { serviceUnread: "0", newsUnread: "1", newsSourceStale: false },
    lastSequence: "0",
    moreNotices: false,
    moreNews: false,
    observedAt: "2026-11-07T00:00:00Z",
    stale: false,
    newsStale: false,
    notices: [],
    news: [
      {
        id,
        title: "Quickly opened notice",
        text: "Notice preview",
        publishedAt: "2026-11-07T00:00:00Z",
        readAt: null,
      },
    ],
  };
  Object.defineProperty(x.client, "support", {
    value: async (request: SupportRequest): Promise<SupportReply> => {
      if (request.action.action !== "feed") throw Error("Unexpected request");
      const action = request.action.request;
      let value: FeedResult;
      switch (action.action) {
        case "session":
          value = { kind: "session", scope: "core-" + "c".repeat(32) };
          break;
        case "read":
          reads++;
          value = {
            kind: "acknowledged",
            operation_id: owner,
            resource: action.resource,
            ids: action.ids,
          };
          break;
        case "notices":
          value = {
            kind: "notices",
            items: [],
            next_cursor: null,
            last_sequence: "0",
          };
          break;
        case "summary":
          value = {
            kind: "summary",
            value: {
              serviceUnread: "0",
              newsUnread: "1",
              newsSourceStale: false,
            },
          };
          break;
        case "news_item":
          return new Promise(() => {});
        default:
          throw Error("Unexpected feed action");
      }
      return {
        customer_id: request.customer_id,
        request_id: request.request_id,
        result: { kind: "feed", value },
      };
    },
  });
  try {
    await x.ui.refresh();
    await tick();
    x.root.querySelector<HTMLButtonElement>(".notification-button")!.click();
    x.root.querySelector<HTMLButtonElement>(".notification-item")!.click();
    assert.equal(!!x.root.querySelector(".notification-dot"), false);
    x.root
      .querySelector<HTMLButtonElement>('[aria-label="Close notification"]')!
      .click();
    for (let i = 0; i < 50 && !reads; i++) await tick();
    assert.equal(reads, 1);
    await x.ui.refresh();
    await tick();
    assert.equal(
      !!x.root.querySelector(".notification-dot"),
      false,
      "an older server count must not unread a locally opened item",
    );
    assert.equal(
      x.client.state.hosted_feed.news[0]!.readAt,
      null,
      "local intent must not fabricate a server timestamp",
    );
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("review context explicitly prepares the current saved route", async () => {
  const x = setup();
  try {
    await tick();
    assert.equal(x.root.querySelector(".review-context"), null);
    click(x.root, "Switch to Shtabium");
    await tick();
    const selected = structuredClone(x.client.state.selected);
    const original = x.client.invoke.bind(x.client);
    const requests: unknown[] = [];
    x.client.invoke = async (request) => {
      if (request.command.command === "route_prepare")
        requests.push(request.command.payload.destination);
      return original(request);
    };
    click(x.root, "Review context");
    await tick();
    assert.deepEqual(requests, [selected]);
    assert.deepEqual(x.client.state.selected, selected);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("automatic context preparation commits without a review dialog", async () => {
  const x = setup("context-review");
  try {
    await tick();
    const invoke = x.client.invoke.bind(x.client);
    x.client.invoke = async (request) => {
      if (request.command.command === "route_prepare")
        assert.equal(request.command.payload.context_preparation, "automatic");
      return invoke(request);
    };
    click(x.root, "Switch to Shtabium");
    await tick();
    await tick();
    assert.equal(x.root.querySelector(".context-review"), null);
    assert.equal(x.client.state.selected.route, "shtabium");
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("manual context review keeps the original route until edited context is confirmed", async () => {
  const x = setup("context-review");
  try {
    await tick();
    click(x.root, "Settings");
    x.root
      .querySelector<HTMLButtonElement>(
        '[role=combobox][aria-label="Context preparation"]',
      )!
      .click();
    x.root
      .querySelector<HTMLButtonElement>('[role=option][data-value="manual"]')!
      .click();
    click(x.root, "Back");
    click(x.root, "Switch to Shtabium");
    await tick();
    await tick();
    const review = x.root.querySelector<HTMLDialogElement>(".context-review")!;
    assert.ok(review?.open);
    assert.equal(x.client.state.selected.route, "native");
    click(x.root, "Cancel");
    await tick();
    assert.equal(x.root.querySelector(".context-review"), null);
    assert.equal(x.client.state.selected.route, "native");
    click(x.root, "Switch to Shtabium");
    await tick();
    await tick();
    const editor = x.root.querySelector<HTMLTextAreaElement>(
      ".context-review textarea",
    )!;
    editor.value = "Reviewed synthetic context";
    editor.dispatchEvent(new x.window.Event("input") as unknown as Event);
    click(x.root, "Continue switching");
    await tick();
    await tick();
    assert.equal(x.client.state.selected.route, "shtabium");
    assert.equal(
      (await x.client.readSummaryPreview("synthetic-summary")).text,
      "Reviewed synthetic context",
    );
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("same-thread route attempt commits without a confirmation modal; native controls survive", async () => {
  const x = setup();
  await tick();
  assert.match(x.root.textContent!, /Development preview/);
  click(x.root, "Switch to Shtabium");
  await tick();
  assert.equal(x.client.state.selected.route, "shtabium");
  assert.equal(x.client.state.observed_route, null);
  click(x.root, "Settings");
  assert.ok(x.root.querySelector(".settings-account"));
  x.root.querySelector(".overlay")!.dispatchEvent(
    new x.d.defaultView!.KeyboardEvent("keydown", {
      key: "Escape",
      bubbles: true,
    }) as unknown as Event,
  );
  assert.equal(
    Array.from(x.root.querySelectorAll("button")).some(
      (b) => b.textContent === "Return to Native",
    ),
    false,
  );
  click(x.root, "Switch to Codex");
  assert.equal(x.root.querySelector(".dialog"), null);
  await tick();
  assert.equal(x.client.state.selected.route, "native");
  assert.ok(
    Array.from(x.root.querySelectorAll("button")).some(
      (b) => b.textContent === "Switch to Shtabium",
    ),
  );
  assert.equal(x.quota.querySelector("button")?.textContent, "Upgrade");
  x.ui.dispose();
  assert.equal(x.anchor.querySelector("[data-shtabium-bridge]"), null);
  assert.equal(
    x.anchor
      .querySelector("[contenteditable]")
      ?.getAttribute("data-codex-composer"),
    "true",
  );
  assert.equal(
    x.anchor.querySelector("[data-bridge-preview-model]")?.textContent,
    "Native model",
  );
  assert.equal(x.quota.querySelectorAll("button").length, 1);
  x.ui.dispose();
});
test("a saved native chat enters the Bridge adapter through one confirmed fork", async () => {
  const x = setup();
  try {
    x.client.state.visible = {
      thread_id: "saved-native",
      composer_id: null,
      context_tokens: 100,
      context_limit: 1000,
    };
    x.client.state.selected = { route: "native", model: null, policy: null };
    await x.ui.refresh();
    const commands: string[] = [];
    const original = x.client.invoke.bind(x.client);
    x.client.invoke = async (request) => {
      commands.push(request.command.command);
      return original(request);
    };
    click(x.root, "Switch to Shtabium");
    await tick();
    assert.ok(x.root.querySelector(".fork-review"));
    assert.equal(x.root.querySelector(".context-review"), null);
    click(x.root, "Create fork");
    await tick();
    assert.deepEqual(commands, ["fork_prepare", "fork_commit"]);
    assert.equal(x.client.state.selected.route, "shtabium");
    assert.equal(x.root.querySelector(".fork-review"), null);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});
test("dialog Escape restores focus and retains development label", async () => {
  const x = setup();
  await tick();
  const trigger = Array.from(x.root.querySelectorAll("button")).find(
    (b) => b.textContent === "Settings",
  )!;
  trigger.focus();
  trigger.click();
  const dialog = x.root.querySelector(".dialog")!;
  assert.match(dialog.textContent!, /Development preview/);
  dialog.dispatchEvent(
    new x.d.defaultView!.KeyboardEvent("keydown", {
      key: "Escape",
      bubbles: true,
    }) as unknown as Event,
  );
  assert.equal(x.root.querySelector(".dialog"), null);
  assert.equal(x.root.activeElement, trigger);
  x.ui.dispose();
});
test("account updates and preview top-up do not route or create credit", async () => {
  const x = setup("account-signed_out");
  await tick();
  click(x.root, "Settings");
  click(x.root, "Sign in to Shtabium");
  await tick();
  assert.equal(x.client.state.account, "provisioning");
  assert.equal(x.client.state.selected.route, "native");
  click(x.root, "Back");
  click(x.root, "Top up");
  assert.equal(x.root.querySelector(".checkout-primary"), null);
  assert.doesNotMatch(
    x.root.textContent!,
    /Preview estimate|no charge or credit is created/i,
  );
  assert.equal(x.client.state.selected.route, "native");
  x.ui.dispose();
});

test("hosted top-up shows its form while restoring checkout and blocks payment until policy is ready", async () => {
  const { applyLanguage } = await import("../../bridge-i18n/src/index.js");
  const x = setup("ready", "", true);
  try {
    const customerId = "11111111-1111-4111-8111-111111111111";
    x.client.state.hosted_customer_id = customerId;
    let requests = 0;
    let finishRecovery!: () => void;
    const recovering = new Promise<void>((resolve) => {
      finishRecovery = resolve;
    });
    (x.client as BridgeClient).support = async (request) => {
      if (!request.action.action.startsWith("topup_"))
        throw Error("Unavailable in this fixture");
      assert.equal(request.customer_id, customerId);
      if (request.action.action === "topup_recovery") {
        await recovering;
        return Promise.resolve({
          ...request,
          result: { kind: "topup_recovery", journal: null, candidates: [] },
        });
      }
      assert.equal(request.action.action, "topup_policy");
      requests++;
      if (requests === 1)
        throw Error(
          "Top-ups are disabled in Core. The checkout cannot start until a payment method is enabled.",
        );
      return {
        ...request,
        result: {
          kind: "topup_policy",
          rub_enabled: false,
          usd_enabled: true,
          min_paid_usd: "1",
          max_paid_usd: "500",
          amount_options: [],
          tos_revision: "1",
          tos_url: "https://core.shtabium.com/terms",
          checkout_origin: "https://pay.shtabium.com",
        },
      };
    };
    await x.ui.refresh();
    click(x.root, "Top up");
    assert.ok(x.root.querySelector(".topup-new-panel:not([hidden])"));
    assert.equal(x.root.querySelector("[data-checkout-status]"), null);
    assert.equal(
      x.root.querySelector<HTMLElement>(".checkout-consent")?.hidden,
      false,
      "Top Up terms are visible as soon as the amount form opens",
    );
    assert.equal(
      x.root
        .querySelector<HTMLElement>(".checkout-consent")
        ?.classList.contains("is-reserved"),
      false,
    );
    finishRecovery();
    await tick();
    const checkout =
      x.root.querySelector<HTMLButtonElement>(".checkout-primary")!;
    assert.equal(requests, 1);
    assert.equal(checkout.disabled, true);
    assert.match(
      x.root.querySelector(".dialog")!.textContent!,
      /Top-ups are disabled in Core/,
    );
    const grid = x.root.querySelector<HTMLElement>(".topup-presets")!;
    assert.equal(grid.children.length, 8);
    assert.equal(grid.lastElementChild!.textContent, "500 USD");
    assert.doesNotMatch(grid.textContent!, /bonus|\$525/);
    (grid.lastElementChild as HTMLButtonElement).click();
    checkout.click();
    assert.equal(requests, 1);
    applyLanguage({ preference: "ru", system_languages: ["en"] });
    assert.match(
      x.root.querySelector(".dialog")!.textContent!,
      /Пополнение отключено в Core/,
    );
    x.root.querySelector<HTMLButtonElement>(".topup-policy-retry")!.click();
    await tick();
    assert.equal(requests, 2);
    assert.equal(checkout.disabled, true);
    assert.equal(grid.children.length, 0);
    assert.equal(
      x.root.querySelector<HTMLInputElement>(".topup-amount-control input")!
        .value,
      "500",
    );
  } finally {
    applyLanguage({ preference: "en", system_languages: ["en"] });
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("a profile change closes top-up while the original policy request is pending", async () => {
  const x = setup("ready", "", true);
  try {
    x.client.state.hosted_customer_id = "11111111-1111-4111-8111-111111111111";
    x.client.state.connection_profile = "shtabium";
    let rejectPolicy!: (error: Error) => void;
    let markPolicyStarted!: () => void;
    const policyStarted = new Promise<void>((resolve) => {
      markPolicyStarted = resolve;
    });
    (x.client as BridgeClient).support = async (request) => {
      if (request.action.action === "topup_recovery")
        return {
          ...request,
          result: { kind: "topup_recovery", journal: null, candidates: [] },
        };
      if (request.action.action !== "topup_policy")
        throw Error("Unavailable in this fixture");
      return new Promise((_, reject) => {
        rejectPolicy = reject;
        markPolicyStarted();
      });
    };
    await x.ui.refresh();
    click(x.root, "Top up");
    await policyStarted;
    assert.ok(x.root.querySelector(".topup-view"));
    x.client.state.connection_profile = "byok";
    x.client.state.revision++;
    await x.ui.refresh();
    rejectPolicy(Error("The previous checkout failed"));
    await tick();
    assert.equal(x.root.querySelector(".topup-view"), null);
    assert.doesNotMatch(x.root.textContent!, /The previous checkout failed/);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("hosted top-up validates USD and permits switching to RUB with a fresh amount", async () => {
  const { applyLanguage } = await import("../../bridge-i18n/src/index.js");
  const x = setup("ready", "", true);
  let resolvePolicy!: (reply: SupportReply) => void;
  let policyStarted!: () => void;
  const requested = new Promise<void>((resolve) => {
    policyStarted = resolve;
  });
  let policyRequest!: SupportRequest;
  let requests = 0;
  try {
    const customerId = "11111111-1111-4111-8111-111111111111";
    x.client.state.hosted_customer_id = customerId;
    (x.client as BridgeClient).support = (request) => {
      if (!request.action.action.startsWith("topup_"))
        return Promise.reject(Error("Unavailable in this fixture"));
      if (request.action.action === "topup_recovery")
        return Promise.resolve({
          ...request,
          result: { kind: "topup_recovery", journal: null, candidates: [] },
        });
      assert.equal(request.action.action, "topup_policy");
      requests++;
      policyRequest = request;
      return new Promise((resolve) => {
        resolvePolicy = resolve;
        policyStarted();
      });
    };
    await x.ui.refresh();
    click(x.root, "Top up");
    const checkout =
      x.root.querySelector<HTMLButtonElement>(".checkout-primary")!;
    const notice = () => x.root.querySelector(".dialog")!.textContent!;
    assert.equal(checkout.disabled, true);
    assert.doesNotMatch(notice(), /Checking available payment methods/);
    applyLanguage({ preference: "ru", system_languages: ["en"] });
    assert.doesNotMatch(notice(), /Проверяем доступные способы оплаты/);
    await requested;
    resolvePolicy({
      ...policyRequest,
      result: {
        kind: "topup_policy",
        rub_enabled: true,
        prefer_rub: false,
        rub_amount_options: [{ amountRub: "1800", basedOnUsd: "20" }],
        usd_enabled: true,
        min_paid_usd: "1",
        max_paid_usd: "1000",
        amount_options: [
          { amountUsd: "3", bonusUsd: "0.06", creditUsd: "3.06" },
          { amountUsd: "20", bonusUsd: "0.40", creditUsd: "20.40" },
          { amountUsd: "50", bonusUsd: "1.25", creditUsd: "51.25" },
        ],
        tos_revision: "1",
        tos_url: "https://core.shtabium.com/terms",
        checkout_origin: "https://pay.shtabium.com",
      },
    });
    await tick();
    const calculating = x.root.querySelector<HTMLElement>(
      ".checkout-summary .checkout-bonus-calculating",
    );
    assert.ok(calculating, "calculation status belongs to the credit summary");
    assert.equal(calculating.hidden, false);
    assert.equal(
      x.root.querySelector<HTMLElement>("#topup-projected-credit")!.hidden,
      true,
      "the draft field does not duplicate calculation status or reserve a second line",
    );
    assert.doesNotMatch(
      x.root.querySelector(".topup-amount-field")?.textContent ?? "",
      /Calculating credit and bonus/i,
    );
    assert.doesNotMatch(
      x.root.querySelector(".topup-policy-notice")?.textContent ?? "",
      /checking available payment methods|проверяем доступные способы оплаты/i,
      "the policy lookup does not add a separate status row",
    );
    assert.equal(x.root.querySelector(".topup-currency"), null);
    assert.match(
      x.root.querySelector(".dialog")!.textContent!,
      /СБП.*USDT.*BEP-20/,
    );
    assert.equal(checkout.disabled, true);
    assert.match(
      x.root.querySelector(".topup-presets")!.textContent!,
      /50 USDT→\$51,25Бонус \+\$1,25/,
    );
    assert.match(
      x.root.querySelector(".topup-amount-field small")!.textContent!,
      /\$20,40/,
    );
    const amount = x.root.querySelector<HTMLInputElement>(
      ".topup-amount-control input",
    )!;
    for (const [value, enabled] of [
      ["-1", false],
      ["0", false],
      ["0.99", false],
      ["1", true],
      ["1000", true],
      ["1000.01", false],
      ["20.123", false],
      ["20.25", true],
      ["20,25", true],
      ["2e1", false],
      ["1000000000000000000000000", false],
      ["20", true],
    ] as const) {
      amount.value = value;
      amount.dispatchEvent(
        new x.d.defaultView!.Event("input", {
          bubbles: true,
        }) as unknown as Event,
      );
      assert.equal(
        amount.getAttribute("aria-invalid"),
        String(!enabled),
        value,
      );
    }
    assert.equal(requests, 1);
    const method = x.root.querySelector<HTMLButtonElement>(
      ".topup-method [role=combobox]",
    )!;
    method.click();
    assert.equal(
      x.root
        .querySelector('[role=option][data-value="USD"]')
        ?.getAttribute("aria-selected"),
      "true",
    );
    x.root
      .querySelector<HTMLButtonElement>('[role=option][data-value="RUB"]')!
      .click();
    assert.equal(amount.value, "");
    assert.match(x.root.querySelector(".topup-presets")!.textContent!, /₽/);
    assert.equal(x.client.state.selected.route, "native");
  } finally {
    applyLanguage({ preference: "en", system_languages: ["en"] });
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("top-up History preserves the amount and paginates owned credit rows", async () => {
  const x = setup("ready", "", true);
  const customerId = "11111111-1111-4111-8111-111111111111";
  x.client.state.hosted_customer_id = customerId;
  const requests: SupportRequest[] = [];
  let failOlderPage = true;
  (x.client as BridgeClient).support = async (request) => {
    requests.push(request);
    if (request.action.action === "topup_recovery")
      return {
        ...request,
        result: { kind: "topup_recovery", journal: null, candidates: [] },
      };
    if (
      request.action.action === "topup_history" &&
      request.action.after &&
      failOlderPage
    ) {
      failOlderPage = false;
      throw Error("private transport detail");
    }
    const result =
      request.action.action === "topup_history"
        ? request.action.after
          ? {
              kind: "topup_history" as const,
              items: [
                {
                  id: "77777777-7777-4777-8777-777777777777",
                  source: "beta_credit",
                  amountUsd: "5.00",
                  state: "applied",
                  createdAt: "2026-11-18T10:00:00Z",
                  receiptId: null,
                  appliedAt: null,
                  payment: null,
                },
              ],
              next_cursor: null,
            }
          : {
              kind: "topup_history" as const,
              items: [
                {
                  id: "55555555-5555-4555-8555-555555555555",
                  source: "paid_topup",
                  amountUsd: "19.75",
                  state: "applied",
                  createdAt: "2026-11-19T10:00:00Z",
                  receiptId: "receipt-1",
                  appliedAt: "2026-11-19T10:00:02Z",
                  payment: {
                    currency: "RUB",
                    amount: "1250.00",
                    orderState: "credited",
                    orderCreatedAt: "2026-11-19T09:59:00Z",
                  },
                },
              ],
              next_cursor: "66666666-6666-4666-8666-666666666666",
            }
        : {
            kind: "topup_policy" as const,
            rub_enabled: true,
            usd_enabled: true,
            min_paid_usd: "1",
            max_paid_usd: "1000",
            tos_revision: "1",
            tos_url: "https://shtabium.com/terms",
            checkout_origin: "https://pay.shtabium.com",
          };
    return {
      customer_id: request.customer_id,
      request_id: request.request_id,
      result,
    };
  };
  try {
    await x.ui.refresh();
    click(x.root, "Top up");
    const box = x.root.querySelector(".dialog")!;
    assert.ok(
      box.closest(".overlay")?.classList.contains("checkout-panel-mode"),
      "Top up should use the measured, stable checkout panel geometry",
    );
    assert.equal(
      box.closest(".overlay")?.classList.contains("checkout-expand-mode"),
      false,
      "The amount form must hug content instead of inheriting Orders/History height",
    );
    const toggle = box.querySelector<HTMLButtonElement>(
      '[aria-controls="topup-history"]',
    )!;
    const amount = box.querySelector<HTMLInputElement>(
      ".topup-amount-control input",
    )!;
    amount.value = "91.25";
    amount.dispatchEvent(
      new x.window.Event("input", { bubbles: true }) as unknown as Event,
    );
    toggle.click();
    await tick();
    assert.equal(box.querySelector("h2")?.textContent, "Top-up history");
    assert.equal(x.root.activeElement, box.querySelector("h2"));
    assert.equal(
      box.querySelector<HTMLElement>(".topup-new-panel")?.hidden,
      true,
    );
    assert.equal(
      x.root.querySelector<HTMLButtonElement>(".view-navigation .view-action")
        ?.hidden,
      true,
    );
    assert.match(box.textContent!, /19\.75 USD/);
    assert.match(box.textContent!, /Paid1250\.00 RUB/);
    assert.equal(box.querySelector(".topup-history-beta"), null);
    toggle.click();
    assert.equal(amount.value, "91.25");
    assert.equal(
      box.querySelector<HTMLElement>(".topup-history")?.hidden,
      true,
    );
    toggle.click();
    const more = box.querySelector<HTMLButtonElement>(".topup-history-more")!;
    more.click();
    await tick();
    assert.match(box.textContent!, /Top-up history is unavailable/);
    assert.match(box.textContent!, /19\.75 USD/);
    assert.doesNotMatch(box.textContent!, /private transport detail/);
    assert.match(more.textContent!, /Try again/);
    more.click();
    await tick();
    assert.match(box.textContent!, /5\.00 USD/);
    assert.doesNotMatch(box.textContent!, /beta|test payment/i);
    assert.equal(
      requests.filter((request) => request.action.action === "topup_history")
        .length,
      3,
    );
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("top-up presets update the draft and a fresh view selects 20 USD", async () => {
  const x = setup();
  try {
    await tick();
    click(x.root, "Top up");
    const box = x.root.querySelector(".dialog")!;
    assert.equal(box.querySelector(".topup-currency"), null);
    const input = box.querySelector<HTMLInputElement>(
      ".topup-amount-control input",
    )!;
    const selected = () =>
      box.querySelector<HTMLButtonElement>(
        '.topup-presets [aria-pressed="true"]',
      );
    box.querySelector<HTMLButtonElement>(".topup-presets > button")!.click();
    assert.equal(input.value, "3");
    assert.match(selected()?.textContent ?? "", /3 USD→\$3\.06\+\$0\.06 bonus/);
    input.value = "3.01";
    input.dispatchEvent(
      new x.window.Event("input", { bubbles: true }) as unknown as Event,
    );
    assert.equal(selected(), null);
    assert.equal(
      box.querySelector<HTMLElement>("#topup-projected-credit")!.hidden,
      true,
    );
    assert.equal(input.getAttribute("aria-invalid"), "false");
    click(x.root, "Back");
    click(x.root, "Top up");
    const reopened = x.root.querySelector<HTMLInputElement>(
      ".topup-amount-control input",
    )!;
    assert.equal(reopened.value, "20");
    assert.match(
      x.root.querySelector('.topup-presets [aria-pressed="true"]')
        ?.textContent ?? "",
      /20 USD/,
    );
    assert.equal(reopened.getAttribute("aria-label"), "Top-up amount in USD");
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("top-up custom selection shows validation and no projected bonus before a quote", async () => {
  const x = setup();
  try {
    await tick();
    click(x.root, "Top up");
    const box = x.root.querySelector(".dialog")!;
    const input = box.querySelector<HTMLInputElement>(
      ".topup-amount-control input",
    )!;
    for (const value of ["3.01", "1500", "1000000", "0", "2.99"]) {
      input.value = value;
      input.dispatchEvent(
        new x.window.Event("input", { bubbles: true }) as unknown as Event,
      );
      assert.equal(box.querySelector(".topup-summary"), null);
      assert.equal(
        box.querySelector<HTMLElement>("#topup-projected-credit")!.hidden,
        true,
      );
      const validation = box.querySelector<HTMLElement>("#topup-validation")!;
      if (value === "0")
        assert.match(validation.textContent!, /positive amount/);
      else assert.equal(validation.hidden, true);
    }
    assert.equal(x.client.state.selected.route, "native");
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("logo tips cycle without rebuilding the panel and Invite & Earn remains in navigation without routing", async () => {
  const x = setup();
  try {
    await tick();
    const logo = x.root.querySelector<HTMLButtonElement>(".title-logo")!;
    const panel = x.root.querySelector(".popup");
    const first = logo.querySelector(".logo-joke")!.textContent;
    const messages = [
      "Yea, still green.Click it again!",
      "Hmmm... Nothing changes",
      "Try harder! CLICK IT!",
      "CLICK IT MORE",
      first,
    ];
    for (const text of messages) {
      logo.click();
      assert.equal(logo.querySelector(".logo-joke")!.textContent, text);
      assert.equal(x.root.querySelector(".popup"), panel);
    }
    click(x.root, "Top up");
    assert.equal(x.root.querySelector(".partnership-entry"), null);
    click(x.root, "Invite & Earn");
    await tick();
    assert.ok(x.root.querySelector('.overlay[data-view="Invite & Earn"]'));
    assert.ok(x.root.querySelector('[aria-label="Your referral link"]'));
    x.root
      .querySelector<HTMLButtonElement>('[aria-label="Back to Shtabium"]')!
      .click();
    assert.equal(x.root.querySelector(".overlay"), null);
    assert.equal(x.client.state.selected.route, "native");
  } finally {
    x.ui.dispose();
  }
});

function withBusyForkOffer(client: DevelopmentClient) {
  const invoke = client.invoke.bind(client);
  client.invoke = async (request) => {
    const result = await invoke(request);
    if (
      request.command.command === "route_prepare" &&
      result.error?.code === "HISTORY_INCOMPATIBLE"
    )
      return { ...result, error: { ...result.error, code: "TURN_BUSY" } };
    return result;
  };
}

function chooseForkCleanup(
  root: ShadowRoot,
  value: "keep" | "archive" | "delete",
) {
  const input = root.querySelector<HTMLInputElement>(
    `.fork-cleanup input[value="${value}"]`,
  )!;
  assert.ok(input);
  input.click();
  assert.equal(input.checked, true);
}

test("fork cleanup remembers the last confirmed choice across remount and ignores cancellation", async () => {
  const x = setup("history_incompatible");
  const key = "shtabium.forkCleanup";
  const storage = x.d.defaultView!.localStorage;
  try {
    withBusyForkOffer(x.client);
    await tick();
    click(x.root, "Switch to Shtabium");
    await tick();
    const box = x.root.querySelector(".fork-review")!;
    assert.ok(box);
    assert.match(box.textContent!, /Codex can’t switch providers in this chat/);
    assert.match(box.textContent!, /without sending a message/);
    assert.equal(box.querySelector("legend")?.textContent, "Original chat");
    assert.deepEqual(
      Array.from(
        box.querySelectorAll(".fork-cleanup-choice strong"),
        (node) => node.textContent,
      ),
      ["Keep", "Archive after creation", "Delete after creation"],
    );
    assert.deepEqual(
      Array.from(
        box.querySelectorAll<HTMLInputElement>("input[type=radio]"),
        (input) => input.value,
      ),
      ["keep", "archive", "delete"],
    );
    assert.equal(
      box.querySelector<HTMLInputElement>("input:checked")?.value,
      "archive",
    );
    chooseForkCleanup(x.root, "delete");
    assert.equal(
      box.querySelector<HTMLElement>(".fork-delete-warning")!.hidden,
      false,
    );
    assert.match(
      box.querySelector(".fork-delete-warning")!.textContent!,
      /This cannot be undone/,
    );
    assert.match(
      box.querySelector(".primary-action")!.textContent!,
      /delete original/,
    );
    click(x.root, "Cancel");
    assert.equal(storage.getItem(key), null);
    assert.equal(x.client.state.selected.route, "native");

    click(x.root, "Switch to Shtabium");
    await tick();
    chooseForkCleanup(x.root, "keep");
    click(x.root, "Create fork");
    await tick();
    assert.equal(storage.getItem(key), '"keep"');
    x.ui.dispose();
    const client = new DevelopmentClient("history_incompatible");
    const ui = mountBridgeUI(
      x.anchor as unknown as Element,
      client,
      MOCK_CONTEXT,
      x.quota as unknown as Element,
    );
    try {
      await tick();
      (
        x.anchor
          .querySelector("[data-shtabium-bridge]")!
          .shadowRoot!.querySelector(".launcher") as unknown as HTMLElement
      ).click();
      const root = x.d.querySelector("[data-shtabium-bridge-panel]")!
        .shadowRoot! as unknown as ShadowRoot;
      click(root, "Switch to Shtabium");
      await tick();
      assert.equal(
        root.querySelector<HTMLInputElement>(".fork-cleanup input:checked")
          ?.value,
        "keep",
      );
    } finally {
      ui.dispose();
    }
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("Shtabium, BYOK and the quota CTA offer the captured fork once and wait for confirmation", async () => {
  for (const { scenario, quota, cleanup } of [
    { scenario: "ready", quota: false, cleanup: "keep" },
    { scenario: "byok-connected", quota: false, cleanup: "archive" },
    { scenario: "ready", quota: true, cleanup: "delete" },
  ] as const) {
    const x = setup(scenario);
    try {
      await tick();
      const original = x.client.invoke.bind(x.client);
      const writes: string[] = [];
      let target: unknown;
      x.client.invoke = async (request) => {
        const command = request.command;
        writes.push(command.command);
        if (command.command === "route_prepare") {
          target = structuredClone(command.payload.destination);
          const result = await original({
            ...request,
            command: { command: "capabilities_get" },
          });
          return {
            ...result,
            state: "failed",
            preview: null,
            error: {
              code: "HISTORY_INCOMPATIBLE",
              message: "Synthetic confirmed refusal",
              retryable: false,
              recovery: ["offer_fork", "offer_summary"],
            },
          };
        }
        if (command.command === "fork_prepare") {
          assert.deepEqual(command.payload.destination, target);
          assert.equal(command.payload.cleanup, cleanup);
        }
        return original(request);
      };
      const quotaCta = (
        x.quota as unknown as HTMLElement
      ).querySelector<HTMLButtonElement>("[data-shtabium-quota]")!;
      if (quota) quotaCta.click();
      else
        click(
          x.root,
          scenario === "ready" ? "Switch to Shtabium" : "Switch to BYOK",
        );
      await tick();
      const review = x.root.querySelector(".fork-review");
      assert.ok(review);
      assert.doesNotMatch(
        x.root.textContent!,
        /Synthetic confirmed refusal|Check again/,
      );
      if (quota) {
        quotaCta.click();
        assert.equal(x.root.querySelector(".fork-review"), review);
      }
      assert.deepEqual(writes, ["route_prepare"]);
      assert.equal(x.client.state.selected.route, "native");
      chooseForkCleanup(x.root, cleanup);
      click(
        x.root,
        cleanup === "delete"
          ? "Create fork and delete original"
          : "Create fork",
      );
      await tick();
      assert.deepEqual(writes, [
        "route_prepare",
        "fork_prepare",
        "fork_commit",
      ]);
      assert.equal(
        x.client.state.selected.route,
        scenario === "ready" ? "shtabium" : "byok",
      );
    } finally {
      x.ui.dispose();
      x.window.happyDOM.abort();
    }
  }
});
test("a refused switch preserves the chat without offering summary or submitting a turn", async () => {
  const x = setup("history_incompatible");
  try {
    x.client.state.capabilities.fork = false;
    await tick();
    const original = x.client.invoke.bind(x.client);
    const writes: string[] = [];
    x.client.invoke = async (request) => {
      writes.push(request.command.command);
      return original(request);
    };
    click(x.root, "Switch to Shtabium");
    await tick();
    assert.ok(x.root.querySelector(".dialog"));
    assert.doesNotMatch(
      x.root.textContent!,
      /Start with a summary|Try with a summary/,
    );
    assert.deepEqual(writes, ["route_prepare"]);
    assert.equal(x.client.state.selected.route, "native");
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});
test("newer build can prepare route mutations; stale foreign context events cannot replace snapshot", async () => {
  const x = setup("native-unknown-build");
  await tick();
  const b = Array.from(x.root.querySelectorAll("button")).find(
    (b) => b.textContent === "Switch to Shtabium",
  )!;
  assert.equal(b.disabled, false);
  click(x.root, "Switch to Shtabium");
  assert.doesNotMatch(x.root.textContent!, /Provider switching is unavailable/);
  x.ui.dispose();
});

test("currency display converts rates, balance and spend without changing USD accounting", async () => {
  const x = setup();
  x.client.state.usage.cost = {
    decimal: "0.001686",
    currency: "USD",
    scale: 6,
    rounding: "half_even",
  };
  x.client.state.usage.state = "estimated";
  await x.ui.refresh();
  await tick();
  const before = structuredClone(x.client.state);
  assert.match(x.root.textContent!, /\$5/);
  assert.match(x.root.textContent!, /−85%/);
  const rubles = x.root.querySelector<HTMLElement>(".currency-switch")!;
  rubles.click();
  assert.match(x.root.textContent!, /430 ₽/);
  assert.match(x.root.textContent!, /0\.14 ₽/);
  const cells = Array.from(
    x.root.querySelectorAll(
      ".model-field .picker-trigger .price-breakdown > span",
    ),
  );
  assert.deepEqual(
    cells.map((cell) => [
      cell.querySelector("small")?.textContent,
      cell.querySelector("strong")?.textContent,
    ]),
    [
      ["Input", "129 ₽"],
      ["Output", "645 ₽"],
      ["Cache", "12.9 ₽"],
    ],
  );
  (x.root.querySelector(".currency-switch") as HTMLElement).click();
  assert.match(x.root.textContent!, /\$5/);
  (x.root.querySelector(".unit-switch") as HTMLElement).click();
  assert.equal(
    x.root.querySelector(".unit-switch [aria-pressed='true']")?.textContent,
    "1K",
  );
  assert.deepEqual(x.client.state, before);
  assert.match(x.root.textContent!, /\$0\.0017/);
  x.ui.dispose();
});

test("quota CTA replaces the matched native actions and restores them on detach", async () => {
  const window = new Window();
  const d = window.document;
  d.body.innerHTML =
    '<div id="billing"><button>Add credits</button></div><div id="banner" data-shtabium-native-quota-banner="owned"><strong>Лимит использования Codex и режима «Работа» исчерпан</strong><div id="actions" data-shtabium-native-quota-actions="owned" style="display:flex;font-family:Arial"><button>Добавить кредиты</button><button>Повысить тариф</button></div></div><div id="composer"><button data-bridge-preview-model>Model</button></div>';
  const actions = d.querySelector("#actions")! as unknown as HTMLElement;
  assert.equal(findQuotaActionAnchor(d as unknown as Document), actions);
  const client = new DevelopmentClient();
  const ui = mountBridgeUI(
    d.querySelector("#composer")! as unknown as Element,
    client,
    MOCK_CONTEXT,
  );
  await tick();
  const row = actions.querySelector(
    "[data-shtabium-quota-row]",
  )! as unknown as HTMLElement;
  assert.equal(row.style.width, "50%");
  assert.equal(row.style.display, "flex");
  assert.equal(
    row.querySelector("button")?.textContent,
    "Continue with Shtabium",
  );
  assert.equal(actions.querySelectorAll("button").length, 3);
  assert.equal(actions.querySelector("button")?.style.display, "none");
  assert.equal(
    actions.querySelector("button")?.getAttribute("aria-hidden"),
    "true",
  );
  assert.equal(actions.querySelectorAll("button")[2].style.fontFamily, "Arial");
  assert.ok(
    Number.parseFloat(actions.querySelectorAll("button")[2].style.height) > 0,
  );
  assert.equal(actions.style.flexWrap, "wrap");
  ui.dispose();
  assert.equal(actions.querySelectorAll("button").length, 2);
  assert.equal(actions.querySelector("button")?.style.display, "");
  assert.equal(
    actions.querySelector("button")?.hasAttribute("aria-hidden"),
    false,
  );
  assert.equal(actions.style.flexWrap, "");
  assert.equal(d.querySelector("#billing button")?.textContent, "Add credits");
  // happy-dom's close() waits for browser resources that are not present in
  // this fixture and leaves the test promise pending; abort is the synchronous
  // teardown path for a standalone Window.
  window.happyDOM.abort();
});

test("composer model selector follows acknowledged route and is restored on return and disposal", async () => {
  const window = new Window();
  const d = window.document;
  d.body.innerHTML =
    '<div id="composer"><button data-bridge-preview-model style="display:inline-flex" aria-hidden="false">Native model</button></div>';
  const anchor = d.querySelector("#composer")! as unknown as HTMLElement;
  const native = d.querySelector("button")!;
  const client = new DevelopmentClient();
  const ui = mountBridgeUI(anchor, client, MOCK_CONTEXT);
  await tick();
  const launcherRoot = anchor.querySelector(
    "[data-shtabium-bridge]",
  )!.shadowRoot!;
  const root = d.querySelector("[data-shtabium-bridge-panel]")!
    .shadowRoot! as unknown as ShadowRoot;
  const launcher = launcherRoot.querySelector(".launcher")!;
  const assertLauncherTip = (text: string) => {
    assert.equal(launcherRoot.querySelector(".launcher"), launcher);
    assert.equal(launcher.getAttribute("aria-description"), text);
    assert.equal(launcher.hasAttribute("title"), false);
    if (root.querySelector(".popup")) return;
    launcher.dispatchEvent(
      new window.Event("pointerenter") as unknown as Event,
    );
    assert.equal(root.querySelector(".hover-box")?.textContent, text);
    launcher.dispatchEvent(
      new window.Event("pointerleave") as unknown as Event,
    );
  };
  assertLauncherTip("Shtabium");
  assert.equal(native.style.display, "inline-flex");
  assert.equal(
    (launcherRoot.querySelector(".shtabium-mode-label") as HTMLElement).style
      .display,
    "none",
  );
  (
    launcherRoot.querySelector(".launcher") as unknown as HTMLButtonElement
  ).click();
  click(root, "Switch to Shtabium");
  await tick();
  assert.equal(native.style.display, "none");
  assertLauncherTip("Shtabium mode is on");
  assert.equal(
    launcherRoot.querySelector(".shtabium-mode-label .context-pill-spend")
      ?.textContent,
    "—",
  );
  click(root, "Switch to Codex");
  await tick();
  assert.equal(native.style.display, "inline-flex");
  assertLauncherTip("Shtabium");
  assert.equal(native.getAttribute("aria-hidden"), "false");
  assert.equal(
    (launcherRoot.querySelector(".shtabium-mode-label") as HTMLElement).style
      .display,
    "none",
  );
  click(root, "Switch to Shtabium");
  await tick();
  ui.dispose();
  assert.equal(native.style.display, "inline-flex");
  assert.equal(native.getAttribute("aria-hidden"), "false");
  window.happyDOM.abort();
});

test("both native quota variants replace actions at half banner width and track resize", async () => {
  for (const recovery of ["Сбросить лимит", "Добавить кредиты"]) {
    const w = new Window();
    const d = w.document;
    d.body.innerHTML =
      '<aside id="banner" data-shtabium-native-quota-banner="owned"><h3>Лимит использования Codex и режима «Работа» исчерпан</h3><div id="actions" data-shtabium-native-quota-actions="owned" style="display:flex"><button>Повысить тариф</button><button>' +
      recovery +
      '</button></div></aside><div id="composer"><button data-bridge-preview-model>Model</button></div>';
    let width = 800;
    d.querySelector("#banner")!.getBoundingClientRect = () =>
      ({ width }) as never;
    const ui = mountBridgeUI(
      d.querySelector("#composer")! as unknown as Element,
      new DevelopmentClient(),
      MOCK_CONTEXT,
    );
    try {
      await tick();
      const row = d.querySelector(
        "[data-shtabium-quota-row]",
      )! as unknown as HTMLElement;
      assert.equal(row.style.width, "400px");
      const replacement = d.createElement("button");
      replacement.textContent = "任意";
      d.querySelector("#actions > button")!.replaceWith(replacement);
      await tick();
      assert.equal(replacement.style.display, "none");
      assert.ok(
        Array.from(d.querySelectorAll("#actions > button"))
          .map((n) => n as unknown as HTMLElement)
          .every(
            (n) =>
              n.style.display === "none" &&
              n.getAttribute("aria-hidden") === "true",
          ),
      );
      width = 600;
      w.dispatchEvent(new w.Event("resize"));
      assert.equal(row.style.width, "300px");
      width = 380;
      w.dispatchEvent(new w.Event("resize"));
      assert.equal(row.style.width, "100%");
    } finally {
      ui.dispose();
      assert.equal(d.querySelector("[data-shtabium-quota-row]"), null);
      assert.ok(
        Array.from(d.querySelectorAll("#actions > button"))
          .map((n) => n as unknown as HTMLElement)
          .every(
            (n) => n.style.display === "" && !n.hasAttribute("aria-hidden"),
          ),
      );
      w.happyDOM.abort();
    }
  }
});

test("quota discovery uses only native metadata markers, independent of visible labels", () => {
  const w = new Window();
  try {
    w.document.body.innerHTML =
      '<aside><h3>Codex usage limit reached</h3><div><button>Add credits</button><button>Upgrade</button></div></aside><aside data-shtabium-native-quota-banner="owned"><div id="matched" data-shtabium-native-quota-actions="owned"><button>任意</button><button>任意</button></div></aside>';
    assert.equal(
      findQuotaActionAnchor(w.document as unknown as Document),
      w.document.querySelector("#matched"),
    );
    w.document
      .querySelector("#matched")!
      .removeAttribute("data-shtabium-native-quota-actions");
    assert.equal(
      findQuotaActionAnchor(w.document as unknown as Document),
      undefined,
    );
    w.document.body.innerHTML =
      '<article data-message-id="example"><div data-shtabium-native-quota-actions="owned"><button>A</button><button>B</button></div></article>';
    assert.equal(
      findQuotaActionAnchor(w.document as unknown as Document),
      undefined,
    );
  } finally {
    w.happyDOM.abort();
  }
});

test("composer replacement caused by snapshot reads cannot feed another read/redraw", async () => {
  const w = new Window();
  const d = w.document;
  d.body.innerHTML = '<div id="slot"></div>';
  const slot = d.querySelector("#slot")!;
  const replaceComposer = () => {
    slot.innerHTML =
      '<div data-composer-layout data-composer-surface-variant="default"><div data-codex-composer contenteditable="true">Preserved draft</div><button data-composer-navigation-target="reasoning" aria-haspopup="menu">Native model</button></div>';
    const editor = slot.querySelector("[contenteditable]")!;
    editor.getClientRects = () => [{ width: 400, height: 40 }] as never;
  };
  replaceComposer();
  const client = new DevelopmentClient();
  const snapshot = client.snapshot.bind(client);
  let reads = 0;
  client.snapshot = async (context) => {
    reads++;
    // Model the native thread read publishing state and replacing its composer.
    replaceComposer();
    return snapshot(context);
  };
  const ui = mountBridgeUI(slot as unknown as Element, client, MOCK_CONTEXT);
  try {
    await new Promise((r) => setTimeout(r, 450));
    assert.equal(
      reads,
      1,
      "DOM reattachment must not issue a native snapshot read",
    );
    assert.equal(d.querySelectorAll("[data-shtabium-bridge]").length, 1);
    const owned = d.querySelector("[data-shtabium-bridge]")!;
    assert.notEqual((owned as unknown as HTMLElement).style.display, "none");
    assert.ok(
      owned.nextElementSibling?.querySelector(
        '[data-composer-navigation-target="reasoning"]',
      ),
    );
    const launcher = owned.shadowRoot!.querySelector(".launcher");
    slot
      .querySelector("[contenteditable]")!
      .setAttribute("style", "min-height: 45px");
    await new Promise((r) => setTimeout(r, 150));
    assert.equal(owned.shadowRoot!.querySelector(".launcher"), launcher);
    assert.equal(reads, 1);
    const rect = (left: number, top: number, width: number, height: number) =>
      new w.DOMRect(left, top, width, height);
    owned.getBoundingClientRect = () => rect(120, 250, 28, 28);
    slot.querySelector(
      "[data-composer-surface-variant]",
    )!.getBoundingClientRect = () => rect(100, 200, 400, 100);
    w.dispatchEvent(new w.Event("resize"));
    slot.replaceChildren();
    await new Promise((r) => setTimeout(r, 30));
    assert.ok(
      owned.isConnected,
      "native removal cannot remove the owned launcher",
    );
    assert.equal((owned as unknown as HTMLElement).hidden, true);
    assert.notEqual((owned as unknown as HTMLElement).style.position, "fixed");
    assert.equal(owned.shadowRoot!.querySelector(".launcher"), launcher);
    slot.innerHTML =
      '<form style="display:flex"><div data-codex-composer role="textbox" contenteditable="true">Preserved draft</div><button aria-haspopup="menu">Native model</button></form>';
    const replacement = slot.querySelector("[contenteditable]")!;
    replacement.getClientRects = () => [{ width: 400, height: 40 }] as never;
    slot.querySelector("button")!.getClientRects = () =>
      [{ width: 100, height: 28 }] as never;
    slot.querySelector("button")!.getBoundingClientRect = () =>
      rect(200, 250, 100, 28);
    await new Promise((r) => setTimeout(r, 50));
    assert.equal(owned.parentElement, slot.querySelector("form"));
    assert.equal((owned as unknown as HTMLElement).style.position, "");
    assert.equal(owned.shadowRoot!.querySelector(".launcher"), launcher);
    assert.equal(
      reads,
      1,
      "placement recovery must not request route or thread data",
    );
    assert.equal(
      slot.querySelector("[contenteditable]")!.textContent,
      "Preserved draft",
    );
  } finally {
    ui.dispose();
    w.happyDOM.abort();
  }
});

test("Balance opens on click only and notification list stays open when using the panel", async () => {
  const x = setup();
  try {
    await tick();
    const balance = x.root.querySelector<HTMLButtonElement>(".balance-action")!;
    balance.dispatchEvent(
      new x.d.defaultView!.Event("pointerenter") as unknown as Event,
    );
    assert.equal(x.root.querySelector(".dialog"), null);
    balance.click();
    assert.equal(
      x.root.querySelector(".dialog")?.getAttribute("aria-label"),
      "Top up",
    );
    click(x.root, "Back");
    x.root
      .querySelector<HTMLButtonElement>('[aria-label="Open notifications"]')!
      .click();
    const section = x.root.querySelector<HTMLElement>(".popup")!;
    section.getBoundingClientRect = () => ({ left: 0, width: 600 }) as DOMRect;
    x.root.querySelector(".menu-scroll")!.dispatchEvent(
      new x.d.defaultView!.MouseEvent("click", {
        bubbles: true,
        clientX: 100,
      }) as unknown as Event,
    );
    assert.ok(x.root.querySelector(".notifications-panel"));
    assert.equal(
      x.root
        .querySelector('[aria-label="Close notifications"]')
        ?.getAttribute("aria-expanded"),
      "true",
    );
  } finally {
    x.ui.dispose();
  }
});

test("left switches retain the notification panel and its scroll position", async () => {
  const x = setup();
  try {
    await tick();
    x.root
      .querySelector<HTMLButtonElement>('[aria-label="Open notifications"]')!
      .click();
    const panel = x.root.querySelector<HTMLElement>(".notifications-panel")!;
    const list = panel.querySelector<HTMLElement>(".notification-list")!;
    list.scrollTop = 125;
    for (const selector of [".currency-switch", ".unit-switch"]) {
      x.root.querySelector<HTMLElement>(selector)!.click();
      assert.equal(x.root.querySelector(".notifications-panel"), panel);
      assert.equal(panel.querySelector(".notification-list"), list);
      assert.equal(list.scrollTop, 125);
      assert.ok(panel.classList.contains("is-stable"));
    }
    x.root.querySelector<HTMLButtonElement>(".notification-item")!.click();
    assert.notEqual(x.root.querySelector(".notifications-panel"), panel);
    assert.ok(x.root.querySelector(".notification-detail"));
    x.root.querySelector<HTMLButtonElement>('[aria-label="Back"]')!.click();
    assert.ok(x.root.querySelector(".notification-list"));
  } finally {
    x.ui.dispose();
  }
});

test("notifications keep the brand and introduce their title in the shared header only on opening", async () => {
  const x = setup();
  try {
    await tick();
    const brand = () =>
      x.root.querySelector("header .brand-label")?.textContent;
    const title = () => x.root.querySelector("header .notification-title");
    const toggle = () =>
      x.root.querySelector<HTMLButtonElement>(".notification-button")!.click();
    assert.equal(brand(), "Shtabium");
    assert.equal(title(), null);
    toggle();
    assert.equal(brand(), "Shtabium");
    assert.equal(title()?.textContent, "Notifications");
    assert.equal(title()?.classList.contains("is-stable"), false);
    assert.equal(
      x.root.querySelector(".notifications-panel .notification-title"),
      null,
    );
    x.root.querySelector<HTMLButtonElement>(".currency-switch")!.click();
    assert.equal(title()?.classList.contains("is-stable"), true);
    x.root.querySelector<HTMLButtonElement>(".notification-item")!.click();
    assert.equal(brand(), "Shtabium");
    assert.equal(title()?.classList.contains("is-stable"), true);
    x.root.querySelector<HTMLButtonElement>('[aria-label="Back"]')!.click();
    assert.equal(title()?.classList.contains("is-stable"), true);
    toggle();
    assert.equal(brand(), "Shtabium");
    assert.equal(title(), null);
    toggle();
    assert.equal(title()?.classList.contains("is-stable"), false);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("navigation from notifications or expanded views opens immediately and cannot replay a stale destination", async () => {
  const x = setup();
  try {
    await tick();
    const commands: string[] = [];
    const invoke = x.client.invoke.bind(x.client);
    x.client.invoke = async (request) => {
      commands.push(request.command.command);
      return invoke(request);
    };
    x.root.querySelector<HTMLButtonElement>(".notification-button")!.click();
    const navigate = (name: string) =>
      x.root
        .querySelector<HTMLButtonElement>(
          `.morph-button[aria-label="${name}"]`,
        )!
        .click();
    const view = () =>
      x.root.querySelector<HTMLElement>(".overlay")?.dataset.view;
    navigate("Settings");
    assert.equal(view(), "Settings");
    assert.equal(x.root.querySelector(".notifications-panel"), null);
    x.root
      .querySelector<HTMLButtonElement>(".settings-fullscreen-button")!
      .click();
    navigate("Top up");
    assert.equal(view(), "Top up");
    navigate("Support");
    assert.equal(view(), "Support");
    x.root
      .querySelector<HTMLButtonElement>(".support-fullscreen-button")!
      .click();
    navigate("Settings");
    assert.equal(view(), "Settings");
    assert.equal(
      x.root.querySelector(".support-fullscreen,.settings-fullscreen"),
      null,
    );
    await new Promise((resolve) => setTimeout(resolve, 500));
    assert.equal(view(), "Settings");
    assert.deepEqual(commands, []);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("channel summaries explain route tradeoffs while model prices remain available", async () => {
  const x = setup();
  try {
    await tick();
    const descriptions = () =>
      Array.from(x.root.querySelectorAll("#choices-Channel button small")).map(
        (node) => node.textContent,
      );
    assert.deepEqual(descriptions(), [
      "85% off Official pricing · Lowest cost · Availability varies",
      "50% off Official pricing · Cost and reliability in balance",
      "Official pricing · Reliability first",
    ]);
    const selected = x.root.querySelector(
      ".channel-column .picker-trigger small",
    )!;
    assert.equal(selected.textContent, "-85%");
    assert.equal(
      x.root.querySelector(".shtabium-route-hint")?.textContent,
      "Lowest cost · Availability varies",
    );
    assert.equal(x.root.querySelector(".fallback-field"), null);
    assert.doesNotMatch(
      x.root.textContent!,
      /Auto fallback|Managed by service|Cheaper → Balanced → Official/,
    );
    assert.equal(
      x.root.querySelector<HTMLAnchorElement>(".shtabium-api-link")?.href,
      "https://api.shtabium.com/dashboard/overview",
    );
    const apiLink = x.root.querySelector<HTMLElement>(".shtabium-api-link")!;
    apiLink.dispatchEvent(
      new x.window.Event("pointerenter", { bubbles: true }) as unknown as Event,
    );
    assert.match(
      x.root.querySelector<HTMLElement>('[role="tooltip"]')?.textContent ?? "",
      /models, pricing and access setup.*Same balance/i,
    );
    assert.equal(
      x.root.querySelectorAll(
        ".model-field > .picker-trigger .price-breakdown strong",
      ).length,
      3,
    );
    x.root.querySelector<HTMLElement>(".currency-switch")!.click();
    x.root.querySelector<HTMLElement>(".unit-switch")!.click();
    assert.deepEqual(descriptions(), [
      "85% off Official pricing · Lowest cost · Availability varies",
      "50% off Official pricing · Cost and reliability in balance",
      "Official pricing · Reliability first",
    ]);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("hover tips stay dismissed after pointer activation, focus and redraw until pointer re-entry", async () => {
  const x = setup();
  try {
    await tick();
    const event = (node: HTMLElement, name: string) =>
      node.dispatchEvent(
        new x.window.Event(name, {
          bubbles: name === "pointerdown",
        }) as unknown as Event,
      );
    const mode = x.root.querySelector<HTMLElement>(".reasoning-mode")!;
    event(mode, "pointerenter");
    assert.ok(x.root.querySelector(".floating-hover"));
    event(mode, "pointerdown");
    event(mode, "focus"); // Browser focus follows pointerdown, before click.
    assert.equal(x.root.querySelector(".floating-hover"), null);
    mode.click();
    await tick();
    event(mode, "pointerenter"); // Reparenting may synthesize an enter.
    assert.equal(x.root.querySelector(".floating-hover"), null);
    event(mode, "pointerleave");
    event(mode, "pointerenter");
    assert.ok(x.root.querySelector(".floating-hover"));
    event(mode, "pointerleave");
    await new Promise((resolve) => setTimeout(resolve, 230));

    for (const selector of [".currency-switch", ".unit-switch"]) {
      const old = x.root.querySelector<HTMLElement>(selector)!;
      event(old, "pointerenter");
      assert.ok(x.root.querySelector(".floating-hover"));
      // Child handlers stop click propagation and rebuild the panel.
      old.querySelector<HTMLElement>(".switcher-option")!.click();
      const replacement = x.root.querySelector<HTMLElement>(selector)!;
      assert.notEqual(replacement, old);
      event(old, "pointerleave"); // A detached node cannot rearm its replacement.
      event(replacement, "focus");
      event(replacement, "pointerenter");
      assert.equal(x.root.querySelector(".floating-hover"), null);
      event(replacement, "pointerleave");
      event(replacement, "pointerenter");
      assert.ok(x.root.querySelector(".floating-hover"));
      event(replacement, "pointerleave");
      await new Promise((resolve) => setTimeout(resolve, 230));
    }
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("keyboard activation dismisses a tip until focus leaves and returns", async () => {
  const x = setup();
  try {
    await tick();
    const mode = x.root.querySelector<HTMLElement>(".reasoning-mode")!;
    mode.focus();
    assert.ok(x.root.querySelector(".floating-hover"));
    mode.dispatchEvent(
      new x.window.KeyboardEvent("keydown", { key: " " }) as unknown as Event,
    );
    assert.equal(x.root.querySelector(".floating-hover"), null);
    mode.dispatchEvent(new x.window.Event("focus") as unknown as Event);
    assert.equal(x.root.querySelector(".floating-hover"), null);
    mode.blur();
    mode.focus();
    assert.ok(x.root.querySelector(".floating-hover"));
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("Model settings collapses notifications and reused hints cannot survive navigation or queued frames", async () => {
  const x = setup();
  try {
    await tick();
    const event = (name: string) =>
      new x.window.Event(name) as unknown as Event;
    const gear = () =>
      x.root.querySelector<HTMLButtonElement>(".model-settings-button")!;
    const modelHint = () =>
      Array.from(x.root.querySelectorAll<HTMLElement>(".floating-hover")).find(
        (node) => node.textContent === gear().getAttribute("aria-description"),
      );
    gear().dispatchEvent(event("pointerenter"));
    gear().dispatchEvent(event("pointerleave"));
    await new Promise((resolve) => setTimeout(resolve, 230));
    assert.equal(!!modelHint(), false);
    x.root.querySelector<HTMLButtonElement>(".notification-button")!.click();
    gear().dispatchEvent(event("pointerenter"));
    const hint = modelHint()!;
    assert.ok(hint);
    gear().click();
    assert.equal(
      x.root.querySelector<HTMLElement>(".overlay")!.dataset.view,
      "Model settings",
    );
    assert.equal(x.root.querySelector(".notifications-panel"), null);
    assert.equal(
      x.root.querySelector(".popup")!.classList.contains("notifications-open"),
      false,
    );
    assert.equal(hint.isConnected, false);
    await new Promise((resolve) => setTimeout(resolve, 50));
    assert.equal(hint.classList.contains("is-visible"), false);
    assert.equal(!!modelHint(), false);
    // An owned but inert control cannot resurrect its old hint behind the form.
    gear().dispatchEvent(event("pointerenter"));
    assert.equal(!!modelHint(), false);
    click(x.root, "Back");
    gear().dispatchEvent(event("pointerleave"));
    gear().dispatchEvent(event("pointerenter"));
    assert.ok(modelHint());
    x.window.dispatchEvent(new x.window.Event("blur"));
    assert.equal(!!modelHint(), false);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("left pane scrolling gently dismisses dropdowns without closing notifications or dropdown self-scrolling", async () => {
  const x = setup();
  try {
    await tick();
    x.root
      .querySelector<HTMLButtonElement>('[aria-label="Open notifications"]')!
      .click();
    const trigger = x.root.querySelector<HTMLButtonElement>(
      '[role="combobox"][aria-label="Model"]',
    )!;
    trigger.click();
    const menu = x.root.querySelector<HTMLElement>(
      '[role="listbox"][aria-label="Model"]',
    )!;
    menu.dispatchEvent(
      new x.d.defaultView!.Event("scroll") as unknown as Event,
    );
    assert.equal(trigger.getAttribute("aria-expanded"), "true");
    x.root
      .querySelector(".menu-scroll")!
      .dispatchEvent(new x.d.defaultView!.Event("scroll") as unknown as Event);
    assert.equal(trigger.getAttribute("aria-expanded"), "false");
    assert.ok(menu.classList.contains("is-dismissing"));
    assert.equal(menu.inert, true);
    assert.ok(x.root.querySelector(".notification-list"));
    await new Promise((r) => setTimeout(r, 190));
    assert.equal(menu.hidden, true);
    assert.equal(menu.inert, false);
    trigger.click();
    assert.equal(menu.hidden, false);
    // Rendering during a dismissal clears its pending cleanup safely.
    x.root
      .querySelector(".menu-scroll")!
      .dispatchEvent(new x.d.defaultView!.Event("scroll") as unknown as Event);
    x.root.querySelector<HTMLElement>(".currency-switch")!.click();
    await new Promise((r) => setTimeout(r, 190));
    assert.equal(
      x.root.querySelectorAll(".picker-menu.is-dismissing").length,
      0,
    );
  } finally {
    x.ui.dispose();
  }
});

test("Shtabium route preference survives navigation to a new chat and keeps the native selector hidden", async () => {
  const w = new Window();
  const d = w.document;
  const anchor = d.createElement("div");
  d.body.append(anchor);
  const client = new DevelopmentClient();
  client.state.capabilities.verified_build = true;
  const ui = mountBridgeUI(
    anchor as unknown as Element,
    client,
    MOCK_CONTEXT,
    undefined,
  );
  await tick();
  const launcher = anchor
    .querySelector("[data-shtabium-bridge]")!
    .shadowRoot!.querySelector(".launcher") as unknown as HTMLButtonElement;
  launcher.click();
  const root = d.querySelector("[data-shtabium-bridge-panel]")!
    .shadowRoot! as unknown as ShadowRoot;
  click(root, "Switch to Shtabium");
  await tick();
  assert.ok(
    anchor
      .querySelector("[data-shtabium-bridge]")!
      .shadowRoot!.querySelector(".shtabium-mode-label"),
  );
  const newContext = structuredClone(MOCK_CONTEXT);
  newContext.thread_id = null;
  // Model the host's new-composer context transition before asking Bridge for
  // the matching snapshot. A real transport updates its selected context as
  // navigation completes; the development client exposes that state directly
  // for deterministic tests.
  client.state.context = structuredClone(newContext);
  client.state.revision++;
  await ui.refresh(newContext);
  await tick();
  assert.ok(
    anchor
      .querySelector("[data-shtabium-bridge]")!
      .shadowRoot!.querySelector(".shtabium-mode-label"),
  );
  assert.equal(getScopedRoutePreference(d), "development");
  ui.dispose();
  w.happyDOM.abort();
});

test("panel interactions preserve the launcher and route pill without native-control mutations", async () => {
  const x = setup();
  try {
    x.client.state.selected = {
      route: "shtabium",
      model: "gpt-6-astra",
      policy: null,
    };
    x.client.state.engine_acknowledged = true;
    x.client.state.revision++;
    await x.ui.refresh();
    const owned = x.d.querySelector("[data-shtabium-bridge]")!;
    const launcher = owned.shadowRoot!.querySelector(".launcher");
    const pill = owned.shadowRoot!.querySelector(".shtabium-mode-label");
    const panel = x.root.querySelector(".popup");
    assert.ok(pill);
    assert.ok(panel);
    for (const selector of [
      ".currency-switch",
      ".unit-switch",
      '[aria-label="Open notifications"]',
    ]) {
      x.root.querySelector<HTMLElement>(selector)!.click();
      assert.equal(owned.shadowRoot!.querySelector(".launcher"), launcher);
      assert.equal(
        owned.shadowRoot!.querySelector(".shtabium-mode-label"),
        pill,
      );
      assert.equal(
        x.root.querySelector(".popup"),
        panel,
        "local control updates must retain the mounted popup surface",
      );
    }
    const row = x.root.querySelector(".overview")!;
    assert.deepEqual(
      Array.from(row.children).map((n) => n.classList[0]),
      ["balance-action", "lifetime-usage", "chat-usage"],
    );
    assert.equal(
      row.closest(".menu-scroll"),
      null,
      "stats retain the full panel width with notifications open",
    );
  } finally {
    x.ui.dispose();
  }
});

test("the exhausted native quota banner follows the actual chat route and restores on detach", async () => {
  const w = new Window();
  const d = w.document;
  d.body.innerHTML =
    '<section id="banner" data-shtabium-native-quota-banner="owned"><strong>Codex usage limit reached</strong><div id="actions" data-shtabium-native-quota-actions="owned"><button>Add credits</button><button>Upgrade</button></div></section><div id="composer"><button data-bridge-preview-model>Native model</button></div>';
  const client = new DevelopmentClient();
  const ui = mountBridgeUI(
    d.querySelector("#composer")! as unknown as Element,
    client,
    MOCK_CONTEXT,
  );
  try {
    await tick();
    const banner = d.querySelector("#banner")! as unknown as HTMLElement;
    const actions = d.querySelector("#actions")!;
    assert.ok(actions.querySelector("[data-shtabium-quota]"));
    d.documentElement.dataset.shtabiumRoute = "external";
    await tick();
    assert.equal(banner.style.display, "none");
    assert.equal(actions.querySelector("[data-shtabium-quota]"), null);
    d.documentElement.dataset.shtabiumRoute = "native";
    await tick();
    assert.equal(banner.style.display, "");
    assert.ok(actions.querySelector("[data-shtabium-quota]"));
    d.documentElement.dataset.shtabiumRoute = "external";
    await tick();
    ui.dispose();
    assert.equal(banner.style.display, "");
    assert.equal(actions.querySelector("button")?.style.display, "");
  } finally {
    ui.dispose();
    w.happyDOM.abort();
  }
});

test("view navigation retains button identity, active state and focus without invoking routing", async () => {
  const x = setup();
  try {
    await tick();
    const stylesheet = x.root.querySelector("style")!;
    assert.equal(x.root.querySelectorAll("style").length, 1);
    const commands: string[] = [];
    const invoke = x.client.invoke.bind(x.client);
    x.client.invoke = async (request) => {
      commands.push(request.command.command);
      return invoke(request);
    };
    const navigation = x.root.querySelector(".utilities")!;
    const controls = Array.from(
      navigation.querySelectorAll<HTMLButtonElement>(".morph-button"),
    );
    const back = navigation.querySelector<HTMLButtonElement>(".utility-back")!;
    assert.equal(back.tabIndex, -1);
    for (const [index, title] of [
      [0, "Settings"],
      [1, "Top up"],
      [3, "Support"],
    ] as const) {
      controls[index].focus();
      controls[index].click();
      assert.equal(x.root.querySelector(".utilities"), navigation);
      assert.equal(
        x.root.querySelector(".dialog")?.getAttribute("aria-label"),
        title,
      );
      assert.equal(controls[index].getAttribute("aria-current"), "page");
      assert.match(
        stylesheet.textContent!,
        /\.utilities\.is-secondary \.morph-button:not\(\.is-active\):is\(:hover,:focus-visible\) \.morph-label\{opacity:1;transform:translateX\(-50%\)\}/,
      );
      assert.match(
        stylesheet.textContent!,
        /\.utilities\.is-secondary \.morph-button:not\(\.is-active\):is\(:hover,:focus-visible\) \.morph-icon\{opacity:0;transform:scale\(\.8\)\}/,
      );
      if (index === 0) {
        assert.match(
          x.root.querySelector(".settings-fork .fork-cleanup")!.textContent!,
          /Leave the original in your chat list/,
        );
        chooseForkCleanup(x.root, "delete");
        assert.equal(
          x.root.querySelector<HTMLInputElement>(".fork-cleanup input:checked")
            ?.value,
          "delete",
        );
        chooseForkCleanup(x.root, "keep");
        assert.equal(
          x.root.querySelector<HTMLInputElement>(".fork-cleanup input:checked")
            ?.value,
          "keep",
        );
      }
      assert.equal(
        navigation.querySelectorAll('[aria-current="page"]').length,
        1,
      );
      assert.equal(back.tabIndex, 0);
      if (index > 0) {
        const action = x.root.querySelector<HTMLButtonElement>(
          ".view-navigation .view-action",
        );
        if (index === 1) {
          assert.equal(action, null);
        } else {
          assert.equal(action, null);
          assert.ok(x.root.querySelector(".support-composer"));
          assert.ok(x.root.querySelector(".support-send-button"));
        }
        assert.equal(x.root.querySelector(".dialog .view-action"), null);
        assert.equal(
          Array.from(x.root.querySelectorAll(".overlay button")).some(
            (b) => b.textContent === "Cancel",
          ),
          false,
        );
        if (index === 3) {
          assert.equal(
            x.root.activeElement?.getAttribute("aria-label"),
            "Message",
          );
          assert.equal(x.root.querySelector(".support-form") !== null, true);
        }
      }
      assert.equal(
        navigation.closest(".overlay")?.getAttribute("aria-modal"),
        "true",
      );
      await x.ui.refresh();
      assert.equal(x.root.querySelectorAll("style").length, 1);
      assert.equal(x.root.querySelector("style"), stylesheet);
      assert.equal(x.root.querySelector(".utilities"), navigation);
      assert.equal(
        x.root.querySelector(".view-navigation")?.firstElementChild,
        navigation,
      );
      assert.deepEqual(
        Array.from(navigation.querySelectorAll(".morph-button")),
        controls,
      );
    }
    back.click();
    assert.equal(x.root.querySelector(".overlay"), null);
    assert.equal(navigation.closest(".panel-footer") !== null, true);
    assert.equal(navigation.querySelector('[aria-current="page"]'), null);
    assert.equal(x.root.activeElement, controls[3]);
    assert.deepEqual(commands, []);
  } finally {
    x.ui.dispose();
  }
});

test("usage tips use owned accessible tooltips without browser title attributes", async () => {
  const x = setup();
  try {
    await tick();
    assert.equal(x.root.querySelectorAll("[title]").length, 0);
    const metric = x.root.querySelector(".chat-metrics>div")!;
    assert.equal(metric.getAttribute("tabindex"), "0");
    assert.match(metric.getAttribute("aria-description")!, /context/i);
    metric.dispatchEvent(
      new x.d.defaultView!.Event("pointerenter") as unknown as Event,
    );
    assert.ok(
      Array.from(x.root.querySelectorAll('[role="tooltip"]')).some(
        (tip) => tip.textContent === metric.getAttribute("aria-description"),
      ),
    );
  } finally {
    x.ui.dispose();
  }
});

test("external quota hiding removes the whole native shell and restores its original display", async () => {
  const w = new Window();
  const d = w.document;
  d.body.innerHTML =
    '<div id="wrapper" class="@container w-full" style="display:flex"><aside class="relative isolate flex w-full overflow-hidden"><svg aria-label="Usage"></svg><div><div>Codex usage limit reached</div><div id="actions" data-shtabium-native-quota-actions="owned"><button>Add credits</button><button>Upgrade</button></div></div></aside></div><div id="composer"><button data-bridge-preview-model>Native model</button></div>';
  const ui = mountBridgeUI(
    d.querySelector("#composer")! as unknown as Element,
    new DevelopmentClient(),
    MOCK_CONTEXT,
  );
  try {
    await tick();
    const shell = d.querySelector("#wrapper")! as unknown as HTMLElement;
    d.documentElement.dataset.shtabiumRoute = "external";
    await tick();
    assert.equal(shell.style.display, "none");
    assert.equal(d.querySelector("[data-shtabium-quota]"), null);
    d.documentElement.dataset.shtabiumRoute = "native";
    await tick();
    assert.equal(shell.style.display, "flex");
    assert.ok(d.querySelector("[data-shtabium-quota]"));
    d.documentElement.dataset.shtabiumRoute = "external";
    await tick();
    ui.dispose();
    assert.equal(shell.style.display, "flex");
  } finally {
    ui.dispose();
    w.happyDOM.abort();
  }
});

test("quota hiding owns the installed CSS-module shell and follows shell replacement", async () => {
  const w = new Window();
  const d = w.document;
  d.body.innerHTML =
    '<div id="layout"><aside id="banner" data-shtabium-native-quota-banner="owned" class="_banner_iwyc9_1 @container" style="display:flex"><div id="content"><strong>Codex usage limit reached</strong><div id="actions" data-shtabium-native-quota-actions="owned"><button>Add credits</button><button>Upgrade</button></div></div></aside><div id="composer"><button data-bridge-preview-model>Native model</button></div><aside id="unrelated">Other information</aside></div>';
  const ui = mountBridgeUI(
    d.querySelector("#composer")! as unknown as Element,
    new DevelopmentClient(),
    MOCK_CONTEXT,
  );
  try {
    await tick();
    const shell = d.querySelector("#banner")! as unknown as HTMLElement;
    const content = d.querySelector("#content")! as unknown as HTMLElement;
    d.documentElement.dataset.shtabiumRoute = "external";
    await tick();
    assert.equal(shell.style.display, "none");
    assert.equal(content.style.display, "");
    assert.equal(
      (d.querySelector("#composer")! as unknown as HTMLElement).style.display,
      "",
    );
    assert.equal(
      (d.querySelector("#unrelated")! as unknown as HTMLElement).style.display,
      "",
    );
    // Native banners change shells when sendBlocked changes. Keep the same
    // action anchor while replacing its parent so stale ownership cannot win.
    const replacement = d.createElement("aside") as unknown as HTMLElement;
    replacement.className = "relative isolate flex w-full overflow-hidden";
    shell.replaceWith(replacement);
    replacement.append(content);
    await tick();
    assert.equal(shell.style.display, "flex");
    assert.equal(replacement.style.display, "none");
    d.documentElement.dataset.shtabiumRoute = "native";
    await tick();
    assert.equal(replacement.style.display, "");
    assert.ok(replacement.querySelector("[data-shtabium-quota]"));
    ui.dispose();
    assert.equal(content.style.display, "");
  } finally {
    ui.dispose();
    w.happyDOM.abort();
  }
});

test("semantic quota CTA follows native metadata changes and replaced actions without a cached anchor", async () => {
  const w = new Window();
  const d = w.document;
  d.body.innerHTML =
    '<aside data-shtabium-native-quota-banner="owned"><strong id="heading">Subscription status</strong><div id="actions"><button>Add credits</button><button>Upgrade</button></div></aside><div id="composer"><button data-bridge-preview-model>Native model</button></div>';
  const ui = mountBridgeUI(
    d.querySelector("#composer")! as unknown as Element,
    new DevelopmentClient(),
    MOCK_CONTEXT,
  );
  try {
    await tick();
    assert.equal(d.querySelector("[data-shtabium-quota]"), null);
    d.querySelector("#heading")!.firstChild!.textContent =
      "You’re out of Codex and Work usage";
    d.querySelector("#actions")!.setAttribute(
      "data-shtabium-native-quota-actions",
      "owned",
    );
    await tick();
    assert.ok(d.querySelector("[data-shtabium-quota]"));
    const actions = d.querySelector("#actions")!;
    actions.outerHTML =
      '<div id="replacement" data-shtabium-native-quota-actions="owned"><span><button>Add credits</button></span><span><button>Upgrade</button></span></div>';
    await tick();
    assert.ok(d.querySelector("#replacement [data-shtabium-quota]"));
    d.querySelector("#heading")!.firstChild!.textContent =
      "Subscription status";
    d.querySelector("#replacement")!.removeAttribute(
      "data-shtabium-native-quota-actions",
    );
    await tick();
    assert.equal(d.querySelector("[data-shtabium-quota]"), null);
    assert.equal(
      (d.querySelector("#replacement button") as unknown as HTMLElement).style
        .display,
      "",
    );
  } finally {
    ui.dispose();
    w.happyDOM.abort();
  }
});

test("fresh mode toggles repeatedly without dialogs, preserves draft and restores the native selector", async () => {
  const x = setup(
    "ready",
    '<div contenteditable="true">Draft with attachments</div><button data-bridge-preview-model>Native model</button>',
  );
  try {
    await tick();
    x.client.state.visible = {
      thread_id: null,
      composer_id: "draft-toggle",
      context_tokens: 0,
      context_limit: null,
    };
    await x.ui.refresh();
    const calls: string[] = [];
    const original = x.client.invoke.bind(x.client);
    x.client.invoke = async (request) => {
      if (request.command.command !== "appearance_set")
        calls.push(request.command.command);
      const result = await original(request);
      // A prepared fresh route has no saved engine thread yet.
      if (request.command.command === "route_commit") {
        x.client.state.engine_acknowledged = false;
        result.snapshot!.engine_acknowledged = false;
      }
      return result;
    };
    // Three complete cycles exercise repeatability without retaining twelve
    // full Happy DOM render trees in the test process.
    for (let n = 0; n < 3; n++) {
      click(x.root, "Switch to Shtabium");
      await tick();
      const launcher = x.anchor.querySelector(
        "[data-shtabium-bridge]",
      )!.shadowRoot!;
      assert.equal(
        launcher.querySelector(".shtabium-mode-label .context-pill-spend")
          ?.textContent,
        "—",
      );
      assert.equal(x.anchor.querySelector("button")!.style.display, "none");
      assert.equal(x.root.querySelector(".dialog"), null);
      click(x.root, "Switch to Codex");
      await tick();
      assert.equal(
        launcher
          .querySelector(".shtabium-mode-label")!
          .getAttribute("style")
          ?.includes("display: none;"),
        true,
      );
      assert.equal(x.anchor.querySelector("button")!.style.display, "");
      assert.equal(x.root.querySelector(".dialog"), null);
      assert.equal(
        x.anchor.querySelector("[contenteditable]")!.textContent,
        "Draft with attachments",
      );
      assert.equal(getScopedRoutePreference(x.d), "native");
    }
    assert.equal(calls.length, 9);
    assert.ok(
      calls.every((c) =>
        ["route_prepare", "route_commit", "return_native"].includes(c),
      ),
    );
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("one switch follows the visible draft through rejected prepare, commit and return", async () => {
  const x = setup("ready", '<div contenteditable="true">Keep this draft</div>');
  try {
    await tick();
    x.client.state.visible = {
      thread_id: null,
      composer_id: "first",
      context_tokens: 0,
      context_limit: null,
    };
    await x.ui.refresh();
    const original = x.client.invoke.bind(x.client);
    const calls: string[] = [];
    let rejectedCommit: Awaited<ReturnType<typeof original>> | undefined;
    let commitLookups = 0;
    x.client.invoke = async (request) => {
      const command = request.command.command;
      if (request.command.command === "operation_get" && rejectedCommit) {
        assert.equal(
          request.command.payload.operation_id,
          rejectedCommit.operation_id,
        );
        assert.ok(
          (request.command.payload.abandon_if_missing_before ?? 0) >
            Math.floor(Date.now() / 1000),
        );
        if (++commitLookups === 1) throw Error("lookup unavailable");
        return rejectedCommit;
      }
      if (!["route_prepare", "route_commit", "return_native"].includes(command))
        return original(request);
      const composer = x.client.state.visible.composer_id;
      calls.push(`${command}:${request.expected_visible_composer}`);
      assert.equal(request.expected_visible_composer, composer);
      const replacement =
        command === "route_prepare" && composer === "first"
          ? "second"
          : command === "route_commit" && composer === "second"
            ? "third"
            : command === "return_native" && composer === "third"
              ? "fourth"
              : null;
      if (!replacement) return original(request);
      x.client.state.visible.composer_id = replacement;
      const result = {
        api_version: 1 as const,
        operation_id: request.operation_id,
        context: request.context,
        revision: x.client.state.revision,
        state: "failed" as const,
        snapshot: structuredClone(x.client.state),
        preview: null,
        checkout_id: null,
        payment: null,
        error: {
          code:
            command === "route_commit"
              ? ("OPERATION_NOT_ACCEPTED" as const)
              : ("CONTEXT_CHANGED" as const),
          message: "Selected conversation changed",
          retryable: false,
          recovery: [],
        },
      };
      if (command === "route_commit") {
        rejectedCommit = result;
        throw Error("reply lost before rejection arrived");
      }
      return result;
    };
    const waitFor = async (route: "shtabium" | "native") => {
      for (let n = 0; n < 100; n++) {
        assert.equal(x.root.querySelector(".dialog"), null);
        assert.doesNotMatch(
          x.root.textContent!,
          /Selected conversation changed/,
        );
        const button = x.root.querySelector<HTMLButtonElement>(".route-switch");
        if (x.client.state.selected.route === route && !button?.disabled)
          return;
        await tick();
      }
      assert.fail(`Switch to ${route} did not finish: ${calls.join(", ")}`);
    };
    click(x.root, "Switch to Shtabium");
    await waitFor("shtabium");
    click(x.root, "Switch to Codex");
    await waitFor("native");
    assert.deepEqual(calls, [
      "route_prepare:first",
      "route_prepare:second",
      "route_commit:second",
      "route_prepare:third",
      "route_commit:third",
      "return_native:third",
      "return_native:fourth",
    ]);
    assert.equal(commitLookups, 2);
    assert.equal(
      x.anchor.querySelector("[contenteditable]")!.textContent,
      "Keep this draft",
    );
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("lost fresh prepare, commit and return replies reconcile original IDs without repeating writes", async () => {
  for (const lost of ["route_prepare", "route_commit", "return_native"]) {
    const x = setup();
    try {
      await tick();
      x.client.state.visible = {
        thread_id: null,
        composer_id: "lost-reply",
        context_tokens: 0,
        context_limit: null,
      };
      await x.ui.refresh();
      const original = x.client.invoke.bind(x.client);
      const writes: string[] = [];
      const lookups: string[] = [];
      let lostId = "";
      x.client.invoke = async (request) => {
        if (request.command.command === "operation_get")
          lookups.push(request.command.payload.operation_id);
        else writes.push(request.command.command);
        const result = await original(request);
        if (request.command.command === lost && !lostId) {
          lostId = request.operation_id;
          throw Error("reply lost");
        }
        return result;
      };
      click(x.root, "Switch to Shtabium");
      await tick();
      assert.equal(x.client.state.selected.route, "shtabium");
      click(x.root, "Switch to Codex");
      await tick();
      assert.equal(x.client.state.selected.route, "native");
      assert.deepEqual(writes, [
        "route_prepare",
        "route_commit",
        "return_native",
      ]);
      assert.deepEqual(lookups, [lostId]);
      assert.equal(
        x.root.querySelector<HTMLButtonElement>(".route-switch")!.disabled,
        false,
      );
    } finally {
      x.ui.dispose();
      x.window.happyDOM.abort();
    }
  }
});

test("a new chat restores Shtabium after a delayed rejection without replaying the original switch", async () => {
  for (const scenario of [
    "missing prepare",
    "missing commit",
    "lost prepare reply",
  ]) {
    const missed =
      scenario === "missing commit" ? "route_commit" : "route_prepare";
    const x = setup();
    try {
      await tick();
      x.client.state.visible = {
        thread_id: null,
        composer_id: "new-chat",
        context_tokens: 0,
        context_limit: null,
      };
      setScopedRoutePreference(x.d, "development");
      const original = x.client.invoke.bind(x.client);
      const calls: string[] = [];
      let lostId: string | undefined;
      let accepted: Awaited<ReturnType<typeof original>> | undefined;
      let checked = false;
      x.client.invoke = async (request) => {
        if (request.command.command === "operation_get") {
          assert.equal(request.command.payload.operation_id, lostId);
          assert.ok(request.command.payload.abandon_if_missing_before);
          calls.push("lookup");
          if (!checked) {
            checked = true;
            throw Error("lookup unavailable");
          }
          if (accepted) return accepted;
          return {
            api_version: 1,
            operation_id: lostId!,
            context: request.context,
            revision: x.client.state.revision,
            state: "failed",
            snapshot: structuredClone(x.client.state),
            preview: null,
            checkout_id: null,
            payment: null,
            error: {
              code: "OPERATION_NOT_ACCEPTED",
              message: "Bridge did not start the switch.",
              retryable: true,
              recovery: ["refresh_context"],
            },
          };
        }
        const command = request.command.command;
        if (command !== "route_prepare" && command !== "route_commit")
          return original(request);
        assert.equal(request.expected_visible_composer, "new-chat");
        calls.push(command);
        if (command === missed && !lostId) {
          lostId = request.operation_id;
          if (scenario === "lost prepare reply")
            accepted = await original(request);
          throw Error("request timed out");
        }
        assert.notEqual(request.operation_id, lostId);
        return original(request);
      };
      await x.ui.refresh();
      for (
        let n = 0;
        n < 150 && x.client.state.selected.route !== "shtabium";
        n++
      ) {
        assert.equal(x.root.querySelector(".dialog"), null);
        await tick();
      }
      assert.equal(x.client.state.selected.route, "shtabium");
      assert.deepEqual(calls, [
        "route_prepare",
        ...(missed === "route_commit" ? ["route_commit"] : []),
        "lookup",
        "lookup",
        ...(accepted ? [] : ["route_prepare"]),
        "route_commit",
      ]);
    } finally {
      x.ui.dispose();
      x.window.happyDOM.abort();
    }
  }
});

test("an automatic switch result preserves a newer default chosen in another window", async () => {
  const x = setup();
  try {
    await tick();
    const native = structuredClone(x.client.state.selected);
    setScopedRoutePreference(x.d, "development");
    x.client.state.visible = {
      thread_id: null,
      composer_id: "background-switch",
      context_tokens: 0,
      context_limit: null,
    };
    const original = x.client.invoke.bind(x.client);
    const prepared: Array<string | undefined> = [];
    let commitId = "";
    const lookups: string[] = [];
    x.client.invoke = async (request) => {
      const command = request.command.command;
      if (command === "route_prepare")
        prepared.push(request.expected_visible_composer);
      if (request.command.command === "operation_get")
        lookups.push(request.command.payload.operation_id);
      const result = await original(request);
      if (command === "route_commit" && !commitId) {
        commitId = request.operation_id;
        // Model the shared storage write from an explicit switch in another window.
        setScopedRoutePreference(x.d, "native");
        throw Error("commit reply lost");
      }
      return result;
    };
    await x.ui.refresh();
    for (
      let n = 0;
      n < 100 && x.d.documentElement.dataset.shtabiumRoute !== "external";
      n++
    ) {
      await tick();
    }
    assert.ok(commitId);
    assert.deepEqual(lookups, [commitId]);
    assert.equal(x.client.state.selected.route, "shtabium");
    assert.equal(getScopedRoutePreference(x.d), "native");

    x.client.state.visible.composer_id = "next-chat";
    x.client.state.selected = native;
    x.client.state.revision++;
    await x.ui.refresh();
    await tick();
    assert.deepEqual(prepared, ["background-switch"]);
    assert.equal(x.client.state.selected.route, "native");
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("unresolved saved switches and draft preparation do not block another saved chat", async () => {
  for (const savedSource of [true, false]) {
    const x = setup();
    try {
      await tick();
      const native = structuredClone(x.client.state.selected);
      x.client.state.visible = {
        thread_id: savedSource ? "first-chat" : null,
        composer_id: savedSource ? null : "first-chat",
        context_tokens: 0,
        context_limit: null,
      };
      const first = structuredClone(x.client.state.visible);
      await x.ui.refresh();
      const original = x.client.invoke.bind(x.client);
      let unresolved: Awaited<ReturnType<typeof original>> | undefined;
      const writes: Array<string | undefined> = [];
      const lookups: string[] = [];
      x.client.invoke = async (request) => {
        if (
          request.command.command === "operation_get" &&
          request.command.payload.operation_id === unresolved?.operation_id
        ) {
          assert.equal(
            request.expected_visible_thread,
            first.thread_id ?? undefined,
          );
          lookups.push(request.command.payload.operation_id);
          return unresolved;
        }
        if (request.command.command === "route_prepare") {
          const source =
            request.expected_visible_thread ??
            request.expected_visible_composer;
          writes.push(source);
          if (source === "first-chat") {
            unresolved = {
              api_version: 1,
              operation_id: request.operation_id,
              context: request.context,
              revision: x.client.state.revision,
              state: "indeterminate",
              error: {
                code: "OPERATION_INDETERMINATE",
                message: "Checking the first chat switch.",
                retryable: false,
                recovery: ["reconcile_operation"],
              },
              snapshot: structuredClone(x.client.state),
              preview: null,
              checkout_id: null,
              payment: null,
            };
            return unresolved;
          }
        }
        return original(request);
      };
      click(x.root, "Switch to Shtabium");
      await tick();
      assert.equal(
        x.root.querySelector(".route-switch")!.textContent,
        "Checking switch…",
      );
      const id = unresolved!.operation_id;
      assert.deepEqual(lookups, [id]);

      x.client.state.visible = {
        ...first,
        thread_id: "second-chat",
        composer_id: null,
      };
      await x.ui.refresh();
      click(x.root, "Switch to Shtabium");
      await tick();
      assert.equal(x.client.state.selected.route, "shtabium");
      assert.deepEqual(writes, ["first-chat", "second-chat"]);

      x.client.state.visible = first;
      x.client.state.selected = native;
      x.client.state.engine_acknowledged = false;
      await x.ui.refresh();
      for (let n = 0; n < 50 && lookups.length < 2; n++) await tick();
      assert.deepEqual(lookups, [id, id]);
      assert.deepEqual(writes, ["first-chat", "second-chat"]);
    } finally {
      x.ui.dispose();
      x.window.happyDOM.abort();
    }
  }
});

test("confirmed active response offers a fork and never inherits source cleanup", async () => {
  for (const stop of [false, true]) {
    const x = setup();
    try {
      await tick();
      const original = x.client.invoke.bind(x.client);
      const writes: Command[] = [];
      x.client.invoke = async (request) => {
        writes.push(request.command);
        return original(request);
      };
      Object.assign(x.client.state.visible, {
        switch_ready: false,
        turn_active: true,
        active_response: "turn-a",
      });
      await x.ui.refresh();
      click(x.root, "Continue in a fork…");
      assert.equal(
        x.root.querySelector<HTMLInputElement>(".fork-review input:checked")
          ?.value,
        "continue",
      );
      assert.equal(
        x.root.querySelector(".fork-review input[value=delete]"),
        null,
      );
      click(x.root, "Cancel");
      assert.equal(writes.length, 0);
      click(x.root, "Continue in a fork…");
      if (stop)
        x.root
          .querySelector<HTMLInputElement>(".fork-review input[value=stop]")!
          .click();
      click(x.root, "Create fork");
      await tick();
      assert.deepEqual(
        writes.map((c) => c.command),
        ["fork_prepare", "fork_commit"],
      );
      const first = writes[0];
      assert.ok(first?.command === "fork_prepare");
      assert.equal(first.payload.cleanup, "keep");
      assert.equal(first.payload.stop_response, stop ? "turn-a" : undefined);
      assert.equal(first.payload.destination.route, "shtabium");
    } finally {
      x.ui.dispose();
      x.window.happyDOM.abort();
    }
  }
});

test("a switch refused by a newly active turn offers the response choice", async () => {
  const x = setup("history_incompatible");
  try {
    await tick();
    const original = x.client.invoke.bind(x.client);
    x.client.invoke = async (request) => {
      const result = await original(request);
      if (
        request.command.command === "route_prepare" &&
        result.error &&
        result.snapshot
      ) {
        result.error.code = "TURN_BUSY";
        Object.assign(result.snapshot.visible, {
          switch_ready: false,
          turn_active: true,
          active_response: "turn-b",
        });
      }
      return result;
    };
    click(x.root, "Switch to Shtabium");
    await tick();
    assert.ok(x.root.querySelector(".fork-review input[value=stop]"));
    assert.equal(x.client.state.selected.route, "native");
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("an unreadable route and a failed refresh never claim a chat change or write to another chat", async () => {
  const x = setup();
  try {
    await tick();
    let writes = 0;
    const original = x.client.invoke.bind(x.client);
    x.client.invoke = async (request) => {
      writes++;
      return original(request);
    };
    x.client.state.visible.thread_id = null;
    x.client.state.visible.composer_id = null;
    await x.ui.refresh();
    x.client.snapshot = async () => {
      throw Error("INVALID_SNAPSHOT");
    };
    click(x.root, "Switch to Shtabium");
    await tick();
    assert.equal(writes, 0);
    assert.match(
      x.root.querySelector(".status")!.textContent!,
      /Codex could not read/,
    );
    await x.ui.refresh();
    assert.match(
      x.root.querySelector(".status")!.textContent!,
      /Could not refresh Bridge status/,
    );
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("reconnecting during switch preparation cannot retarget the switch or leave a stale progress label", async () => {
  const x = setup();
  try {
    await tick();
    const writes: string[] = [];
    const original = x.client.invoke.bind(x.client);
    x.client.invoke = async (request) => {
      if (request.command.command !== "route_prepare") return original(request);
      writes.push(request.operation_id);
      const snapshot = structuredClone(x.client.state);
      x.client.state.visible.thread_id = "different-thread";
      return {
        api_version: 1,
        operation_id: request.operation_id,
        context: request.context,
        revision: request.expected_revision,
        state: "failed",
        error: {
          code: "OPERATION_NOT_ACCEPTED",
          message: "Request closed",
          retryable: true,
          recovery: ["refresh_context"],
        },
        snapshot,
        preview: null,
        checkout_id: null,
        payment: null,
      };
    };
    click(x.root, "Switch to Shtabium");
    await new Promise((resolve) => setTimeout(resolve, 200));
    assert.equal(writes.length, 1);
    assert.equal(x.client.state.selected.route, "native");
    assert.doesNotMatch(
      x.root.querySelector(".status")?.textContent ?? "",
      /Preparing your switch/,
    );
    assert.equal(
      x.root.querySelector<HTMLButtonElement>(".route-switch")!.disabled,
      false,
    );
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("a saved switch requires a new user action after a busy refusal", async () => {
  const x = setup();
  try {
    await tick();
    const original = x.client.invoke.bind(x.client);
    const prepares: string[] = [];
    x.client.invoke = async (request) => {
      if (request.command.command === "route_prepare") {
        prepares.push(request.operation_id);
        if (prepares.length === 1) {
          x.client.state.visible.switch_ready = false;
          return {
            api_version: 1,
            operation_id: request.operation_id,
            context: request.context,
            revision: request.expected_revision,
            state: "failed",
            error: {
              code: "TURN_BUSY",
              message:
                "The chat is busy. Stop the current turn before switching.",
              retryable: true,
              recovery: ["retry_read"],
            },
            snapshot: structuredClone(x.client.state),
            preview: null,
            checkout_id: null,
            payment: null,
          };
        }
      }
      return original(request);
    };
    click(x.root, "Switch to Shtabium");
    await tick();
    const route = () =>
      x.root.querySelector<HTMLButtonElement>(".route-switch")!;
    assert.equal(route().disabled, true);
    assert.equal(route().textContent, "Chat is busy");
    assert.equal(x.root.querySelector(".dialog"), null);
    x.client.state.visible.switch_ready = true;
    await x.ui.refresh();
    await new Promise((resolve) => setTimeout(resolve, 200));
    assert.equal(x.client.state.selected.route, "native");
    assert.equal(prepares.length, 1);
    assert.equal(route().disabled, false);
    click(x.root, "Switch to Shtabium");
    await tick();
    assert.equal(x.client.state.selected.route, "shtabium");
    assert.equal(prepares.length, 2);
    assert.notEqual(prepares[0], prepares[1]);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("a workspace failure leaves the route button available without offering a fork", async () => {
  const x = setup();
  try {
    await tick();
    const original = x.client.invoke.bind(x.client);
    let rejected = false;
    x.client.invoke = async (request) => {
      if (request.command.command === "route_prepare" && !rejected) {
        rejected = true;
        return {
          api_version: 1,
          operation_id: request.operation_id,
          context: request.context,
          revision: request.expected_revision,
          state: "failed",
          error: {
            code: "UPSTREAM_UNAVAILABLE",
            message: "Codex could not prepare the new provider.",
            retryable: true,
            recovery: ["retry_read"],
          },
          snapshot: structuredClone(x.client.state),
          preview: null,
          checkout_id: null,
          payment: null,
        };
      }
      return original(request);
    };
    click(x.root, "Switch to Shtabium");
    await tick();
    assert.equal(x.root.querySelector(".dialog"), null);
    assert.equal(x.client.state.selected.route, "native");
    click(x.root, "Switch to Shtabium");
    await tick();
    assert.equal(x.client.state.selected.route, "shtabium");
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("uncertain switch reconciles automatically and failed lookups retain the mutation ID", async () => {
  const x = setup();
  try {
    await tick();
    x.client.state.visible = {
      thread_id: null,
      composer_id: "uncertain",
      context_tokens: 0,
      context_limit: null,
    };
    await x.ui.refresh();
    const original = x.client.invoke.bind(x.client);
    const readSnapshot = x.client.snapshot.bind(x.client);
    let snapshotAvailable = true;
    x.client.snapshot = (context) =>
      snapshotAvailable ? readSnapshot(context) : new Promise(() => {});
    const writes: string[] = [];
    const lookupIds: string[] = [];
    let committed = "";
    x.client.invoke = async (request) => {
      if (request.command.command === "operation_get") {
        lookupIds.push(request.command.payload.operation_id);
        assert.equal(snapshotAvailable, false);
        if (lookupIds.length <= 2) throw Error("read unavailable");
        snapshotAvailable = true;
      } else writes.push(request.command.command);
      const result = await original(request);
      if (request.command.command === "route_commit") {
        committed = request.operation_id;
        snapshotAvailable = false;
        throw Error("reply lost");
      }
      return result;
    };
    click(x.root, "Switch to Shtabium");
    await tick();
    assert.equal(
      x.root.querySelector<HTMLButtonElement>(".route-switch")!.disabled,
      true,
    );
    assert.equal(
      x.root.querySelector<HTMLButtonElement>(".route-switch")!.textContent,
      "Checking switch…",
    );
    assert.doesNotMatch(
      x.root.textContent!,
      /Resume switch|Check existing operation/,
    );
    for (let attempt = 0; attempt < 20 && lookupIds.length < 3; attempt++) {
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    assert.deepEqual(lookupIds, [committed, committed, committed]);
    assert.deepEqual(writes, ["route_prepare", "route_commit"]);
    assert.equal(getScopedRoutePreference(x.d), "development");
    assert.equal(
      x.root.querySelector<HTMLButtonElement>(".route-switch")!.textContent,
      "Switch to Codex",
    );
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("fresh commit failure keeps native controls and allows another explicit choice", async () => {
  const x = setup();
  try {
    await tick();
    x.anchor.insertAdjacentHTML(
      "afterbegin",
      "<button data-bridge-preview-model>Native model</button>",
    );
    x.client.state.visible = {
      thread_id: null,
      composer_id: "failed-commit",
      context_tokens: 0,
      context_limit: null,
    };
    await x.ui.refresh();
    const original = x.client.invoke.bind(x.client);
    const writes: string[] = [];
    let fail = true;
    x.client.invoke = async (request) => {
      if (["route_prepare", "route_commit"].includes(request.command.command))
        writes.push(request.command.command);
      if (request.command.command === "route_commit" && fail) {
        fail = false;
        return {
          api_version: 1,
          operation_id: request.operation_id,
          context: request.context,
          revision: request.expected_revision,
          state: "failed",
          snapshot: structuredClone(x.client.state),
          preview: null,
          error: {
            code: "CONTEXT_CHANGED",
            message: "Composer changed",
            retryable: false,
            recovery: [],
          },
          checkout_id: null,
          payment: null,
        };
      }
      return original(request);
    };
    click(x.root, "Switch to Shtabium");
    await tick();
    assert.equal(
      x.anchor
        .querySelector("[data-shtabium-bridge]")!
        .shadowRoot!.querySelector(".shtabium-mode-label")!
        .getAttribute("style")
        ?.includes("display: none;"),
      true,
    );
    assert.equal(x.anchor.querySelector("button")!.style.display, "");
    assert.equal(x.client.state.selected.route, "native");
    assert.deepEqual(writes, ["route_prepare", "route_commit"]);
    assert.ok(x.root.querySelector(".dialog"));
    click(x.root, "Close");
    assert.equal(
      x.root.querySelector<HTMLButtonElement>(".route-switch")!.disabled,
      false,
    );
    click(x.root, "Switch to Shtabium");
    await tick();
    assert.equal(x.client.state.selected.route, "shtabium");
    assert.deepEqual(writes, [
      "route_prepare",
      "route_commit",
      "route_prepare",
      "route_commit",
    ]);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("same-composer navigation signals do not consume the first switch or fork click", async () => {
  for (const scenario of ["ready", "history_incompatible"] as const) {
    const x = setup(scenario);
    try {
      await tick();
      if (scenario === "ready") {
        x.client.state.visible = {
          thread_id: null,
          composer_id: "stable-draft",
          context_tokens: null,
          context_limit: null,
        };
        await x.ui.refresh();
      }
      const original = x.client.invoke.bind(x.client);
      const commands: string[] = [];
      let returnConflict = scenario === "ready";
      x.client.invoke = async (request) => {
        commands.push(request.command.command);
        if (request.command.command === "return_native" && returnConflict) {
          returnConflict = false;
          x.client.state.revision++;
          x.emit({
            event_id: "navigation-same-composer-return",
            context: MOCK_CONTEXT,
            revision: x.client.state.revision,
            timestamp: "2026-11-23T00:00:00Z",
            operation_id: null,
          });
          return {
            api_version: 1,
            operation_id: request.operation_id,
            context: request.context,
            revision: x.client.state.revision,
            state: "failed",
            error: {
              code: "REVISION_CONFLICT",
              message: "Snapshot changed before the operation started.",
              retryable: false,
              recovery: [],
            },
            snapshot: structuredClone(x.client.state),
            preview: null,
            checkout_id: null,
            payment: null,
          };
        }
        const result = await original(request);
        if (["route_prepare", "fork_prepare"].includes(request.command.command))
          x.emit({
            event_id: `navigation-same-composer-${commands.length}`,
            context: MOCK_CONTEXT,
            revision: x.client.state.revision,
            timestamp: "2026-11-15T00:00:00Z",
            operation_id: null,
          });
        return result;
      };
      click(x.root, "Switch to Shtabium");
      await tick();
      if (scenario === "history_incompatible") {
        assert.ok(x.root.querySelector(".fork-review"));
        assert.deepEqual(commands, ["route_prepare"]);
        click(x.root, "Create fork");
        await tick();
        assert.deepEqual(commands, [
          "route_prepare",
          "fork_prepare",
          "fork_commit",
        ]);
      } else assert.deepEqual(commands, ["route_prepare", "route_commit"]);
      assert.equal(x.client.state.selected.route, "shtabium");
      if (scenario === "ready") {
        click(x.root, "Switch to Codex");
        await tick();
        assert.equal(x.client.state.selected.route, "native");
        assert.deepEqual(commands.slice(2), ["return_native", "return_native"]);
        assert.equal(
          x.root.querySelector<HTMLButtonElement>(".route-switch")!.disabled,
          false,
        );
      }
    } finally {
      x.ui.dispose();
      x.window.happyDOM.abort();
    }
  }
});

test("navigation while preparing retains the destination context and never commits the old composer", async () => {
  const x = setup();
  try {
    await tick();
    x.client.state.visible = {
      thread_id: null,
      composer_id: "leaving",
      context_tokens: 0,
      context_limit: null,
    };
    await x.ui.refresh();
    const original = x.client.invoke.bind(x.client);
    let release!: () => void;
    const wait = new Promise<void>((resolve) => {
      release = resolve;
    });
    const commands: string[] = [];
    x.client.invoke = async (request) => {
      commands.push(request.command.command);
      const result = await original(request);
      if (request.command.command === "route_prepare") await wait;
      return result;
    };
    click(x.root, "Switch to Shtabium");
    const next = { ...MOCK_CONTEXT, thread_id: "destination" };
    x.client.state.context = next;
    x.client.state.visible = {
      thread_id: "destination",
      composer_id: null,
      context_tokens: 0,
      context_limit: null,
    };
    await x.ui.refresh(next);
    release();
    await tick();
    await tick();
    assert.deepEqual(commands, ["route_prepare"]);
    assert.equal(x.client.state.selected.route, "native");
    assert.equal(
      x.anchor
        .querySelector("[data-shtabium-bridge]")!
        .shadowRoot!.querySelector(".shtabium-mode-label")!
        .getAttribute("style")
        ?.includes("display: none;"),
      true,
    );
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("a delayed return to Codex only updates the original visible chat", async () => {
  for (const navigate of [false, true]) {
    const x = setup();
    try {
      await tick();
      x.client.state.visible = {
        thread_id: null,
        composer_id: "original-draft",
        context_tokens: 0,
        context_limit: null,
      };
      await x.ui.refresh();
      click(x.root, "Switch to Shtabium");
      await tick();
      assert.equal(x.client.state.selected.route, "shtabium");
      const external = structuredClone(x.client.state.selected);
      const original = x.client.invoke.bind(x.client);
      let release!: () => void;
      const held = new Promise<void>((resolve) => {
        release = resolve;
      });
      let applied!: () => void;
      const committed = new Promise<void>((resolve) => {
        applied = resolve;
      });
      x.client.invoke = async (request) => {
        const result = await original(request);
        if (request.command.command === "return_native") {
          applied();
          await held;
        }
        return result;
      };
      click(x.root, "Switch to Codex");
      await committed;
      if (navigate) {
        x.client.state.visible = {
          ...x.client.state.visible,
          thread_id: "next-chat",
          composer_id: null,
        };
        x.client.state.selected = external;
        x.client.state.engine_acknowledged = true;
        x.d.documentElement.dataset.shtabiumRoute = "external";
        x.d.documentElement.dataset.shtabiumRouteIntent = "external";
      }
      x.emit({
        event_id: "navigation-return-native",
        context: MOCK_CONTEXT,
        revision: x.client.state.revision,
        timestamp: "2026-11-23T00:00:00Z",
        operation_id: null,
      });
      release();
      await tick();
      await tick();
      assert.equal(
        x.d.documentElement.dataset.shtabiumRoute,
        navigate ? "external" : "native",
      );
      assert.equal(
        getScopedRoutePreference(x.d),
        navigate ? "development" : "native",
      );
      assert.equal(
        x.root.querySelector(".route-switch")!.textContent,
        navigate ? "Switch to Codex" : "Switch to Shtabium",
      );
    } finally {
      x.ui.dispose();
      x.window.happyDOM.abort();
    }
  }
});

test("saved external return offers a native fork after recovering the original switch", async () => {
  const x = setup(
    "ready",
    '<div data-composer-layout data-composer-surface-variant><div data-codex-composer contenteditable="true"></div><button data-bridge-preview-model>Native model</button></div>',
  );
  Object.defineProperty(
    x.anchor.querySelector("[data-codex-composer]"),
    "getClientRects",
    { value: () => [{}] },
  );
  try {
    await tick();
    x.client.state.selected = {
      route: "shtabium",
      model: "gpt-6-astra",
      policy: null,
    };
    x.client.state.engine_acknowledged = true;
    Object.defineProperty(x.client, "developmentMode", { value: false });
    await x.ui.refresh();
    const original = x.client.invoke.bind(x.client);
    const commands: string[] = [];
    let originalOperation = "";
    x.client.invoke = async (request) => {
      commands.push(request.command.command);
      if (request.command.command === "return_native") {
        originalOperation = request.operation_id;
        throw Error("lost switch reply");
      }
      if (request.command.command === "operation_get") {
        assert.equal(request.command.payload.operation_id, originalOperation);
        return {
          api_version: 1,
          operation_id: originalOperation,
          context: request.context,
          revision: x.client.state.revision,
          state: "failed",
          error: {
            code: "HISTORY_INCOMPATIBLE",
            message: "This Codex version keeps the provider of a saved chat.",
            retryable: false,
            recovery: ["offer_fork"],
          },
          snapshot: structuredClone(x.client.state),
          preview: null,
          checkout_id: null,
          payment: null,
        };
      }
      if (request.command.command === "fork_prepare")
        assert.equal(request.command.payload.cleanup, "keep");
      return original(request);
    };
    click(x.root, "Switch to Codex");
    await tick();
    assert.ok(x.root.querySelector(".fork-review"));
    assert.deepEqual(commands, ["return_native", "operation_get"]);
    chooseForkCleanup(x.root, "keep");
    click(x.root, "Create fork");
    await tick();
    assert.deepEqual(commands, [
      "return_native",
      "operation_get",
      "fork_prepare",
      "fork_commit",
    ]);
    assert.equal(x.client.state.selected.route, "native");
    assert.equal(
      x.anchor
        .querySelector("[data-shtabium-bridge]")!
        .shadowRoot!.querySelector(".shtabium-mode-label")!
        .getAttribute("style")
        ?.includes("display: none;"),
      true,
    );
    assert.equal(getScopedRoutePreference(x.d), "native");
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("a stalled switch offers an actionable status check without repeating the mutation", async () => {
  const x = setup();
  try {
    await tick();
    const original = x.client.invoke.bind(x.client);
    const writes: string[] = [];
    const lookups: string[] = [];
    let switchId = "";
    let reachable = false;
    x.client.invoke = async (request) => {
      if (request.command.command === "operation_get") {
        lookups.push(request.command.payload.operation_id);
        if (!reachable) throw Error("Bridge did not answer");
      }
      if (request.command.command === "route_prepare") {
        writes.push(request.command.command);
        switchId = request.operation_id;
        await original(request);
        throw Error("Switch reply lost");
      }
      if (request.command.command === "route_commit")
        writes.push(request.command.command);
      return original(request);
    };
    click(x.root, "Switch to Shtabium");
    const deadline = Date.now() + 10_000;
    while (
      x.root.querySelector(".route-switch")?.textContent !==
        "Check switch again" &&
      Date.now() < deadline
    ) {
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
    const check = x.root.querySelector<HTMLButtonElement>(".route-switch")!;
    assert.equal(check.textContent, "Check switch again");
    assert.equal(check.disabled, false);
    assert.deepEqual(lookups, Array(6).fill(switchId));
    assert.deepEqual(writes, ["route_prepare"]);
    reachable = true;
    check.click();
    await tick();
    assert.equal(x.client.state.selected.route, "shtabium");
    assert.deepEqual(lookups, Array(7).fill(switchId));
    assert.deepEqual(writes, ["route_prepare", "route_commit"]);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("a switch permission conflict waits for an explicit read of the original operation", async () => {
  const x = setup();
  try {
    await tick();
    const original = x.client.invoke.bind(x.client);
    let switchId = "";
    const reads: string[] = [];
    x.client.invoke = async (request) => {
      const command = request.command;
      if (command.command === "route_prepare") switchId = request.operation_id;
      else if (command.command === "operation_get")
        reads.push(command.payload.operation_id);
      else return original(request);
      return {
        api_version: 1,
        operation_id: switchId,
        context: request.context,
        revision: x.client.state.revision,
        state: "indeterminate",
        error: {
          code: "OPERATION_INDETERMINATE",
          message: "Original permissions changed.",
          retryable: false,
          recovery: ["reconcile_operation", "review_conflict"],
        },
        snapshot: structuredClone(x.client.state),
        preview: null,
        checkout_id: null,
        payment: null,
      };
    };
    click(x.root, "Switch to Shtabium");
    await tick();
    assert.match(x.root.textContent!, /original chat’s permissions changed/);
    await new Promise((resolve) => setTimeout(resolve, 300));
    assert.deepEqual(reads, [switchId]);
    click(x.root, "Check switch again");
    await tick();
    assert.deepEqual(reads, [switchId, switchId]);
    assert.equal(x.root.querySelector(".fork-review"), null);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("quota continuation reconciles a pending preparation instead of starting another switch", async () => {
  const x = setup();
  try {
    await tick();
    const original = x.client.invoke.bind(x.client);
    const writes: string[] = [];
    const reads: string[] = [];
    let id = "";
    x.client.invoke = async (request) => {
      if (request.command.command === "operation_get") {
        reads.push(request.command.payload.operation_id);
        if (reads.length === 1) throw Error("offline");
      } else writes.push(request.command.command);
      const result = await original(request);
      if (request.command.command === "route_prepare") {
        id = request.operation_id;
        throw Error("lost reply");
      }
      return result;
    };
    click(x.root, "Switch to Shtabium");
    await tick();
    x.quota
      .querySelector("button[data-shtabium-quota]")!
      .dispatchEvent(
        new x.d.defaultView!.MouseEvent("click", { bubbles: true }),
      );
    await tick();
    assert.deepEqual(writes, ["route_prepare", "route_commit"]);
    assert.deepEqual(reads, [id, id]);
    assert.equal(x.root.querySelector(".dialog"), null);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("thinking levels follow the model catalog and discounts live inside the selected model", async () => {
  const x = setup();
  try {
    await tick();
    const selected = x.root.querySelector(".model-column .picker-trigger")!;
    assert.equal(selected.querySelector(".model-heading .savings-pill"), null);
    assert.equal(x.root.querySelector(".savings-hint"), null);
    let input = x.root.querySelector<HTMLInputElement>(
      ".thinking-selector input",
    )!;
    assert.equal(input.max, "4");
    assert.equal(input.getAttribute("aria-valuetext"), "Medium");
    input.value = "4";
    input.dispatchEvent(
      new x.d.defaultView!.Event("input") as unknown as Event,
    );
    assert.equal(input.getAttribute("aria-valuetext"), "Max");
    assert.equal(
      x.root.querySelector(".thinking-labels .is-selected")!.textContent,
      "Max",
    );
    assert.equal(x.client.state.selected.route, "native");
    for (const entry of x.client.state.catalog)
      if (entry.model === "gpt-6.1-sol")
        entry.reasoning = { levels: ["low", "high"], default: "high" };
    await x.ui.refresh();
    (
      x.root.querySelector(".model-column .picker-trigger") as HTMLElement
    ).click();
    (
      Array.from(x.root.querySelectorAll("[role=option]")).find((option) =>
        option.textContent?.includes("GPT-6.1 Sol"),
      ) as HTMLElement
    ).click();
    input = x.root.querySelector<HTMLInputElement>(".thinking-selector input")!;
    assert.equal(input.max, "1");
    assert.equal(input.getAttribute("aria-valuetext"), "High");
  } finally {
    x.ui.dispose();
  }
});

test("reasoning mode retains the route button and thinking row through preference acknowledgement", async () => {
  for (const scenario of ["ready", "selected-not-observed"]) {
    const x = setup(scenario);
    try {
      await tick();
      await tick();
      const route = x.root.querySelector<HTMLButtonElement>(".route-switch")!;
      const row = x.root.querySelector(".reasoning-controls")!;
      const gear = row.querySelector(".model-settings-button");
      const thinking = row.querySelector(".thinking-selector");
      const mode = row.querySelector<HTMLButtonElement>(".reasoning-mode")!;
      const text = route.textContent;
      const calls: string[] = [];
      const invoke = x.client.invoke.bind(x.client);
      let release!: () => void;
      const gate = new Promise<void>((resolve) => {
        release = resolve;
      });
      x.client.invoke = async (request) => {
        if (request.command.command !== "appearance_set")
          calls.push(request.command.command);
        if (request.command.command === "reasoning_set") await gate;
        return invoke(request);
      };
      mode.click();
      assert.equal(x.root.querySelector(".route-switch"), route);
      assert.equal(route.textContent, text);
      assert.equal(route.disabled, false);
      assert.equal(x.root.querySelector(".reasoning-controls"), row);
      release();
      await tick();
      await tick();
      assert.equal(x.root.querySelector(".route-switch"), route);
      assert.equal(x.root.querySelector(".reasoning-controls"), row);
      assert.equal(row.querySelector(".model-settings-button"), gear);
      assert.equal(row.querySelector(".thinking-selector"), thinking);
      assert.equal(row.querySelector(".reasoning-mode"), mode);
      assert.equal(mode.dataset.selected, "pro");
      assert.equal(route.textContent, text);
      assert.deepEqual(calls, scenario === "ready" ? [] : ["reasoning_set"]);
    } finally {
      x.ui.dispose();
      x.window.happyDOM.abort();
    }
  }
});

test("thinking changes apply to the selected external chat without a route change or turn", async () => {
  const x = setup("selected-not-observed");
  const commands: import("../../bridge-contracts/src/index.js").Command[] = [];
  const invoke = x.client.invoke.bind(x.client);
  x.client.invoke = async (request) => {
    if (request.command.command !== "appearance_set")
      commands.push(request.command);
    return invoke(request);
  };
  try {
    await tick();
    const input = x.root.querySelector<HTMLInputElement>(
      ".thinking-selector input",
    )!;
    input.value = "3";
    input.dispatchEvent(
      new x.d.defaultView!.Event("input") as unknown as Event,
    );
    input.dispatchEvent(
      new x.d.defaultView!.Event("change") as unknown as Event,
    );
    await tick();
    assert.equal(commands.length, 1);
    assert.deepEqual(commands[0], {
      command: "reasoning_set",
      payload: {
        model: "gpt-6-astra",
        effort: "xhigh",
        parameters: {},
        thread_id: x.client.state.visible.thread_id,
        composer_id: x.client.state.visible.composer_id,
      },
    });
    assert.equal(x.client.state.selected.reasoning_effort, "xhigh");
    assert.equal(x.root.querySelector(".thinking-selector input"), input);
    x.client.state.visible.thread_id = "another-saved-chat";
    x.client.state.visible.composer_id = "another-composer";
    x.client.state.selected.reasoning_effort = "low";
    await x.ui.refresh();
    assert.equal(
      x.root
        .querySelector(".thinking-selector input")!
        .getAttribute("aria-valuetext"),
      "Low",
    );
    assert.equal(commands.length, 1);
  } finally {
    x.ui.dispose();
  }
});

test("request updates animate current chat and lifetime totals across the million boundary", async () => {
  const x = setup();
  try {
    x.client.state.metrics.lifetime_tokens = 999900;
    x.client.state.metrics.chat_tokens = 999;
    await x.ui.refresh();
    const lifetime = x.root.querySelector(".lifetime-usage strong")!;
    const chat = Array.from(x.root.querySelectorAll(".chat-metrics>div"))
      .find((node) => node.querySelector("small")?.textContent === "Tokens")!
      .querySelector("strong")!;
    assert.equal(lifetime.textContent, "999.9K");
    assert.equal(chat.textContent, "999");
    const picker = x.root.querySelector<HTMLButtonElement>(
      ".model-field .picker-trigger",
    )!;
    picker.click();
    picker.focus();
    const menu = x.root.querySelector("[role=listbox]");
    const thinking = x.root.querySelector(".thinking-selector");
    x.client.state.metrics.lifetime_tokens = 1001000;
    x.client.state.metrics.chat_tokens = 2099;
    x.client.state.revision++;
    x.emit({
      event_id: "usage-1",
      context: MOCK_CONTEXT,
      revision: x.client.state.revision,
      timestamp: new Date().toISOString(),
      operation_id: null,
    });
    await tick();
    assert.equal(x.root.querySelector(".model-field .picker-trigger"), picker);
    assert.equal(x.root.querySelector("[role=listbox]"), menu);
    assert.equal(x.root.activeElement, picker);
    assert.equal(x.root.querySelector(".thinking-selector"), thinking);
    assert.equal(x.root.querySelector(".lifetime-usage strong"), lifetime);
    assert.equal(lifetime.textContent, "1M");
    assert.equal(chat.textContent, "2.1K");
    assert.equal((lifetime as HTMLElement).dataset.previousNumber, "999.9K");
    assert.equal((chat as HTMLElement).dataset.previousNumber, "999");
    x.client.state.metrics.lifetime_tokens = null;
    x.client.state.metrics.lifetime_known_tokens = 1001000;
    x.client.state.metrics.lifetime_unknown_requests = 3;
    await x.ui.refresh();
    assert.equal(lifetime.textContent, "1M+");
    assert.match(
      x.root
        .querySelector(".lifetime-usage")!
        .getAttribute("aria-description")!,
      /3 requests/,
    );
  } finally {
    x.ui.dispose();
  }
});

test("advanced model settings stage edits, cancel safely and apply catalog fields to the exact external chat", async () => {
  const x = setup("selected-not-observed");
  const commands: import("../../bridge-contracts/src/index.js").Command[] = [];
  const invoke = x.client.invoke.bind(x.client);
  x.client.invoke = async (request) => {
    if (request.command.command !== "appearance_set")
      commands.push(request.command);
    return invoke(request);
  };
  const click = (selector: string) =>
    (x.root.querySelector(selector) as HTMLElement).click();
  const edit = (key: string, value: string) => {
    const input = x.root.querySelector<HTMLInputElement>(
      `[data-parameter="${key}"]`,
    )!;
    if (input.getAttribute("role") === "combobox") {
      input.click();
      (
        x.root.querySelector(
          `.parameter-menu:not([hidden]) [data-value="${value}"]`,
        ) as HTMLElement
      ).click();
    } else {
      input.value = value;
      input.dispatchEvent(
        new x.d.defaultView!.Event("input") as unknown as Event,
      );
    }
    return input;
  };
  try {
    await tick();
    const row = x.root.querySelector(".reasoning-controls")!;
    assert.equal(
      row.firstElementChild?.getAttribute("aria-label"),
      "Advanced model settings",
    );
    assert.equal(
      row.lastElementChild?.getAttribute("aria-label"),
      "Reasoning mode",
    );
    assert.equal(
      x.root.querySelector(".reasoning-mode [data-mode].is-selected")!
        .textContent,
      "Standard",
    );
    click(".model-settings-button");
    const effortChoice = edit("reasoning.effort", "low");
    assert.equal(
      effortChoice.querySelector(".picker-selection")?.textContent,
      "Low",
    );
    // Locale refresh must not restore the old initial selection or duplicate labels.
    await tick();
    assert.equal(
      effortChoice.querySelector(".picker-selection")?.textContent,
      "Low",
    );
    effortChoice.click();
    const effortMenu = x.root.querySelector(".parameter-menu:not([hidden])")!;
    assert.equal(
      effortMenu.querySelectorAll('[aria-selected="true"]').length,
      1,
    );
    assert.equal(
      effortMenu
        .querySelector('[aria-selected="true"]')
        ?.getAttribute("data-value"),
      "low",
    );
    (effortMenu.querySelector('[data-value="high"]') as HTMLElement).click();
    edit("reasoning.mode", "pro");
    edit("max_output_tokens", "100");
    assert.equal(commands.length, 0);
    click(".model-settings-actions button:nth-child(2)");
    assert.equal(x.client.state.selected.model_parameters, undefined);
    click(".model-settings-button");
    assert.equal(
      x.root.querySelector<HTMLInputElement>(
        '[data-parameter="max_output_tokens"]',
      )!.value,
      "",
    );
    edit("max_output_tokens", "128001");
    click(".model-settings-actions .primary-action");
    assert.equal(commands.length, 0);
    assert.equal(
      x.root
        .querySelector('[data-parameter="max_output_tokens"]')!
        .getAttribute("aria-invalid"),
      "true",
    );
    edit("max_output_tokens", "64000");
    edit("reasoning.mode", "pro");
    edit("text.verbosity", "low");
    click(".model-settings-actions .primary-action");
    await tick();
    assert.equal(commands.length, 1);
    assert.equal(commands[0].command, "reasoning_set");
    assert.deepEqual(x.client.state.selected.model_parameters, {
      max_output_tokens: "64000",
      "reasoning.mode": "pro",
      "text.verbosity": "low",
    });
    assert.equal(x.root.querySelector(".model-settings-view"), null);
    assert.equal(
      x.root.querySelector(".reasoning-mode [data-mode].is-selected")!
        .textContent,
      "Pro",
    );
    const mode = x.root.querySelector(".reasoning-mode");
    click('.reasoning-mode [data-mode="standard"]');
    await tick();
    assert.equal(x.root.querySelector(".reasoning-mode"), mode);
    assert.equal(
      x.client.state.selected.model_parameters?.["reasoning.mode"],
      "standard",
    );
    click(".model-settings-button");
    click(".model-settings-actions button:first-child");
    assert.equal(commands.length, 2);
    click(".model-settings-actions .primary-action");
    await tick();
    assert.deepEqual(x.client.state.selected.model_parameters, {});
    assert.equal(x.client.state.selected.reasoning_effort, "medium");
    const slider = x.root.querySelector<HTMLInputElement>(
      ".thinking-selector input",
    )!;
    slider.value = "0";
    slider.dispatchEvent(
      new x.d.defaultView!.Event("input") as unknown as Event,
    );
    assert.equal(
      x.root.querySelector(".thinking-selector")!.classList.contains("is-low"),
      true,
    );
  } finally {
    x.ui.dispose();
  }
});

test("DeepSeek selection follows the current catalog without exposing unsupported settings", async () => {
  const x = setup("selected-not-observed");
  try {
    await tick();
    x.client.state.selected.model = "deepseek-flash";
    x.client.state.selected.reasoning_effort = "high";
    x.client.state.desired = structuredClone(x.client.state.selected);
    x.client.state.visible.thread_id = "deepseek-settings-thread";
    x.client.state.revision++;
    await x.ui.refresh();
    assert.equal(
      x.root
        .querySelector(".thinking-selector input")
        ?.getAttribute("aria-valuetext"),
      "Medium",
    );
    (x.root.querySelector(".model-settings-button") as HTMLElement).click();
    assert.equal(x.root.querySelector('[data-parameter="temperature"]'), null);
  } finally {
    x.ui.dispose();
  }
});

test("advanced parameter form renders sampling fields only when supplied by the model catalog", async () => {
  const x = setup();
  try {
    await tick();
    const entry = x.client.state.catalog.find(
      (e) => e.model === "gpt-6-astra" && e.channel === "cheaper",
    )!;
    entry.reasoning = {
      levels: [],
      default: "medium",
      parameters: [
        {
          key: "temperature",
          label: "Temperature",
          description: "Sampling randomness",
          group: "Sampling",
          kind: "number",
          choices: [],
          default: "1",
          min: "0",
          max: "2",
          step: "0.1",
        },
        {
          key: "top_p",
          label: "Top P",
          description: "Nucleus sampling",
          group: "Sampling",
          kind: "number",
          choices: [],
          default: "1",
          min: "0",
          max: "1",
          step: "0.05",
        },
      ],
    };
    await x.ui.refresh();
    (x.root.querySelector(".model-settings-button") as HTMLElement).click();
    assert.equal(
      x.root.querySelector('[data-parameter="reasoning.mode"]'),
      null,
    );
    assert.ok(x.root.querySelector('[data-parameter="temperature"]'));
    assert.ok(x.root.querySelector('[data-parameter="top_p"]'));
    assert.equal(x.root.querySelector('[aria-label="Thinking level"]'), null);
  } finally {
    x.ui.dispose();
  }
});

test("reasoning capsule toggles anywhere, stays visually idle on unrelated redraws and accepts active-response preferences", async () => {
  const x = setup("selected-not-observed");
  try {
    await tick();
    const mode = x.root.querySelector<HTMLButtonElement>(".reasoning-mode")!;
    assert.equal(mode.getAttribute("role"), "switch");
    (mode.querySelector("[data-mode=standard]") as HTMLElement).click();
    await tick();
    assert.equal(mode.getAttribute("aria-checked"), "true");
    const indicator = mode.querySelector(".reasoning-mode-indicator")!;
    indicator.getAnimations().forEach((animation) => animation.cancel());
    (x.root.querySelector('[aria-label="Price unit"]') as HTMLElement).click();
    assert.equal(x.root.querySelector(".reasoning-mode"), mode);
    assert.equal(mode.getAttribute("aria-checked"), "true");
    assert.equal(indicator.getAnimations().length, 0);
    mode.click();
    await tick();
    assert.equal(mode.getAttribute("aria-checked"), "false");
    x.client.state.boundary.active_turn = true;
    await x.ui.refresh();
    const slider = x.root.querySelector<HTMLInputElement>(
      ".thinking-selector input",
    )!;
    assert.equal(slider.disabled, false);
    assert.equal(
      (x.root.querySelector(".model-settings-button") as HTMLButtonElement)
        .disabled,
      false,
    );
    slider.value = "3";
    slider.dispatchEvent(new x.window.Event("change") as unknown as Event);
    await tick();
    assert.equal(x.client.state.selected.reasoning_effort, "xhigh");
    assert.equal(x.root.querySelector(".status"), null);
  } finally {
    x.ui.dispose();
  }
});

test("advanced menus expose All turns per model, keep drafts and restore focus with keyboard", async () => {
  const x = setup();
  const open = () =>
    (x.root.querySelector(".model-settings-button") as HTMLElement).click();
  try {
    await tick();
    open();
    assert.equal(x.root.querySelector(".model-settings-view select"), null);
    let trigger = x.root.querySelector<HTMLButtonElement>(
      '[data-parameter="reasoning.context"]',
    )!;
    trigger.click();
    let option = x.root.querySelector<HTMLButtonElement>(
      '.parameter-menu:not([hidden]) [data-value="all_turns"]',
    )!;
    assert.equal(option.disabled, false);
    trigger.dispatchEvent(
      new x.window.KeyboardEvent("keydown", {
        key: "Escape",
        bubbles: true,
      }) as unknown as KeyboardEvent,
    );
    assert.equal(trigger.getAttribute("aria-expanded"), "false");
    assert.equal(x.root.activeElement, trigger);
    (
      x.root.querySelector(
        ".model-settings-actions button:nth-child(2)",
      ) as HTMLElement
    ).click();
    (
      x.root.querySelector(".model-field [role=combobox]") as HTMLElement
    ).click();
    const nextModel = Array.from(
      x.root.querySelectorAll<HTMLButtonElement>(
        ".picker-menu:not([hidden]) [role=option]",
      ),
    )[0]!;
    nextModel.click();
    await tick();
    open();
    trigger = x.root.querySelector<HTMLButtonElement>(
      '[data-parameter="reasoning.context"]',
    )!;
    trigger.click();
    option = x.root.querySelector<HTMLButtonElement>(
      '.parameter-menu:not([hidden]) [data-value="all_turns"]',
    )!;
    assert.equal(option.disabled, false);
    option.click();
    assert.equal(trigger.dataset.value, "all_turns");
    assert.equal(x.root.activeElement, trigger);
    assert.equal(x.client.state.selected.model_parameters, undefined);
    (
      x.root.querySelector(
        ".model-settings-actions button:first-child",
      ) as HTMLElement
    ).click();
    assert.equal(trigger.dataset.value, "");
  } finally {
    x.ui.dispose();
  }
});

test("composer infographic uses occupied context and recorded chat cost, retaining controls on usage-only updates", async () => {
  const x = setup(
    "selected-not-observed",
    "<button data-bridge-preview-model>Native model</button>",
  );
  try {
    x.client.state.engine_acknowledged = true;
    x.client.state.metrics.chat_tokens = 9000000;
    x.client.state.visible.context_tokens = 50000;
    x.client.state.visible.context_limit = 100000;
    x.client.state.usage = {
      ...x.client.state.usage,
      cost: {
        decimal: "1.234567",
        currency: "USD",
        scale: 6,
        rounding: "half_even",
      },
      state: "settled",
      authority: "server_authoritative",
    };
    await x.ui.refresh();
    const shadow = x.anchor.querySelector("[data-shtabium-bridge]")!
      .shadowRoot! as unknown as ShadowRoot;
    const pill = shadow.querySelector<HTMLElement>(".shtabium-mode-label")!;
    const launcher = shadow.querySelector(".launcher")!;
    const contextNode = pill.querySelector(".context-pill-context")!;
    const spendNode = pill.querySelector(".context-pill-spend")!;
    assert.equal(contextNode.textContent, "50K / 100K");
    assert.equal(spendNode.textContent, "$1.23");
    assert.match(
      pill.getAttribute("aria-description")!,
      /50,000 of 100,000.*50%/,
    );
    assert.match(pill.getAttribute("aria-description")!, /1\.234567/);
    pill.dispatchEvent(new x.window.Event("focus") as unknown as Event);
    const contextTip = x.root.querySelector<HTMLElement>(".context-tooltip")!;
    assert.ok(contextTip.querySelector(".context-tooltip-section strong"));
    assert.equal(
      contextTip.querySelectorAll(".context-tooltip-section").length,
      2,
    );
    assert.match(contextTip.textContent!, /Context window[\s\S]*Chat spend/);
    assert.equal(launcher.classList.contains("is-shtabium-active"), true);
    assert.equal(x.anchor.querySelector("button")!.style.display, "none");
    // Browsing another model/channel must not reprice previously recorded usage.
    x.root.querySelector<HTMLElement>(".model-column .picker-trigger")!.click();
    Array.from(x.root.querySelectorAll<HTMLElement>("[role=option]"))
      .find((option) => option.textContent?.includes("GPT-6.1 Sol"))!
      .click();
    assert.equal(spendNode.textContent, "$1.23");
    const channelPicker = x.root.querySelector<HTMLElement>(
      ".channel-column .picker-trigger",
    );
    assert.ok(channelPicker);
    channelPicker.click();
    Array.from(x.root.querySelectorAll<HTMLElement>("[role=option]"))
      .find((option) => option.textContent?.includes("Official"))!
      .click();
    assert.equal(spendNode.textContent, "$1.23");
    x.root.querySelector<HTMLElement>(".currency-switch")!.click();
    assert.equal(spendNode.textContent, "106.17 ₽");
    x.root.querySelector<HTMLElement>(".currency-switch")!.click();
    assert.equal(spendNode.textContent, "$1.23");
    (launcher as HTMLButtonElement).click(); // Update even while the panel is closed.
    const routeButton = x.root.querySelector(".route-switch");
    x.client.state.visible.context_tokens = 12000; // Compaction may reduce context.
    x.client.state.metrics.chat_tokens = 9500000;
    x.client.state.usage.cost!.decimal = "1.8";
    x.client.state.revision++;
    x.emit({
      event_id: "usage-pill-1",
      context: MOCK_CONTEXT,
      revision: x.client.state.revision,
      timestamp: "2026-10-21T00:00:00Z",
      operation_id: null,
    });
    await tick();
    assert.equal(shadow.querySelector(".shtabium-mode-label"), pill);
    assert.equal(pill.querySelector(".context-pill-context"), contextNode);
    assert.equal(pill.querySelector(".context-pill-spend"), spendNode);
    assert.equal(contextNode.textContent, "12K / 100K");
    assert.equal(spendNode.textContent, "$1.8");
    assert.equal(
      pill.style.getPropertyValue("--bridge-context-progress"),
      "12%",
    );
    assert.equal(x.root.querySelector(".route-switch"), routeButton);
    assert.equal(shadow.querySelector(".launcher"), launcher);
    x.client.state.selected = { route: "native", model: null, policy: null };
    x.client.state.revision++;
    await x.ui.refresh();
    assert.equal(launcher.classList.contains("is-shtabium-active"), false);
    assert.equal(pill.style.display, "none");
    assert.equal(x.anchor.querySelector("button")!.style.display, "");
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("Shtabium context pill pins its popup until outside dismissal", async () => {
  const x = setup(
    "selected-not-observed",
    "<button data-bridge-preview-model>Native model</button>",
  );
  try {
    x.client.state.engine_acknowledged = true;
    x.client.state.visible.context_tokens = 50000;
    x.client.state.visible.context_limit = 100000;
    await x.ui.refresh();
    const composer = x.anchor.querySelector(
      "[data-shtabium-bridge]",
    )!.shadowRoot!;
    const pill = composer.querySelector(
      ".shtabium-mode-label",
    )! as unknown as HTMLElement;
    pill.click();
    assert.equal(pill.getAttribute("aria-expanded"), "true");
    x.client.state.visible.context_tokens = 25000;
    x.client.state.revision++;
    await x.ui.refresh();
    assert.equal(pill.getAttribute("aria-expanded"), "true");
    assert.match(x.root.querySelector(".context-tooltip")!.textContent!, /25K/);
    await new Promise((resolve) => x.window.requestAnimationFrame(resolve));
    assert.equal(
      x.root.querySelector(".context-hover")!.classList.contains("is-visible"),
      true,
    );
    x.client.state.revision++;
    await x.ui.refresh();
    assert.equal(
      x.root.querySelector(".context-hover")!.classList.contains("is-visible"),
      true,
      "telemetry preserves visible pinned state",
    );
    assert.equal(
      x.root.querySelector(".context-hover")!.classList.contains("is-pinned"),
      true,
    );

    pill.dispatchEvent(new x.window.Event("pointerleave") as unknown as Event);
    pill.dispatchEvent(new x.window.Event("blur") as unknown as Event);
    const tip = x.root.querySelector<HTMLElement>(".context-tooltip")!;
    assert.equal(tip.isConnected, true);
    tip.dispatchEvent(
      new x.window.Event("pointerdown", {
        bubbles: true,
        composed: true,
      }) as unknown as Event,
    );
    assert.equal(pill.getAttribute("aria-expanded"), "true");
    x.window.document.body.dispatchEvent(
      new x.window.Event("pointerdown", { bubbles: true, composed: true }),
    );
    assert.equal(pill.getAttribute("aria-expanded"), "false");
    assert.equal(tip.isConnected, false);
    for (const key of ["Enter", " "]) {
      pill.dispatchEvent(
        new x.window.KeyboardEvent("keydown", {
          key,
          bubbles: true,
        }) as unknown as Event,
      );
      assert.equal(pill.getAttribute("aria-expanded"), "true");
      x.d.dispatchEvent(
        new x.window.KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
      );
      assert.equal(pill.getAttribute("aria-expanded"), "false");
    }
    const outside = x.d.createElement("button");
    x.d.body.append(outside);
    outside.addEventListener("pointerdown", (event) => event.stopPropagation());
    for (let attempt = 0; attempt < 2; attempt++) {
      pill.click();
      assert.equal(pill.getAttribute("aria-expanded"), "true");
      outside.dispatchEvent(
        new x.window.Event("pointerdown", { bubbles: true, composed: true }),
      );
      pill.dispatchEvent(new x.window.Event("focus") as unknown as Event);
      assert.equal(pill.getAttribute("aria-expanded"), "false");
      assert.equal(x.root.querySelector(".context-tooltip"), null);
    }
    pill.click();
    pill.click();
    assert.equal(pill.getAttribute("aria-expanded"), "false");
    pill.click();
    x.client.state.visible.thread_id = "different-chat";
    x.client.state.revision++;
    await x.ui.refresh();
    assert.equal(pill.getAttribute("aria-expanded"), "false");
  } finally {
    x.ui.dispose();
  }
});

test("composer infographic distinguishes unknown, zero, capacity and pending costs without inventing usage", async () => {
  const x = setup("selected-not-observed");
  try {
    await tick();
    const pill = x.anchor
      .querySelector("[data-shtabium-bridge]")!
      .shadowRoot!.querySelector(
        ".shtabium-mode-label",
      )! as unknown as HTMLElement;
    const text = (selector: string) =>
      pill.querySelector(selector)!.textContent;
    assert.equal(text(".context-pill-context"), "— / —");
    assert.equal(text(".context-pill-spend"), "—");
    assert.equal(pill.dataset.contextLevel, "unknown");
    x.client.state.visible.context_tokens = 0;
    x.client.state.visible.context_limit = 100000;
    x.client.state.usage.cost = {
      decimal: "0",
      currency: "USD",
      scale: 6,
      rounding: "half_even",
    };
    x.client.state.usage.state = "estimated";
    await x.ui.refresh();
    assert.equal(text(".context-pill-context"), "0 / 100K");
    assert.equal(text(".context-pill-spend"), "~$0");
    assert.equal(pill.dataset.contextLevel, "normal");
    x.client.state.visible.context_tokens = 85000;
    x.client.state.usage.cost.decimal = "0.000012";
    await x.ui.refresh();
    assert.equal(pill.dataset.contextLevel, "high");
    assert.equal(text(".context-pill-spend"), "~$0.000012");
    assert.match(
      pill.getAttribute("aria-description")!,
      /Estimated chat spend: \$0\.000012/,
    );
    x.client.state.visible.context_tokens = 101000;
    x.client.state.usage.state = "pending";
    await x.ui.refresh();
    assert.equal(text(".context-pill-context"), "101K / 100K");
    assert.equal(text(".context-pill-spend"), "~$0.000012");
    assert.equal(
      pill.style.getPropertyValue("--bridge-context-progress"),
      "100%",
    );
    assert.equal(pill.dataset.contextLevel, "critical");
    assert.match(pill.getAttribute("aria-description")!, /101% used.*pending/);
    pill.click();
    assert.equal(
      x.root.querySelector(".context-tooltip-state")!.textContent,
      "Pending",
    );
    assert.equal(
      x.root.querySelectorAll(".context-tooltip-section strong")[1]!
        .textContent,
      "~$0.000012",
    );
    pill.click();
    x.client.state.usage.cost = null;
    await x.ui.refresh();
    assert.equal(text(".context-pill-spend"), "Pending");
    pill.dispatchEvent(
      new x.window.PointerEvent("pointerleave") as unknown as Event,
    );
    x.client.state.visible.context_limit = null;
    x.client.state.usage.state = "unavailable";
    await x.ui.refresh();
    assert.equal(text(".context-pill-context"), "101K / —");
    assert.equal(text(".context-pill-spend"), "—");
    assert.equal(pill.dataset.contextLevel, "unknown");
    assert.equal(pill.tabIndex, 0);
    assert.equal(pill.hasAttribute("title"), false);
    pill.dispatchEvent(new x.window.Event("focus") as unknown as Event);
    await tick();
    assert.match(
      x.root.querySelector('[role="tooltip"]')!.textContent!,
      /capacity unavailable/,
    );
    x.ui.dispose();
    assert.equal(x.d.querySelector("[data-shtabium-bridge]"), null);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("composer infographic follows display currency for ledger USD or RUB and never mutates accounting", async () => {
  const x = setup("selected-not-observed");
  try {
    x.client.state.usage.cost = {
      decimal: "172",
      currency: "RUB",
      scale: 2,
      rounding: "half_even",
    };
    x.client.state.usage.state = "settled";
    x.client.state.usage.authority = "server_authoritative";
    await x.ui.refresh();
    const pill = x.anchor
      .querySelector("[data-shtabium-bridge]")!
      .shadowRoot!.querySelector(".shtabium-mode-label")!;
    const amount = () => pill.querySelector(".context-pill-spend")!.textContent;
    assert.equal(amount(), "$2");
    assert.match(pill.getAttribute("aria-description")!, /Display conversion/);
    x.root.querySelector<HTMLElement>(".currency-switch")!.click();
    assert.equal(amount(), "172 ₽");
    assert.equal(x.client.state.usage.cost.decimal, "172");
    assert.equal(x.client.state.usage.cost.currency, "RUB");
    x.client.state.usage.cost = {
      decimal: "1234567",
      currency: "USD",
      scale: 2,
      rounding: "half_even",
    };
    await x.ui.refresh();
    assert.equal(amount(), "106.17M ₽");
    assert.match(pill.getAttribute("aria-description")!, /106,172,762/);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("composer infographic clears previous chat values while awaiting another scoped snapshot", async () => {
  const x = setup("selected-not-observed");
  let release!: () => void;
  try {
    x.client.state.visible.context_tokens = 50000;
    x.client.state.visible.context_limit = 100000;
    x.client.state.usage.cost = {
      decimal: "9",
      currency: "USD",
      scale: 2,
      rounding: "half_even",
    };
    x.client.state.usage.state = "estimated";
    await x.ui.refresh();
    const pill = x.anchor
      .querySelector("[data-shtabium-bridge]")!
      .shadowRoot!.querySelector(".shtabium-mode-label")!;
    const next = { ...MOCK_CONTEXT, thread_id: "another-chat" };
    x.client.state.context = structuredClone(next);
    x.client.state.visible.thread_id = "another-chat";
    x.client.state.visible.context_tokens = 1500;
    x.client.state.usage.cost.decimal = "0.2";
    const snapshot = x.client.snapshot.bind(x.client);
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    x.client.snapshot = async (context) => {
      await gate;
      return snapshot(context);
    };
    const reading = x.ui.refresh(next);
    assert.equal(pill.querySelector(".context-pill-spend")!.textContent, "—");
    assert.equal(
      pill.querySelector(".context-pill-context")!.textContent,
      "— / —",
    );
    release();
    await reading;
    assert.equal(
      pill.querySelector(".context-pill-context")!.textContent,
      "1.5K / 100K",
    );
    assert.equal(
      pill.querySelector(".context-pill-spend")!.textContent,
      "~$0.2",
    );
    assert.equal(
      pill
        .querySelector(".context-pill-spend")!
        .classList.contains("is-changing"),
      false,
    );
  } finally {
    release?.();
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("partial recorded chat spend and tokens survive unavailable requests without inventing a complete total", async () => {
  const x = setup("selected-not-observed");
  try {
    await tick();
    x.client.state.engine_acknowledged = true;
    x.client.state.usage.cost = null;
    x.client.state.usage.state = "unavailable";
    x.client.state.usage.authority = "direct_estimate";
    x.client.state.metrics.chat_tokens = null;
    x.client.state.metrics.chat_known_tokens = 123456;
    x.client.state.metrics.chat_unknown_requests = 1;
    x.client.state.metrics.chat_known_cost = {
      decimal: "0.123456",
      currency: "USD",
      scale: 6,
      rounding: "half_even",
    };
    x.client.state.metrics.chat_unknown_cost_requests = 1;
    x.client.state.visible.context_tokens = 188918;
    await x.ui.refresh();
    const shadow = x.anchor.querySelector(
      "[data-shtabium-bridge]",
    )!.shadowRoot!;
    const pill = shadow.querySelector(".shtabium-mode-label")!;
    assert.equal(
      pill.querySelector(".context-pill-spend")!.textContent,
      "~$0.12+",
    );
    assert.match(
      pill.getAttribute("aria-description")!,
      /partial estimate.*0.123456.*1 request.*complete total is unknown/,
    );
    assert.match(
      x.root.querySelector(".chat-metrics")!.textContent!,
      /Tokens123.5K\+Spend~\$0.12\+/,
    );
    x.root.querySelector<HTMLButtonElement>(".currency-switch")!.click();
    assert.equal(
      pill.querySelector(".context-pill-spend")!.textContent,
      "~10.62 ₽+",
    );
    assert.equal(x.client.state.usage.cost, null);
    assert.equal(x.client.state.metrics.chat_tokens, null);
    x.client.state.usage.state = "pending";
    await x.ui.refresh();
    assert.equal(
      pill.querySelector(".context-pill-spend")!.textContent,
      "~10.62 ₽+",
    );
    x.client.state.usage.state = "unavailable";
    delete x.client.state.metrics.chat_known_cost;
    delete x.client.state.metrics.chat_known_tokens;
    await x.ui.refresh();
    assert.equal(pill.querySelector(".context-pill-spend")!.textContent, "—");
    assert.match(
      x.root.querySelector(".chat-metrics")!.textContent!,
      /Tokens—Spend—/,
    );
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("BYOK spend shows tiny and zero known subtotals while incomplete requests stay explicit", async () => {
  const x = setup("byok-connected", "", true);
  try {
    await tick();
    x.client.state.selected.route = "byok";
    x.client.state.engine_acknowledged = true;
    x.client.state.usage.cost = null;
    x.client.state.usage.state = "unavailable";
    x.client.state.usage.authority = "direct_estimate";
    x.client.state.metrics.byok_unknown_cost_requests = 1;
    x.client.state.metrics.chat_unknown_cost_requests = 1;
    const pill = x.anchor
      .querySelector("[data-shtabium-bridge]")!
      .shadowRoot!.querySelector(".shtabium-mode-label")!;
    const spend = () => x.root.querySelector(".balance-action strong");
    for (const [decimal, expected] of [
      ["0.000001", "$0.000001"],
      ["0", "$0"],
    ]) {
      const cost = {
        decimal,
        currency: "USD",
        scale: 6,
        rounding: "half_even" as const,
      };
      x.client.state.metrics.byok_total_spent = cost;
      x.client.state.metrics.chat_known_cost = cost;
      await x.ui.refresh();
      assert.equal(spend()!.textContent, `${expected}+`);
      assert.match(
        x.root
          .querySelector(".balance-action")!
          .getAttribute("aria-description")!,
        /partial estimate.*1 request.*complete total is unknown/i,
      );
      assert.match(
        x.root.querySelector(".chat-metrics")!.textContent!,
        /Spend~\$[\d.]+\+/,
      );
      assert.equal(
        pill.querySelector(".context-pill-spend")!.textContent,
        `~${expected}+`,
      );
    }
    x.client.state.metrics.byok_unknown_cost_requests = 0;
    x.client.state.metrics.chat_unknown_cost_requests = 0;
    x.client.state.usage.cost = x.client.state.metrics.chat_known_cost!;
    x.client.state.usage.state = "estimated";
    await x.ui.refresh();
    assert.equal(spend()!.textContent, "$0");
    assert.equal(pill.querySelector(".context-pill-spend")!.textContent, "~$0");
    delete x.client.state.metrics.byok_total_spent;
    delete x.client.state.metrics.chat_known_cost;
    x.client.state.metrics.byok_unknown_cost_requests = 1;
    x.client.state.metrics.chat_unknown_cost_requests = 1;
    x.client.state.usage.cost = null;
    x.client.state.usage.state = "unavailable";
    await x.ui.refresh();
    assert.equal(spend()!.textContent, "—");
    assert.match(x.root.querySelector(".chat-metrics")!.textContent!, /Spend—/);
    assert.equal(pill.querySelector(".context-pill-spend")!.textContent, "—");
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("BYOK never renders the managed development endpoint notice", async () => {
  const x = setup("byok-connected", "", true);
  try {
    x.client.state.connection_profile = "byok";
    x.client.state.selected.route = "development";
    await x.ui.refresh();
    assert.doesNotMatch(
      x.root.textContent!,
      /Shtabium API|Hosted channels are unavailable|Costs are estimated/i,
    );
    assert.equal(x.root.querySelector(".shtabium-api-field"), null);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("BYOK without a Shtabium session has no logout action", async () => {
  const x = setup();
  try {
    x.client.state.account = "signed_out";
    x.client.state.selected.route = "byok";
    x.client.state.connection_profile = "byok";
    await x.ui.refresh();
    click(x.root, "Settings");
    assert.equal(
      Array.from(x.root.querySelectorAll("button")).some(
        (item) => item.textContent === "Log out",
      ),
      false,
    );
    assert.match(x.root.textContent!, /Sign in to Shtabium/);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("switching the connection profile from BYOK signs the current chat into Shtabium", async () => {
  const x = setup("byok-connected");
  try {
    x.client.state.selected = { route: "byok", model: null, policy: null };
    x.client.state.connection_profile = "byok";
    x.client.state.account = "ready";
    await x.ui.refresh();
    const commands: string[] = [];
    const original = x.client.invoke.bind(x.client);
    x.client.invoke = async (request) => {
      commands.push(request.command.command);
      return original(request);
    };
    click(x.root, "Settings");
    click(x.root, "Shtabium");
    await tick();
    await tick();
    assert.deepEqual(commands.slice(0, 3), [
      "profile_set",
      "route_prepare",
      "route_commit",
    ]);
    assert.equal(x.client.state.selected.route, "shtabium");
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("switching from Shtabium to BYOK prepares the route after the profile commit", async () => {
  const x = setup("byok-connected");
  try {
    x.client.state.account = "ready";
    x.client.state.connection_profile = "shtabium";
    x.client.state.byok!.profile = "shtabium";
    x.client.state.selected = {
      route: "shtabium",
      model: null,
      policy: null,
    };
    await x.ui.refresh();
    const commands: string[] = [];
    const original = x.client.invoke.bind(x.client);
    x.client.invoke = async (request) => {
      commands.push(request.command.command);
      return original(request);
    };
    click(x.root, "Settings");
    click(x.root, "BYOK");
    await tick();
    await tick();
    assert.deepEqual(commands.slice(0, 3), [
      "profile_set",
      "route_prepare",
      "route_commit",
    ]);
    assert.equal(x.client.state.selected.route, "byok");
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("settings saves the connection profile when native route switching is unavailable", async () => {
  const x = setup("byok-connected");
  try {
    x.client.nativeRouteAvailable = false;
    x.client.state.connection_profile = "shtabium";
    x.client.state.byok!.profile = "shtabium";
    x.client.state.selected = { route: "native", model: null, policy: null };
    await x.ui.refresh();
    const commands: string[] = [];
    const original = x.client.invoke.bind(x.client);
    x.client.invoke = async (request) => {
      commands.push(request.command.command);
      return original(request);
    };
    click(x.root, "Settings");
    assert.match(
      x.root.querySelector(".settings-connection")!.textContent!,
      /Native routing is unavailable/,
    );
    click(x.root, "BYOK");
    await tick();
    await tick();
    assert.equal(x.client.state.connection_profile, "byok");
    assert.equal(x.client.state.selected.route, "native");
    assert.deepEqual(commands, ["profile_set"]);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("BYOK connection profile switch is not gated by model availability", async () => {
  const x = setup("byok-connected");
  try {
    x.client.state.selected = { route: "native", model: null, policy: null };
    x.client.state.connection_profile = "shtabium";
    x.client.state.byok!.providers = [];
    await x.ui.refresh();
    click(x.root, "Settings");
    click(x.root, "BYOK");
    await tick();
    assert.equal(x.client.state.byok!.profile, "byok");
    assert.doesNotMatch(x.root.textContent!, /Add an enabled BYOK model/);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("Shtabium profile remains selectable while the hosted catalog is unavailable", async () => {
  const x = setup("byok-connected", "", true);
  try {
    x.client.state.account = "ready";
    x.client.state.connection_profile = "byok";
    x.client.state.selected = { route: "native", model: null, policy: null };
    delete x.client.state.hosted_catalog;
    await x.ui.refresh();
    click(x.root, "Settings");
    click(x.root, "Shtabium");
    await tick();
    await tick();
    assert.equal(x.client.state.connection_profile, "shtabium");
    assert.doesNotMatch(x.root.textContent!, /models are still loading/i);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("injected session management requests Keycloak sessions without signing out", async () => {
  const x = setup();
  try {
    x.client.state.demo_mode = false;
    x.client.state.account = "ready";
    await x.ui.refresh();
    const commands: string[] = [];
    const original = x.client.invoke.bind(x.client);
    x.client.invoke = async (request) => {
      commands.push(request.command.command);
      return original(request);
    };
    click(x.root, "Settings");
    const account = x.root.querySelector<HTMLElement>(".settings-account")!;
    assert.equal(
      account.querySelectorAll(".settings-account-actions > button").length,
      2,
    );
    assert.equal(
      account.textContent?.includes("End sessions on other devices"),
      false,
    );
    click(x.root, "Manage sessions…");
    await tick();
    assert.equal(
      commands.filter((c) => c === "auth_manage_sessions").length,
      1,
    );
    assert.equal(commands.includes("auth_sign_out"), false);
    assert.equal(x.client.state.account, "ready");
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("rejected injected logout restores the retained account action instead of freezing Signing out", async () => {
  const x = setup();
  try {
    await tick();
    const original = x.client.invoke.bind(x.client);
    x.client.invoke = async (request) => {
      if (request.command.command === "auth_sign_out")
        throw Error("Invalid or unsupported request");
      return original(request);
    };
    click(x.root, "Settings");
    const logout = click(x.root, "Log out");
    await tick();
    assert.equal(logout.isConnected, true);
    assert.equal(logout.disabled, false);
    assert.equal(logout.textContent, "Log out");
    assert.equal(logout.hasAttribute("aria-busy"), false);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("lost logout replies reconcile the original operation without sending logout again", async () => {
  const x = setup();
  try {
    await tick();
    const original = x.client.invoke.bind(x.client);
    let captured: Parameters<typeof original>[0] | null = null;
    const commands: string[] = [];
    x.client.invoke = async (request) => {
      commands.push(request.command.command);
      if (request.command.command === "auth_sign_out") {
        captured = request;
        throw Error("reply lost");
      }
      if (request.command.command === "operation_get" && captured) {
        assert.equal(
          request.command.payload.operation_id,
          captured.operation_id,
        );
        return original(captured);
      }
      return original(request);
    };
    click(x.root, "Settings");
    click(x.root, "Log out");
    await tick();
    click(x.root, "Check sign-out");
    await tick();
    assert.equal(commands.filter((c) => c === "auth_sign_out").length, 1);
    assert.equal(commands.filter((c) => c === "operation_get").length, 1);
    assert.equal(x.d.querySelector("[data-shtabium-bridge]"), null);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("pending switch stays with its chat and Logout bypasses it, detaches UI and clears the preview account", async () => {
  const x = setup();
  try {
    await tick();
    const original = x.client.invoke.bind(x.client);
    const commands: string[] = [];
    let switchId = "";
    const lookupIds: string[] = [];
    x.client.invoke = async (request) => {
      commands.push(request.command.command);
      if (request.command.command === "route_prepare")
        switchId = request.operation_id;
      if (request.command.command === "operation_get")
        lookupIds.push(request.command.payload.operation_id);
      if (["route_prepare", "operation_get"].includes(request.command.command))
        throw Error("transport unavailable");
      return original(request);
    };
    click(x.root, "Switch to Shtabium");
    await tick();
    assert.equal(
      x.root.querySelector(".route-switch")!.textContent,
      "Checking switch…",
    );
    x.client.state.visible.thread_id = "other-saved-chat";
    await x.ui.refresh();
    assert.equal(
      x.root.querySelector<HTMLButtonElement>(".route-switch")!.disabled,
      false,
    );
    assert.equal(
      x.root.querySelector(".route-switch")!.textContent,
      "Switch to Shtabium",
    );
    x.client.state.context = {
      ...x.client.state.context,
      session_id: "restored-saved-chat-session",
    };
    x.client.state.visible.thread_id = "mock-thread";
    await x.ui.refresh(x.client.state.context);
    assert.equal(
      x.root.querySelector(".route-switch")!.textContent,
      "Checking switch…",
    );
    for (let attempt = 0; attempt < 20 && lookupIds.length < 2; attempt++)
      await new Promise((resolve) => setTimeout(resolve, 25));
    assert.ok(lookupIds.length >= 2, "returning resumes receipt lookup");
    assert.ok(lookupIds.every((id) => id === switchId));
    const launcher = x.anchor
      .querySelector("[data-shtabium-bridge]")!
      .shadowRoot!.querySelector(".launcher")! as unknown as HTMLButtonElement;
    launcher.click();
    click(x.root, "Settings");
    assert.doesNotMatch(
      x.root.textContent!,
      /Recovery and diagnostics|Restore Original Codex|Preview support export/,
    );
    click(x.root, "Log out");
    await tick();
    assert.equal(x.client.state.account, "signed_out");
    assert.equal(x.d.querySelector("[data-shtabium-bridge]"), null);
    assert.equal(x.d.querySelector("[data-shtabium-bridge-panel]"), null);
    assert.equal(commands.filter((c) => c === "auth_sign_out").length, 1);
    assert.equal(commands.filter((c) => c === "route_prepare").length, 1);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("a proven revision rejection refreshes once automatically while a lost retry reply keeps its own ID", async () => {
  const x = setup();
  try {
    await tick();
    x.client.state.visible = {
      thread_id: null,
      composer_id: "revision-race",
      context_tokens: null,
      context_limit: null,
    };
    await x.ui.refresh();
    const original = x.client.invoke.bind(x.client);
    const attempts: { id: string; revision: number }[] = [];
    let retryId = "";
    const lookups: string[] = [];
    x.client.invoke = async (request) => {
      if (request.command.command === "operation_get")
        lookups.push(request.command.payload.operation_id);
      if (request.command.command === "route_prepare") {
        attempts.push({
          id: request.operation_id,
          revision: request.expected_revision,
        });
        if (attempts.length === 1) {
          x.client.state.revision++;
          return {
            api_version: 1,
            operation_id: request.operation_id,
            context: request.context,
            revision: x.client.state.revision,
            state: "failed",
            error: {
              code: "REVISION_CONFLICT",
              message: "Changed",
              retryable: true,
              recovery: ["refresh_context"],
            },
            snapshot: structuredClone(x.client.state),
            preview: null,
            checkout_id: null,
            payment: null,
          };
        }
        retryId = request.operation_id;
        await original(request);
        throw Error("lost successful retry reply");
      }
      return original(request);
    };
    click(x.root, "Switch to Shtabium");
    await tick();
    assert.equal(attempts.length, 2);
    assert.notEqual(attempts[0].id, attempts[1].id);
    assert.equal(attempts[1].revision, attempts[0].revision + 1);
    assert.deepEqual(lookups, [retryId]);
    assert.equal(x.client.state.selected.route, "shtabium");
    assert.doesNotMatch(
      x.root.textContent!,
      /Resume switch|Check existing operation/,
    );
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("lost fresh preparation finishes automatically after the popup closes", async () => {
  const x = setup();
  try {
    await tick();
    x.client.state.visible = {
      thread_id: null,
      composer_id: "closed-prepare",
      context_tokens: null,
      context_limit: null,
    };
    await x.ui.refresh();
    const original = x.client.invoke.bind(x.client);
    let lookups = 0,
      commits = 0;
    x.client.invoke = async (request) => {
      if (request.command.command === "operation_get" && ++lookups === 1)
        throw Error("read unavailable");
      if (request.command.command === "route_commit") commits++;
      const result = await original(request);
      if (request.command.command === "route_prepare")
        throw Error("reply lost");
      return result;
    };
    click(x.root, "Switch to Shtabium");
    await tick();
    const launcher = x.anchor
      .querySelector("[data-shtabium-bridge]")!
      .shadowRoot!.querySelector(".launcher")! as unknown as HTMLButtonElement;
    launcher.click();
    for (let i = 0; i < 20 && commits === 0; i++)
      await new Promise((r) => setTimeout(r, 100));
    await tick();
    assert.equal(commits, 1);
    assert.equal(x.client.state.selected.route, "shtabium");
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("development appearance handoff leaves chat revision and event stream unchanged", async () => {
  const client = new DevelopmentClient();
  const events: BridgeEvent[] = [];
  const unsubscribe = client.subscribe((event) => events.push(event));
  const before = await client.snapshot(MOCK_CONTEXT);
  const request = {
    api_version: 1 as const,
    operation_id: "appearance-isolated",
    context: MOCK_CONTEXT,
    expected_revision: before.revision,
    command: {
      command: "appearance_set" as const,
      payload: { preference: "auto", resolved: "light" },
    },
  };
  const result = await client.invoke(request);
  assert.equal(result.state, "committed");
  assert.equal(result.revision, before.revision);
  assert.deepEqual(result.snapshot, before);
  assert.deepEqual(await client.invoke(request), result);
  assert.deepEqual(events, []);
  unsubscribe();
  client.dispose();
});

test("Invite & Earn copies the full link, refreshes QR and applies duplicate deliveries once", async () => {
  const x = setup();
  try {
    await tick();
    const controls = Array.from(x.root.querySelectorAll(".morph-button")).map(
      (node) => node.getAttribute("aria-label"),
    );
    assert.deepEqual(controls, [
      "Settings",
      "Top up",
      "Invite & Earn",
      "Support",
    ]);
    click(x.root, "Invite & Earn");
    await tick();
    const box = () => x.root.querySelector<HTMLElement>(".referral-view")!;
    assert.equal(
      x.root.querySelector('[aria-current="page"]')?.getAttribute("aria-label"),
      "Invite & Earn",
    );
    assert.doesNotMatch(
      box().textContent!,
      /Development preview|Pending|Withdraw|Transfer/,
    );
    assert.match(box().textContent!, /\$42.50/);
    const copied: string[] = [];
    x.window.navigator.clipboard.writeText = async (value: string) => {
      copied.push(value);
    };
    const link = x.root.querySelector<HTMLInputElement>(
      '[aria-label="Your referral link"]',
    )!.value;
    click(x.root, "Copy link");
    await tick();
    assert.deepEqual(copied, [link]);
    assert.ok(
      Array.from(box().querySelectorAll("button")).some(
        (b) => b.textContent === "Copied",
      ),
    );
    const qr = box().querySelector("img")!.src;
    const rotated =
      "https://shtabium.com/invite/new-link?code=" + "a".repeat(180);
    x.client.referrals.setLink(rotated);
    assert.equal(box().querySelector("input")!.value, rotated);
    assert.notEqual(box().querySelector("img")!.src, qr);
    const payment = {
      id: "confirmed-20",
      referralId: "Member 8F2A",
      paidCents: 2000,
      source: "payment" as const,
      paymentConfirmed: true,
      walletCredited: true,
    };
    assert.equal(x.client.referrals.creditTopUp(payment), true);
    assert.equal(x.client.referrals.creditTopUp(payment), false);
    assert.match(box().textContent!, /\$47.50/);
    assert.match(box().textContent!, /4 \/ 7 top-ups/);
    click(x.root, "Back");
    x.root
      .querySelector<HTMLButtonElement>('[aria-label="Open notifications"]')!
      .click();
    const rows = Array.from(
      x.root.querySelectorAll<HTMLButtonElement>(".notification-item"),
    ).filter((row) =>
      row.textContent?.includes("You earned $5.00 from a referral’s top-up."),
    );
    assert.equal(rows.length, 1);
    rows[0].click();
    assert.ok(box());
    assert.match(box().textContent!, /\$47.50/);
    click(x.root, "Back");
    x.root
      .querySelector<HTMLElement>('[aria-label="Display currency"]')!
      .click();
    click(x.root, "Invite & Earn");
    await tick();
    assert.match(box().textContent!, /4,085.00/);
    assert.equal((await x.client.referrals.load()).balanceCents, 4750);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("referral error has Retry and no fabricated zero; empty and signed-out states are distinct", async () => {
  const x = setup();
  try {
    await tick();
    x.client.referrals.scenario = "error";
    click(x.root, "Invite & Earn");
    assert.doesNotMatch(
      x.root.querySelector(".referral-view")!.textContent!,
      /Loading/,
    );
    await tick();
    assert.match(
      x.root.querySelector(".referral-view")!.textContent!,
      /Couldn’t load/,
    );
    assert.equal(x.root.querySelector(".referral-balance"), null);
    x.client.referrals.scenario = "ready";
    click(x.root, "Retry");
    await tick();
    assert.ok(x.root.querySelector(".referral-balance"));
    click(x.root, "Back");
    x.client.state.account = "signed_out";
    x.client.state.revision++;
    await x.ui.refresh();
    click(x.root, "Invite & Earn");
    assert.match(
      x.root.querySelector(".referral-view")!.textContent!,
      /Sign in/,
    );
    assert.equal(x.root.querySelector(".referral-balance"), null);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("signed-out referral copy refreshes from Core and displays plain text", async () => {
  const x = setup("ready", "", true);
  let copy: string | null = "<b>New referral terms</b>";
  Object.defineProperty(x.client, "support", {
    value: async (request: SupportRequest): Promise<SupportReply> => {
      assert.equal(request.action.action, "referral_copy");
      assert.equal(request.customer_id, "public");
      if (copy === null) throw Error("Core unavailable");
      return {
        customer_id: request.customer_id,
        request_id: request.request_id,
        result: {
          kind: "referral_copy",
          value: { description: { en: copy }, rules: {} },
        },
      };
    },
  });
  try {
    x.client.state.account = "signed_out";
    await x.ui.refresh();
    const description = () => x.root.querySelector(".referral-description")!;
    click(x.root, "Invite & Earn");
    assert.equal(description().textContent, "");
    await tick();
    assert.equal(description().textContent, copy);
    assert.equal(description().querySelector("b"), null);
    assert.equal(x.root.querySelector(".referral-balance"), null);
    click(x.root, "Back");
    copy = "Revised terms";
    click(x.root, "Invite & Earn");
    await tick();
    assert.equal(description().textContent, copy);
    click(x.root, "Back");
    copy = null;
    click(x.root, "Invite & Earn");
    await tick();
    assert.equal(description().textContent, "");
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("late referral replies do not reopen a dismissed view or overwrite newer subscription data", async () => {
  const x = setup();
  try {
    await tick();
    const original = x.client.referrals.load.bind(x.client.referrals);
    const old = await original();
    let finish!: (value: typeof old) => void;
    x.client.referrals.load = () =>
      new Promise((resolve) => {
        finish = resolve;
      });
    click(x.root, "Invite & Earn");
    x.client.referrals.setLink("https://shtabium.com/invite/updated");
    finish(old);
    await tick();
    assert.equal(
      x.root.querySelector<HTMLInputElement>(".referral-link-row input")!.value,
      "https://shtabium.com/invite/updated",
    );
    click(x.root, "Back");
    click(x.root, "Invite & Earn");
    click(x.root, "Support");
    finish(old);
    await tick();
    assert.equal(
      x.root.querySelector(".overlay")?.getAttribute("data-view"),
      "Support",
    );
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("empty referrals show an invitation prompt and a successful zero balance", async () => {
  const x = setup("referrals-empty");
  try {
    await tick();
    click(x.root, "Invite & Earn");
    await tick();
    assert.match(
      x.root.querySelector(".referral-view")!.textContent!,
      /No referrals yet/,
    );
    assert.match(
      x.root.querySelector(".referral-balance")!.textContent!,
      /\$0.00/,
    );
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("explicit demo AccessPending session can load referrals, retain data and receive fixture rewards without hosted readiness", async () => {
  const x = setup();
  try {
    await tick();
    // Local password/credit fixtures require explicit demo mode.
    assert.equal(x.client.developmentMode, true);
    x.client.state.development_mode = true;
    x.client.state.account = "access_pending";
    x.client.state.revision++;
    await x.ui.refresh();
    click(x.root, "Invite & Earn");
    await tick();
    assert.ok(x.root.querySelector('[aria-label="Your referral link"]'));
    assert.match(
      x.root.querySelector(".referral-balance")!.textContent!,
      /\$42.50/,
    );
    assert.doesNotMatch(
      x.root.querySelector(".referral-view")!.textContent!,
      /Sign in/,
    );
    await x.ui.refresh();
    assert.ok(
      x.root.querySelector(".referral-balance"),
      "ordinary refresh retains authenticated fixture data",
    );
    assert.equal(
      x.client.referrals.creditTopUp({
        id: "local-session-payment",
        referralId: "Member 8F2A",
        paidCents: 2000,
        source: "payment",
        paymentConfirmed: true,
        walletCredited: true,
      }),
      true,
    );
    assert.match(
      x.root.querySelector(".referral-balance")!.textContent!,
      /\$47.50/,
    );
    assert.equal(
      x.client.state.account,
      "access_pending",
      "no fabricated hosted readiness",
    );
    x.client.state.account = "expired";
    x.client.state.revision++;
    await x.ui.refresh();
    assert.equal(x.root.querySelector(".referral-balance"), null);
    assert.match(
      x.root.querySelector(".referral-view")!.textContent!,
      /Sign in/,
    );
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("Invite & Earn reuses Settings expansion and clears expansion on navigation", async () => {
  const x = setup();
  try {
    await tick();
    click(x.root, "Invite & Earn");
    await tick();
    const overlay = x.root.querySelector<HTMLElement>(".overlay")!;
    const expand = x.root.querySelector<HTMLButtonElement>(
      '[aria-label="Expand Invite & Earn"]',
    )!;
    assert.ok(overlay.classList.contains("settings-mode"));
    expand.click();
    assert.equal(expand.getAttribute("aria-expanded"), "true");
    assert.ok(overlay.classList.contains("settings-fullscreen"));
    assert.equal(expand.getAttribute("aria-label"), "Collapse Invite & Earn");
    expand.click();
    assert.equal(expand.getAttribute("aria-expanded"), "false");
    expand.click();
    click(x.root, "Top up");
    assert.equal(!!x.root.querySelector(".settings-fullscreen"), false);
    click(x.root, "Invite & Earn");
    assert.equal(
      x.root
        .querySelector('[aria-label="Expand Invite & Earn"]')
        ?.getAttribute("aria-expanded"),
      "false",
    );
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("sidebar expansion hugs content below the trigger before using the upper viewport", async () => {
  const x = setup("ready", "", false, false);
  try {
    Object.defineProperty(x.window, "visualViewport", {
      value: Object.assign(new x.window.EventTarget(), {
        offsetTop: 40,
        offsetLeft: 0,
        height: 800,
      }),
    });
    const rail = x.d.createElement("nav");
    rail.setAttribute("data-app-navigation-rail", "true");
    x.d.body.prepend(rail);
    await tick();
    const entry = rail.querySelector(
      "[data-shtabium-bridge-navigation]",
    ) as unknown as HTMLElement;
    entry.getBoundingClientRect = () =>
      new x.window.DOMRect(0, 200, 40, 40) as DOMRect;
    entry.shadowRoot!.querySelector("button")!.click();
    await tick();
    click(x.root, "Settings");
    const popup = x.root.querySelector<HTMLElement>(".popup")!;
    const overlay = x.root.querySelector<HTMLElement>(".overlay")!;
    const scroll = overlay.querySelector<HTMLElement>(".settings-content")!;
    const expand = overlay.querySelector<HTMLButtonElement>(
      ".settings-fullscreen-button",
    )!;
    const height = () =>
      Number.parseFloat(
        popup.style.getPropertyValue("--bridge-expanded-height"),
      );
    const top = () => Number.parseFloat(popup.style.top);
    const sizeContent = (height: number) => {
      Object.defineProperty(scroll, "scrollHeight", {
        value: height,
        configurable: true,
      });
      x.window.dispatchEvent(new x.window.Event("resize"));
      return Number(overlay.dataset.expandedContentHeight);
    };

    const short = sizeContent(520);
    assert.equal(expand.getAttribute("aria-hidden"), "false");
    expand.click();
    assert.equal(height(), short);
    assert.equal(top(), 200);
    assert.ok(top() + height() < 832);

    const tall = sizeContent(680);
    assert.equal(height(), tall);
    assert.ok(top() < 200 && top() > 48);
    assert.equal(top() + height(), 832);

    sizeContent(950);
    assert.equal(height(), 784);
    assert.equal(top(), 48);
    assert.equal(top() + height(), 832);

    expand.click();
    assert.equal(top(), 200);
    assert.ok(height() <= 632);
  } finally {
    x.ui.dispose();
    await x.window.happyDOM.abort();
  }
});

test("hosted route discounts are model-scoped, providers have artwork, and model recency survives remount", async () => {
  const x = setup("ready", "", true);
  const entry = (id: string, multiplier: string) => ({
    id,
    protocols: ["openai-response"],
    parameters: [],
    contextLimit: null,
    outputLimit: null,
    limitations: [],
    price: {
      state: "known",
      currency: "USD",
      unit: "per_million_tokens",
      billingModel: id,
      groupMultiplier: multiplier,
      components: { input: "1", output: "5", cached_input: "0.1" },
      conditions: [],
      limitations: [],
    },
  });
  x.client.state.catalog = [];
  x.client.state.hosted_catalog = {
    accessId: "owned",
    customerId: "owner",
    revision: 1,
    usable: true,
    restriction: null,
    accessRevision: "a".repeat(64),
    catalogRevision: "b".repeat(64),
    observedAt: new Date().toISOString(),
    // Expired discovery freshness must not blank any picker during refresh.
    validUntil: new Date(Date.now() - 60000).toISOString(),
    limitations: [],
    routes: [
      {
        id: "group:official",
        displayName: "Official",
        description: "Reference",
        models: [
          entry("gpt-6-astra", "1"),
          entry("gpt-6.1-sol", "1"),
          entry("gpt-6-next", "1"),
          entry("grok-4.7", "1"),
        ],
      },
      {
        id: "half",
        displayName: "Half",
        description: "Half price",
        models: [entry("gpt-6-astra", "0.5"), entry("gpt-6.1-sol", "0.1")],
      },
      {
        id: "lowest",
        displayName: "Lowest",
        description: "Best discount",
        models: [entry("gpt-6-astra", "0.2"), entry("gpt-6.1-sol", "0.8")],
      },
      {
        id: "unknown",
        displayName: "Unknown",
        description: "Unknown multiplier",
        models: [entry("gpt-6-astra", "unknown")],
      },
    ],
  };
  const options = (label: string) =>
    Array.from(
      x.root.querySelectorAll<HTMLElement>(
        `.picker-menu[aria-label="${label}"] [role=option]`,
      ),
    );
  let remounted: ReturnType<typeof mountBridgeUI> | undefined;
  try {
    await x.ui.refresh();
    assert.deepEqual(
      options("Route").map((o) => o.dataset.value),
      ["lowest", "half", "unknown", "group:official"],
    );
    assert.match(options("Route")[0].textContent!, /−80%/);
    const catalog = x.client.state.hosted_catalog!;
    catalog.routes.push({
      id: "free",
      displayName: "Free",
      description: "Configured zero multiplier",
      models: [entry("gpt-6-astra", "0")],
    });
    await x.ui.refresh();
    assert.equal(options("Route")[0].dataset.value, "free");
    assert.match(options("Route")[0].textContent!, /−100%/);
    catalog.routes.unshift(
      {
        id: "claude-code",
        displayName: "Claude · Code",
        description: "",
        models: [
          entry("claude-haiku-5-5", "0.1"),
          entry("claude-fable-5-1", "0.6"),
        ],
      },
      {
        id: "claude-official",
        displayName: "Claude · Official",
        description: "",
        models: [entry("claude-fable-5-1", "0.4")],
      },
      {
        id: "group:R1BUIMK3IENvZGV4",
        displayName: "GPT · Codex",
        description: "",
        models: [entry("gpt-6.2-sol", "0.7")],
      },
    );
    catalog.routes
      .find((route) => route.id === "lowest")!
      .models.push(entry("gpt-6.2-sol", "0.2"));
    await x.ui.refresh();
    const picked = (label: string) =>
      options(label).find(
        (option) => option.getAttribute("aria-selected") === "true",
      )?.dataset.value;
    assert.equal(picked("Provider"), "openai");
    assert.equal(picked("Model"), "gpt-6.2-sol");
    assert.equal(picked("Route"), "group:R1BUIMK3IENvZGV4");
    options("Provider")
      .find((option) => option.dataset.value === "anthropic")!
      .click();
    assert.equal(picked("Model"), "claude-fable-5-1");
    assert.equal(picked("Route"), "claude-official");
    options("Provider")
      .find((option) => option.dataset.value === "openai")!
      .click();
    assert.equal(picked("Model"), "gpt-6.2-sol");
    assert.equal(picked("Route"), "lowest");
    for (const option of options("Provider"))
      assert.ok(option.querySelector("[data-provider-logo]"));
    options("Model")
      .find((o) => o.dataset.value === "gpt-6.1-sol")!
      .click();
    assert.equal(options("Model")[0].dataset.value, "gpt-6.1-sol");
    assert.deepEqual(
      options("Route").map((o) => o.dataset.value),
      ["half", "lowest", "group:official"],
    );
    options("Model")
      .find((o) => o.dataset.value === "gpt-6-next")!
      .click();
    assert.deepEqual(
      options("Model")
        .slice(0, 2)
        .map((o) => o.dataset.value),
      ["gpt-6-next", "gpt-6.1-sol"],
    );
    x.ui.dispose();
    remounted = mountBridgeUI(
      x.anchor as unknown as Element,
      x.client,
      MOCK_CONTEXT,
    );
    await tick();
    (
      x.anchor
        .querySelector("[data-shtabium-bridge]")!
        .shadowRoot!.querySelector(".launcher") as unknown as HTMLButtonElement
    ).click();
    const root = x.d.querySelector("[data-shtabium-bridge-panel]")!
      .shadowRoot! as unknown as ShadowRoot;
    assert.deepEqual(
      Array.from(
        root.querySelectorAll<HTMLElement>(
          '.picker-menu[aria-label="Model"] [role=option]',
        ),
      )
        .slice(0, 2)
        .map((o) => o.dataset.value),
      ["gpt-6-next", "gpt-6.1-sol"],
    );
  } finally {
    (remounted ?? x.ui).dispose();
    x.window.happyDOM.abort();
  }
});

test("notification observations preserve the connected reading pane and support action opens only the chat", async () => {
  const x = setup("ready", "", true);
  const feed = (x.client.state.hosted_feed = {
    customerId: "owner",
    lastSequence: "1",
    moreNotices: false,
    moreNews: false,
    observedAt: new Date().toISOString(),
    stale: false,
    newsStale: false,
    notices: [
      {
        id: "support-receipt",
        sequence: "1",
        noticeType: "support.reply",
        sourceOutcome: "received",
        createdAt: new Date().toISOString(),
        readAt: null,
      },
    ],
    news: [],
  });
  try {
    await x.ui.refresh();
    x.root.querySelector<HTMLButtonElement>(".notification-button")!.click();
    x.root.querySelector<HTMLButtonElement>(".notification-item")!.click();
    await tick();
    await tick();
    const pane = x.root.querySelector<HTMLElement>(".notifications-panel")!;
    const body = pane.closest(".menu-body")!;
    const detail = pane.querySelector<HTMLElement>(".notification-detail")!;
    detail.scrollTop = 90;
    const removals: Node[] = [];
    const observer = new x.window.MutationObserver((records) => {
      for (const record of records)
        removals.push(
          ...(Array.from(record.removedNodes) as unknown as Node[]),
        );
    });
    observer.observe(x.root as never, { childList: true, subtree: true });
    feed.observedAt = new Date(Date.now() + 1000).toISOString();
    x.client.state.hosted_feed!.stale = true;
    await x.ui.refresh();
    await tick();
    assert.equal(x.root.querySelector(".notifications-panel"), pane);
    assert.equal(pane.querySelector(".notification-detail"), detail);
    assert.equal(detail.scrollTop, 90);
    assert.ok(
      !removals.some(
        (node) => node === pane || node === body || node.contains(pane),
      ),
    );
    // An item leaving the bounded feed must not close the item being read.
    feed.notices = [];
    await x.ui.refresh();
    assert.equal(x.root.querySelector(".notification-detail"), detail);
    observer.disconnect();
    const action = Array.from(
      detail.querySelectorAll<HTMLButtonElement>("button"),
    ).find((b) => b.textContent === "Open support chat")!;
    assert.ok(action.closest(".notification-actions"));
    action.click();
    assert.equal(x.root.querySelector(".notifications-panel"), null);
    assert.ok(
      x.root.querySelector('.overlay[data-view="Support"] .support-chat-view'),
    );
    assert.ok(x.root.querySelector(".support-composer"));
    assert.equal(x.root.querySelector(".notification-detail-open"), null);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("hosted settings distinguish missing configuration, restore server controls and use owned range hints", async () => {
  const x = setup("ready", "", true);
  const profiles = JSON.parse(
    readFileSync(
      new URL("./fixtures/hosted-model-profiles.json", import.meta.url),
      "utf8",
    ),
  ) as { models: Record<string, { parameters: HostedModel["parameters"] }> };
  x.client.state.catalog = [];
  x.client.state.hosted_catalog = {
    accessId: "access",
    customerId: "owner",
    revision: 1,
    usable: true,
    restriction: null,
    accessRevision: "a".repeat(64),
    catalogRevision: "b".repeat(64),
    observedAt: new Date().toISOString(),
    validUntil: new Date(Date.now() + 60000).toISOString(),
    limitations: [],
    routes: [
      {
        id: "route",
        displayName: "Official",
        description: "Reference",
        models: [
          {
            id: "gpt-6.1-sol",
            protocols: ["openai-response"],
            parameters: [],
            contextLimit: null,
            outputLimit: null,
            limitations: ["parameter_metadata_not_configured"],
            price: {
              state: "conditional",
              currency: "USD",
              unit: "expression",
              billingModel: "gpt-6.1-sol",
              groupMultiplier: "1",
              components: {},
              expression:
                'len <= 200000 ? tier("standard", p * 1 + c * 5) : tier("long", p * 2 + c * 10)',
              expressionSemantics: "newapi_token_expression_v1",
              conditions: [],
              limitations: [],
            },
          },
        ],
      },
    ],
  };
  try {
    await x.ui.refresh();
    assert.match(
      x.root.querySelector(".model-configuration-status")!.textContent!,
      /not configured by the service/,
    );
    assert.equal(
      x.root.querySelector<HTMLButtonElement>(".route-switch")!.disabled,
      true,
    );
    x.root.querySelector<HTMLButtonElement>(".model-settings-button")!.click();
    assert.match(
      x.root.querySelector(".model-settings-chip")!.textContent!,
      /GPT-6.1 Sol/,
    );
    assert.match(
      x.root.querySelector(".model-settings-form")!.textContent!,
      /not configured by the service/,
    );
    assert.equal(
      x.root.querySelector<HTMLButtonElement>(
        ".model-settings-actions .primary-action",
      )!.disabled,
      true,
    );
    x.root
      .querySelector<HTMLButtonElement>(
        ".model-settings-actions button:nth-child(2)",
      )!
      .click();
    const selected = x.client.state.hosted_catalog.routes[0].models[0];
    selected.limitations = [];
    selected.parameters = profiles.models["gpt-6.1-sol"].parameters;
    x.client.state.hosted_catalog.catalogRevision = "c".repeat(64);
    await x.ui.refresh();
    assert.equal(x.root.querySelector(".model-configuration-status"), null);
    const rates = x.root.querySelector<HTMLElement>(
      ".model-column > .picker-trigger .price-breakdown",
    )!;
    assert.ok(rates);
    assert.equal(rates.getAttribute("title"), null);
    assert.match(
      rates.querySelector(".price-info")!.getAttribute("aria-description")!,
      /full input context/,
    );
    rates.dispatchEvent(
      new x.window.PointerEvent("pointerenter") as unknown as Event,
    );
    assert.equal(x.root.querySelector(".price-hover"), null);
    const info = rates.querySelector<HTMLElement>(".price-info")!;
    info.focus();
    assert.match(
      x.root.querySelector('[role="tooltip"]')!.textContent!,
      /full input context/,
    );
    info.click();
    assert.equal(info.getAttribute("aria-expanded"), "true");
    info.dispatchEvent(
      new x.window.PointerEvent("pointerleave") as unknown as Event,
    );
    assert.ok(x.root.querySelector(".price-hover.is-pinned.is-visible"));
    assert.equal(
      info.closest(".picker-trigger")!.getAttribute("aria-expanded"),
      "false",
    );
    rates.dispatchEvent(
      new x.window.PointerEvent("pointerdown", {
        bubbles: true,
        composed: true,
      }) as unknown as Event,
    );
    assert.equal(x.root.querySelector(".price-hover"), null);
    assert.equal(info.getAttribute("aria-expanded"), "false");
    info.dispatchEvent(
      new x.window.KeyboardEvent("keydown", {
        key: "Enter",
        bubbles: true,
        cancelable: true,
      }) as unknown as Event,
    );
    assert.equal(info.getAttribute("aria-expanded"), "true");
    assert.equal(
      info.closest(".picker-trigger")!.getAttribute("aria-expanded"),
      "false",
    );
    x.window.document.dispatchEvent(
      new x.window.KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
    );
    assert.equal(x.root.querySelector(".price-hover"), null);
    x.root.querySelector<HTMLButtonElement>(".model-settings-button")!.click();
    assert.ok(x.root.querySelector('[data-parameter="max_output_tokens"]'));
    assert.ok(x.root.querySelector('[data-parameter="reasoning.mode"]'));
    assert.ok(x.root.querySelector('[data-parameter="text.verbosity"]'));
    assert.ok(x.root.querySelector('[data-parameter="reasoning.effort"]'));
    assert.equal(
      x.root.querySelector<HTMLButtonElement>(
        ".model-settings-actions .primary-action",
      )!.disabled,
      false,
    );
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("a background read receipt preserves notification reading position without copying news into DOM identity", async () => {
  const x = setup("ready", "", true);
  const id = "22222222-2222-4222-8222-222222222222",
    owner = "11111111-1111-4111-8111-111111111111",
    at = "2026-11-03T00:00:00Z";
  let release!: () => void;
  const pendingRead = new Promise<void>((resolve) => {
    release = resolve;
  });
  let readStarted = false,
    readFinished = false;
  x.client.state.hosted_feed = {
    customerId: owner,
    lastSequence: "0",
    moreNotices: false,
    moreNews: false,
    observedAt: at,
    stale: false,
    newsStale: false,
    notices: [],
    news: [
      {
        id,
        title: "Original news",
        text: "Excerpt",
        publishedAt: at,
        readAt: null,
      },
    ],
  };
  Object.defineProperty(x.client, "support", {
    value: async (request: SupportRequest): Promise<SupportReply> => {
      if (request.action.action !== "feed")
        throw Error("Unexpected support operation");
      let value: FeedResult;
      switch (request.action.request.action) {
        case "session":
          value = { kind: "session", scope: "core-" + "a".repeat(32) };
          break;
        case "news_item":
          value = {
            kind: "news_item",
            value: {
              id,
              current: true,
              currentItemId: id,
              title: "Original news",
              text: "Full news body. ".repeat(100),
              format: "plain_text",
              category: "default",
              link: null,
              publishedAt: at,
              readAt: null,
            },
          };
          break;
        case "read":
          readStarted = true;
          await pendingRead;
          readFinished = true;
          value = {
            kind: "acknowledged",
            operation_id: owner,
            resource: "news",
            ids: [id],
          };
          break;
        case "summary":
          value = {
            kind: "summary",
            value: {
              serviceUnread: "0",
              newsUnread: readFinished ? "0" : "1",
              newsSourceStale: false,
            },
          };
          break;
        default:
          throw Error("Unexpected feed operation");
      }
      return {
        customer_id: request.customer_id,
        request_id: request.request_id,
        result: { kind: "feed", value },
      };
    },
  });
  try {
    await x.ui.refresh();
    x.root.querySelector<HTMLButtonElement>(".notification-button")!.click();
    x.root.querySelector<HTMLButtonElement>(".notification-item")!.click();
    for (let i = 0; i < 80 && !readStarted; i++) await tick();
    assert.ok(readStarted);
    const detail = x.root.querySelector<HTMLElement>(".notification-detail")!;
    assert.match(detail.textContent!, /Full news body/);
    detail.scrollTop = 125;
    const pane = x.root.querySelector<HTMLElement>(".notifications-panel")!;
    assert.ok(pane.dataset.view!.length < 16);
    release();
    for (let i = 0; i < 80 && !readFinished; i++) await tick();
    assert.ok(readFinished);
    assert.equal(
      x.root.querySelector<HTMLElement>(".notification-detail")!.scrollTop,
      125,
    );
    assert.ok(x.root.querySelector(".notifications-panel.is-stable"));
  } finally {
    release();
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("Open support chat ignores a notification-history recovery target returned by Core", async () => {
  const x = setup("ready", "", true);
  const id = "22222222-2222-4222-8222-222222222222";
  const owner = "11111111-1111-4111-8111-111111111111";
  const at = "2026-11-03T00:00:00Z";
  x.client.state.hosted_feed = {
    customerId: owner,
    lastSequence: "1",
    moreNotices: false,
    moreNews: false,
    observedAt: at,
    stale: false,
    newsStale: false,
    news: [],
    notices: [
      {
        id,
        sequence: "1",
        noticeType: "support.reply",
        sourceOutcome: "ready",
        createdAt: at,
        readAt: null,
      },
    ],
  };
  let originalLoaded = false;
  let previewReads = 0;
  Object.defineProperty(x.client, "support", {
    value: async (request: SupportRequest): Promise<SupportReply> => {
      if (request.action.action === "read") previewReads++;
      if (
        request.action.action === "feed" &&
        request.action.request.action === "read"
      )
        previewReads++;
      if (request.action.action !== "feed") throw Error("Unexpected request");
      let value: FeedResult;
      switch (request.action.request.action) {
        case "session":
          value = { kind: "session", scope: "core-" + "a".repeat(32) };
          break;
        case "notice":
          originalLoaded = true;
          value = {
            kind: "notice",
            value: {
              id,
              sequence: "1",
              type: "support.reply",
              sourceOutcome: "ready",
              createdAt: at,
              readAt: null,
              target: { screen: "notifications" },
            },
          };
          break;
        default:
          throw Error("This action must not read history or change read state");
      }
      return {
        customer_id: request.customer_id,
        request_id: request.request_id,
        result: { kind: "feed", value },
      };
    },
  });
  try {
    await x.ui.refresh();
    x.root.querySelector<HTMLButtonElement>(".notification-button")!.click();
    x.root.querySelector<HTMLButtonElement>(".notification-item")!.click();
    for (let i = 0; i < 80 && !originalLoaded; i++) await tick();
    await tick();
    assert.ok(originalLoaded);
    assert.equal(
      previewReads,
      0,
      "preview must not acknowledge notification or conversation",
    );
    assert.match(
      x.root.querySelector(".notification-detail")!.textContent!,
      /1 unread support message/,
    );
    const button = Array.from(
      x.root.querySelectorAll<HTMLButtonElement>(
        ".notification-actions button",
      ),
    ).find((b) => b.textContent === "Open support chat")!;
    assert.ok(button);
    button.click();
    assert.ok(
      x.root.querySelector('.overlay[data-view="Support"] .support-chat-view'),
    );
    assert.equal(
      x.root.querySelector('.overlay[data-view="Notification history"]'),
      null,
    );
    assert.equal(x.root.querySelector(".notifications-panel"), null);
    assert.ok(x.root.querySelector(".support-composer"));
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("language switching preserves Settings drafts, focus, scroll and the native Codex locale", async () => {
  const x = setup();
  try {
    await tick();
    x.d.documentElement.lang = "pl";
    click(x.root, "Settings");
    const overlay = x.root.querySelector<HTMLElement>(".overlay")!;
    const form = x.root.querySelector<HTMLElement>(".settings-content")!;
    const input = x.root.querySelector<HTMLInputElement>(
      ".settings-currency input",
    )!;
    assert.ok(input);
    input.value = "MY DRAFT";
    input.focus();
    form.scrollTop = 37;
    const trigger = x.root.querySelector<HTMLButtonElement>(
      '[aria-label="Language"][role="combobox"]',
    )!;
    trigger.click();
    x.root
      .querySelector<HTMLButtonElement>('[role="option"][data-value="de"]')!
      .click();
    await tick();
    await tick();
    assert.equal(x.client.state.language?.preference, "de");
    assert.equal(x.root.querySelector(".overlay"), overlay);
    assert.equal(x.root.querySelector(".settings-content"), form);
    assert.equal(input.value, "MY DRAFT");
    assert.equal(form.scrollTop, 37);
    assert.equal(x.root.activeElement, trigger);
    assert.match(x.root.textContent!, /Sprache/);
    assert.equal(trigger.getAttribute("aria-label"), "Sprache");
    assert.match(trigger.textContent!, /Deutsch/);
    assert.equal(x.d.documentElement.lang, "pl");
    assert.equal(x.quota.firstChild?.textContent, "Original quota");
    assert.equal(x.quota.querySelector("button")?.textContent, "Upgrade");
    trigger.click();
    const selected = x.root.querySelector<HTMLButtonElement>(
      '[role="option"][data-value="de"]',
    )!;
    assert.equal(selected.getAttribute("aria-selected"), "true");
    assert.equal(selected.lang, "de");
    x.root
      .querySelector<HTMLButtonElement>('[role="option"][data-value="en"]')!
      .click();
    await tick();
    await tick();
    assert.equal(x.client.state.language?.preference, "en");
    assert.equal(x.root.querySelector(".overlay"), overlay);
    assert.equal(input.value, "MY DRAFT");
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
    const { applyLanguage } = await import("../../bridge-i18n/src/index.js");
    applyLanguage({ preference: "en", system_languages: ["en"] });
  }
});

test("rejected language writes leave route controls usable without reconciling a nonexistent switch", async () => {
  const x = setup();
  const invoke = x.client.invoke.bind(x.client);
  let lookups = 0;
  x.client.invoke = async (request) => {
    if (request.command.command === "language_set")
      throw Error("Invalid or unsupported request");
    if (request.command.command === "operation_get") lookups++;
    return invoke(request);
  };
  try {
    await tick();
    click(x.root, "Settings");
    const trigger = x.root.querySelector<HTMLButtonElement>(
      '[aria-label="Language"][role="combobox"]',
    )!;
    trigger.click();
    x.root
      .querySelector<HTMLButtonElement>('[role="option"][data-value="de"]')!
      .click();
    await tick();
    await tick();
    assert.ok(x.root.querySelector(".language-feedback")?.textContent);
    assert.doesNotMatch(x.root.textContent!, /Checking (?:switch|your switch)/);
    assert.equal(lookups, 0);
    trigger.click();
    x.root
      .querySelector<HTMLButtonElement>('[role="option"][data-value="en"]')!
      .click();
    await tick();
    assert.equal(lookups, 0);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("routing choices survive remount and catalog outages, are account scoped, and yield to the active chat", async () => {
  const x = setup("ready", "", true);
  const entry = (id: string): HostedModel => ({
    id,
    protocols: ["openai-response"],
    parameters: [],
    contextLimit: null,
    outputLimit: null,
    limitations: [],
    price: {
      state: "known",
      currency: "USD",
      unit: "per_million_tokens",
      billingModel: id,
      groupMultiplier: "1",
      components: { input: "2", output: "10", cached_input: "0.1" },
      conditions: [],
      limitations: [],
    },
  });
  x.client.state.selected = { route: "native", model: null, policy: null };
  x.client.state.catalog = [];
  x.client.state.hosted_customer_id = "account-a";
  x.client.state.hosted_catalog = {
    accessId: "owned",
    customerId: "account-a",
    revision: 1,
    usable: true,
    restriction: null,
    accessRevision: "a".repeat(64),
    catalogRevision: "b".repeat(64),
    observedAt: new Date().toISOString(),
    validUntil: new Date(Date.now() + 60000).toISOString(),
    limitations: [],
    routes: [
      {
        id: "first",
        displayName: "First",
        description: "",
        models: [
          entry("claude-opus-5-5"),
          entry("gpt-6-astra"),
          entry("gpt-6.1-sol"),
        ],
      },
      {
        id: "second",
        displayName: "Second",
        description: "",
        models: [entry("gpt-6-astra"), entry("gpt-6.1-sol")],
      },
    ],
  };
  let ui = x.ui;
  let root = x.root;
  const choose = (label: string, value: string) =>
    root
      .querySelector<HTMLElement>(
        `.picker-menu[aria-label="${label}"] [data-value="${value}"]`,
      )!
      .click();
  const selected = (label: string) =>
    root.querySelector<HTMLElement>(
      `.picker-menu[aria-label="${label}"] [aria-selected=true]`,
    )?.dataset.value;
  const remount = async () => {
    ui.dispose();
    ui = mountBridgeUI(x.anchor as unknown as Element, x.client, MOCK_CONTEXT);
    await ui.refresh();
    (
      x.anchor
        .querySelector("[data-shtabium-bridge]")!
        .shadowRoot!.querySelector(".launcher") as unknown as HTMLElement
    ).click();
    root = x.d.querySelector("[data-shtabium-bridge-panel]")!
      .shadowRoot! as unknown as ShadowRoot;
  };
  const calls: string[] = [];
  const invoke = x.client.invoke.bind(x.client);
  x.client.invoke = async (request) => {
    calls.push(request.command.command);
    return invoke(request);
  };
  try {
    await ui.refresh();
    choose("Provider", "openai");
    choose("Model", "gpt-6.1-sol");
    choose("Route", "second");
    await remount();
    assert.equal(selected("Provider"), "openai");
    assert.equal(selected("Model"), "gpt-6.1-sol");
    assert.equal(selected("Route"), "second");
    const catalog = x.client.state.hosted_catalog!;
    delete x.client.state.hosted_catalog;
    await remount();
    x.client.state.hosted_catalog = catalog;
    await ui.refresh();
    assert.equal(selected("Model"), "gpt-6.1-sol");
    assert.equal(selected("Route"), "second");
    setScopedRoutePreference(x.d, "development");
    const accountAKey = routingPreferenceKey(x.d);
    // Older builds stored an unowned global preference. It cannot be used
    // to choose a provider for a different account.
    x.d.defaultView!.localStorage.setItem(
      "shtabium.bridge.default-route",
      "development",
    );
    x.client.state.hosted_customer_id = catalog.customerId = "account-b";
    await ui.refresh();
    assert.notEqual(routingPreferenceKey(x.d), accountAKey);
    assert.equal(getScopedRoutePreference(x.d), undefined);
    assert.equal(selected("Provider"), "openai");
    assert.equal(selected("Model"), "gpt-6-astra");
    assert.equal(selected("Route"), "first");
    const savedChat = structuredClone(x.client.state.visible);
    x.client.state.visible = {
      thread_id: null,
      composer_id: "account-b-fresh",
      context_tokens: 0,
      context_limit: null,
    };
    await ui.refresh();
    await tick();
    assert.equal(x.client.state.selected.route, "native");
    assert.equal(
      calls.some((c) => c === "route_prepare" || c === "route_commit"),
      false,
    );
    x.client.state.visible = savedChat;
    x.client.state.hosted_customer_id = catalog.customerId = "account-a";
    await ui.refresh();
    assert.equal(getScopedRoutePreference(x.d), "development");
    assert.equal(selected("Route"), "second");
    x.client.state.selected = {
      route: "shtabium",
      model: null,
      policy: null,
      model_ref: { provider_id: "shtabium", model_id: "gpt-6-astra" },
      hosted_selection: {
        accessId: "owned",
        routeId: "first",
        catalogRevision: catalog.catalogRevision,
      },
    };
    await remount();
    assert.equal(selected("Model"), "gpt-6-astra");
    assert.equal(selected("Route"), "first");
    x.client.state.hosted_customer_id = catalog.customerId = "account-c";
    await ui.refresh();
    assert.equal(
      selected("Model"),
      "gpt-6-astra",
      "a late account observation preserves the active binding",
    );
    assert.equal(selected("Route"), "first");
    assert.equal(
      calls.some((c) => ["route_prepare", "route_commit"].includes(c)),
      false,
      "restoring choices never switches an existing chat",
    );
    x.client.state.engine_acknowledged = true;
    await ui.refresh();
    let releaseCommit!: () => void;
    let commitStarted = false;
    const commitGate = new Promise<void>((resolve) => {
      releaseCommit = resolve;
    });
    const beforeDelay = x.client.invoke.bind(x.client);
    x.client.invoke = async (request) => {
      if (request.command.command === "route_commit") {
        commitStarted = true;
        await commitGate;
      }
      return beforeDelay(request);
    };
    choose("Model", "gpt-6.1-sol");
    await tick();
    await tick();
    assert.equal(commitStarted, true);
    assert.equal(
      root.querySelector<HTMLButtonElement>(".route-switch")?.disabled,
      true,
      "routing stays locked for the complete prepare/commit transition",
    );
    const preparesBefore = calls.filter((c) => c === "route_prepare").length;
    choose("Route", "second");
    await tick();
    assert.equal(
      calls.filter((c) => c === "route_prepare").length,
      preparesBefore,
      "a second choice cannot race an outstanding commit",
    );
    releaseCommit();
    await tick();
    await tick();
    assert.ok(calls.includes("route_prepare"));
    assert.ok(calls.includes("route_commit"));
    assert.equal(
      x.client.state.selected.model_ref?.model_id,
      "gpt-6.1-sol",
      "an active hosted picker applies its exact selected model",
    );
    choose("Route", "second");
    await tick();
    await tick();
    assert.equal(x.client.state.selected.hosted_selection?.routeId, "second");
    choose("Provider", "anthropic");
    await tick();
    await tick();
    assert.equal(
      x.client.state.selected.model_ref?.model_id,
      "claude-opus-5-5",
    );
  } finally {
    ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("a busy saved chat disables only the native switch and explains how to stop", async () => {
  const x = setup("byok-connected");
  try {
    x.client.state.visible = {
      thread_id: "busy-chat",
      composer_id: null,
      context_tokens: null,
      context_limit: null,
      switch_ready: false,
    };
    await x.ui.refresh();
    const route = () =>
      x.root.querySelector<HTMLButtonElement>(".route-switch")!;
    const stylesheet = x.root.querySelector("style")!.textContent!;
    assert.match(
      stylesheet,
      /\.utilities,\.route-actions\{display:flex;align-items:center;gap:4px;flex-wrap:wrap\}/,
    );
    assert.match(
      stylesheet,
      /\.route-busy-help\{display:inline-grid;place-items:center;width:22px;height:22px;/,
    );
    assert.doesNotMatch(stylesheet, /\.utilities,\.route-busy-help/);
    assert.equal(route().disabled, true);
    assert.equal(route().textContent, "Chat is busy");
    assert.equal(
      x.root
        .querySelector(".route-busy-help")
        ?.getAttribute("aria-description"),
      "Stop the current turn before switching providers.",
    );
    assert.equal(
      x.root.querySelector<HTMLButtonElement>(".routing-grid .picker-trigger")
        ?.disabled,
      false,
    );
    x.client.state.visible.switch_ready = true;
    await x.ui.refresh();
    assert.equal(route().disabled, false);
    assert.equal(x.root.querySelector(".route-busy-help"), null);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("a send-locked native editor retains the composer launcher and context pill", async () => {
  const x = setup(
    "selected-not-observed",
    '<div data-composer-layout data-composer-surface-variant="default"><div data-codex-composer contenteditable="true"></div><button data-codex-intelligence-trigger="true" data-composer-navigation-target="reasoning" aria-haspopup="menu">Native model</button></div>',
    true,
  );
  try {
    x.client.state.engine_acknowledged = true;
    await x.ui.refresh();
    const owned = x.anchor.querySelector(
      "[data-shtabium-bridge]",
    )! as unknown as HTMLElement;
    const launcher = owned.shadowRoot!.querySelector(".launcher");
    const pill = owned.shadowRoot!.querySelector(".shtabium-mode-label");
    const editor = x.anchor.querySelector(
      "[data-codex-composer]",
    )! as unknown as HTMLElement;
    editor.setAttribute("contenteditable", "false");
    editor.parentElement!.append(x.d.createElement("span") as unknown as Node);
    await tick();
    await tick();
    assert.equal(
      owned.hidden,
      false,
      "locking a connected native editor during Send must not hide Bridge",
    );
    assert.notEqual(owned.style.display, "none");
    assert.equal(owned.shadowRoot!.querySelector(".launcher"), launcher);
    assert.equal(owned.shadowRoot!.querySelector(".shtabium-mode-label"), pill);
    editor.setAttribute("contenteditable", "true");
    await tick();
    assert.equal(owned.hidden, false);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("secondary navigation excludes transient errors from its baseline and releases fixed height on return", async () => {
  const x = setup();
  try {
    await tick();
    const popup = x.root.querySelector<HTMLElement>(".popup")!;
    const notice = x.d.createElement("p");
    notice.className = "status";
    notice.textContent = "Temporary failure";
    popup.append(notice as unknown as Node);
    popup.getBoundingClientRect = () =>
      ({
        height: notice.hidden ? 360 : 440,
        width: 680,
        left: 0,
        right: 680,
        top: 0,
        bottom: 440,
        x: 0,
        y: 0,
        toJSON: () => ({}),
      }) as DOMRect;
    x.root
      .querySelector<HTMLButtonElement>(
        '.utilities button[aria-label="Settings"]',
      )!
      .click();
    assert.equal(
      x.root.querySelector<HTMLElement>(".overlay")!.dataset.mainHeight,
      "360",
    );
    popup.style.height = "440px";
    x.root.querySelector<HTMLButtonElement>(".utility-back")!.click();
    assert.equal(popup.style.getPropertyValue("height"), "");
    assert.equal(popup.style.getPropertyValue("--bridge-main-height"), "");
  } finally {
    x.ui.dispose();
    await x.window.happyDOM.abort();
  }
});

test("account views start background reads before the popup or any utility tab is opened", async () => {
  const x = setup("ready", "", true, false);
  const owner = "11111111-1111-4111-8111-111111111111",
    calls: string[] = [];
  x.client.state.hosted_customer_id = owner;
  x.client.state.hosted_feed = {
    customerId: owner,
    notices: [],
    news: [],
    lastSequence: "0",
    moreNotices: false,
    moreNews: false,
    stale: false,
    newsStale: false,
    observedAt: new Date().toISOString(),
  };
  Object.defineProperty(x.client, "support", {
    value: async (request: SupportRequest): Promise<SupportReply> => {
      const a = request.action;
      calls.push(
        a.action === "feed" || a.action === "referral" || a.action === "files"
          ? a.action + "." + a.request.action
          : a.action,
      );
      if (a.action === "feed" && a.request.action === "session")
        return {
          customer_id: owner,
          request_id: request.request_id,
          result: {
            kind: "feed",
            value: { kind: "session", scope: "core-" + "a".repeat(32) },
          },
        };
      throw Error("Offline fixture");
    },
  });
  try {
    await x.ui.refresh();
    await tick();
    await tick();
    for (const action of [
      "feed.notices",
      "feed.news",
      "tickets",
      "referral.overview",
      "referral.invitees",
      "topup_policy",
      "files.policy",
    ])
      assert.ok(
        calls.includes(action),
        action + " must start before navigation",
      );
    assert.equal(calls.includes("send"), false);
    assert.equal(calls.includes("read"), false);
    assert.equal(x.root.querySelector(".overlay"), null);
  } finally {
    x.ui.dispose();
    await x.window.happyDOM.abort();
  }
});

test("support demo reveals older messages above current rows and removes the exhausted history button", async () => {
  const x = setup();
  try {
    await tick();
    x.root
      .querySelector<HTMLButtonElement>('.morph-button[aria-label="Support"]')!
      .click();
    const messages = x.root.querySelector<HTMLElement>(".support-messages")!;
    const history = messages.querySelector<HTMLButtonElement>(
      ".support-history-divider",
    )!;
    const current = Array.from(messages.querySelectorAll(".support-message"));
    const customerMessage = messages.querySelector<HTMLElement>(
      ".support-message-user",
    )!;
    assert.ok(
      customerMessage.querySelector(".support-delivery-footer time"),
      "demo timestamps use the same bottom footer as live support messages",
    );
    assert.equal(
      customerMessage.querySelector<HTMLElement>(".support-delivery-indicator")
        ?.dataset.appearance,
      "sent",
      "demo customer messages show the delivered check in the footer",
    );
    assert.equal(customerMessage.querySelector(":scope > time"), null);
    assert.equal(messages.firstElementChild, history);
    history.click();
    assert.equal(history.isConnected, false);
    const rows = Array.from(messages.querySelectorAll(".support-message"));
    assert.ok(rows.length > current.length);
    assert.deepEqual(rows.slice(-current.length), current);
    assert.equal(messages.querySelector(".support-history-divider"), null);
  } finally {
    x.ui.dispose();
    x.window.happyDOM.abort();
  }
});

test("the signed-out Desktop widget can send through the native guest session", async () => {
  const x = setup("account-signed_out", "", true);
  const guestId = "11111111-1111-4111-8111-111111111111";
  const messageId = "22222222-2222-4222-8222-222222222222";
  const sent: SupportRequest[] = [];
  (x.client as BridgeClient).support = async (request) => {
    const result =
      ((): import("../../bridge-contracts/src/index.js").SupportResult => {
        switch (request.action.action) {
          case "widget_session":
            assert.equal(request.customer_id, "guest");
            return { kind: "widget_session", owner_id: guestId };
          case "tickets":
            assert.equal(request.customer_id, guestId);
            return { kind: "tickets", items: [], next_cursor: null };
          case "feed":
            return {
              kind: "feed",
              value: { kind: "session", scope: "core-" + "a".repeat(32) },
            };
          case "send":
            assert.equal(request.customer_id, guestId);
            sent.push(request);
            return {
              kind: "sent",
              ticket_id: guestId,
              message_id: messageId,
              operation_id: messageId,
              sequence: "1",
            };
          default:
            throw Error("Unexpected support action");
        }
      })();
    return {
      customer_id: request.customer_id,
      request_id: request.request_id,
      result,
    };
  };
  try {
    await tick();
    x.root
      .querySelector<HTMLButtonElement>('.morph-button[aria-label="Support"]')!
      .click();
    await tick();
    const input = x.root.querySelector<HTMLTextAreaElement>(
      ".support-composer textarea",
    )!;
    input.value = "Guest message";
    input.dispatchEvent(
      new x.window.Event("input", { bubbles: true }) as unknown as Event,
    );
    x.root
      .querySelector<HTMLButtonElement>('[aria-label="Send message"]')!
      .click();
    for (let i = 0; i < 20 && !sent.length; i++) await tick();
    assert.equal(sent.length, 1);
    assert.equal(
      sent[0]!.action.action === "send" && sent[0]!.action.text,
      "Guest message",
    );
  } finally {
    x.ui.dispose();
    await x.window.happyDOM.abort();
  }
});
