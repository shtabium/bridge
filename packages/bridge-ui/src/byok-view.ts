import { readText, type TextValue } from "../../bridge-i18n/src/index.js";
import { currentLocale } from "../../bridge-i18n/src/index.js";
import {
  t,
  bindText,
  withText,
  bindAttribute,
  bindProperty,
  bindMarkup,
} from "../../bridge-i18n/src/index.js";
import type {
  ByokProvider,
  ByokModel,
  Command,
} from "../../bridge-contracts/src/index.js";
import { byokBlockReason, byokCatalog } from "./byok.js";
import { mountByokEditor } from "./byok-editor.js";
import { providerLogo } from "./byok-logos.js";

type Options = {
  document: Document;
  providers(): ByokProvider[];
  mutate(command: Command, preserveSurface?: boolean): Promise<void>;
  storeKey?(providerId: string, secret: string): Promise<void>;
  select(provider: ByokProvider, model: ByokModel): void;
  addCustom(): void;
  currencyControl?(refresh: () => void): HTMLElement;
  formatMoney?(money: NonNullable<ByokModel["pricing"]>["input"]): string;
  hint?(target: HTMLElement, text: string): void;
};

/** One provider workspace, shared by the injected UI and the live-reloading studio. */
export function mountByokModels(body: HTMLElement, options: Options) {
  const d = options.document;
  const node = <K extends keyof HTMLElementTagNameMap>(
    tag: K,
    className = "",
    text: TextValue = "",
  ) => {
    const n = d.createElement(tag);
    n.className = className;
    bindText(n, () => readText(text));
    return n;
  };
  const action = (text: TextValue, run: () => void, className = "") => {
    const b = node("button", className, text);
    b.type = "button";
    b.onclick = run;
    return b;
  };
  let selected = byokCatalog(options.providers())[0]?.id ?? "";
  let query = "";
  let running = false;
  let paintedCatalog = "";
  let syncProvider: (
    provider: ByokProvider,
    updateFeedback: boolean,
  ) => boolean;
  const feedbackTransitions = new WeakMap<HTMLElement, symbol>();
  const savedUntil = new Map<string, number>();
  const keyTitles = new Map<
    string,
    {
      node: HTMLElement;
      timer?: ReturnType<typeof setTimeout>;
      value?: "unset" | "saved" | "set";
      animations?: Animation[];
    }
  >();
  const historyText = (provider: ByokProvider) => {
    const test = provider.last_test?.full_test;
    if (!test) return "";
    const when = new Date(test.tested_at);
    const date = Number.isNaN(when.getTime())
      ? ""
      : new Intl.DateTimeFormat(currentLocale(), {
          month: "short",
          day: "numeric",
          hour: "2-digit",
          minute: "2-digit",
          second: "2-digit",
          hour12: false,
        }).format(when);
    const count =
      " · " +
      t("models.availability", {
        available: test.available,
        total: test.total,
      });
    return t("message.last.test.p0.p1p2.p3s", {
      p0: date,
      p1: test.success ? t("common.successful") : t("common.failed"),
      p2: count,
      p3: (test.elapsed_ms / 1000).toLocaleString(currentLocale(), {
        maximumFractionDigits: 1,
      }),
    });
  };
  // Feedback owns its entire content. bindText deliberately preserves children,
  // so a terminal status must explicitly retire the previous progress subtree.
  function setFeedback(message: HTMLElement, text: () => string) {
    feedbackTransitions.delete(message);
    message.replaceChildren();
    bindText(message, text);
  }
  function showHistory(message: HTMLElement, provider: ByokProvider) {
    const text = historyText(provider);
    if (!text) return;
    setFeedback(message, () => historyText(provider));
    message.classList.toggle(
      "is-error",
      provider.last_test?.full_test?.success === false,
    );
    message.classList.toggle(
      "is-success",
      provider.last_test?.full_test?.success === true,
    );
  }
  function settleResult(message: HTMLElement, providerId: string) {
    const transition = Symbol();
    feedbackTransitions.set(message, transition);
    message.classList.add("is-result");
    const stillCurrent = () =>
      message.isConnected &&
      selected === providerId &&
      feedbackTransitions.get(message) === transition &&
      !message.classList.contains("is-pending");
    setTimeout(() => {
      if (!stillCurrent()) return;
      message.classList.add("is-changing");
      setTimeout(() => {
        if (!stillCurrent()) return;
        const current = options.providers().find((p) => p.id === providerId);
        if (current?.last_test) showHistory(message, current);
        message.classList.remove("is-changing", "is-result");
      }, 180);
    }, 4200);
  }

  const toolbar = node("div", "byok-toolbar");
  const search = node("input", "byok-search");
  search.type = "search";
  bindProperty(search, "placeholder", () =>
    t("message.search.providers.or.models"),
  );
  bindAttribute(search, "aria-label", () =>
    t("message.search.providers.or.models"),
  );
  const custom = action("", options.addCustom, "byok-subtle-button");
  custom.innerHTML =
    '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5 12h14"/><path d="M12 5v14"/></svg>';
  custom.append(node("span", "", () => t("message.custom")));
  const toolbarActions = node("div", "byok-toolbar-actions");
  toolbarActions.append(custom);
  toolbar.append(search, toolbarActions);
  const workspace = node("div", "byok-workspace");
  const rail = node("nav", "byok-providers");
  bindAttribute(rail, "aria-label", () => t("message.providers"));
  const detail = node("section", "byok-detail");
  bindAttribute(detail, "aria-label", () => t("message.provider.models"));
  workspace.append(rail, detail);
  body.append(toolbar, workspace);
  search.oninput = () => {
    query = search.value.trim().toLowerCase();
    paint();
  };
  function emptyState(title: TextValue, description: TextValue) {
    const empty = node("div", "byok-empty-state");
    const mark = node("span", "byok-empty-mark");
    mark.innerHTML =
      '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true"><circle cx="10.5" cy="10.5" r="6.5"/><path d="m16 16 4 4M8 10.5h5"/></svg>';
    empty.append(mark, node("strong", "", title), node("p", "", description));
    return empty;
  }
  function modelPrice(model: ByokModel) {
    const format =
      options.formatMoney ??
      ((money: NonNullable<ByokModel["pricing"]>["input"]) =>
        "$" + money.decimal);
    const rates = model.pricing;
    return rates
      ? format(rates.input) +
          " / " +
          format(rates.output) +
          " / " +
          (rates.cached_input ? format(rates.cached_input) : "—")
      : "— / — / —";
  }
  function visibleProviders(providers: ByokProvider[]) {
    return providers.filter((p) =>
      `${p.name} ${p.id}`.toLowerCase().includes(query),
    );
  }
  function paintRail(visible: ByokProvider[]) {
    rail.replaceChildren();
    if (!visible.length)
      rail.append(
        emptyState(
          () => t("message.no.providers.found"),
          () => t("message.try.another.provider.name"),
        ),
      );
    for (const p of visible) {
      const b = action(
        "",
        () => {
          selected = p.id;
          paint();
        },
        "byok-provider",
      );
      b.dataset.providerId = p.id;
      b.setAttribute("aria-pressed", String(p.id === selected));
      const mark = providerLogo(d, p.id);
      mark.classList.add("byok-provider-mark");
      mark.setAttribute("aria-hidden", "true");
      const copy = node("span", "byok-provider-copy");
      copy.append(
        node("strong", "", p.name),
        node("small", "", () => t("models.count", { count: p.models.length })),
      );
      const dot = node("span", `byok-status-dot is-${p.credential_status}`);
      bindAttribute(
        dot,
        "aria-label",
        () => byokBlockReason(p) ?? t("message.connected"),
      );
      b.append(mark, copy, dot);
      rail.append(b);
    }
  }
  function syncCatalog(updateFeedback = true) {
    if (toolbar.hidden) return;
    const configured = options.providers();
    const signature = JSON.stringify(configured);
    if (signature === paintedCatalog) return;
    const providers = byokCatalog(configured);
    const current = providers.find((p) => p.id === selected);
    if (current && syncProvider(current, updateFeedback)) {
      paintedCatalog = signature;
      paintRail(visibleProviders(providers));
      return;
    }
    const previous = selected;
    const input = detail.querySelector<HTMLInputElement>(
      'input[type="password"]',
    );
    const focused =
      !!input &&
      (body.getRootNode() as ShadowRoot | Document).activeElement === input;
    const scrollTop = body.scrollTop;
    paint(configured);
    body.scrollTop = scrollTop;
    if (selected !== previous || !input) return;
    const replacement = detail.querySelector<HTMLInputElement>(
      'input[type="password"]',
    );
    if (!replacement) return;
    replacement.value = input.value;
    if (replacement.value)
      replacement.dispatchEvent(new d.defaultView!.Event("input"));
    if (focused) {
      replacement.focus({ preventScroll: true });
      replacement.setSelectionRange(input.selectionStart, input.selectionEnd);
    }
  }
  function paint(configured = options.providers()) {
    paintedCatalog = JSON.stringify(configured);
    syncProvider = () => false;
    const providers = byokCatalog(configured);
    const visible = visibleProviders(providers);
    const matchesModel = (m: ByokModel) =>
      `${m.label} ${m.id}`.toLowerCase().includes(query);
    const current = providers.find((p) => p.id === selected);
    if (
      !current ||
      (query &&
        !visible.some((p) => p.id === selected) &&
        !current.models.some(matchesModel))
    )
      selected =
        visible[0]?.id ??
        providers.find((p) => p.models.some(matchesModel))?.id ??
        selected;
    paintRail(visible);
    detail.replaceChildren();
    const found = providers.find((p) => p.id === selected);
    const models = found?.models.filter(matchesModel) ?? [];
    if (!found || (query && !models.length)) {
      detail.classList.add("is-empty");
      detail.append(
        emptyState(
          () => t("message.no.models.found"),
          () => t("message.try.another.model.name.or.id"),
        ),
      );
      return;
    }
    let provider: ByokProvider = found;
    const edit = (model: ByokModel | null, create = false) => {
      toolbar.hidden = true;
      mountByokEditor(detail, provider, model, {
        document: d,
        save: options.mutate,
        create,
        close: () => {
          toolbar.hidden = false;
          paint();
        },
      });
    };
    detail.classList.remove("is-empty");
    const header = node("div", "byok-provider-heading");
    const headingCopy = node("div");
    const endpoint = action(
      provider.base_url,
      () => edit(null),
      "byok-endpoint",
    );
    bindAttribute(endpoint, "aria-label", () =>
      t("message.edit.p0.endpoint", { p0: provider.name }),
    );
    headingCopy.append(node("h3", "", provider.name), endpoint);
    const providerId = provider.id;
    const local = (() => {
      try {
        return ["127.0.0.1", "localhost", "[::1]"].includes(
          new URL(provider.base_url).hostname,
        );
      } catch {
        return false;
      }
    })();
    let connected = !byokBlockReason(provider);
    const badge = node(
      "span",
      `byok-status${connected ? " is-connected" : ""}`,
      () =>
        connected
          ? t("message.connected")
          : provider.credential_status === "invalid"
            ? t("message.invalid.key")
            : provider.credential_status === "checking"
              ? t("message.checking")
              : provider.credential_status === "present"
                ? t("message.test.required")
                : provider.credential_status === "unknown"
                  ? t("message.test.failed")
                  : t("message.not.connected"),
    );
    const statusLamp = node(
      "span",
      `byok-status-dot is-${provider.credential_status}`,
    );
    statusLamp.setAttribute("aria-hidden", "true");
    badge.append(statusLamp);
    const settings = action(
      () => t("message.edit.provider"),
      () => edit(null),
      "byok-text-button",
    );
    settings.append(node("span", "", ""));
    settings.lastElementChild!.innerHTML =
      '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M18 8L22 12L18 16"/><path d="M2 12H22"/></svg>';
    const headerActions = node("div", "byok-provider-header-actions");
    headerActions.append(badge, settings);
    header.append(headingCopy, headerActions);
    detail.append(header);
    const form = node("form", "byok-key-form");
    const keyLabel = node("label", "byok-key-label");
    const keyHeading = node("span", "byok-key-heading");
    let titleState = keyTitles.get(provider.id);
    if (!titleState) {
      const title = node("span", "byok-key-title");
      title.append(
        node("span", "byok-key-title-base", () =>
          local ? t("message.local.server") : t("message.api.key.is.set"),
        ),
      );
      if (!local)
        title.append(
          node("span", "byok-key-title-unset", () => t("message.set.api.key")),
          node("span", "byok-key-title-saved", () =>
            t("message.api.key.saved.successfully"),
          ),
        );
      for (const label of Array.from(title.children))
        label.setAttribute("aria-hidden", "true");
      titleState = { node: title };
      keyTitles.set(provider.id, titleState);
    }
    // Keep the animated title through connection-test repaints.
    const keyTitle = titleState.node;
    const syncSavedTitle = () => {
      clearTimeout(titleState.timer);
      const current =
        options.providers().find((p) => p.id === providerId) ?? provider;
      const missing = current!.credential_status === "missing";
      const until = savedUntil.get(providerId) ?? 0;
      const saved = !local && until > Date.now();
      const value = saved ? "saved" : !local && missing ? "unset" : "set";
      const changed =
        titleState.value !== undefined && titleState.value !== value;
      const layers = Array.from(keyTitle.children) as HTMLElement[];
      const before =
        changed && keyTitle.isConnected
          ? layers.map((layer) => {
              const style = d.defaultView!.getComputedStyle(layer);
              return { opacity: style.opacity, transform: style.transform };
            })
          : undefined;
      if (changed)
        titleState.animations?.forEach((animation) => animation.cancel());
      keyTitle.classList.toggle("is-saved", saved);
      keyTitle.classList.toggle("is-unset", !local && missing);
      titleState.value = value;
      if (
        before &&
        !d.defaultView?.matchMedia("(prefers-reduced-motion: reduce)").matches
      ) {
        // Explicit animations survive the test-result repaint/reparent of this title.
        titleState.animations = layers.flatMap((layer, index) => {
          if (typeof layer.animate !== "function") return [];
          const active = layer.classList.contains(
            value === "saved"
              ? "byok-key-title-saved"
              : value === "unset"
                ? "byok-key-title-unset"
                : "byok-key-title-base",
          );
          return [
            layer.animate(
              [
                before[index],
                {
                  opacity: active ? "1" : "0",
                  transform: active ? "translateY(0)" : "translateY(-5px)",
                },
              ],
              { duration: 420, easing: "cubic-bezier(.22,1,.36,1)" },
            ),
          ];
        });
      }
      bindAttribute(keyTitle, "aria-label", () =>
        local
          ? t("message.local.server")
          : saved
            ? t("message.api.key.saved.successfully")
            : missing
              ? t("message.set.api.key")
              : t("message.api.key.is.set"),
      );
      if (saved)
        titleState.timer = setTimeout(syncSavedTitle, until - Date.now());
    };
    syncSavedTitle();
    keyHeading.append(keyTitle);
    if (!local) {
      const vault = node("small", "byok-vault-note", () =>
        t("message.all.keys.stay.in.your.local.secure.os.vault"),
      );
      keyHeading.append(vault);
    }
    keyLabel.append(keyHeading);
    const keyRow = node("div", "byok-key-row");
    const input = node("input");
    input.type = "password";
    input.autocomplete = "new-password";
    input.spellcheck = false;
    bindProperty(input, "placeholder", () =>
      connected
        ? t("message.replace.api.key")
        : t("message.enter.your.api.key"),
    );
    bindAttribute(input, "aria-label", () =>
      t("message.p0.api.key", { p0: provider.name }),
    );
    input.hidden = local;
    input.disabled = local;
    const submit = node("button", "byok-connect", () =>
      local
        ? connected
          ? t("message.reconnect")
          : t("message.connect.local.server")
        : connected
          ? t("message.replace.key")
          : t("message.connect"),
    );
    submit.type = "submit";
    keyRow.append(input, submit);
    keyLabel.append(keyRow);
    form.append(keyLabel);
    const feedback = node("p", "byok-feedback");
    feedback.setAttribute("role", "status");
    feedback.setAttribute("aria-live", "polite");
    if (
      provider.credential_status === "invalid" ||
      provider.credential_status === "revoked"
    )
      setFeedback(feedback, () =>
        t("message.this.key.was.rejected.replace.it.to.unlock.models"),
      );
    else if (provider.credential_status === "valid")
      setFeedback(feedback, () => t("message.connection.verified"));
    else if (provider.credential_status === "present")
      setFeedback(feedback, () =>
        t("message.key.saved.test.the.connection.to.unlock.models"),
      );
    else if (provider.credential_status === "unknown")
      setFeedback(feedback, () =>
        t(
          "message.test.failed.no.valid.response.check.model.access.and.your.connection",
        ),
      );
    if (provider.last_test && provider.credential_status !== "missing")
      showHistory(feedback, provider);
    const manage = node("div", "byok-key-actions byok-key-status-row");
    manage.append(feedback);
    const test = action(
      () => t("message.test"),
      () => void saveAndTest(),
      "byok-test-connection",
    );
    bindAttribute(test, "aria-label", () => t("message.test.connection"));
    const testAnchor = node("span", "byok-key-test-anchor byok-action-anchor");
    testAnchor.append(test);
    keyRow.append(testAnchor);
    const updateTest = () => {
      test.disabled =
        !local &&
        !input.value.trim() &&
        provider.credential_status === "missing";
      options.hint?.(
        testAnchor,
        test.disabled
          ? t("message.enter.an.api.key.to.test.this.connection")
          : t(
              "message.test.every.model.in.this.list.each.model.must.return.the.exact.reply.test.succ",
            ),
      );
    };
    updateTest();
    input.oninput = () => {
      updateTest();
      syncModels.forEach((sync) => sync());
    };
    input.onchange = () => {
      if (input.value.trim()) void saveAndTest();
    };
    let syncRemove = () => {};
    if (!local) {
      const remove = action(
        "",
        () =>
          void run(
            async () => {
              await options.mutate({
                command: "byok_credential_remove",
                payload: { provider_id: provider.id },
              });
              savedUntil.delete(providerId);
              syncSavedTitle();
            },
            () => t("message.removing.key"),
          ),
        "byok-text-button byok-remove-key",
      );
      bindAttribute(remove, "aria-label", () =>
        t("message.remove.saved.api.key"),
      );
      const normal = node("span", "byok-remove-key-label", () =>
        t("message.remove.key"),
      );
      const hovered = node("span", "byok-remove-key-confirm", () =>
        t("message.remove.saved.api.key.2"),
      );
      normal.setAttribute("aria-hidden", "true");
      hovered.setAttribute("aria-hidden", "true");
      remove.append(normal, hovered);
      syncRemove = () => {
        if (provider.credential_status === "missing") remove.remove();
        else if (remove.parentElement !== manage) manage.append(remove);
      };
      syncRemove();
    }
    const controls = () =>
      Array.from(
        detail.querySelectorAll<HTMLButtonElement | HTMLInputElement>(
          "button,input",
        ),
      );
    async function run(
      work: () => Promise<void>,
      label: TextValue = () => t("message.testing.connection"),
      modelId?: string,
    ) {
      if (running) return;
      running = true;
      const testedProviderId = provider.id;
      let rowError: string | undefined;
      const started = performance.now();
      const previousControls = controls().map((control) => ({
        control,
        disabled: control.disabled,
      }));
      controls().forEach((c) => (c.disabled = true));
      search.disabled = custom.disabled = true;
      rail
        .querySelectorAll<HTMLButtonElement>("button")
        .forEach((button) => (button.disabled = true));
      form.setAttribute("aria-busy", "true");
      if (!modelId) feedback.className = "byok-feedback is-pending";
      const spinner = node("span", "byok-test-spinner");
      spinner.innerHTML =
        '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 12a9 9 0 1 1-6.219-8.56"/></svg>';
      const progress = node("span");
      if (!modelId) feedback.replaceChildren(spinner, progress);
      const tick = () => {
        bindText(progress, () =>
          t("common.elapsed", {
            text: readText(label) + "…",
            seconds: ((performance.now() - started) / 1000).toLocaleString(
              currentLocale(),
              { maximumFractionDigits: 1 },
            ),
          }),
        );
        if (readText(label) === t("message.testing.connection")) {
          for (const row of Array.from(
            list.querySelectorAll<HTMLElement>("[data-model-id]"),
          )) {
            if (modelId && row.dataset.modelId !== modelId) continue;
            const status = row.querySelector<HTMLElement>(
              ".byok-model-health-title",
            );
            if (status) bindText(status, () => progress.textContent);
            const dot = row.querySelector<HTMLElement>(
              ".byok-model-health-dot",
            );
            if (dot) {
              dot.className =
                "byok-status-dot byok-model-health-dot is-checking";
              bindAttribute(dot, "aria-label", () =>
                t("message.testing.model"),
              );
            }
            row.setAttribute("aria-busy", "true");
          }
        }
      };
      tick();
      const timer = setInterval(tick, 100);
      try {
        await work();
        running = false;
        if (body.isConnected) {
          syncCatalog(!modelId);
          const message = detail.querySelector(".byok-feedback");
          if (
            message &&
            selected === testedProviderId &&
            readText(label) !== t("message.removing.key") &&
            !modelId
          ) {
            const tested = options.providers().find((p) => p.id === selected);
            setFeedback(message as HTMLElement, () =>
              readText(label) === t("message.testing.connection")
                ? t("models.testResult", {
                    success: tested?.last_test?.success ? "yes" : "no",
                    available:
                      tested?.last_test?.models?.filter((m) => m.success)
                        .length ?? 0,
                    total: tested?.models.length ?? 0,
                    seconds: (
                      (tested?.last_test_ms ?? performance.now() - started) /
                      1000
                    ).toLocaleString(currentLocale(), {
                      maximumFractionDigits: 1,
                    }),
                  })
                : t("common.elapsed", {
                    text:
                      readText(label) === t("message.fetching.models")
                        ? t("message.models.updated")
                        : t("message.done"),
                    seconds: (
                      (performance.now() - started) /
                      1000
                    ).toLocaleString(currentLocale(), {
                      maximumFractionDigits: 1,
                    }),
                  }),
            );
            message.classList.add("is-success");
            settleResult(message as HTMLElement, testedProviderId);
          }
        }
      } catch (error) {
        running = false;
        if (modelId)
          rowError =
            error instanceof Error
              ? error.message
              : t("message.test.request.unavailable");
        if (body.isConnected) {
          syncCatalog(!modelId);
          const message = detail.querySelector(".byok-feedback");
          if (message && selected === testedProviderId && !modelId) {
            setFeedback(message as HTMLElement, () =>
              t("common.elapsed", {
                text:
                  error instanceof Error
                    ? error.message
                    : t("message.connection.unavailable"),
                seconds: ((performance.now() - started) / 1000).toLocaleString(
                  currentLocale(),
                  { maximumFractionDigits: 1 },
                ),
              }),
            );
            if (readText(label) === t("message.testing.connection")) {
              const current = options
                .providers()
                .find((p) => p.id === testedProviderId);
              const availability = node("span");
              bindText(
                availability,
                () =>
                  " · " +
                  t("models.availability", {
                    available:
                      current?.last_test?.models?.filter((m) => m.success)
                        .length ?? 0,
                    total: current?.models.length ?? 0,
                  }),
              );
              message.append(availability);
            }
            message.classList.add("is-error");
            settleResult(message as HTMLElement, testedProviderId);
          }
        }
      } finally {
        if (!modelId) feedback.classList.remove("is-pending");
        clearInterval(timer);
        running = false;
        list
          .querySelectorAll("[aria-busy]")
          .forEach((row) => row.removeAttribute("aria-busy"));
        previousControls.forEach(
          ({ control, disabled }) => (control.disabled = disabled),
        );
        if (form.isConnected) {
          syncConnection(false);
          if (modelId && rowError) {
            const row = Array.from(
              list.querySelectorAll<HTMLElement>("[data-model-id]"),
            ).find((r) => r.dataset.modelId === modelId);
            const outcome = provider.last_test?.models?.find(
              (m) => m.model_id === modelId,
            );
            // An admission/transport error must be visible even without a new model outcome.
            if (row && (!outcome || outcome.success)) {
              bindText(row.querySelector(".byok-model-health-title")!, () =>
                t("message.test.request.failed"),
              );
              options.hint?.(
                row.querySelector<HTMLElement>(".byok-model-health")!,
                rowError,
              );
            }
          }
        }
        search.disabled = custom.disabled = false;
        rail
          .querySelectorAll<HTMLButtonElement>("button")
          .forEach((button) => (button.disabled = false));
        form.removeAttribute("aria-busy");
      }
    }
    async function saveAndTest(modelId?: string) {
      if (running) return;
      let secret = modelId ? "" : input.value.trim();
      if (!modelId) input.value = "";
      if (!local && !secret && provider.credential_status === "missing") {
        input.focus();
        setFeedback(feedback, () => t("message.enter.an.api.key.first"));
        return;
      }
      await run(
        async () => {
          if (!options.providers().some((p) => p.id === provider.id) || local)
            await options.mutate(
              {
                command: "byok_provider_update",
                payload: {
                  provider: {
                    ...provider,
                    allow_insecure_loopback:
                      local || provider.allow_insecure_loopback,
                  },
                },
              },
              true,
            );
          if (secret) {
            if (!options.storeKey)
              throw Error(t("message.secure.credential.channel.unavailable"));
            try {
              await options.storeKey(provider.id, secret);
              savedUntil.set(provider.id, Date.now() + 2600);
              syncSavedTitle();
            } finally {
              secret = "";
            }
            await options.mutate(
              {
                command: "byok_credential_status",
                payload: { provider_id: provider.id },
              },
              true,
            );
          }
          await options.mutate(
            {
              command: "byok_provider_validate",
              payload: {
                provider_id: provider.id,
                ...(modelId ? { model_id: modelId } : {}),
              },
            },
            true,
          );
        },
        t("message.testing.connection"),
        modelId,
      );
      secret = "";
    }
    form.onsubmit = (event) => {
      event.preventDefault();
      void saveAndTest();
    };
    detail.append(form, manage);

    const modelHeader = node("div", "byok-model-list-heading");
    const modelActions = node("div", "byok-model-list-actions");
    const autoTest = action(
      () => t("message.auto.test"),
      () => {
        const next = autoTest.getAttribute("aria-checked") !== "true";
        autoTest.setAttribute("aria-checked", String(next));
        autoTest.disabled = true;
        void options
          .mutate(
            {
              command: "byok_provider_update",
              payload: {
                provider: {
                  ...(options.providers().find((p) => p.id === providerId) ??
                    provider),
                  test_on_startup: next,
                },
              },
            },
            true,
          )
          .catch(() => {
            autoTest.setAttribute("aria-checked", String(!next));
          })
          .finally(() => {
            autoTest.disabled = false;
          });
      },
      "byok-auto-test",
    );
    autoTest.setAttribute("role", "switch");
    autoTest.setAttribute("aria-checked", String(provider.test_on_startup));
    bindAttribute(autoTest, "aria-label", () => t("message.auto.test"));
    options.hint?.(autoTest, t("byok.startupTestHelp"));
    const autofetch = action(
      "",
      () =>
        void run(
          async () => {
            if (
              local &&
              (!provider.allow_insecure_loopback ||
                !options.providers().some((p) => p.id === providerId))
            )
              await options.mutate({
                command: "byok_provider_update",
                payload: {
                  provider: { ...provider, allow_insecure_loopback: true },
                },
              });
            await options.mutate({
              command: "byok_provider_discover",
              payload: { provider_id: provider.id },
            });
          },
          () => t("message.fetching.models"),
        ),
      "byok-autofetch",
    );
    autofetch.innerHTML =
      '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 3v12m-4-4 4 4 4-4M5 15v5h14v-5"/></svg>';
    autofetch.append(node("span", "", () => t("message.autofetch")));
    autofetch.disabled =
      !local && !["valid", "present"].includes(provider.credential_status);
    const fetchAnchor = node("span", "byok-action-anchor");
    fetchAnchor.append(autofetch);
    options.hint?.(
      fetchAnchor,
      autofetch.disabled
        ? t("message.add.an.api.key.to.fetch.models.from.this.provider")
        : t(
            "message.fetch.the.models.available.to.your.api.key.this.does.not.run.a.connection.test",
          ),
    );
    const addModel = action(
      "",
      () => {
        const base: ByokModel = provider.models[0] ?? {
          id: "",
          label: "",
          enabled: true,
          lifecycle: "unverified",
          source_url: null,
          catalog_revision: "user-configured",
          protocol: provider.protocol,
          parameters: {},
          request_options: undefined,
          capabilities: {
            streaming: true,
            tools: false,
            function_calling: false,
            structured_outputs: false,
            vision: false,
            previous_response_id: false,
          },
          limits: {
            context_tokens: 128000,
            max_output_tokens: 16384,
            request_body_bytes: 50331648,
            max_images: 0,
            max_inline_image_bytes: null,
            max_file_bytes: null,
            max_total_file_bytes: null,
            file_inputs: false,
          },
          reasoning: null,
          pricing: null,
        };
        edit(
          {
            ...structuredClone(base),
            id: "",
            label: "",
            pricing: null,
            lifecycle: "unverified",
            catalog_revision: "user-configured",
            parameters: {},
          },
          true,
        );
      },
      "byok-autofetch",
    );
    addModel.innerHTML =
      '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" aria-hidden="true"><path d="M5 12h14M12 5v14"/></svg>';
    addModel.append(node("span", "", () => t("message.model")));
    bindAttribute(addModel, "aria-label", () => t("message.add.model"));
    options.hint?.(addModel, t("message.add.a.model.to.this.provider"));

    const modelTitle = node("div", "byok-model-list-title");
    modelTitle.append(
      node("h4", "", () => t("message.models")),
      node("span", "byok-model-count", String(models.length)),
    );
    const priceCaption = node("div", "byok-price-caption");
    if (options.currencyControl)
      priceCaption.append(
        options.currencyControl(() => {
          for (const row of Array.from(
            list.querySelectorAll<HTMLElement>("[data-model-id]"),
          )) {
            const model = models.find((m) => m.id === row.dataset.modelId);
            const price = row.querySelector(".byok-model-price");
            if (price && model) {
              bindText(price, () => modelPrice(model));
            }
          }
        }),
      );
    const priceUnitLabel = node("small", "", () =>
      t("message.input.output.cache.read.per.1m.tokens"),
    );
    priceCaption.append(priceUnitLabel);
    modelActions.append(autoTest, fetchAnchor, addModel);
    const modelToolbar = node("div", "byok-model-toolbar");
    modelToolbar.append(priceCaption, modelActions);
    modelHeader.append(modelTitle, modelToolbar);
    detail.append(modelHeader);
    const list = node("div", "byok-model-list");
    const syncModels: (() => void)[] = [];
    for (const model of models) {
      const row = node("div", "byok-model-row");
      row.dataset.modelId = model.id;
      const copy = node("div", "byok-model-copy");
      const name = node("div", "byok-model-name");
      const health = node("span", "byok-model-health");
      const healthDot = node("span", "byok-model-health-dot");
      healthDot.setAttribute("role", "img");
      const healthCopy = node("span", "byok-model-health-copy");
      const healthTitle = node("span", "byok-model-health-title");
      const healthTime = node("small", "byok-model-health-time");
      const retest = action(
        "",
        () => void saveAndTest(model.id),
        "byok-model-test",
      );
      bindAttribute(
        retest,
        "aria-label",
        () => t("message.test.2") + model.label,
      );
      retest.innerHTML =
        '<svg xmlns="http://www.w3.org/2000/svg" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/></svg>';
      options.hint?.(
        retest,
        t(
          "message.test.this.model.only.the.short.request.may.incur.provider.charges",
        ),
      );
      healthCopy.append(healthTitle, healthTime);
      health.append(healthDot, healthCopy);
      name.append(node("strong", "", model.label));
      copy.append(name, node("small", "", model.id));
      const reason = byokBlockReason(provider, model);
      const price = node("span", "byok-model-price", modelPrice(model));
      options.hint?.(
        price,
        t(
          "message.input.output.cache.read.per.1m.tokens.a.dash.means.the.price.is.unknown",
        ),
      );
      if (!model.pricing) options.hint?.(price, t("message.price.unavailable"));
      const choose = action(
        "",
        () => options.select(provider, model),
        "byok-use-model",
      );
      const modelAction = node("span", "byok-model-action");
      if (reason) {
        modelAction.tabIndex = 0;
        bindAttribute(
          modelAction,
          "aria-label",
          () => `${model.label}: ${reason}`,
        );
      }
      const editButton = action("", () => edit(model), "byok-edit-model");
      bindAttribute(editButton, "aria-label", () =>
        t("message.edit.p0", { p0: model.label }),
      );
      editButton.innerHTML =
        '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m16 3 5 5-12 12-6 1 1-6Z"/><path d="m14 5 5 5"/></svg>';
      options.hint?.(
        editButton,
        t("message.edit.model.prices.limits.and.supported.settings"),
      );
      const lockedAction = node("span", "byok-lock-anchor");
      lockedAction.append(choose);
      options.hint?.(lockedAction, reason ?? t("message.use.this.model"));
      modelAction.append(retest, editButton, lockedAction);

      const syncModel = () => {
        const outcome = provider.last_test?.models?.find(
          (entry) => entry.model_id === model.id,
        );
        const state = outcome
          ? outcome.success
            ? "available"
            : "unavailable"
          : "untested";
        const description = outcome
          ? outcome.success
            ? t("message.available.on.this.endpoint")
            : t("message.last.test.failed") +
              (outcome.error_code === "BYOK_CREDENTIAL_REJECTED"
                ? t("message.http.401.key.rejected")
                : t("byok.testFailed"))
          : t("message.not.tested");
        healthDot.className =
          "byok-status-dot byok-model-health-dot " +
          (state === "available"
            ? "is-valid"
            : state === "unavailable"
              ? "is-invalid"
              : "is-missing");
        bindAttribute(
          healthDot,
          "aria-label",
          () => model.label + ": " + description,
        );
        bindText(healthTitle, () =>
          outcome
            ? outcome.success
              ? t("message.test.successful")
              : t("message.test.failed")
            : t("message.not.tested"),
        );
        bindText(healthTime, () =>
          outcome?.tested_at && Number.isFinite(Date.parse(outcome.tested_at))
            ? new Intl.DateTimeFormat(currentLocale(), {
                month: "short",
                day: "numeric",
                hour: "2-digit",
                minute: "2-digit",
                hour12: false,
              }).format(new Date(outcome.tested_at))
            : "",
        );
        options.hint?.(healthDot, description);
        retest.disabled =
          running || (!local && provider.credential_status === "missing");
        const reason = byokBlockReason(provider, model);
        choose.innerHTML = reason
          ? '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="5" y="10" width="14" height="11" rx="3"/><path d="M8 10V7a4 4 0 0 1 8 0v3"/></svg>'
          : '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5 12h14m-6-6 6 6-6 6"/></svg>';
        choose.disabled = !!reason;
        bindAttribute(
          choose,
          "aria-label",
          () => model.label + ": " + (reason ?? t("message.use.model")),
        );
        row.classList.toggle("is-locked", !!reason);
        if (reason) {
          modelAction.tabIndex = 0;
          bindAttribute(
            modelAction,
            "aria-label",
            () => model.label + ": " + reason,
          );
        } else {
          modelAction.removeAttribute("tabindex");
          modelAction.removeAttribute("aria-label");
        }
        options.hint?.(lockedAction, reason ?? t("message.use.this.model"));
      };
      syncModels.push(syncModel);
      syncModel();
      copy.append(price);
      row.append(copy, health, modelAction);
      list.append(row);
    }
    function syncConnection(updateFeedback = true) {
      connected = !byokBlockReason(provider);
      badge.classList.toggle("is-connected", connected);
      bindText(badge.firstChild!, () =>
        connected
          ? t("message.connected")
          : provider.credential_status === "invalid"
            ? t("message.invalid.key")
            : provider.credential_status === "present"
              ? t("message.test.required")
              : provider.credential_status === "unknown"
                ? t("message.test.failed")
                : t("message.not.connected"),
      );
      statusLamp.className = "byok-status-dot is-" + provider.credential_status;
      rail
        .querySelectorAll<HTMLElement>("[data-provider-id]")
        .forEach((entry) => {
          if (entry.dataset.providerId !== providerId) return;
          const dot = entry.querySelector<HTMLElement>(".byok-status-dot")!;
          dot.className = statusLamp.className;
          bindAttribute(
            dot,
            "aria-label",
            () => byokBlockReason(provider) ?? t("message.connected"),
          );
        });
      bindProperty(input, "placeholder", () =>
        connected
          ? t("message.replace.api.key")
          : t("message.enter.your.api.key"),
      );
      bindText(submit, () =>
        local
          ? connected
            ? t("message.reconnect")
            : t("message.connect.local.server")
          : connected
            ? t("message.replace.key")
            : t("message.connect"),
      );
      syncSavedTitle();
      syncRemove();
      updateTest();
      autoTest.setAttribute("aria-checked", String(provider.test_on_startup));
      autofetch.disabled =
        !local && !["valid", "present"].includes(provider.credential_status);
      syncModels.forEach((sync) => sync());
      if (updateFeedback) {
        feedback.className = "byok-feedback";
        setFeedback(feedback, () => "");
        if (provider.credential_status !== "missing")
          showHistory(feedback, provider);
      }
    }
    if (!models.length)
      list.append(
        node("p", "byok-empty", () =>
          provider.models.length
            ? t("message.no.matching.models")
            : t(
                "message.no.models.in.this.configuration.add.a.custom.model.or.edit.your.catalog",
              ),
        ),
      );
    detail.append(list);
    syncProvider = (current, updateFeedback) => {
      if (
        current.name !== provider.name ||
        current.base_url !== provider.base_url ||
        JSON.stringify(current.models) !== JSON.stringify(provider.models)
      )
        return false;
      if (JSON.stringify(current) !== JSON.stringify(provider)) {
        provider = current;
        syncConnection(updateFeedback);
      }
      return true;
    };
  }
  paint();
  return () => {
    if (!running) syncCatalog();
  };
}
