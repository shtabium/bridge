import {
  bindAttribute,
  bindText,
  currentPreference,
  languages,
  onLanguageChange,
  t,
  type LanguagePreference,
} from "../../../packages/bridge-i18n/src/index.js";

/** Owned listbox; no OS select popup or browser focus decoration. */
export function mountLanguageMenu(
  document: Document,
  select: (value: LanguagePreference) => Promise<void>,
  changed = () => {},
) {
  const root = document.createElement("div");
  root.className = "launcher-language";
  const trigger = document.createElement("button");
  trigger.type = "button";
  trigger.className = "launcher-language-trigger";
  trigger.setAttribute("role", "combobox");
  trigger.setAttribute("aria-haspopup", "listbox");
  bindAttribute(trigger, "aria-label", () => t("message.language"));
  const languageIcon = document.createElement("span");
  languageIcon.className = "launcher-language-icon";
  languageIcon.setAttribute("aria-hidden", "true");
  languageIcon.innerHTML =
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m5 8 6 6"/><path d="m4 14 6-6 2-3"/><path d="M2 5h12"/><path d="M7 2h1"/><path d="m22 22-5-10-5 10"/><path d="M14 18h6"/></svg>';
  const label = bindText(document.createElement("span"), () =>
    currentPreference() === "system"
      ? t("language.system")
      : (languages.find((v) => v.id === currentPreference())?.name ??
        t("language.system")),
  );
  label.className = "launcher-language-label";
  const icon = document.createElement("span");
  icon.className = "launcher-language-chevron";
  icon.setAttribute("aria-hidden", "true");
  icon.innerHTML =
    '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5"><path d="m4 6 4 4 4-4"/></svg>';
  trigger.append(languageIcon, label, icon);
  const menu = document.createElement("div");
  menu.className = "launcher-language-menu";
  menu.id = "launcher-language-list";
  menu.setAttribute("role", "listbox");
  bindAttribute(menu, "aria-label", () => t("message.language"));
  trigger.setAttribute("aria-controls", menu.id);
  menu.hidden = true;
  trigger.setAttribute("aria-expanded", "false");
  let saving = false;
  const options = [{ id: "system", name: "" }, ...languages].map((item) => {
    const option = document.createElement("button");
    option.type = "button";
    option.tabIndex = -1;
    option.setAttribute("role", "option");
    option.dataset.value = item.id;
    if (item.id !== "system") option.lang = item.id;
    bindText(option, () =>
      item.id === "system" ? t("language.system") : item.name,
    );
    option.onclick = async () => {
      if (saving) return;
      close(true);
      saving = true;
      trigger.setAttribute("aria-busy", "true");
      trigger.removeAttribute("aria-invalid");
      trigger.removeAttribute("title");
      try {
        await select(item.id as LanguagePreference);
      } catch {
        trigger.setAttribute("aria-invalid", "true");
        trigger.title = t("errors.languageSave");
      } finally {
        saving = false;
        trigger.removeAttribute("aria-busy");
        update();
      }
    };
    menu.append(option);
    return option;
  });
  function update() {
    for (const option of options)
      option.setAttribute(
        "aria-selected",
        String(option.dataset.value === currentPreference()),
      );
  }
  function close(focus = false) {
    menu.hidden = true;
    trigger.setAttribute("aria-expanded", "false");
    if (focus) trigger.focus();
    changed();
  }
  function show(last = false) {
    update();
    menu.hidden = false;
    trigger.setAttribute("aria-expanded", "true");
    const bounds = trigger.getBoundingClientRect();
    const shell = document.querySelector(".shell")?.getBoundingClientRect();
    menu.style.maxHeight = `${Math.max(48, Math.min(shell?.bottom || document.defaultView!.innerHeight, document.defaultView!.innerHeight) - bounds.bottom - 20)}px`;
    changed();
    (last
      ? options.at(-1)
      : (options.find((o) => o.dataset.value === currentPreference()) ??
        options[0])
    )?.focus();
  }
  trigger.onclick = () => (menu.hidden ? show() : close(true));
  root.onkeydown = (event) => {
    if (event.key === "Escape") {
      close(true);
      event.preventDefault();
    } else if (event.key === "Tab") close();
    else if (["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) {
      event.preventDefault();
      if (menu.hidden) {
        show(event.key === "End" || event.key === "ArrowUp");
        return;
      }
      const index = options.indexOf(
        document.activeElement as HTMLButtonElement,
      );
      const next =
        event.key === "Home"
          ? 0
          : event.key === "End"
            ? options.length - 1
            : (index + (event.key === "ArrowDown" ? 1 : -1) + options.length) %
              options.length;
      options[next].focus();
    }
  };
  const outside = (event: Event) => {
    if (!event.composedPath().includes(root)) close();
  };
  document.addEventListener("pointerdown", outside);
  const blur = (event: FocusEvent) => {
    if (!root.contains(event.relatedTarget as Node | null)) close();
  };
  root.addEventListener("focusout", blur);
  root.append(trigger, menu);
  update();
  const stop = onLanguageChange(update);
  return {
    element: root,
    isOpen: () => !menu.hidden,
    dispose() {
      stop();
      document.removeEventListener("pointerdown", outside);
      root.remove();
    },
  };
}
