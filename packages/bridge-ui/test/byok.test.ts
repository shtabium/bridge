import test from "node:test";
import assert from "node:assert/strict";
import { Window } from "happy-dom";
import { mountBridgeUI } from "../src/index.js";
import { DevelopmentClient, MOCK_CONTEXT } from "../src/development.js";
import { byokBlockReason, previewByokProfile } from "../src/byok.js";
import type {
  Command,
  BridgeEvent,
  CredentialStatus,
  OperationResult,
} from "../../bridge-contracts/src/index.js";

const tick = (ms = 30) => new Promise((resolve) => setTimeout(resolve, ms));

test("BYOK probes do not lock configured Sol after a failed test or before testing", () => {
  const provider = previewByokProfile("valid").providers[0];
  const sol = provider.models.find((m) => m.id === "gpt-6.1-sol")!;
  provider.last_test!.models.find((m) => m.model_id === sol.id)!.success =
    false;
  for (const status of [
    "valid",
    "present",
    "unknown",
    "checking",
  ] as CredentialStatus[]) {
    provider.credential_status = status;
    assert.equal(byokBlockReason(provider, sol), null, status);
    const test = provider.last_test;
    provider.last_test = undefined;
    assert.equal(
      byokBlockReason(provider, sol),
      null,
      `${status} without probe`,
    );
    provider.last_test = test;
  }
  for (const status of [
    "missing",
    "invalid",
    "revoked",
  ] as CredentialStatus[]) {
    provider.credential_status = status;
    assert.ok(byokBlockReason(provider, sol), status);
  }
});

test("BYOK model and provider choices apply the exact route on fresh and saved composers", async () => {
  for (const fresh of [true, false]) {
    const calls: Command[] = [];
    const s = await mount("byok-connected", (client) => {
      const provider = client.state.byok!.providers[0];
      provider.credential_status = "unknown";
      provider.last_test = undefined;
      const reference = { provider_id: provider.id, model_id: "gpt-6-astra" };
      client.state.selected = {
        route: "byok",
        model: null,
        policy: null,
        provider_id: provider.id,
        model_ref: reference,
      };
      client.state.desired = structuredClone(client.state.selected);
      client.state.engine_acknowledged = !fresh;
      if (fresh)
        client.state.visible = {
          thread_id: null,
          composer_id: "byok-model-selection",
          context_tokens: null,
          context_limit: null,
        };
      const second = client.state.byok!.providers[1];
      second.credential_status = "present";
      second.models[0].enabled = true;
      const invoke = client.invoke.bind(client);
      client.invoke = async (request) => {
        if (request.command.command !== "appearance_set")
          calls.push(structuredClone(request.command));
        return invoke(request);
      };
    });
    try {
      const choose = async (id: string) => {
        const option = s.root.querySelector<HTMLButtonElement>(
          `[role="option"][data-value="${id}"]`,
        )!;
        assert.ok(option, id);
        assert.equal(option.disabled, false, id);
        option.click();
        await tick(100);
      };
      await choose("gpt-6.1-sol");
      assert.equal(s.client.state.selected.model_ref?.model_id, "gpt-6.1-sol");
      await s.ui.refresh();
      assert.match(
        s.root.querySelector(".model-field > .picker-trigger")!.textContent!,
        /Sol/,
      );
      s.click('[aria-label="Models"]');
      s.root
        .querySelector<HTMLButtonElement>(
          '[data-model-id="gpt-6-astra"] .byok-use-model',
        )!
        .click();
      await tick(100);
      assert.equal(s.client.state.selected.model_ref?.model_id, "gpt-6-astra");
      const second = s.client.state.byok!.providers[1];
      await choose(second.id);
      assert.deepEqual(s.client.state.selected.model_ref, {
        provider_id: second.id,
        model_id: second.models[0].id,
      });
      assert.deepEqual(
        calls.map((c) => c.command),
        [
          "route_prepare",
          "route_commit",
          "route_prepare",
          "route_commit",
          "route_prepare",
          "route_commit",
        ],
      );
      const prepared = calls.filter((c) => c.command === "route_prepare");
      assert.equal(
        prepared[0].payload.destination.model_ref?.model_id,
        "gpt-6.1-sol",
      );
    } finally {
      s.cleanup();
    }
  }
});
async function mount(
  scenario = "byok",
  configure?: (client: DevelopmentClient) => void,
) {
  const window = new Window();
  const d = window.document;
  const anchor = d.createElement("div");
  d.body.append(anchor);
  const client = new DevelopmentClient(scenario);
  configure?.(client);
  const ui = mountBridgeUI(anchor as unknown as Element, client, MOCK_CONTEXT);
  await tick();
  (
    anchor
      .querySelector("[data-shtabium-bridge]")!
      .shadowRoot!.querySelector(".launcher") as unknown as HTMLButtonElement
  ).click();
  const root = d.querySelector("[data-shtabium-bridge-panel]")!
    .shadowRoot! as unknown as ShadowRoot;
  const click = (selector: string) =>
    (root.querySelector(selector) as unknown as HTMLButtonElement).click();
  return {
    window,
    d,
    root,
    client,
    ui,
    click,
    cleanup: () => {
      ui.dispose();
      window.happyDOM.abort();
    },
  };
}

