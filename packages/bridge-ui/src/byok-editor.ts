import {
  currentLocale,
  readText,
  type TextValue,
} from "../../bridge-i18n/src/index.js";
import {
  t,
  bindText,
  withText,
  bindAttribute,
  bindProperty,
  bindMarkup,
} from "../../bridge-i18n/src/index.js";
import type {
  ByokModel,
  ByokProvider,
  Command,
  Rates,
} from "../../bridge-contracts/src/index.js";
import { BYOK_OFFICIAL_PRICES } from "../../bridge-contracts/src/index.js";
import { createThinkingSelector } from "./thinking-selector.js";
import {
  commonPriceCoefficient,
  officialVariant,
  scaledPrice,
  tariffMoneyKeys,
} from "./byok-pricing.js";

type Options = {
  document: Document;
  save(command: Command): Promise<void>;
  close(): void;
  create?: boolean;
};

/** Metadata only. Credentials always use the separate secure transport. */
export function mountByokEditor(
  host: HTMLElement,
  provider: ByokProvider,
  model: ByokModel | null,
  options: Options,
) {
  const d = options.document;
  const node = <K extends keyof HTMLElementTagNameMap>(
    tag: K,
    text: TextValue = "",
  ) => {
    const n = d.createElement(tag);
    bindText(n, () => readText(text));
    return n;
  };
  const form = node("form");
  form.className = model ? "byok-editor" : "byok-editor is-provider";
  const fieldErrors = new Map<
    HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement,
    HTMLElement
  >();
  const errorText = (
    input: HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement,
    message: TextValue,
  ) => {
    let error = fieldErrors.get(input);
    if (!error) {
      error = node("small");
      error.className = "byok-field-error";
      error.setAttribute("role", "alert");
      input.parentElement?.append(error);
      fieldErrors.set(input, error);
    }
    bindText(error, () => readText(message));
    input.setAttribute("aria-invalid", "true");
    const target = input as HTMLElement & {
      __byokErrorTimer?: ReturnType<typeof setTimeout>;
    };
    if (target.__byokErrorTimer) clearTimeout(target.__byokErrorTimer);
    target.__byokErrorTimer = setTimeout(() => {
      error?.replaceChildren();
      input.removeAttribute("aria-invalid");
    }, 4800);
  };
  const clearError = (
    input: HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement,
  ) => {
    fieldErrors.get(input)?.replaceChildren();
    input.removeAttribute("aria-invalid");
  };
  const trimInput = (
    input: HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement,
  ) => {
    if (
      input instanceof d.defaultView!.HTMLInputElement ||
      input instanceof d.defaultView!.HTMLTextAreaElement
    ) {
      const value = input.value.trim();
      if (input.value !== value) {
        input.value = value;
        input.dispatchEvent(
          new d.defaultView!.Event("input", { bubbles: true }),
        );
      }
    }
  };
  const validateInputs = () => {
    let first: HTMLElement | null = null;
    for (const input of Array.from(
      form.querySelectorAll<
        HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement
      >("input,textarea,select"),
    )) {
      trimInput(input);
      clearError(input);
      if (input.disabled) continue;
      let message: TextValue = "";
      if (input.required && !input.value.trim())
        message = () => t("message.this.field.is.required");
      else if (
        input instanceof d.defaultView!.HTMLInputElement &&
        input.validity.badInput
      )
        message = () => t("message.enter.a.valid.number");
      else if (
        input.type === "url" &&
        input.value &&
        !/^https?:\/\//i.test(input.value)
      )
        message = () => t("message.enter.a.valid.http.s.url");
      else if (
        input instanceof d.defaultView!.HTMLInputElement &&
        input.type === "number" &&
        input.value
      ) {
        const field = input;
        const value = Number(field.value);
        if (!Number.isFinite(value))
          message = () => t("message.enter.a.valid.number");
        else if (field.min && value < Number(field.min))
          message = () =>
            t("validation.minimumValue", {
              value: Number(field.min).toLocaleString(currentLocale()),
            });
        else if (field.max && value > Number(field.max))
          message = () =>
            t("validation.maximumValue", {
              value: Number(field.max).toLocaleString(currentLocale()),
            });
        else if (
          field.step &&
          field.step !== "any" &&
          Math.abs(
            value / Number(field.step) - Math.round(value / Number(field.step)),
          ) > 1e-8
        )
          message = () => t("validation.step", { value: field.step });
      } else if (
        input instanceof d.defaultView!.HTMLInputElement &&
        input.pattern &&
        input.value &&
        !new RegExp(input.pattern).test(input.value)
      )
        message = () => t("message.use.a.supported.value");
      if (message) {
        errorText(input, message);
        first ??= input;
      }
    }
    first?.focus();
    return !first;
  };
  const heading = node("div");
  heading.className = "byok-editor-heading";
  const back = node("button");
  back.className = "byok-editor-back";
  bindAttribute(back, "aria-label", () => t("message.back.to.models"));
  back.innerHTML =
    '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m14 6-6 6 6 6"/></svg>';
  back.type = "button";
  back.onclick = options.close;
  const headingCopy = node("div");
  headingCopy.className = "byok-editor-heading-copy";
  headingCopy.append(
    node("h3", () => (model ? model.label : t("message.provider.settings"))),
    node("small", model ? provider.name : provider.name),
  );
  heading.append(back, headingCopy);
  form.append(heading);
  const p = structuredClone(provider),
    m = model ? structuredClone(model) : null;
  // Normalize profiles created before provider transport settings existed.
  p.transport = Object.assign(
    {
      connect_timeout_ms: 15_000,
      response_headers_timeout_ms: 180_000,
      stream_idle_timeout_ms: 60_000,
      total_timeout_ms: 1_800_000,
    },
    p.transport ?? {},
  );
  const section = (
    label: TextValue,
    description: TextValue = "",
    collapsible = false,
  ) => {
    const group = node(collapsible ? "details" : "section");
    group.className = "byok-editor-section";
    group.append(node(collapsible ? "summary" : "h4", label));
    if (readText(description)) group.append(node("p", description));
    form.append(group);
    return group;
  };
  let closeOpenMenu: (() => void) | null = null;
  let selectSequence = 0;
  const text = (
    group: HTMLElement,
    label: TextValue,
    value: string,
    update: (v: string) => void,
    type = "text",
    required = false,
  ) => {
    const row = node("label", label),
      input = node("input");
    input.type = type;
    input.value = value;
    input.required = required;
    bindAttribute(input, "aria-label", () => readText(label));
    input.oninput = () => {
      clearError(input);
      update(input.value);
    };
    input.onblur = () => trimInput(input);
    row.append(input);
    group.append(row);
    return input;
  };
  const numeric = (
    group: HTMLElement,
    label: TextValue,
    value: number | null | undefined,
    update: (v: number | null) => void,
  ) => {
    const input = text(
      group,
      label,
      value == null ? "" : String(value),
      (v) => update(v === "" ? null : Number(v)),
      "number",
    );
    input.min = "0";
    input.step = "1";
    return input;
  };
  const select = (
    group: HTMLElement,
    label: TextValue,
    value: string,
    choices: string[],
    update: (v: string) => void,
  ) => {
    const row = node("div");
    row.className = "byok-editor-select";
    const labelCopy = node("span", () => readText(label));
    labelCopy.className = "byok-editor-select-label";
    const shell = node("div");
    shell.className = "byok-select-shell";
    const input = node("select");
    input.className = "byok-editor-select-native";
    input.hidden = true;
    input.tabIndex = -1;
    bindAttribute(input, "aria-label", () => readText(label));
    const trigger = node("button");
    trigger.type = "button";
    trigger.className = "byok-select-trigger";
    trigger.setAttribute("role", "combobox");
    trigger.setAttribute("aria-haspopup", "listbox");
    trigger.setAttribute("aria-expanded", "false");
    bindAttribute(trigger, "aria-label", () => readText(label));
    const menuId = `byok-select-${++selectSequence}`;
    trigger.setAttribute("aria-controls", menuId);
    const selectedCopy = node("span");
    const chevron = node("span");
    chevron.className = "byok-select-chevron";
    chevron.innerHTML =
      '<svg viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m2.5 4.5 3.5 3 3.5-3"/></svg>';
    trigger.append(selectedCopy, chevron);
    const menu = node("div");
    menu.className = "byok-select-menu";
    menu.id = menuId;
    menu.setAttribute("role", "listbox");
    bindAttribute(menu, "aria-label", () => readText(label));
    menu.hidden = true;
    const display = (choice: string) =>
      (
        ({
          bearer: t("message.api.key") + " · Bearer",
          x_api_key: t("message.api.key") + " · x-api-key",
          google_api_key: t("message.p0.api.key", { p0: "Google" }),
        }) as Record<string, string>
      )[choice] ?? choice.replaceAll("_", " ");
    let selected = value;
    const setValue = (next: string, notify = false) => {
      if (!choices.includes(next)) return;
      const changed = next !== selected;
      selected = next;
      input.value = next;
      bindText(selectedCopy, () => display(next));
      for (const option of Array.from(
        menu.querySelectorAll<HTMLElement>("[role=option]"),
      ))
        option.setAttribute(
          "aria-selected",
          String(option.dataset.value === next),
        );
      if (notify && changed) {
        clearError(input);
        update(next);
      }
    };
    for (const choice of choices) {
      const option = node("option", () => display(choice));
      option.value = choice;
      input.append(option);
      const item = node("button", () => display(choice));
      item.type = "button";
      item.dataset.value = choice;
      item.setAttribute("role", "option");
      item.onclick = () => {
        setValue(choice, true);
        menu.hidden = true;
        trigger.setAttribute("aria-expanded", "false");
        trigger.focus();
      };
      menu.append(item);
    }
    const close = () => {
      menu.hidden = true;
      trigger.setAttribute("aria-expanded", "false");
      if (closeOpenMenu === close) closeOpenMenu = null;
    };
    const open = () => {
      closeOpenMenu?.();
      closeOpenMenu = close;
      menu.hidden = false;
      trigger.setAttribute("aria-expanded", "true");
      Array.from(menu.querySelectorAll<HTMLElement>("[role=option]"))
        .find((option) => option.dataset.value === selected)
        ?.focus();
    };
    trigger.onclick = () => (menu.hidden ? open() : close());
    trigger.onkeydown = (event) => {
      const index = choices.indexOf(selected);
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        const next =
          choices[
            (index + (event.key === "ArrowDown" ? 1 : -1) + choices.length) %
              choices.length
          ];
        setValue(next, true);
        if (menu.hidden) open();
      } else if (event.key === "Enter" || event.key === " ") {
        event.preventDefault();
        menu.hidden ? open() : close();
      } else if (event.key === "Escape") {
        event.preventDefault();
        close();
      }
    };
    row.append(labelCopy, shell);
    shell.append(trigger, menu, input);
    group.append(row);
    setValue(value);
    return { input, setValue };
  };
  const toggle = (
    group: HTMLElement,
    label: TextValue,
    value: boolean,
    update: (v: boolean) => void,
    description: TextValue = "",
  ) => {
    const row = node("label");
    row.className = "byok-editor-toggle";
    const copy = node("span");
    copy.append(node("strong", label));
    if (readText(description)) copy.append(node("small", description));
    const input = node("input");
    input.type = "checkbox";
    input.checked = value;
    input.setAttribute("role", "switch");
    bindAttribute(input, "aria-label", () => readText(label));
    input.onchange = () => update(input.checked);
    row.append(copy, input);
    group.append(row);
    return input;
  };
  const money = (decimal: string) => ({
    decimal,
    currency: "USD",
    scale: 6,
    rounding: "half_even" as const,
  });
  const priceInput = (
    group: HTMLElement,
    label: TextValue,
    value: Rates["input"] | null | undefined,
    update: (v: Rates["input"] | null) => void,
  ) => {
    const input = text(group, label, value?.decimal ?? "", (value) =>
      update(value.trim() ? money(value.trim()) : null),
    );
    input.type = "number";
    input.min = "0";
    input.step = "any";
    input.inputMode = "decimal";
    bindProperty(input, "placeholder", () => t("message.not.configured"));
    return input;
  };
  let syncPrices = () => {};
  if (!m) {
    const general = section(
      () => t("message.connection"),
      () =>
        t(
          "message.changing.the.endpoint.or.authentication.requires.a.new.connection.test",
        ),
    );
    text(
      general,
      () => t("message.provider.name"),
      p.name,
      (v) => (p.name = v.trim()),
      "text",
      true,
    );
    const auth = select(
      general,
      () => t("message.authentication"),
      p.auth_style,
      ["bearer", "x_api_key", "google_api_key"],
      (v) => (p.auth_style = v as ByokProvider["auth_style"]),
    );
    const endpoint = text(
      general,
      () => t("message.api.base.url"),
      p.base_url,
      (v) => (p.base_url = v.trim()),
      "url",
      true,
    );
    endpoint.parentElement?.classList.add("is-wide");
    const protocol = select(
      general,
      () => t("message.api.protocol"),
      p.protocol,
      [
        "responses",
        "chat_completions",
        "anthropic_messages",
        "gemini_generate_content",
        "local_native",
      ],
      (value) => {
        p.protocol = value as ByokProvider["protocol"];
        p.auth_style =
          value === "anthropic_messages"
            ? "x_api_key"
            : value === "gemini_generate_content"
              ? "google_api_key"
              : "bearer";
        auth.setValue(p.auth_style);
        for (const model of p.models) {
          model.protocol = p.protocol;
          const original = provider.models.find(
            (entry) => entry.id === model.id,
          );
          const restore = original?.protocol === p.protocol;
          model.request_options = restore
            ? structuredClone(original.request_options)
            : undefined;
          model.reasoning = restore
            ? structuredClone(original.reasoning)
            : null;
          model.parameters = restore
            ? structuredClone(original.parameters)
            : {};
        }
      },
    );
    const timeout = numeric(
      general,
      () => t("message.response.headers.timeout.seconds"),
      Math.round(p.transport.response_headers_timeout_ms / 1000),
      (value) => {
        if (value != null)
          p.transport.response_headers_timeout_ms = value * 1000;
      },
    );
    timeout.min = "15";
    timeout.max = "900";
    timeout.step = "1";
    bindProperty(timeout, "placeholder", () => "180");
    const preferences = section(() => t("message.preferences"));
    toggle(
      preferences,
      () => t("message.provider.enabled"),
      p.enabled,
      (v) => (p.enabled = v),
      () =>
        t("message.available.for.selection.after.a.successful.connection.test"),
    );
    toggle(
      preferences,
      () => t("message.allow.local.http"),
      p.allow_insecure_loopback,
      (v) => (p.allow_insecure_loopback = v),
      () => t("message.for.local.servers.on.localhost.127.0.0.1.or.1.only"),
    );
  } else {
    const general = section(() => t("message.model"));
    text(
      general,
      () => t("message.display.name"),
      m.label,
      (v) => (m.label = v.trim()),
      "text",
      true,
    );
    const id = text(
      general,
      () => t("message.api.model.id"),
      m.id,
      (v) => (m.id = v.trim()),
      "text",
      true,
    );
    id.readOnly = !options.create;
    toggle(
      general,
      () => t("message.model.enabled"),
      m.enabled,
      (v) => (m.enabled = v),
    );
    const prices = section(
      () => t("message.prices"),
      () =>
        t(
          "message.all.prices.are.usd.per.1m.tokens.display.currency.never.changes.these.values.l",
        ),
    );
    let inputPrice = m.pricing?.input ?? null,
      outputPrice = m.pricing?.output ?? null,
      cachedPrice = m.pricing?.cached_input ?? null;
    let appliedBase = structuredClone(m.pricing);
    const ruleInputs = new Map<object, Map<string, HTMLInputElement>>();
    const refreshRuleInputs = () => {
      for (const rule of m.pricing?.byok_policy?.variants ?? [])
        for (const key of tariffMoneyKeys) {
          const input = ruleInputs.get(rule)?.get(key);
          if (input) input.value = rule[key]?.decimal ?? "";
        }
    };
    const syncRuleBasePrices = () => {
      if (!appliedBase || !inputPrice || !outputPrice) return;
      for (const rule of m.pricing?.byok_policy?.variants ?? [])
        for (const key of tariffMoneyKeys) {
          const before =
            key === "output"
              ? appliedBase.output
              : key === "cache_read"
                ? appliedBase.cached_input
                : appliedBase.input;
          const after =
            key === "output"
              ? outputPrice
              : key === "cache_read"
                ? cachedPrice
                : inputPrice;
          if (key === "cache_read" && !after) {
            rule.cache_read = null;
            continue;
          }
          if (rule[key] && before && after && Number(before.decimal) > 0)
            rule[key] = scaledPrice(
              rule[key]!,
              Number(after.decimal) / Number(before.decimal),
            );
        }
      appliedBase = {
        ...appliedBase,
        input: inputPrice,
        output: outputPrice,
        cached_input: cachedPrice,
      };
      refreshRuleInputs();
    };
    const inputPriceInput = priceInput(
      prices,
      () => t("message.input.1m"),
      inputPrice,
      (v) => {
        inputPrice = v;
        syncRuleBasePrices();
        syncCoefficientFromPrices();
      },
    );
    const outputPriceInput = priceInput(
      prices,
      () => t("message.output.1m"),
      outputPrice,
      (v) => {
        outputPrice = v;
        syncRuleBasePrices();
        syncCoefficientFromPrices();
      },
    );
    const cachedPriceInput = priceInput(
      prices,
      () => t("message.cache.read.1m"),
      cachedPrice,
      (v) => {
        cachedPrice = v;
        syncRuleBasePrices();
        syncCoefficientFromPrices();
      },
    );
    const official = (() => {
      const catalog = BYOK_OFFICIAL_PRICES as Record<
        string,
        Record<string, Rates>
      >;
      return (
        catalog[provider.id]?.[m.id] ??
        Object.values(catalog).find((models) => models[m.id])?.[m.id] ??
        null
      );
    })();
    let coefficientInput: HTMLInputElement | null = null;
    const coefficientRow = node("label", () =>
      t("message.price.coefficient.official"),
    );
    coefficientRow.className = "byok-price-coefficient";
    coefficientInput = node("input");
    coefficientInput.type = "number";
    coefficientInput.min = "0.0001";
    coefficientInput.max = "10";
    coefficientInput.step = "any";
    coefficientInput.inputMode = "decimal";
    coefficientInput.pattern = "[0-9]+([.][0-9]+)?";
    bindProperty(coefficientInput, "placeholder", () =>
      official ? t("message.custom") : t("message.no.official.rate"),
    );
    coefficientInput.disabled = !official;
    bindAttribute(coefficientInput, "aria-label", () =>
      t("message.price.coefficient.official"),
    );
    const coefficientStatus = node("small", "");
    coefficientStatus.className = "byok-coefficient-status";
    coefficientStatus.setAttribute("role", "status");
    coefficientRow.append(coefficientInput, coefficientStatus);
    prices.append(coefficientRow);
    const coefficientForPrices = () => {
      if (!official || !inputPrice || !outputPrice) return null;
      return commonPriceCoefficient(
        {
          ...m.pricing!,
          input: inputPrice,
          output: outputPrice,
          cached_input: cachedPrice,
        },
        official,
      );
    };
    const formatCoefficient = (coefficient: number | null) =>
      coefficient == null ? "" : Number(coefficient.toPrecision(6)).toString();
    const updateCoefficientStatus = (
      coefficient: number | null,
      custom = false,
    ) => {
      const percent =
        coefficient == null ? null : Math.abs(1 - coefficient) * 100;
      const percentText =
        percent == null ? "" : `${percent.toFixed(2).replace(/\.00$/, "")}%`;
      bindText(coefficientStatus, () =>
        coefficient == null
          ? official
            ? custom
              ? t("byok.pricesCustom")
              : t("message.enter.a.coefficient.to.scale.official.rates")
            : t("message.no.matching.official.rate.for.this.model")
          : `${percentText} ${coefficient <= 1 ? "discount" : "markup"}`,
      );
      coefficientStatus.classList.toggle("is-match", coefficient != null);
    };
    const syncCoefficientFromPrices = () => {
      const coefficient = coefficientForPrices();
      if (coefficientInput)
        coefficientInput.value = formatCoefficient(coefficient);
      updateCoefficientStatus(coefficient, coefficient == null);
    };
    const applyCoefficient = (coefficient: number) => {
      if (!official) return;
      inputPrice = scaledPrice(official.input, coefficient);
      outputPrice = scaledPrice(official.output, coefficient);
      cachedPrice = official.cached_input
        ? scaledPrice(official.cached_input, coefficient)
        : null;
      syncRuleBasePrices();
      for (const rule of m.pricing?.byok_policy?.variants ?? []) {
        const reference = officialVariant(official, rule);
        if (reference)
          for (const key of tariffMoneyKeys)
            if (key === "input" || key === "output")
              rule[key] = scaledPrice(reference[key], coefficient);
            else
              rule[key] = reference[key]
                ? scaledPrice(reference[key]!, coefficient)
                : null;
      }
      refreshRuleInputs();
      inputPriceInput.value = inputPrice.decimal;
      outputPriceInput.value = outputPrice.decimal;
      cachedPriceInput.value = cachedPrice?.decimal ?? "";
      if (coefficientInput)
        coefficientInput.value = formatCoefficient(coefficient);
      syncCoefficientFromPrices();
    };
    coefficientInput.oninput = () => {
      clearError(coefficientInput!);
      if (!coefficientInput!.value.trim()) {
        updateCoefficientStatus(null, true);
        return;
      }
      const coefficient = Number(coefficientInput!.value);
      if (
        !Number.isFinite(coefficient) ||
        coefficient < 0.0001 ||
        coefficient > 10
      ) {
        updateCoefficientStatus(null, true);
        return;
      }
      applyCoefficient(coefficient);
    };
    coefficientInput.onblur = () => trimInput(coefficientInput!);
    syncCoefficientFromPrices();
    const note = node("small", () =>
      m.pricing?.byok_policy
        ? t(
            "message.base.price.edits.scale.all.matching.components.across.cache.context.and.servic",
          )
        : t("message.unknown.prices.are.shown.as.a.dash"),
    );
    prices.append(note);
    syncPrices = () => {
      if (!!inputPrice !== !!outputPrice)
        throw Error(
          t("message.set.both.input.and.output.prices.or.leave.both.blank"),
        );
      if (!inputPrice || !outputPrice) {
        m.pricing = null;
        return;
      }
      m.pricing = {
        ...(m.pricing ?? {
          token_unit: 1000000,
          version: "user-configured",
          effective_at: new Date().toISOString(),
        }),
        input: inputPrice,
        output: outputPrice,
        cached_input: cachedPrice,
      };
      m.pricing.version = "user-configured";
      syncRuleBasePrices();
      syncCoefficientFromPrices();
    };
    const advancedPrices = node("button", () =>
      m.pricing?.byok_policy
        ? t("message.edit.rules.below")
        : t("message.add.advanced.pricing.rules"),
    );
    advancedPrices.type = "button";
    advancedPrices.className = "byok-text-button";
    advancedPrices.hidden = !!m.pricing?.byok_policy;
    advancedPrices.onclick = () => {
      try {
        syncPrices();
        if (!m.pricing)
          throw Error(
            t("message.set.input.and.output.prices.before.adding.rules"),
          );
        m.pricing.byok_policy = {
          source_url: provider.base_url,
          checked_at: new Date().toISOString().slice(0, 10),
          note: t("message.user.configured.tariffs"),
          admitted_at: null,
          complete: true,
          service_tier: "standard",
          cache_mode: m.request_options?.cache_mode ?? "implicit",
          holiday_calendar_through: null,
          holidays: [],
          variants: [
            {
              id: "standard",
              service_tier: "standard",
              schedule: "always",
              min_input_tokens: null,
              max_input_tokens: null,
              starts_at: null,
              ends_at: null,
              input: structuredClone(m.pricing.input),
              output: structuredClone(m.pricing.output),
              cache_read: m.pricing.cached_input
                ? structuredClone(m.pricing.cached_input)
                : null,
              cache_write: null,
              cache_write_5m: null,
              cache_write_1h: null,
              cache_write_30m: null,
              cache_write_12h: null,
              cache_storage_per_million_hour: null,
            },
          ],
        };
        mountByokEditor(host, p, m, options);
      } catch (error) {
        bindText(feedback, () =>
          error instanceof Error
            ? error.message
            : t("message.set.model.prices.first"),
        );
      }
    };
    prices.append(advancedPrices);
    if (m.pricing?.byok_policy) {
      const policy = m.pricing.byok_policy;
      const rules = section(
        () => t("message.pricing.rules"),
        () =>
          t(
            "message.advanced.rules.match.context.size.date.schedule.and.service.tier.cache.write.p",
          ),
        true,
      );
      const addRule = node("button", () => t("message.add.pricing.rule"));
      addRule.type = "button";
      addRule.className = "byok-text-button";
      addRule.onclick = () => {
        syncPrices();
        const base = policy.variants[0];
        if (!base) return;
        policy.variants.push({
          ...structuredClone(base),
          id: `custom-${policy.variants.length + 1}`,
          min_input_tokens: null,
          max_input_tokens: null,
          starts_at: null,
          ends_at: null,
        });
        mountByokEditor(host, p, m, options);
      };
      rules.append(addRule);
      for (const variant of policy.variants) {
        const entry = node("details");
        entry.className = "byok-price-rule";
        entry.append(node("summary", variant.id));
        text(
          entry,
          () => t("message.rule.name"),
          variant.id,
          (v) => (variant.id = v),
          "text",
          true,
        );
        text(
          entry,
          () => t("message.service.tier"),
          variant.service_tier,
          (v) => (variant.service_tier = v),
          "text",
          true,
        );
        numeric(
          entry,
          () => t("message.minimum.input.tokens.inclusive"),
          variant.min_input_tokens,
          (v) => (variant.min_input_tokens = v),
        );
        numeric(
          entry,
          () => t("message.maximum.input.tokens.inclusive"),
          variant.max_input_tokens,
          (v) => (variant.max_input_tokens = v),
        );
        text(
          entry,
          () => t("message.starts.at.iso.date.time"),
          variant.starts_at ?? "",
          (v) => (variant.starts_at = v || null),
        );
        text(
          entry,
          () => t("message.ends.at.iso.date.time"),
          variant.ends_at ?? "",
          (v) => (variant.ends_at = v || null),
        );
        select(
          entry,
          () => t("message.schedule"),
          variant.schedule,
          ["always", "deepseek_peak", "deepseek_off_peak"],
          (v) => (variant.schedule = v),
        );
        for (const [key, label] of Object.entries({
          input: t("message.input"),
          output: t("message.output"),
          cache_read: t("message.cache.read"),
          cache_write: t("message.cache.write"),
          cache_write_5m: t("message.cache.write.5.minutes"),
          cache_write_1h: t("message.cache.write.1.hour"),
          cache_write_30m: t("message.cache.write.30.minutes"),
          cache_write_12h: t("message.cache.write.12.hours"),
          cache_storage_per_million_hour: t(
            "message.cache.storage.1m.tokens.hour",
          ),
        })) {
          const k = key as
            | "input"
            | "output"
            | "cache_read"
            | "cache_write"
            | "cache_write_5m"
            | "cache_write_1h"
            | "cache_write_30m"
            | "cache_write_12h"
            | "cache_storage_per_million_hour";
          const ruleInput = priceInput(entry, label, variant[k], (value) => {
            if ((k === "input" || k === "output") && !value) return;
            variant[k] = value!;
            syncCoefficientFromPrices();
          });
          if (!ruleInputs.has(variant)) ruleInputs.set(variant, new Map());
          ruleInputs.get(variant)!.set(k, ruleInput);
        }
        const remove = node("button", () => t("message.remove.rule"));
        remove.type = "button";
        remove.className = "byok-text-button";
        remove.onclick = () => {
          syncPrices();
          policy.variants = policy.variants.filter((v) => v !== variant);
          if (!policy.variants.length && m.pricing)
            delete m.pricing.byok_policy;
          mountByokEditor(host, p, m, options);
        };
        entry.append(remove);
        rules.append(entry);
      }
    }
    const limits = section(
      () => t("message.limits.and.capabilities"),
      () =>
        t(
          "message.advanced.match.the.actual.api.enabling.a.capability.does.not.add.it.to.the.ups",
        ),
      true,
    );
    for (const [key, label] of Object.entries({
      context_tokens: t("message.context.tokens"),
      max_output_tokens: t("message.maximum.output.tokens"),
      request_body_bytes: t("message.request.size.bytes"),
      max_images: t("message.maximum.images"),
      max_inline_image_bytes: t("message.inline.image.size.bytes"),
      max_file_bytes: t("message.file.size.bytes"),
      max_total_file_bytes: t("message.total.file.size.bytes"),
    })) {
      const k = key as keyof ByokModel["limits"];
      numeric(limits, label, m.limits[k] as number | null, (v) => {
        (m.limits as unknown as Record<string, unknown>)[k] =
          v ?? (k.startsWith("max_") && k.includes("bytes") ? null : 0);
      });
    }
    toggle(
      limits,
      () => t("message.file.inputs"),
      m.limits.file_inputs,
      (v) => (m.limits.file_inputs = v),
    );
    for (const key of Object.keys(
      m.capabilities,
    ) as (keyof ByokModel["capabilities"])[])
      toggle(
        limits,
        key.replaceAll("_", " "),
        m.capabilities[key],
        (v) => (m.capabilities[key] = v),
      );
    if (m.request_options) {
      const options = m.request_options,
        cache = section(
          () => t("message.cache.behavior"),
          () =>
            t(
              "message.provider.specific.cache.modes.are.applied.by.the.request.adapter",
            ),
          true,
        );
      select(
        cache,
        () => t("message.cache.mode"),
        options.cache_mode,
        options.cache_modes,
        (v) => {
          options.cache_mode = v;
          m.parameters = { ...m.parameters, "cache.mode": v };
        },
      );
    }
    if (m.reasoning) {
      const reasoning = m.reasoning;
      const supported = section(
        () => t("message.supported.model.settings"),
        () => t("byok.controlsHelp"),
        true,
      );
      if (reasoning.levels.length) {
        const label = () => t("message.default.thinking.level");
        const row = node("div");
        row.className = "byok-editor-thinking";
        const control = createThinkingSelector(
          d,
          reasoning.levels,
          label,
          (effort) => {
            reasoning.default = effort;
            if (m.request_options) m.request_options.reasoning_effort = effort;
          },
          () => {},
        );
        control.set(reasoning.default);
        row.append(node("span", label), control.node);
        supported.append(row);
      }
      for (const parameter of reasoning.parameters ?? []) {
        const entry = node("details");
        entry.className = "byok-price-rule";
        entry.append(node("summary", parameter.label));
        text(
          entry,
          () => t("message.label"),
          parameter.label,
          (v) => (parameter.label = v),
          "text",
          true,
        );
        text(
          entry,
          () => t("message.description"),
          parameter.description,
          (v) => (parameter.description = v),
        );
        text(
          entry,
          () => t("message.group"),
          parameter.group,
          (v) => (parameter.group = v),
        );
        text(
          entry,
          () => t("message.default.value"),
          parameter.default,
          (v) => (parameter.default = v),
        );
        if (parameter.kind === "choice")
          text(
            entry,
            () => t("message.choices.comma.separated"),
            parameter.choices.join(", "),
            (v) =>
              (parameter.choices = v
                .split(",")
                .map((v) => v.trim())
                .filter(Boolean)),
          );
        else
          for (const key of ["min", "max", "step"] as const)
            text(
              entry,
              key,
              parameter[key] ?? "",
              (v) => (parameter[key] = v || null),
            );
        supported.append(entry);
      }
    }
  }
  const feedback = node("p");
  feedback.className = "byok-feedback";
  feedback.setAttribute("role", "status");
  const actions = node("div");
  actions.className = "byok-editor-actions";
  const cancel = node("button", () => t("message.cancel"));
  cancel.type = "button";
  cancel.onclick = options.close;
  const save = node("button", () => t("message.save.changes"));
  save.type = "submit";
  actions.append(cancel, save);
  form.append(feedback, actions);
  form.onsubmit = async (event) => {
    event.preventDefault();
    if (!validateInputs()) return;
    save.disabled = cancel.disabled = true;
    try {
      syncPrices();
      if (m?.reasoning) m.reasoning.limits = structuredClone(m.limits);
      await options.save(
        m
          ? {
              command: options.create
                ? "byok_model_create"
                : "byok_model_update",
              payload: { provider_id: provider.id, model: m },
            }
          : { command: "byok_provider_update", payload: { provider: p } },
      );
      options.close();
    } catch (error) {
      bindText(feedback, () =>
        error instanceof Error
          ? error.message
          : t("message.could.not.save.configuration"),
      );
    } finally {
      save.disabled = cancel.disabled = false;
    }
  };
  host.replaceChildren(form);
}
