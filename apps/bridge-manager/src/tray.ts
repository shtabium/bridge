import { managerErrorText } from "./manager-error.js";
import {
  currentLocale,
  readText,
  onLanguageChange,
  type TextValue,
} from "../../../packages/bridge-i18n/src/index.js";
import { languageController } from "../../../packages/bridge-i18n/src/controller.js";
import type { LanguageState } from "../../../packages/bridge-i18n/src/index.js";
import {
  t,
  bindText,
  withText,
  bindAttribute,
  bindProperty,
  bindMarkup,
} from "../../../packages/bridge-i18n/src/index.js";
import {
  animateNumber,
  compactNumber,
  numberStyles,
} from "../../../packages/bridge-ui/src/numbers.js";
import { logo } from "../../../packages/bridge-ui/src/logo.js";
import type { Balance } from "../../../packages/bridge-contracts/src/generated.js";
import { fitContent } from "./fit.js";
const core = window.__TAURI__?.core;
const language = languageController(
  document,
  core
    ? {
        read: () => core.invoke<LanguageState>("language_get"),
        write: async () => {
          throw Error("Tray language is read-only");
        },
      }
    : undefined,
);
// Use the same persisted Bridge appearance as the launcher, including Match Codex.
// Its read must remain available when helper IPC is disconnected.
let sharedAppearance: {
  preference: string;
  resolved: "dark" | "light";
} | null = null;
const colorScheme = window.matchMedia("(prefers-color-scheme: light)");
function applyTheme() {
  let preference = "auto";
  try {
    preference = window.localStorage.getItem("shtabium.theme") ?? "auto";
  } catch {
    /* Optional preview preference. */
  }
  const resolved =
    sharedAppearance?.resolved ??
    (preference === "light" || preference === "dark"
      ? preference
      : colorScheme.matches
        ? "light"
        : "dark");
  document.documentElement.dataset.theme = resolved;
  document.documentElement.style.colorScheme = resolved;
}
applyTheme();
colorScheme.addEventListener("change", applyTheme);
window.addEventListener("storage", (event) => {
  if (event.key === "shtabium.theme" || event.key === null) applyTheme();
});
const numberStyle = document.createElement("style");
bindText(numberStyle, () => numberStyles);
document.head.append(numberStyle);
const status = document.querySelector<HTMLElement>("#status")!;
const error = document.querySelector<HTMLElement>("#error")!;
const balance = document.querySelector<HTMLElement>("#balance")!;
const usage = document.querySelector<HTMLElement>("#usage")!;
const visibility = document.querySelector<HTMLButtonElement>("#visibility")!;
const buttons = Array.from(
  document.querySelectorAll<HTMLButtonElement>("button"),
);
document.querySelector<HTMLElement>("#logo")!.innerHTML = logo;
let initialized = false;
let stopFit = () => {};
let pending = false;
let refreshing = false;
let quitting = false;
let feedbackTimer: ReturnType<typeof setTimeout> | null = null;
let operationRevision = 0;
const icons = {
  show: '<path d="M2.5 12s3.5-6 9.5-6 9.5 6 9.5 6-3.5 6-9.5 6-9.5-6-9.5-6Z"/><circle cx="12" cy="12" r="2.5"/>',
  hide: '<path d="M2.5 12s3.5-6 9.5-6 9.5 6 9.5 6-3.5 6-9.5 6-9.5-6-9.5-6Z"/><circle cx="12" cy="12" r="2.5"/><path d="m4 4 16 16"/>',
  pending: '<circle class="progress-ring" cx="12" cy="12" r="7.5"/>',
  success:
    '<circle class="result-ring" cx="12" cy="12" r="7.5"/><circle class="result-core" cx="12" cy="12" r="2.5"/>',
  error: '<circle cx="12" cy="12" r="8"/><path d="M12 8v5m0 3v.1"/>',
};
function clearFeedback() {
  if (feedbackTimer) clearTimeout(feedbackTimer);
  feedbackTimer = null;
}
function setVisibilityLabel(
  text: TextValue,
  icon: keyof typeof icons,
  phase = "idle",
) {
  const label = visibility.querySelector<HTMLElement>(".action-label")!;
  const glyph = visibility.querySelector<HTMLElement>(".action-icon")!;
  const resolvedText = readText(text);
  const changed =
    label.textContent !== resolvedText || visibility.dataset.phase !== phase;
  visibility.dataset.phase = phase;
  visibility.setAttribute("aria-busy", String(phase === "pending"));
  bindAttribute(visibility, "aria-label", () => readText(text));
  if (glyph.dataset.icon !== icon) {
    glyph.dataset.icon = icon;
    glyph.innerHTML = `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">${icons[icon]}</svg>`;
  }
  if (!changed) return;
  const previous = label.textContent;
  label.getAnimations().forEach((animation) => animation.cancel());
  visibility.querySelector(".action-outgoing")?.remove();
  bindText(label, () => readText(text));
  if (
    !initialized ||
    window.matchMedia("(prefers-reduced-motion: reduce)").matches
  )
    return;
  if (previous) {
    const outgoing = document.createElement("span");
    outgoing.className = "action-outgoing";
    outgoing.setAttribute("aria-hidden", "true");
    bindText(outgoing, () => previous);
    label.after(outgoing);
    const fade = outgoing.animate(
      [
        { opacity: 1, transform: "translateY(0)" },
        { opacity: 0, transform: "translateY(-6px)" },
      ],
      { duration: 160, easing: "cubic-bezier(.2,.7,.2,1)" },
    );
    void fade.finished
      .then(() => outgoing.remove())
      .catch(() => outgoing.remove());
  }
  const enter = label.animate(
    [
      { opacity: 0, transform: "translateY(6px)" },
      { opacity: 1, transform: "translateY(0)" },
    ],
    { duration: 240, easing: "cubic-bezier(.2,.7,.2,1)" },
  );
  void enter.finished.catch(() => {});
}
let refreshNumbers = () => {};
const stopLanguageNumbers = onLanguageChange(() => refreshNumbers());
async function refresh() {
  if (!core || refreshing) return;
  refreshing = true;
  const revision = operationRevision;
  try {
    const languageReady = language.refresh().catch(() => {});
    try {
      const appearance =
        await core.invoke<typeof sharedAppearance>("appearance_get");
      if (appearance) {
        sharedAppearance = appearance;
        applyTheme();
      }
    } catch {
      // Keep the last appearance if a transient read fails; status is independent.
    }
    await languageReady;
    const value = await core.invoke<{
      busy: boolean;
      desktop_open?: boolean | null;
      attached: boolean;
      detach_pending: boolean;
      can_show: boolean;
      needs_sign_in?: boolean;
      runtime_available?: boolean;
      balance: Balance;
      profile?: string;
      byok_total_spent?: Balance["amount"];
      lifetime_tokens: number | null;
      lifetime_known_tokens?: number | null;
      lifetime_unknown_requests?: number | null;
    }>("tray_snapshot");
    if (revision !== operationRevision) return;
    if (value.desktop_open === false && pending) {
      pending = false;
      operationRevision++;
      clearFeedback();
      setVisibilityLabel(() => t("message.show.shtabium.in.codex"), "show");
    }
    bindText(status, () =>
      value.needs_sign_in
        ? t("message.sign.in.to.show.shtabium")
        : value.runtime_available === false
          ? t("message.local.runtime.will.start.when.you.connect")
          : value.desktop_open === false
            ? t("message.codex.is.closed")
            : value.detach_pending
              ? t("message.finishing.ui.cleanup")
              : value.attached
                ? t("message.shown.in.codex")
                : t("message.hidden.in.codex"),
    );
    visibility.dataset.action = value.attached ? "hide" : "show";
    if (!pending && !feedbackTimer && visibility.dataset.phase !== "error")
      setVisibilityLabel(
        () =>
          value.attached
            ? t("message.hide.shtabium.in.codex")
            : t("message.show.shtabium.in.codex"),
        value.attached ? "hide" : "show",
      );
    const byok = value.profile === "byok";
    bindText(document.querySelector("#balance-label")!, () =>
      byok ? t("message.total.spent") : t("message.balance"),
    );
    const amount = byok ? value.byok_total_spent : value.balance?.amount;
    const numeric = amount ? Number(amount.decimal) : NaN;
    bindText(document.querySelector("#balance-note")!, () =>
      byok
        ? t("message.estimated.all.byok.chats")
        : value.balance?.stale
          ? t("message.last.known.estimate")
          : t("message.local.estimate"),
    );
    const partial =
      value.lifetime_tokens === null && (value.lifetime_known_tokens ?? 0) > 0;
    const tokens =
      value.lifetime_tokens ?? (partial ? value.lifetime_known_tokens : null);
    refreshNumbers = () => {
      animateNumber(
        balance,
        amount && Number.isFinite(numeric)
          ? new Intl.NumberFormat(currentLocale(), {
              style: "currency",
              currency: amount.currency,
              notation: Math.abs(numeric) >= 1000 ? "compact" : "standard",
              maximumFractionDigits: Math.abs(numeric) >= 1000 ? 1 : 2,
            }).format(numeric)
          : "—",
      );
      animateNumber(
        usage,
        tokens == null ? "—" : compactNumber(tokens, "") + (partial ? "+" : ""),
      );
    };
    refreshNumbers();
    bindText(document.querySelector("#usage-note")!, () =>
      partial
        ? t("message.p0.requests.missing.usage", {
            p0: value.lifetime_unknown_requests ?? t("common.some"),
          })
        : t("message.all.time.tokens"),
    );
    bindAttribute(usage, "aria-label", () =>
      partial
        ? t("usage.trayPartial", {
            p0: value.lifetime_known_tokens!.toLocaleString(currentLocale()),
          })
        : tokens == null
          ? t("message.token.usage.unavailable")
          : t("message.p0.recorded.tokens", {
              p0: tokens.toLocaleString(currentLocale()),
            }),
    );
    for (const button of buttons)
      button.disabled =
        button.dataset.action === "quit"
          ? quitting
          : pending ||
            value.busy ||
            (button === visibility && !value.attached && !value.can_show);
  } catch {
    if (revision !== operationRevision) return;
    bindText(status, () => t("message.local.runtime.unavailable"));
    refreshNumbers = () => {};
    animateNumber(balance, "—");
    animateNumber(usage, "—");
    bindText(document.querySelector("#usage-note")!, () =>
      t("message.runtime.unavailable"),
    );
    bindAttribute(usage, "aria-label", () =>
      t("message.token.usage.unavailable"),
    );
    for (const button of buttons)
      button.disabled = button.dataset.action !== "quit" || quitting;
  } finally {
    refreshing = false;
    if (!pending && revision !== operationRevision) void refresh();
  }
}
for (const button of buttons)
  button.onclick = async () => {
    const action = button.dataset.action;
    if (!core || quitting || (pending && action !== "quit")) return;
    if (action === "quit") {
      quitting = true;
      button.disabled = true;
      bindText(status, () => t("message.closing.shtabium.bridge"));
      // Independent of the visibility command, including a lost/hung reply.
      try {
        await core.invoke("tray_command", { action });
      } catch {
        bindText(error, () =>
          t("message.could.not.close.the.launcher.try.quit.again"),
        );
        error.hidden = false;
      } finally {
        quitting = false;
        button.disabled = false;
      }
      return;
    }
    pending = true;
    const commandRevision = ++operationRevision;
    clearFeedback();
    if (button === visibility)
      setVisibilityLabel(
        () => (action === "show" ? t("message.showing") : t("message.hiding")),
        "pending",
        "pending",
      );
    for (const control of buttons)
      control.disabled = control.dataset.action !== "quit";
    try {
      const result = await core.invoke<string>("tray_command", {
        action,
        options: {},
      });
      if (commandRevision !== operationRevision) return;
      error.hidden = true;
      if (button === visibility) {
        if (result === "launcher") {
          setVisibilityLabel(
            () => t("message.continue.in.bridge"),
            "show",
            "success",
          );
          return;
        }
        setVisibilityLabel(
          () =>
            action === "show"
              ? t("message.shown.in.codex")
              : t("message.hidden.in.codex"),
          "success",
          "success",
        );
        feedbackTimer = setTimeout(() => {
          feedbackTimer = null;
          void refresh();
        }, 800);
      }
    } catch (cause) {
      if (commandRevision !== operationRevision) return;
      bindText(error, () =>
        managerErrorText(cause, () =>
          t(
            "message.action.could.not.finish.check.connection.status.before.retrying",
          ),
        ),
      );
      error.hidden = false;
      if (button === visibility)
        setVisibilityLabel(
          () => t("message.check.connection.status"),
          "error",
          "error",
        );
    } finally {
      if (commandRevision === operationRevision) pending = false;
      void refresh();
    }
  };