test("BYOK native model choice stays staged until the explicit switch", async () => {
  const calls: Command[] = [];
  const s = await mount("byok-connected", (client) => {
    client.state.selected = { route: "native", model: null, policy: null };
    client.state.engine_acknowledged = false;
    const invoke = client.invoke.bind(client);
    client.invoke = async (request) => {
      if (request.command.command !== "appearance_set")
        calls.push(request.command);
      return invoke(request);
    };
  });
  try {
    s.root
      .querySelector<HTMLButtonElement>(
        '[role="option"][data-value="gpt-6.1-sol"]',
      )!
      .click();
    await tick();
    assert.equal(calls.length, 0);
    assert.equal(s.client.state.selected.route, "native");
    s.click('[aria-label="Switch to BYOK"]');
    await tick(100);
    assert.equal(s.client.state.selected.model_ref?.model_id, "gpt-6.1-sol");
    assert.deepEqual(
      calls.map((c) => c.command),
      ["route_prepare", "route_commit"],
    );
  } finally {
    s.cleanup();
  }
});

test("BYOK reasoning controls use and persist the selected model's own settings", async () => {
  const calls: Command[] = [];
  const s = await mount("byok-connected", (client) => {
    const provider = client.state.byok!.providers[0];
    const model = provider.models.find((m) => m.id === "gpt-6-astra")!;
    client.state.selected = {
      route: "byok",
      model: null,
      policy: null,
      model_ref: { provider_id: provider.id, model_id: model.id },
    };
    // A model without descriptors must not inherit controls from Shtabium.
    model.reasoning = null;
    delete model.request_options;
    const invoke = client.invoke.bind(client);
    client.invoke = (request) => {
      calls.push(request.command);
      return invoke(request);
    };
  });
  try {
    assert.equal(s.root.querySelector(".reasoning-controls input"), null);
    assert.equal(s.root.querySelector(".reasoning-mode"), null);
    const provider = s.client.state.byok!.providers[0];
    const model = provider.models.find((m) => m.id === "gpt-6-astra")!;
    const preset = previewByokProfile("valid").providers[0].models.find(
      (m) => m.id === model.id,
    )!;
    model.reasoning = preset.reasoning;
    model.request_options = preset.request_options;
    await s.ui.refresh();
    const slider = s.root.querySelector<HTMLInputElement>(
      ".reasoning-controls .thinking-selector input",
    )!;
    slider.value = String(model.reasoning!.levels.indexOf("high"));
    slider.dispatchEvent(
      new (s.window.Event as unknown as typeof Event)("input"),
    );
    slider.dispatchEvent(
      new (s.window.Event as unknown as typeof Event)("change"),
    );
    await tick();
    assert.equal(slider.getAttribute("aria-valuetext"), "High");
    s.click(".reasoning-mode");
    await tick();
    assert.equal(
      s.root.querySelector(".reasoning-mode")?.getAttribute("aria-checked"),
      "true",
    );
    await s.ui.refresh();
    assert.equal(slider.getAttribute("aria-valuetext"), "High");
    assert.equal(
      provider.models.find((m) => m.id === model.id)?.request_options
        ?.reasoning_effort,
      "high",
    );
    assert.equal(
      provider.models.find((m) => m.id === model.id)?.parameters[
        "reasoning.mode"
      ],
      "pro",
    );
    assert.deepEqual(
      calls.filter((c) => c.command !== "appearance_set").map((c) => c.command),
      ["byok_model_update", "byok_model_update"],
    );
  } finally {
    s.cleanup();
  }
});

