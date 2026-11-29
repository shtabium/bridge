// Studio-only comboboxes. Native selects remain as backing state, never as visible menus.
export function enhanceSelects(document) {
  const view = document.defaultView;
  const entries = [];
  let opened = null;
  let typeahead = "",
    typedAt = 0;
  const popup = document.createElement("div");
  popup.className = "select-menu";
  popup.hidden = true;
  popup.setAttribute("role", "listbox");
  document.body.append(popup);
  function close(focus = false) {
    if (!opened) return;
    const current = opened;
    opened = null;
    popup.hidden = true;
    popup.replaceChildren();
    current.button.setAttribute("aria-expanded", "false");
    current.button.removeAttribute("aria-activedescendant");
    if (focus) current.button.focus();
  }
  function refresh() {
    for (const { select, button } of entries) {
      const text = select.selectedOptions[0]?.textContent ?? "Choose…";
      button.querySelector(".select-value").textContent = text;
      button.title = text;
      button.disabled = select.disabled;
    }
    if (opened && (opened.select.disabled || opened.button.closest("[hidden]")))
      close();
  }
  function activate(index) {
    const choices = Array.from(popup.children);
    if (!choices.length) return;
    opened.index = Math.max(0, Math.min(index, choices.length - 1));
    choices.forEach(
      (choice, i) => (choice.dataset.active = String(i === opened.index)),
    );
    opened.button.setAttribute(
      "aria-activedescendant",
      choices[opened.index].id,
    );
    choices[opened.index].scrollIntoView({ block: "nearest" });
  }
  function commit(index) {
    const entry = opened;
    if (!entry || entry.select.options[index]?.disabled) return;
    entry.select.selectedIndex = index;
    close(true);
    entry.select.dispatchEvent(new view.Event("change", { bubbles: true }));
    refresh();
  }
  function open(entry) {
    if (entry.button.disabled) return;
    if (opened === entry) {
      close();
      return;
    }
    close();
    opened = entry;
    popup.id = entry.button.id + "-options";
    popup.setAttribute("aria-label", entry.label);
    entry.button.setAttribute("aria-controls", popup.id);
    entry.button.setAttribute("aria-expanded", "true");
    Array.from(entry.select.options).forEach((option, index) => {
      const item = document.createElement("div");
      item.id = popup.id + "-" + index;
      item.className = "select-option";
      item.setAttribute("role", "option");
      item.setAttribute(
        "aria-selected",
        String(index === entry.select.selectedIndex),
      );
      item.setAttribute("aria-disabled", String(option.disabled));
      item.textContent = option.textContent;
      item.onpointermove = () => activate(index);
      item.onmousedown = (event) => event.preventDefault();
      item.onclick = () => commit(index);
      popup.append(item);
    });
    const rect = entry.button.getBoundingClientRect();
    const below = view.innerHeight - rect.bottom - 12,
      above = rect.top - 12;
    const up =
      below < Math.min(260, entry.select.options.length * 34 + 12) &&
      above > below;
    const height = Math.max(32, Math.min(300, up ? above : below));
    const width = Math.min(Math.max(rect.width, 208), view.innerWidth - 16);
    Object.assign(popup.style, {
      width: width + "px",
      maxHeight: height + "px",
      left:
        Math.max(8, Math.min(rect.left, view.innerWidth - width - 8)) + "px",
      top: up ? "auto" : rect.bottom + 5 + "px",
      bottom: up ? view.innerHeight - rect.top + 5 + "px" : "auto",
    });
    popup.hidden = false;
    activate(Math.max(0, entry.select.selectedIndex));
  }
  document.querySelectorAll(".controls select").forEach((select) => {
    const host = document.createElement("span");
    host.className = "select-control";
    select.before(host);
    host.append(select);
    select.hidden = true;
    const button = document.createElement("button");
    button.type = "button";
    button.id = select.id + "-trigger";
    button.className = "select-trigger";
    button.setAttribute("role", "combobox");
    button.setAttribute("aria-haspopup", "listbox");
    button.setAttribute("aria-expanded", "false");
    select.closest("label").htmlFor = button.id;
    const label = select.closest("label").firstChild.textContent.trim();
    button.setAttribute("aria-label", label);
    button.innerHTML =
      '<span class="select-value"></span><svg viewBox="0 0 16 16" aria-hidden="true"><path d="m4 6 4 4 4-4"/></svg>';
    host.append(button);
    const entry = { select, button, label, index: 0 };
    entries.push(entry);
    button.onclick = () => open(entry);
    button.onkeydown = (event) => {
      if (
        ["ArrowDown", "ArrowUp", "Home", "End", "Enter", " "].includes(
          event.key,
        )
      ) {
        event.preventDefault();
        if (!opened) {
          open(entry);
          return;
        }
        if (event.key === "Enter" || event.key === " ") commit(opened.index);
        else
          activate(
            event.key === "Home"
              ? 0
              : event.key === "End"
                ? popup.children.length - 1
                : opened.index + (event.key === "ArrowDown" ? 1 : -1),
          );
      } else if (event.key === "Escape") {
        event.preventDefault();
        close(true);
      } else if (event.key === "Tab") close();
      else if (event.key.length === 1 && !event.ctrlKey && !event.metaKey) {
        if (!opened) open(entry);
        typeahead =
          Date.now() - typedAt > 650 ? event.key : typeahead + event.key;
        typedAt = Date.now();
        const index = Array.from(entry.select.options).findIndex((option) =>
          option.textContent.toLowerCase().startsWith(typeahead.toLowerCase()),
        );
        if (index >= 0) activate(index);
      }
    };
    select.addEventListener("change", refresh);
  });
  document.addEventListener("pointerdown", (event) => {
    if (
      opened &&
      !popup.contains(event.target) &&
      !opened.button.contains(event.target)
    )
      close();
  });
  document.addEventListener(
    "scroll",
    (event) => {
      if (opened && !popup.contains(event.target)) close();
    },
    true,
  );
  view.addEventListener("resize", () => close());
  refresh();
  return { refresh, close };
}
