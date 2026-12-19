import { IntlMessageFormat } from "intl-messageformat";
import en from "./locales/en.json" with { type: "json" };
import zh from "./locales/zh-Hans.json" with { type: "json" };
import uk from "./locales/uk.json" with { type: "json" };
import ru from "./locales/ru.json" with { type: "json" };
import de from "./locales/de.json" with { type: "json" };
import fr from "./locales/fr.json" with { type: "json" };
import it from "./locales/it.json" with { type: "json" };
import compiled from "./compiled.json" with { type: "json" };
import type { MessageFormatElement } from "@formatjs/icu-messageformat-parser";
import type { MessageArguments } from "./messages.js";
export const languages = [
  { id: "en", name: "English" },
  { id: "zh-Hans", name: "简体中文" },
  { id: "uk", name: "Українська" },
  { id: "ru", name: "Русский" },
  { id: "de", name: "Deutsch" },
  { id: "fr", name: "Français" },
  { id: "it", name: "Italiano" },
] as const;
export type Locale = (typeof languages)[number]["id"];
export type LanguagePreference = Locale | "system";
export type LanguageState = {
  preference: string;
  revision: number;
  system_languages: string[];
};
export const catalogs: Record<Locale, Record<string, string>> = {
  en,
  "zh-Hans": zh,
  uk,
  ru,
  de,
  fr,
  it,
};
let locale: Locale = "en";
let preference: LanguagePreference = "system";
const listeners = new Set<() => void>();
const formats = new Map<string, IntlMessageFormat>();
const bindings = new WeakMap<Node, Map<string, () => void>>();
const nodes = new Set<WeakRef<Node>>();
const collectedNodes = new FinalizationRegistry<WeakRef<Node>>((ref) => {
  nodes.delete(ref);
});
const textNodes = new WeakMap<Node, Text>();
export function currentLocale() {
  return locale;
}
export function currentPreference() {
  return preference;
}
export function validPreference(value: unknown): value is LanguagePreference {
  return value === "system" || languages.some((v) => v.id === value);
}
export function resolveLocale(preferred: readonly string[]): Locale {
  for (const raw of preferred) {
    let tag: Intl.Locale;
    try {
      tag = new Intl.Locale(raw);
    } catch {
      continue;
    }
    if (tag.language === "zh") {
      if (tag.maximize().script === "Hans") return "zh-Hans";
      continue;
    }
    const found = languages.find((v) => v.id === tag.language);
    if (found) return found.id;
  }
  return "en";
}
export function applyLanguage(
  state: Pick<LanguageState, "preference" | "system_languages">,
): void {
  const nextPreference = validPreference(state.preference)
    ? state.preference
    : "system";
  const next =
    nextPreference === "system"
      ? resolveLocale(state.system_languages)
      : nextPreference;
  if (next === locale && nextPreference === preference) return;
  locale = next;
  preference = nextPreference;
  for (const ref of nodes) {
    const node = ref.deref();
    if (!node) {
      nodes.delete(ref);
      continue;
    }
    // Retained controls can be detached during a locale change and reattached
    // later. Weak references already exclude collected/discarded nodes.
    for (const update of bindings.get(node)?.values() ?? []) update();
  }
  for (const listener of listeners) listener();
}
export function onLanguageChange(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}
export function t<K extends keyof MessageArguments>(
  key: K,
  ...args: MessageArguments[K] extends Record<string, never>
    ? [values?: MessageArguments[K]]
    : [values: MessageArguments[K]]
): string {
  const source = catalogs[locale][key] ?? en[key as keyof typeof en];
  if (source === undefined) throw Error(`Unknown Bridge message: ${key}`);
  const ast = (compiled as Record<string, Record<string, unknown>>)[locale]?.[
    key
  ];
  if (!ast) return source;
  const cacheKey = `${locale}:${key}`;
  let format = formats.get(cacheKey);
  if (!format) {
    format = new IntlMessageFormat(
      ast as MessageFormatElement[],
      locale,
      undefined,
      { ignoreTag: true },
    );
    formats.set(cacheKey, format);
  }
  const values = Object.fromEntries(
    Object.entries(args[0] ?? {}).map(([k, v]) => [
      k,
      typeof v === "number" ? v : String(v ?? "—"),
    ]),
  );
  const result = format.format(values);
  return Array.isArray(result) ? result.join("") : String(result);
}
function remember(node: Node, slot: string, update: () => void) {
  let slots = bindings.get(node);
  if (!slots) {
    slots = new Map();
    bindings.set(node, slots);
    const ref = new WeakRef(node);
    nodes.add(ref);
    collectedNodes.register(node, ref);
  }
  slots.set(slot, update);
  update();
}
/** Bind only explicitly declared UI expressions. User/server text is never looked up. */
export function bindText<T extends Node>(
  node: T,
  render: () => string | null | undefined,
): T {
  // Keep one text node even for an empty label. Later updates must not
  // remove icons, inputs, attachments or child controls appended afterwards.
  if (node.nodeType === 3) {
    remember(node, "text", () => {
      const value = render() ?? "";
      if (node.textContent !== value) node.textContent = value;
    });
    return node;
  }
  let text = textNodes.get(node);
  if (!text || (text.parentNode as Node | null) !== node) {
    const first = node.firstChild;
    if (first?.nodeType === 3) text = first as Text;
    else {
      text = node.ownerDocument!.createTextNode("");
      node.insertBefore(text, first);
    }
    textNodes.set(node, text);
  }
  const label = text;
  remember(node, "text", () => {
    const value = render() ?? "";
    if ((label.parentNode as Node | null) !== node) return; // Another renderer replaced this label.
    if (label.data !== value) label.data = value;
  });
  return node;
}
/** Preserve children/icons when binding a freshly created element's label. */
export function withText<T extends Node>(
  node: T,
  render: () => string | null | undefined,
): T {
  const text = Array.from(node.childNodes).find((n) => n.nodeType === 3) as
    | Text
    | undefined;
  if (text)
    remember(text, "text", () => {
      const value = render() ?? "";
      if (text.data !== value) text.data = value;
    });
  return node;
}
export function bindAttribute<T extends Element>(
  node: T,
  name: string,
  render: () => string,
): T {
  remember(node, `attr:${name}`, () => {
    const value = render();
    if (node.getAttribute(name) !== value) node.setAttribute(name, value);
  });
  return node;
}
export function bindProperty<T extends HTMLElement>(
  node: T,
  name: "title" | "placeholder",
  render: () => string,
): T {
  remember(node, `prop:${name}`, () => {
    (node as unknown as Record<string, string>)[name] = render();
  });
  return node;
}
/** HTML has build-time markers on repository-owned text only; no content guessing. */
export function bindMarkup(root: ParentNode): void {
  const attrs = ["aria-label", "aria-description", "title", "placeholder"];
  for (const node of Array.from(
    root.querySelectorAll<HTMLElement>("[data-i18n]"),
  )) {
    const key = node.dataset.i18n as keyof MessageArguments;
    bindText(node, () => t(key, {} as never));
  }
  for (const attr of attrs)
    for (const node of Array.from(
      root.querySelectorAll<HTMLElement>(`[data-i18n-${attr}]`),
    )) {
      const key = node.getAttribute(
        `data-i18n-${attr}`,
      ) as keyof MessageArguments;
      bindAttribute(node, attr, () => t(key, {} as never));
    }
}
export function bindDocumentLanguage(root: Element): () => void {
  const update = () => root.setAttribute("lang", locale);
  update();
  return onLanguageChange(update);
}

// Explicit adapter for legacy controls whose arguments are repository-owned labels.
// Never use this for model/provider names, messages, news or other server/user data.
const sourceKeys = new Map(
  Object.entries(en).map(([key, value]) => [
    value,
    key as keyof MessageArguments,
  ]),
);
export function ownedLabel(source: string): string {
  const key = sourceKeys.get(source);
  return key ? t(key, {} as never) : source;
}

export type TextValue = string | (() => string);
export function readText(value: TextValue): string;
export function readText(value: TextValue | undefined): string | undefined;
export function readText(value: TextValue | HTMLElement): string | HTMLElement;
export function readText(
  value: TextValue | HTMLElement | undefined,
): string | HTMLElement | undefined;
export function readText(
  value: TextValue | HTMLElement | undefined,
): string | HTMLElement | undefined {
  return typeof value === "function" ? value() : value;
}

/** Exact bundled descriptor text only; never translate custom/provider metadata by resemblance. */
export function bundledLabel(source: string): string {
  return ownedLabel(source);
}