test("BYOK rejected keys stay locked until replacement while model probes remain observations", async () => {
  const s = await mount("byok-invalid-key");
  try {
    const gear = () =>
      s.root.querySelector<HTMLButtonElement>(".model-settings-button")!;
    assert.equal(gear().disabled, true);
    assert.match(gear().getAttribute("aria-description")!, /key rejected/i);
    assert.equal(
      s.root.querySelector<HTMLButtonElement>(
        ".byok-provider-picker .picker-trigger",
      )!.disabled,
      false,
    );
    s.click('[aria-label="Models"]');
    assert.equal(s.root.querySelector("[title]"), null);
    assert.equal(s.root.querySelector(".byok-privacy"), null);
    const input = s.root.querySelector<HTMLInputElement>(
      ".byok-key-row input",
    )!;
    input.value = "fixture-valid-key";
    input.dispatchEvent(
      new (s.window.Event as unknown as typeof Event)("input"),
    );
    s.root.querySelector(".byok-key-form")!.dispatchEvent(
      new (s.window.Event as unknown as typeof Event)("submit", {
        cancelable: true,
      }),
    );
    await tick(100);
    assert.ok(s.root.querySelector(".byok-test-spinner"));
    const savedTitle = s.root.querySelector(".byok-key-title.is-saved");
    assert.ok(savedTitle);
    await tick(750);
    assert.equal(s.client.state.byok!.providers[0].credential_status, "valid");
    assert.equal(s.root.querySelector(".byok-key-title"), savedTitle);
    assert.match(
      s.root.querySelector(".byok-feedback")!.textContent!,
      /Test successful/,
    );
    assert.equal(s.root.querySelector(".byok-test-spinner"), null);
    assert.doesNotMatch(
      s.root.querySelector(".byok-feedback")!.textContent!,
      /Testing/,
    );
    assert.equal(gear().disabled, false);
    assert.equal(
      s.root.querySelector<HTMLButtonElement>(
        '.model-column [data-value="gpt-6-astra"]',
      )!.disabled,
      false,
      "the chat picker has already unlocked while Models is open",
    );
    const resultRow = s.root.querySelector(".byok-feedback")!.parentElement!;
    assert.ok(resultRow.classList.contains("byok-key-status-row"));
    assert.equal(
      resultRow.querySelector("button")!.getAttribute("aria-label"),
      "Remove saved API key",
    );
    await tick(4600);
    assert.match(
      s.root.querySelector(".byok-feedback")!.textContent!,
      /Last test.*Successful/,
    );
    assert.ok(s.client.state.byok!.providers[0].last_test?.tested_at);
    assert.equal(
      s.root.querySelector(".byok-key-title-base")!.textContent,
      "API key is set",
    );
    s.click(".utility-back");
    assert.equal(gear().disabled, false);
    assert.doesNotMatch(
      gear().getAttribute("aria-description")!,
      /key rejected/i,
    );
    s.click('[aria-label="Models"]');
    s.click(".byok-remove-key");
    await tick(100);
    assert.equal(s.root.querySelector(".byok-feedback")!.textContent, "");
    assert.equal(s.root.querySelector(".byok-remove-key"), null);
    assert.equal(s.root.querySelector(".byok-test-spinner"), null);
    assert.equal(
      s.root.querySelector(".byok-key-form")!.hasAttribute("aria-busy"),
      false,
    );
    assert.equal(
      s.root.querySelector(".byok-key-title")!.getAttribute("aria-label"),
      "Set API key",
    );
  } finally {
    s.cleanup();
  }
});

