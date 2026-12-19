import test from "node:test";
import assert from "node:assert/strict";
import { Window } from "happy-dom";
import {
  applyLanguage,
  resolveLocale,
  currentLocale,
  t,
  bindText,
  withText,
  bindAttribute,
  languages,
  catalogs,
} from "../src/index.js";
import { errorText } from "../src/errors.js";
import { languageController } from "../src/controller.js";
import { IntlMessageFormat } from "intl-messageformat";
import { parse } from "@formatjs/icu-messageformat-parser";
const set = (preference: string) =>
  applyLanguage({ preference, system_languages: ["en"] });

test("detached retained labels track locale before reattachment", () => {
  const w = new Window();
  const d = w.document as unknown as Document;
  set("zh-Hans");
  const button = bindText(d.createElement("button"), () =>
    t("message.continue.with.shtabium"),
  );
  bindAttribute(button, "aria-label", () =>
    t("message.continue.with.shtabium"),
  );
  const icon = d.createElement("i");
  button.append(icon);
  try {
    for (const { id } of languages) {
      button.remove();
      set(id);
      d.body.append(button);
      assert.equal(button.textContent, t("message.continue.with.shtabium"));
      assert.equal(
        button.getAttribute("aria-label"),
        t("message.continue.with.shtabium"),
      );
      assert.equal(button.firstElementChild, icon);
    }
  } finally {
    set("en");
    w.happyDOM.abort();
  }
});

test("ordered BCP47 resolution respects script, fallback and manual overrides", () => {
  for (const [values, expected] of [
    [["de-AT", "fr"], "de"],
    [["zh-CN"], "zh-Hans"],
    [["zh-SG"], "zh-Hans"],
    [["zh-Hant", "uk-UA"], "uk"],
    [["zh-HK"], "en"],
    [["invalid_tag", "it-IT"], "it"],
    [["es-MX", "fr-CA"], "fr"],
    [["ru-RU"], "ru"],
  ] as const)
    assert.equal(resolveLocale(values), expected);
  applyLanguage({ preference: "uk", system_languages: ["de-DE"] });
  assert.equal(currentLocale(), "uk");
  set("en");
});
test("every ICU message formats in every locale without translating values or HTML", () => {
  for (const language of languages)
    for (const [key, source] of Object.entries(catalogs[language.id])) {
      const ast = parse(source, { ignoreTag: true });
      const values: Record<string, string | number> = {};
      function args(nodes: typeof ast) {
        for (const node of nodes) {
          if (node.type >= 1 && node.type <= 6)
            values[(node as { value: string }).value] =
              node.type === 6 || node.type === 2
                ? 2
                : "<b>Original API text</b>";
          if ("options" in node)
            for (const option of Object.values(node.options))
              args(option.value);
        }
      }
      args(ast);
      assert.doesNotThrow(
        () =>
          new IntlMessageFormat(ast, language.id, undefined, {
            ignoreTag: true,
          }).format(values),
        language.id + ":" + key,
      );
    }
  set("ru");
  assert.match(t("models.count", { count: 1 }), /1 модель/);
  assert.match(t("models.count", { count: 2 }), /2 модели/);
  assert.match(t("models.count", { count: 5 }), /5 моделей/);
  assert.match(t("models.count", { count: 21 }), /21 модель/);
  set("uk");
  assert.match(t("models.count", { count: 2 }), /2 моделі/);
  set("en");
});
test("retained labels preserve children, drafts, focus, scroll and host language", () => {
  const w = new Window();
  const d = w.document as unknown as Document;
  d.documentElement.lang = "pl";
  const controller = languageController(d, undefined, false);
  const label = bindText(d.createElement("label"), () => t("message.language"));
  const input = d.createElement("input");
  input.value = "draft Settings Support";
  label.append(input);
  const icon = d.createElement("i");
  const empty = bindText(d.createElement("button"), () => "");
  empty.append(icon);
  const original = d.createElement("p");
  original.textContent = "Support";
  d.body.append(label, empty, original);
  input.focus();
  label.scrollTop = 31;
  bindAttribute(label, "aria-label", () => t("message.language"));
  controller.observe({
    preference: "de",
    revision: 1,
    system_languages: ["ru"],
  });
  assert.match(label.textContent!, /Sprache/);
  assert.equal(label.querySelector("input"), input);
  assert.equal(input.value, "draft Settings Support");
  assert.equal(d.activeElement, input);
  assert.equal(label.scrollTop, 31);
  assert.equal(empty.firstElementChild, icon);
  assert.equal(original.textContent, "Support");
  assert.equal(d.documentElement.lang, "pl");
  controller.dispose();
  set("en");
  w.happyDOM.abort();
});
test("native preference is authoritative, rejects stale observations and reconciles a lost write once", async () => {
  const w = new Window();
  let state = { preference: "fr", revision: 2, system_languages: ["ru"] };
  let writes = 0;
  w.localStorage.setItem("shtabium.language", "it");
  const controller = languageController(w.document as unknown as Document, {
    read: async () => structuredClone(state),
    write: async (preference, revision) => {
      writes++;
      assert.equal(revision, 2);
      state = { ...state, preference, revision: 3 };
      throw Error("reply lost");
    },
  });
  await controller.refresh();
  assert.equal(currentLocale(), "fr");
  await assert.rejects(controller.select("de"), /reply lost/);
  assert.equal(writes, 1);
  assert.equal(currentLocale(), "de");
  controller.observe({ ...state, preference: "uk", revision: 1 });
  assert.equal(currentLocale(), "de");
  assert.equal(w.document.documentElement.lang, "de");
  controller.dispose();
  set("en");
  w.happyDOM.abort();
});

