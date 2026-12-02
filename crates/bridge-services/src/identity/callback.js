(() => {
  "use strict";
  const config = JSON.parse(
    document.getElementById("callback-data").textContent,
  );
  const preferred =
    config.language.preference === "system"
      ? config.language.system_languages.length
        ? config.language.system_languages
        : navigator.languages
      : [config.language.preference];
  let locale = "en";
  for (const raw of preferred) {
    try {
      const tag = new Intl.Locale(raw);
      const candidate =
        tag.language === "zh"
          ? tag.maximize().script === "Hans"
            ? "zh-Hans"
            : null
          : tag.language;
      if (candidate && config.messages[candidate]) {
        locale = candidate;
        break;
      }
    } catch (_) {}
  }
  const messages = config.messages[locale];
  const title =
    messages[
      config.success
        ? "auth.callback.success.title"
        : "auth.callback.failure.title"
    ];
  document.documentElement.lang = locale;
  document.title = `Shtabium Bridge · ${title}`;
  document.getElementById("kc-page-title").textContent = title;
  document.getElementById("callback-message").textContent =
    messages[
      config.success
        ? "auth.callback.success.message"
        : "auth.callback.failure.message"
    ];
  const status = document.getElementById("kc-info-wrapper");
  document.getElementById("kc-info").hidden = config.success;
  if (!config.success)
    status.textContent = messages["auth.callback.failure.footer"];
  // The authorization code/state have already been consumed and validated.
  try {
    history.replaceState(null, "", location.pathname);
  } catch (_) {}
  const close = () => {
    try {
      window.close();
    } catch (_) {}
  };
  if (config.success) setTimeout(close, 7000);
})();