test("a Desktop usage event updates both BYOK lists when a background test completes", async () => {
  let receive!: (event: BridgeEvent) => void;
  const s = await mount("byok-invalid-key", (client) => {
    const subscribe = client.subscribe.bind(client);
    client.subscribe = (listener) => {
      receive = listener;
      return subscribe(listener);
    };
  });
  try {
    s.click('[aria-label="Models"]');
    const dialog = s.root.querySelector(".byok-models-view");
    const provider = s.client.state.byok!.providers[0];
    const model = structuredClone(provider.models[0]);
    model.id = "fresh-catalog-model";
    model.label = "Fresh Catalog Model";
    provider.models.push(model);
    const result = previewByokProfile("valid").providers[0].last_test!;
    result.models.push({ ...result.models[0], model_id: model.id });
    provider.credential_status = "valid";
    provider.last_test = result;
    receive({
      event_id: "usage-1",
      operation_id: null,
      revision: s.client.state.revision,
      context: MOCK_CONTEXT,
      timestamp: result.tested_at,
    });
    await tick();
    assert.equal(s.root.querySelector(".byok-models-view"), dialog);
    assert.ok(
      s.root.querySelector(
        '[data-provider-id="openai"] .byok-status-dot.is-valid',
      ),
    );
    assert.ok(
      s.root.querySelector(
        '[data-model-id="fresh-catalog-model"] .byok-model-health-dot.is-valid',
      ),
    );
    assert.equal(
      s.root.querySelector<HTMLButtonElement>(
        '.model-column [data-value="fresh-catalog-model"]',
      )?.disabled,
      false,
    );
  } finally {
    s.cleanup();
  }
});

for (const expires of [false, true]) {
  test(`BYOK probe ${expires ? "shows a red timeout after 60 seconds" : "waits past 30 seconds for the original result"}`, async () => {
    const realNow = Date.now;
    let offset = 0;
    let reads = 0;
    let probes = 0;
    let completed: OperationResult | undefined;
    const s = await mount("byok-connected", (client) => {
      const invoke = client.invoke.bind(client);
      client.invoke = async (request) => {
        if (request.command.command === "byok_provider_validate") {
          probes++;
          completed = await invoke(request);
          return { ...completed, state: "applying" };
        }
        if (request.command.command === "operation_get" && completed) {
          assert.equal(
            request.command.payload.operation_id,
            completed.operation_id,
          );
          reads++;
          // The first lookup precedes the wait loop. Advance time only after
          // that loop has started, without waiting a minute in the test.
          if (reads === 2) offset = expires ? 60_001 : 33_000;
          return !expires && reads >= 3
            ? completed
            : { ...completed, state: "applying" };
        }
        return invoke(request);
      };
    });
    Date.now = () => realNow() + offset;
    try {
      s.click('[aria-label="Models"]');
      s.click(".byok-test-connection");
      await tick(1600);
      const feedback = s.root.querySelector<HTMLElement>(".byok-feedback")!;
      assert.ok(feedback);
      assert.equal(feedback.querySelector(".byok-test-spinner"), null);
      assert.equal(
        s.root.querySelector(".byok-key-form")!.hasAttribute("aria-busy"),
        false,
      );
      if (expires) {
        assert.match(
          feedback.textContent!,
          /Test failed: timed out after 60 seconds/,
        );
        assert.ok(feedback.classList.contains("is-error"));
      } else {
        assert.equal(reads, 3);
        assert.match(feedback.textContent!, /Test successful/);
        assert.ok(feedback.classList.contains("is-success"));
      }
      assert.equal(probes, 1, "reconciliation must never replay a probe");
    } finally {
      Date.now = realNow;
      s.cleanup();
    }
  });
}

