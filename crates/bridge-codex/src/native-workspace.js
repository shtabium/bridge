(() => {
  // A listening debug port precedes document and React readiness.
  if (
    document.readyState === "loading" ||
    !document.body ||
    document.body.childElementCount === 0
  ) {
    return { kind: "loading" };
  }
  const visible = (element) =>
    element instanceof HTMLElement &&
    element.getClientRects().length > 0 &&
    getComputedStyle(element).visibility !== "hidden" &&
    getComputedStyle(element).display !== "none";
  if (
    [
      ...document.querySelectorAll(
        '[data-codex-composer][contenteditable="true"]',
      ),
    ].some(visible)
  ) {
    return { kind: "ready" };
  }
  // A visible composer belonging to another Desktop mode does not block the
  // bounded, explicit Home -> picker transition. Never inspect or mutate its
  // draft; the native picker owns the mode change.
  const existing = [
    ...document.querySelectorAll(
      'textarea, [role="textbox"], [contenteditable="true"]',
    ),
  ].find((element) => {
    if (!visible(element)) return false;
    if (element.matches("[data-codex-composer]")) return false;
    const structural = Boolean(
      element.closest(
        '[data-composer-layout][data-composer-surface-variant], [class*="composer" i], [id*="composer" i]',
      ),
    );
    const descriptor = `${element.getAttribute("aria-label") || ""} ${element.getAttribute("placeholder") || ""}`;
    return (
      structural || /message|prompt|ask|chat|сообщ|запрос/i.test(descriptor)
    );
  });
  const hasExistingComposer = Boolean(existing);
  const codex = [
    ...document.querySelectorAll(
      '[role="menuitem"], [role="menuitemradio"], [role="option"]',
    ),
  ].find(
    (element) =>
      visible(element) && /^Codex\b/i.test((element.textContent || "").trim()),
  );
  const brand = (element) =>
    /^(ChatGPT|Codex)\b/i.test((element.textContent || "").trim()) ||
    /\b(ChatGPT|Codex)\b/i.test(element.getAttribute("aria-label") || "");
  const picker = [
    ...document.querySelectorAll(
      'button[aria-haspopup="menu"], button[aria-haspopup="listbox"], [role="combobox"]',
    ),
  ].find((element) => visible(element) && brand(element));
  const target = codex || picker;
  if (!target) {
    const rail = document.querySelector('[data-app-navigation-rail="true"]');
    const home = rail && [...rail.querySelectorAll('button[data-sidebar-destination="builtin:home"]')]
      .find((element) => visible(element) && !element.disabled && element.getAttribute("aria-disabled") !== "true" && element.getAttribute("inert") === null);
    if (!home) return { kind: "missing" };
    const bounds = home.getBoundingClientRect();
    return {
      kind: "home",
      x: bounds.left + Math.min(Math.max(bounds.width / 2, 1), Math.max(bounds.width - 1, 1)),
      y: bounds.top + Math.min(Math.max(bounds.height / 2, 1), Math.max(bounds.height - 1, 1)),
      existing_composer: hasExistingComposer,
    };
  }
  const bounds = target.getBoundingClientRect();
  return {
    kind: codex ? "codex_item" : "picker",
    x: bounds.left + bounds.width / 2,
    y: bounds.top + bounds.height / 2,
    existing_composer: hasExistingComposer,
  };
})();