test("idle preferences update independently of slow status work and dispose their observer", async () => {
  const w = new Window();
  let state = { preference: "en", revision: 1, system_languages: ["en"] };
  let reads = 0;
  const controller = languageController(w.document as unknown as Document, {
    read: async () => {
      reads++;
      return structuredClone(state);
    },
    write: async (preference, revision) => {
      assert.equal(revision, state.revision);
      return (state = { ...state, preference, revision: revision + 1 });
    },
  });
  try {
    await controller.refresh();
    state = { ...state, preference: "uk", revision: 2 };
    await new Promise((resolve) => setTimeout(resolve, 210));
    assert.equal(currentLocale(), "uk");
    await controller.select("de");
    assert.equal(currentLocale(), "de");
    controller.dispose();
    const atDispose = reads;
    await new Promise((resolve) => setTimeout(resolve, 210));
    assert.equal(reads, atDispose);
  } finally {
    controller.dispose();
    set("en");
    w.happyDOM.abort();
  }
});

test("runtime errors use localized guidance without exposing unknown diagnostics", () => {
  const diagnostic = "Internal Windows activation detail";
  try {
    set("ru");
    assert.equal(
      errorText({ code: "CODEX_WINDOW_PENDING", message: diagnostic }),
      "Codex открывается. Оставьте лаунчер открытым и повторите попытку, когда окно Codex будет готово.",
    );
    for (const { id } of languages) {
      set(id);
      assert.equal(
        errorText({ code: "CODEX_WINDOW_PENDING", message: diagnostic }, () =>
          t("errors.bridgeStartup"),
        ),
        t("errors.codexWindowPending"),
      );
    }
    set("ru");
    assert.match(
      errorText({ code: "CODEX_COMPOSER_UNSUPPORTED", message: diagnostic }),
      /рабочее пространство Codex/,
    );
    assert.equal(
      errorText({ code: "CODEX_LISTENER_UNCONFIRMED", message: diagnostic }),
      t("errors.codexListener"),
    );
    assert.equal(
      errorText({ code: "UNKNOWN", message: diagnostic }),
      t("message.the.operation.failed"),
    );
    assert.equal(
      errorText({ code: "__proto__", message: diagnostic }),
      t("message.the.operation.failed"),
    );
    set("fr");
    assert.equal(
      errorText({ code: "CODEX_LISTENER_UNCONFIRMED", message: diagnostic }),
      t("errors.codexListener"),
    );
  } finally {
    set("en");
  }
});