test("BYOK model prices save in USD and defaults restore through advanced settings", async () => {
  const s = await mount();
  try {
    const originalModelCount = s.client.state.byok!.providers[0].models.length;
    s.click('[aria-label="Models"]');
    assert.equal(
      s.root.querySelector('[aria-label="Reload saved providers"]'),
      null,
    );
    assert.ok(s.root.querySelector('[aria-label="Display currency"]'));
    assert.equal(
      s.root.querySelector(".byok-key-title")!.getAttribute("aria-label"),
      "Set API key",
    );
    const keyBefore = s.root.querySelector<HTMLInputElement>(
      ".byok-key-row input",
    )!;
    keyBefore.value = "unfinished-key-draft";
    const detailBefore = s.root.querySelector(".byok-detail");
    s.click('.byok-price-caption [aria-label="Display currency"]');
    assert.equal(s.root.querySelector(".byok-detail"), detailBefore);
    assert.equal(s.root.querySelector(".byok-key-row input"), keyBefore);
    assert.equal(keyBefore.value, "unfinished-key-draft");
    assert.match(s.root.querySelector(".byok-model-price")!.textContent!, /₽/);
    s.click(".byok-edit-model");
    const input = s.root.querySelector<HTMLInputElement>(
      '[aria-label="Input · $ / 1M"]',
    )!;
    input.value = "1.25";
    input.dispatchEvent(
      new (s.window.Event as unknown as typeof Event)("input"),
    );
    s.root.querySelector(".byok-editor")!.dispatchEvent(
      new (s.window.Event as unknown as typeof Event)("submit", {
        cancelable: true,
      }),
    );
    await tick(100);
    const price = s.client.state.byok!.providers[0].models[0].pricing!;
    assert.equal(price.input.decimal, "1.25");
    assert.equal(price.input.currency, "USD");
    assert.equal(price.token_unit, 1000000);
    s.click('[aria-label="Add model"]');
    const name = s.root.querySelector<HTMLInputElement>(
      '[aria-label="Display name"]',
    )!;
    const id = s.root.querySelector<HTMLInputElement>(
      '[aria-label="API model ID"]',
    )!;
    name.value = "Custom model";
    id.value = "custom-model";
    name.dispatchEvent(
      new (s.window.Event as unknown as typeof Event)("input"),
    );
    id.dispatchEvent(new (s.window.Event as unknown as typeof Event)("input"));
    s.root.querySelector(".byok-editor")!.dispatchEvent(
      new (s.window.Event as unknown as typeof Event)("submit", {
        cancelable: true,
      }),
    );
    await tick(100);
    assert.equal(
      s.root.querySelector(".byok-model-count")!.textContent,
      String(originalModelCount + 1),
    );
    assert.ok(
      s.root.querySelector('.model-column [data-value="custom-model"]'),
    );
    s.click('[aria-label="Settings"]');
    const card = s.root.querySelector(".byok-advanced-configuration")!;
    assert.match(card.textContent!, /For advanced users/);
    const restore = Array.from(card.querySelectorAll("button")).find(
      (b) => b.textContent === "Restore defaults",
    )!;
    restore.click();
    assert.equal(restore.textContent, "Confirm restore");
    restore.click();
    await tick(100);
    assert.equal(
      s.client.state.byok!.providers[0].models[0].pricing!.input.decimal,
      "10",
    );
  } finally {
    s.cleanup();
  }
});

