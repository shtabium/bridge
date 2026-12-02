import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import vm from "node:vm";
import { Window } from "happy-dom";
const script = await readFile(
  new URL(
    "../crates/bridge-services/src/identity/callback.js",
    import.meta.url,
  ),
  "utf8",
);
const messages = {};
for (const locale of ["en", "zh-Hans", "uk", "ru", "de", "fr", "it"]) {
  const all = JSON.parse(
    await readFile(
      new URL(
        `../packages/bridge-i18n/src/locales/${locale}.json`,
        import.meta.url,
      ),
      "utf8",
    ),
  );
  messages[locale] = Object.fromEntries(
    Object.entries(all).filter(([key]) => key.startsWith("auth.callback.")),
  );
}
function open({
  success = true,
  preference = "en",
  system = ["en"],
  closable = false,
} = {}) {
  const window = new Window({
    url: "http://127.0.0.1:43127/callback?code=private-code&state=private-state",
  });
  window.document.body.innerHTML =
    '<h1 id="kc-page-title"></h1><p id="callback-message"></p><button id="kc-login"></button><div id="kc-info-wrapper"></div><script type="application/json" id="callback-data"></script>';
  window.document.getElementById("callback-data").textContent = JSON.stringify({
    success,
    messages,
    language: { preference, system_languages: system },
  });
  const timers = [];
  let closes = 0;
  Object.defineProperty(window, "closed", { value: false, writable: true });
  window.close = () => {
    closes++;
    if (closable) window.closed = true;
  };
  vm.runInNewContext(script, {
    window,
    document: window.document,
    navigator: window.navigator,
    history: window.history,
    location: window.location,
    Intl,
    setTimeout: (fn, delay) => {
      timers.push({ fn, delay });
      return timers.length;
    },
  });
  return {
    window,
    timers,
    closes: () => closes,
    status: () => window.document.getElementById("kc-info-wrapper").textContent,
  };
}
test("successful callback tries closing once after seven seconds and explains a browser refusal", () => {
  const page = open();
  assert.equal(page.closes(), 0);
  assert.equal(page.window.location.search, "");
  assert.equal(page.timers.length, 1);
  assert.equal(page.timers[0].delay, 7000);
  page.timers[0].fn();
  assert.equal(page.closes(), 1);
  assert.equal(page.status(), messages.en["auth.callback.kept.open"]);
  page.window.document.getElementById("kc-login").click();
  assert.equal(page.closes(), 2);
});
test("script-closable callback closes without claiming the browser kept it open", () => {
  const page = open({ closable: true });
  page.timers[0].fn();
  assert.equal(page.window.closed, true);
  assert.notEqual(page.status(), messages.en["auth.callback.kept.open"]);
});
test("failed sign-in stays open and the explicit Bridge language wins over the OS", () => {
  const page = open({ success: false, preference: "ru", system: ["en-US"] });
  assert.equal(page.timers.length, 0);
  assert.equal(page.closes(), 0);
  assert.equal(page.window.document.documentElement.lang, "ru");
  assert.equal(
    page.window.document.getElementById("kc-page-title").textContent,
    messages.ru["auth.callback.failure.title"],
  );
  assert.equal(page.status(), messages.ru["auth.callback.failure.footer"]);
  assert.equal(page.window.location.search, "");
});
test("system language resolution keeps the shared simplified-Chinese and fallback semantics", () => {
  assert.equal(
    open({ preference: "system", system: ["zh-CN"] }).window.document
      .documentElement.lang,
    "zh-Hans",
  );
  assert.equal(
    open({ preference: "system", system: ["zh-TW", "uk-UA"] }).window.document
      .documentElement.lang,
    "uk",
  );
});
