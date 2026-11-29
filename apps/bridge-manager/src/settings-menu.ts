import { t, bindText, withText, bindAttribute, bindProperty, bindMarkup } from "../../../packages/bridge-i18n/src/index.js";
type MenuState = {
  busy: boolean;
  signedIn: boolean;
  profile: string;
  hosted: boolean;
};
export function mountSettingsMenu(
  document: Document,
  state: () => MenuState,
  actions: {
    changeConnection(): void;
    logout(): void;
    manageSessions(): void;
    changed(): void;
  },
) {
  const view = document.defaultView!;
  let row = document.querySelector<HTMLElement>(".launch-preferences");
  const ownsRow = !row;
  if (!row) {
    row = document.createElement("div");
    row.className = "launch-preferences";
    document.querySelector("#app")!.before(row);
  }
  const anchor = document.createElement("div");
  anchor.className = "launcher-settings";
  (anchor.innerHTML = "<button id=\"launcher-settings\" class=\"launcher-settings-toggle\" type=\"button\" aria-label=\"Launcher settings\" data-i18n-aria-label=\"message.launcher.settings\" aria-haspopup=\"menu\" aria-controls=\"launcher-settings-menu\" aria-expanded=\"false\"><svg viewBox=\"0 0 24 24\" fill=\"none\" aria-hidden=\"true\"><path d=\"m9 3-.5 2-2 1-2-.5-2 3 1.5 1.5v3L2.5 15l2 3 2-.5 2 1L9 21h4l.5-2.5 2-1 2 .5 2-3-1.5-2v-3L20 8.5l-2-3-2 .5-2-1L13 3Z\"/><circle cx=\"11.25\" cy=\"12\" r=\"3\"/></svg></button><div id=\"launcher-settings-menu\" class=\"launcher-settings-menu\" role=\"menu\" aria-label=\"Launcher settings\" data-i18n-aria-label=\"message.launcher.settings\" hidden><div class=\"launcher-settings-context\" role=\"presentation\"></div><button id=\"change-profile\" type=\"button\" role=\"menuitem\"><span data-i18n=\"message.change.connection\">Change connection</span></button><button id=\"logout\" type=\"button\" role=\"menuitem\"><span data-i18n=\"message.log.out\">Log out</span></button><button id=\"manage-sessions\" type=\"button\" role=\"menuitem\"><span data-i18n=\"message.manage.sessions\">Manage sessions…</span></button></div>", bindMarkup(anchor));
  row.prepend(anchor);
  const toggle = anchor.querySelector<HTMLButtonElement>("#launcher-settings")!;
  const menu = anchor.querySelector<HTMLElement>("#launcher-settings-menu")!;
  const change = anchor.querySelector<HTMLButtonElement>("#change-profile")!;
  const logout = anchor.querySelector<HTMLButtonElement>("#logout")!;
  const manageSessions =
    anchor.querySelector<HTMLButtonElement>("#manage-sessions")!;
  let open = false;
  let removal: ReturnType<typeof setTimeout> | undefined;
  const position = () => {
    const bounds = document.querySelector(".shell")!.getBoundingClientRect();
    const trigger = toggle.getBoundingClientRect();
    const width = menu.getBoundingClientRect().width;
    const right = bounds.width
      ? Math.min(bounds.right - 16, view.innerWidth - 16)
      : view.innerWidth - 16;
    const left = bounds.width ? Math.max(16, bounds.left + 16) : 16;
    menu.style.left = `${Math.max(left, Math.min(trigger.left, right - width)) - anchor.getBoundingClientRect().left}px`;
    menu.style.maxHeight = `${Math.max(48, (bounds.height ? Math.min(bounds.bottom, view.innerHeight) : view.innerHeight) - trigger.bottom - 24)}px`;
  };
  const refresh = () => {
    const value = state();
    change.disabled = value.busy;
    logout.hidden = !value.signedIn;
    logout.disabled = value.busy;
    manageSessions.hidden = !value.signedIn || !value.hosted;
    manageSessions.disabled = value.busy;
    bindText(menu.querySelector(".launcher-settings-context")!, () => value.signedIn
        ? t("message.shtabium.account")
        : value.profile === "byok"
          ? t("message.your.own.providers")
          : t("message.connection"));
    if (open) position();
  };
  const close = (restore = false) => {
    if (!open) return;
    open = false;
    toggle.setAttribute("aria-expanded", "false");
    menu.dataset.open = "false";
    menu.inert = true;
    if (restore) toggle.focus();
    removal = setTimeout(
      () => {
        menu.hidden = true;
      },
      view.matchMedia("(prefers-reduced-motion: reduce)").matches ? 0 : 160,
    );
    actions.changed();
  };
  const show = (last = false) => {
    if (removal) clearTimeout(removal);
    open = true;
    menu.hidden = false;
    menu.inert = false;
    refresh();
    // Establish the closed frame before the short opening transition.
    menu.getBoundingClientRect();
    menu.dataset.open = "true";
    toggle.setAttribute("aria-expanded", "true");
    const items = Array.from(
      menu.querySelectorAll<HTMLButtonElement>(
        "button:not([hidden]):not(:disabled)",
      ),
    );
    (last ? items.at(-1) : items[0])?.focus();
    actions.changed();
  };
  toggle.onclick = () => (open ? close(true) : show());
  change.onclick = () => {
    if (state().busy) return;
    close();
    actions.changeConnection();
  };
  logout.onclick = () => {
    if (state().busy || !state().signedIn) return;
    close();
    actions.logout();
  };
  manageSessions.onclick = () => {
    if (state().busy || !state().signedIn || !state().hosted) return;
    close();
    actions.manageSessions();
  };
  const key = (event: KeyboardEvent) => {
    if (
      event.target === toggle &&
      ["ArrowDown", "ArrowUp"].includes(event.key)
    ) {
      event.preventDefault();
      show(event.key === "ArrowUp");
      return;
    }
    if (!open) return;
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      close(true);
      return;
    }
    if (event.key === "Tab") {
      close();
      return;
    }
    if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return;
    event.preventDefault();
    const items = Array.from(
      menu.querySelectorAll<HTMLButtonElement>(
        "button:not([hidden]):not(:disabled)",
      ),
    );
    const index = items.indexOf(document.activeElement as HTMLButtonElement);
    items[
      event.key === "Home"
        ? 0
        : event.key === "End"
          ? items.length - 1
          : (index + (event.key === "ArrowDown" ? 1 : -1) + items.length) %
            items.length
    ]?.focus();
  };
  anchor.addEventListener("keydown", key);
  const outside = (event: PointerEvent) => {
    if (!event.composedPath().includes(anchor)) close();
  };
  const resize = () => {
    if (open) position();
  };
  document.addEventListener("pointerdown", outside);
  view.addEventListener("resize", resize);
  refresh();
  return {
    refresh,
    close,
    isOpen: () => open,
    dispose() {
      if (removal) clearTimeout(removal);
      document.removeEventListener("pointerdown", outside);
      view.removeEventListener("resize", resize);
      anchor.remove();
      if (ownsRow) row.remove();
    },
  };
}