test("BYOK provider settings use shared listboxes and validate the header timeout", async () => {
  const s = await mount();
  try {
    s.click('[aria-label="Models"]');
    s.click(".byok-endpoint");
    const timeout = s.root.querySelector<HTMLInputElement>(
      '[aria-label="Response headers timeout · seconds"]',
    )!;
    assert.equal(timeout.value, "180");
    assert.equal(timeout.min, "15");
    assert.equal(timeout.max, "900");
    const triggers = s.root.querySelectorAll('.byok-editor [role="combobox"]');
    assert.equal(triggers.length, 2);
    assert.equal(s.root.querySelectorAll(".byok-editor select").length, 2);
    (triggers[0] as HTMLButtonElement).click();
    const authOption = s.root.querySelector<HTMLButtonElement>(
      '.byok-select-menu [role="option"][data-value="x_api_key"]',
    )!;
    authOption.click();
    assert.equal(triggers[0].textContent, "API key · x-api-key");
    for (const [value, label] of [
      ["bearer", "API key · Bearer"],
      ["x_api_key", "API key · x-api-key"],
    ]) {
      (triggers[0] as HTMLButtonElement).click();
      s.root
        .querySelector<HTMLButtonElement>(
          `.byok-select-menu [data-value="${value}"]`,
        )!
        .click();
      assert.equal(triggers[0].textContent, label);
    }
    timeout.value = "901";
    timeout.dispatchEvent(
      new (s.window.Event as unknown as typeof Event)("input", {
        bubbles: true,
      }),
    );
    s.root.querySelector(".byok-editor")!.dispatchEvent(
      new (s.window.Event as unknown as typeof Event)("submit", {
        cancelable: true,
      }),
    );
    assert.equal(timeout.getAttribute("aria-invalid"), "true");
    assert.equal(
      s.client.state.byok!.providers[0].transport.response_headers_timeout_ms,
      180000,
    );
  } finally {
    s.cleanup();
  }
});

test("saving a provider after reselecting its protocol preserves its model controls", async () => {
  const s = await mount("byok-connected");
  try {
    const provider = s.client.state.byok!.providers[0];
    const before = provider.models[0].reasoning;
    assert.ok(before?.levels.length);
    s.click('[aria-label="Models"]');
    s.click(".byok-endpoint");
    const protocol = '[role="combobox"][aria-label="API protocol"]';
    for (const value of ["responses", "chat_completions", "responses"]) {
      s.click(protocol);
      s.click(`.byok-select-menu:not([hidden]) [data-value="${value}"]`);
    }
    s.click(".byok-editor-actions [type=submit]");
    await tick();
    assert.equal(s.root.querySelector(".byok-editor"), null);
    assert.deepEqual(
      s.client.state.byok!.providers[0].models[0].reasoning,
      before,
    );
  } finally {
    s.cleanup();
  }
});

test("BYOK price coefficient scales official rates and clears on a non-proportional edit", async () => {
  const s = await mount("byok-connected");
  try {
    s.click('[aria-label="Models"]');
    s.click(".byok-edit-model");
    const coefficient = s.root.querySelector<HTMLInputElement>(
      '[aria-label="Price coefficient · official"]',
    )!;
    assert.equal(coefficient.value, "1");
    coefficient.value = "0.02";
    coefficient.dispatchEvent(
      new (s.window.Event as unknown as typeof Event)("input", {
        bubbles: true,
      }),
    );
    assert.equal(
      s.root.querySelector<HTMLInputElement>('[aria-label="Input · $ / 1M"]')!
        .value,
      "0.2",
    );
    assert.equal(
      s.root.querySelector<HTMLInputElement>('[aria-label="Output · $ / 1M"]')!
        .value,
      "1",
    );
    coefficient.value = "2";
    coefficient.dispatchEvent(
      new (s.window.Event as unknown as typeof Event)("input", {
        bubbles: true,
      }),
    );
    assert.match(
      s.root.querySelector(".byok-coefficient-status")!.textContent!,
      /^100% markup$/,
    );
    const output = s.root.querySelector<HTMLInputElement>(
      '[aria-label="Output · $ / 1M"]',
    )!;
    output.value = "1.1";
    output.dispatchEvent(
      new (s.window.Event as unknown as typeof Event)("input", {
        bubbles: true,
      }),
    );
    assert.equal(coefficient.value, "");
    assert.match(
      s.root.querySelector(".byok-coefficient-status")!.textContent!,
      /custom/i,
    );
    coefficient.value = "0.00001";
    s.root.querySelector(".byok-editor")!.dispatchEvent(
      new (s.window.Event as unknown as typeof Event)("submit", {
        cancelable: true,
      }),
    );
    assert.equal(coefficient.getAttribute("aria-invalid"), "true");
  } finally {
    s.cleanup();
  }
});