document.addEventListener("keydown", (event) => {
  if (event.key === "Escape") {
    event.preventDefault();
    void core?.invoke("tray_command", { action: "close" });
  }
  if (["ArrowUp", "ArrowDown", "Home", "End"].includes(event.key)) {
    event.preventDefault();
    const enabled = buttons.filter((b) => !b.disabled);
    const index = enabled.indexOf(document.activeElement as HTMLButtonElement);
    enabled[
      event.key === "Home"
        ? 0
        : event.key === "End"
          ? enabled.length - 1
          : index < 0
            ? event.key === "ArrowUp"
              ? enabled.length - 1
              : 0
            : (index + (event.key === "ArrowUp" ? -1 : 1) + enabled.length) %
              enabled.length
    ]?.focus();
  }
});
window.addEventListener("focus", () => {
  void refresh();
});
if (!core) {
  bindText(status, () => t("message.ui.preview.runtime.disconnected"));
  for (const button of buttons) button.disabled = true;
} else {
  // Preload the first localized snapshot in the hidden tray, then report its
  // intrinsic height so the native click handler can size it before reveal.
  void refresh().then(() => {
    initialized = true;
    stopFit = fitContent(document, document.querySelector("main")!, core);
  });
  setInterval(() => {
    if (document.hasFocus()) void refresh();
  }, 2000);
}

window.addEventListener(
  "pagehide",
  () => {
    stopFit();
    language.dispose();
    stopLanguageNumbers();
  },
  { once: true },
);