test("full BYOK tests show mixed outcomes; row retests preserve full feedback and DOM", async () => {
  const s = await mount("byok-connected", (client) => {
    const provider = client.state.byok!.providers[0];
    provider.last_test = undefined;
    provider.last_test_ms = undefined;
    provider.credential_status = "present";
  });
  try {
    const provider = s.client.state.byok!.providers[0];
    provider.last_test = undefined;
    provider.last_test_ms = undefined;
    provider.credential_status = "present";
    const ids = provider.models.map((m) => m.id);
    for (const id of ids.slice(1)) s.client.fixtureUnavailableModels.add(id);
    s.click('[aria-label="Models"]');
    const form = s.root.querySelector(".byok-key-form")!;
    const rows = Array.from(
      s.root.querySelectorAll<HTMLElement>(".byok-model-row"),
    );
    const feedback = s.root.querySelector<HTMLElement>(".byok-feedback")!;
    assert.equal(rows.length, ids.length);
    assert.ok(
      rows.every((r) => r.querySelector(".byok-model-health-dot.is-missing")),
    );
    assert.match(
      s.root.querySelector(".byok-price-caption")!.textContent!,
      /cache read/,
    );
    assert.equal(
      rows[0].querySelector(".byok-model-price")!.textContent!.split(" / ")
        .length,
      3,
    );
    s.click(".byok-test-connection");
    await tick(100);
    assert.ok(rows.every((r) => r.getAttribute("aria-busy") === "true"));
    assert.ok(
      rows.every((r) => r.querySelector(".byok-model-health-dot.is-checking")),
    );
    await tick(750);
    assert.equal(s.root.querySelector(".byok-key-form"), form);
    assert.equal(s.root.querySelector(".byok-model-row"), rows[0]);
    assert.match(
      feedback.textContent!,
      new RegExp(`successful.*1/${ids.length} models available`, "i"),
    );
    assert.equal(feedback.querySelector(".byok-test-spinner"), null);
    assert.doesNotMatch(feedback.textContent!, /Testing/);
    assert.ok(rows[0].querySelector(".byok-model-health-dot.is-valid"));
    assert.ok(rows[1].querySelector(".byok-model-health-dot.is-invalid"));
    assert.ok(
      rows.every(
        (r) => r.querySelector(".byok-model-health-time")!.textContent,
      ),
    );
    const fullSummary = structuredClone(provider.last_test!.full_test);
    const otherDate = provider.last_test!.models.find(
      (m) => m.model_id === ids[0],
    )!.tested_at;
    const fullFeedback = feedback.textContent;
    s.client.fixtureUnavailableModels.delete(ids[1]);
    (rows[1].querySelector(".byok-model-test") as HTMLButtonElement).click();
    await tick(100);
    assert.match(
      rows[1].querySelector(".byok-model-health-title")!.textContent!,
      /Testing/,
    );
    assert.equal(rows[0].getAttribute("aria-busy"), null);
    assert.equal(feedback.textContent, fullFeedback);
    await tick(750);
    assert.ok(rows[1].querySelector(".byok-model-health-dot.is-valid"));
    assert.equal(feedback.textContent, fullFeedback);
    assert.deepEqual(provider.last_test!.full_test, fullSummary);
    assert.equal(
      provider.last_test!.models.find((m) => m.model_id === ids[0])!.tested_at,
      otherDate,
    );
    // A later failure replaces this model's success without changing full-test feedback.
    s.client.fixtureUnavailableModels.add(ids[1]);
    (rows[1].querySelector(".byok-model-test") as HTMLButtonElement).click();
    await tick(850);
    assert.ok(rows[1].querySelector(".byok-model-health-dot.is-invalid"));
    assert.equal(feedback.textContent, fullFeedback);
    s.client.fixtureUnavailableModels.add(ids[0]);
    s.click(".byok-test-connection");
    await tick(850);
    assert.ok(
      feedback.textContent!.includes(`0/${ids.length} models available`),
    );
    assert.equal(feedback.querySelector(".byok-test-spinner"), null);
    assert.doesNotMatch(feedback.textContent!, /Testing/);
    assert.ok(
      rows.every((r) => r.querySelector(".byok-model-health-dot.is-invalid")),
    );
    assert.equal(s.root.querySelector(".byok-model-row"), rows[0]);
  } finally {
    s.cleanup();
  }
});

test("configured model deletion stays authoritative over bundled presets", async () => {
  const { byokCatalog, previewByokProfile } = await import("../src/byok.js");
  const profile = previewByokProfile("valid");
  const deleted = profile.providers[0].models.shift()!;
  assert.ok(
    !byokCatalog(profile.providers)[0].models.some((m) => m.id === deleted.id),
  );
});

test("BYOK coefficient discounts cache writes, long context and tiers, with custom-rule detection and save/reopen", async () => {
  const s = await mount("byok-connected");
  try {
    s.click('[aria-label="Models"]');
    s.click(".byok-edit-model");
    const input = (label: string) =>
      s.root.querySelector<HTMLInputElement>(`[aria-label="${label}"]`)!;
    const edit = (label: string, value: string) => {
      const field = input(label);
      field.value = value;
      field.dispatchEvent(
        new (s.window.Event as unknown as typeof Event)("input", {
          bubbles: true,
        }),
      );
    };
    edit("Price coefficient · official", "0.02");
    assert.equal(input("Cache write · 30 minutes").value, "0.25");
    const rates = s.client.state.byok!.providers[0].models[0].pricing!;
    assert.equal(
      rates.input.decimal,
      "10",
      "editing does not mutate the saved model",
    );
    // Changing a base component preserves the ratios in every context/tier rule.
    edit("Input · $ / 1M", "0.4");
    assert.equal(input("Cache write · 30 minutes").value, "0.5");
    assert.equal(input("Price coefficient · official").value, "");
    edit("Price coefficient · official", "0.02");
    edit("Cache write · 30 minutes", "0.3");
    assert.equal(
      input("Price coefficient · official").value,
      "",
      "advanced tariffs participate in common-coefficient detection",
    );
    edit("Price coefficient · official", "0.02");
    s.root.querySelector(".byok-editor")!.dispatchEvent(
      new (s.window.Event as unknown as typeof Event)("submit", {
        cancelable: true,
      }),
    );
    await tick(100);
    const saved = s.client.state.byok!.providers[0].models[0].pricing!;
    const official = (await import("../../bridge-contracts/src/index.js"))
      .BYOK_OFFICIAL_PRICES.openai["gpt-6-astra"];
    for (const rule of saved.byok_policy!.variants) {
      const reference = official.byok_policy.variants.find(
        (r) => r.id === rule.id,
      )!;
      for (const key of [
        "input",
        "output",
        "cache_read",
        "cache_write_30m",
        "cache_write_12h",
      ] as const)
        assert.ok(
          Math.abs(
            Number(rule[key]!.decimal) - Number(reference[key]!.decimal) * 0.02,
          ) < 1e-10,
          `${rule.id} ${key}`,
        );
    }
    s.click(".byok-edit-model");
    assert.equal(input("Price coefficient · official").value, "0.02");
    edit("Price coefficient · official", "0.0001");
    assert.equal(
      input("Cache read · $ / 1M").value,
      "0.0001",
      "small coefficients retain cache-price precision",
    );
  } finally {
    s.cleanup();
  }
});
