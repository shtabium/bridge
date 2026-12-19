import {
  managerErrorText,
  ManagerMessageError,
  type ManagerFailure,
} from "./manager-error.js";
import { mountLanguageMenu } from "./language-menu.js";
import {
  readText,
  type TextValue,
} from "../../../packages/bridge-i18n/src/index.js";
import { languageController } from "../../../packages/bridge-i18n/src/controller.js";
import {
  languages,
  currentPreference,
  onLanguageChange,
  type LanguageState,
  type LanguagePreference,
} from "../../../packages/bridge-i18n/src/index.js";
import {
  t,
  bindText,
  withText,
  bindAttribute,
  bindProperty,
  bindMarkup,
} from "../../../packages/bridge-i18n/src/index.js";
import { supportAttachmentStyles } from "../../../packages/bridge-ui/src/support-attachment-styles.js";
import {
  mountSupportComposer,
  supportComposerStyles,
} from "../../../packages/bridge-ui/src/support-composer.js";
import {
  bindHostedSupport,
  bindSupportDatePill,
  mountSupportEmojiPicker,
} from "../../../packages/bridge-ui/src/support.js";
import type {
  BridgeClient,
  SupportReply,
} from "../../../packages/bridge-contracts/src/index.js";
import {
  SUPPORT_LIMITS,
  supportWidgetExtensions,
} from "../../../packages/bridge-contracts/src/support-formats.js";
import { mountSettingsMenu } from "./settings-menu.js";
import { mountScrollbarHover } from "../../../packages/bridge-ui/src/scrollbars.js";
import { logo } from "../../../packages/bridge-ui/src/logo.js";
import { ManagerClient, type ManagerTransport } from "./client.js";
import { fitContent } from "./fit.js";
type LaunchSnapshot = {
  appearance?: {
    preference: "auto" | "dark" | "light";
    resolved: "dark" | "light";
  } | null;
  signed_in: boolean;
  shtabium_signed_in?: boolean;
  sign_out_revision?: number;
  profile?: "shtabium" | "byok";
  phase: string;
  busy: boolean;
  launch_id?: string | null;
  error?: ManagerFailure | null;
  decision?: {
    decision?: string;
    reason?: string;
    composer_unavailable?: boolean;
    restart_inventory?: string;
    instances?: number;
    total_windows?: number;
    close_windows?: number;
    keep_windows?: number;
    open_windows?: number;
    close_instances?: number;
    windows?: { label: string; port: number; target_id: string }[];
  };
};
const stages: Record<string, { title: string; step: number }> = {
  runtime: {
    get title() {
      return t("message.starting.local.bridge");
    },
    step: 0,
  },
  access_pending: {
    get title() {
      return t("message.preparing.shtabium.access");
    },
    step: 0,
  },
  detecting: {
    get title() {
      return t("message.scanning.for.codex");
    },
    step: 1,
  },
  detected: {
    get title() {
      return t("message.codex.found");
    },
    step: 1,
  },
  debug_ready: {
    get title() {
      return t("message.using.codex.debug.session");
    },
    step: 2,
  },
  restarting: {
    get title() {
      return t("message.restarting.codex");
    },
    step: 2,
  },
  relaunching: {
    get title() {
      return t("message.relaunching.codex");
    },
    step: 2,
  },
  launching: {
    get title() {
      return t("message.launching.codex");
    },
    step: 2,
  },
  waiting: {
    get title() {
      return t("message.waiting.for.codex.window");
    },
    step: 2,
  },
  injecting: {
    get title() {
      return t("message.attaching.bridge.ui");
    },
    step: 3,
  },
  ready: {
    get title() {
      return t("message.shtabium.ready");
    },
    step: 4,
  },
  closed: {
    get title() {
      return t("message.codex.is.closed");
    },
    step: -1,
  },
  decision: {
    get title() {
      return t("message.choose.how.to.connect");
    },
    step: -1,
  },
  failed: {
    get title() {
      return t("message.connection.needs.attention");
    },
    step: -1,
  },
};
const processStages = () =>
  [
    [
      t("message.prepare.bridge"),
      t("message.preparing.bridge"),
      t("message.bridge.ready"),
    ],
    [
      t("message.detect.codex"),
      t("message.detecting.codex"),
      t("message.codex.connected"),
    ],
    [
      t("message.connect.desktop"),
      t("message.connecting.desktop"),
      t("message.desktop.connected"),
    ],
    [
      t("message.set.up.shtabium"),
      t("message.setting.up.shtabium"),
      t("message.shtabium.connected"),
    ],
  ] as const;
const phaseRank: Record<string, number> = {
  runtime: 0,
  helper_update: 0,
  helper_store: 0,
  helper_gateway: 0,
  helper_ipc: 0,
  account_sync: 0,
  detecting: 1,
  detected: 2,
  debug_ready: 3,
  restarting: 3,
  relaunching: 3,
  launching: 3,
  waiting: 4,
  injecting: 5,
  ready: 6,
};
const helperPhaseCopy = {
  helper_update: "launcher.checkingPreviousRuntime",
  helper_store: "launcher.openingLocalStore",
  helper_gateway: "launcher.startingLocalGateway",
  helper_ipc: "launcher.waitingForLocalConnection",
  account_sync: "launcher.syncingAccount",
} as const;
export function mountLauncher(
  document: Document,
  transport?: ManagerTransport,
) {
  const view = document.defaultView!;
  const language = languageController(
    document,
    transport
      ? {
          read: () => transport.invoke<LanguageState>("language_get"),
          write: (preference, revision) =>
            transport.invoke<LanguageState>("language_set", {
              preference,
              expectedRevision: revision,
            }),
        }
      : undefined,
  );
  const initialLanguage = language.refresh().catch(() => {});
  const languageMenu = mountLanguageMenu(
    document,
    (value) => language.select(value),
    () => scheduleHide(),
  );
  const languageSelect = languageMenu.element;
  const preferences = document.querySelector(".launch-preferences");
  if (preferences) preferences.append(languageSelect);
  else {
    const row = document.createElement("div");
    row.className = "launch-preferences";
    row.append(languageSelect);
    document.querySelector("#app")?.before(row);
  }
  const stopLanguage = onLanguageChange(() => {
    if (screen === "progress") progress();
  });
  const themeKey = "shtabium.theme";
  let sharedAppearance: LaunchSnapshot["appearance"] = null;
  const applyTheme = () => {
    let preference: "auto" | "dark" | "light" = "auto";
    try {
      const stored = view.localStorage.getItem(themeKey);
      if (stored === "dark" || stored === "light" || stored === "auto")
        preference = stored;
    } catch {
      /* Restricted preview storage. */
    }
    const resolved =
      sharedAppearance?.resolved ??
      (preference === "auto"
        ? view.matchMedia?.("(prefers-color-scheme: light)").matches
          ? "light"
          : "dark"
        : preference);
    document.documentElement.dataset.theme = resolved;
    document.documentElement.style.colorScheme = resolved;
  };
  applyTheme();
  const onThemeStorage = (event: StorageEvent) => {
    if (event.key === themeKey) applyTheme();
  };
  view.addEventListener("storage", onThemeStorage);
  const colorScheme = view.matchMedia?.("(prefers-color-scheme: light)");
  colorScheme?.addEventListener?.("change", applyTheme);
  const app = document.querySelector<HTMLElement>("#app")!;
  let stopFit = () => {};
  let initialized = false;
  const mark = document.querySelector<HTMLElement>(".brand-mark");
  if (mark) mark.innerHTML = logo;
  const client = transport ? new ManagerClient(transport) : null;
  let backendMode: "hosted" | "demo" = "hosted";
  let supportDialog: HTMLElement | null = null;
  let navigationDialog: HTMLDialogElement | null = null;
  let navigationRefresh: ReturnType<typeof setTimeout> | undefined;
  let supportEmojiCleanup: (() => void) | undefined;
  let supportComposerCleanup: (() => void) | undefined;
  let supportDatePillCleanup: (() => void) | undefined;
  let supportView: ReturnType<typeof bindHostedSupport> | undefined;
  let supportOwner: string | undefined;
  let supportReturnFocus: HTMLElement | null = null;
  let supportPreviewUrls = new Map<File, string>();
  const supportDrafts = new Map<string, { text: string; files: File[] }>();
  const supportClient: BridgeClient = {
    developmentMode: false,
    async invoke() {
      throw Error("Unsupported support operation");
    },
    async snapshot() {
      throw Error("Unsupported support operation");
    },
    subscribe() {
      return () => {};
    },
    support: (request) => invoke<SupportReply>("launcher_support", { request }),
    dispose() {},
  };
  let stopSupportScrollbarHover: (() => void) | null = null;
  let autoClose = false;
  const autoRestartKey = "shtabium.auto-restart";
  let autoRestart = false;
  try {
    autoRestart = view.localStorage.getItem(autoRestartKey) === "true";
  } catch {
    /* Restricted preview storage. */
  }
  type Decision = {
    decision?: string;
    reason?: string;
    composer_unavailable?: boolean;
    restart_inventory?: string;
    instances?: number;
    total_windows?: number;
    close_windows?: number;
    keep_windows?: number;
    open_windows?: number;
    close_instances?: number;
    windows?: { label: string; port: number; target_id: string }[];
  };
  let decision: Decision | null = null;
  let focusAfterLaunch = false;
  let launchEpoch = 0;
  let accessPendingSince = 0;
  let snapshotFailure = false;
  let dragging = false;
  let shtabiumSession = false;
  let signOutRevision = 0;
  let logged = false,
    busy = false,
    stopped = false,
    polling = false,
    handoffPending = false,
    screen = "",
    mode: "login" | "register" = "login",
    phase = "runtime",
    error: unknown = "",
    hideTimer: ReturnType<typeof setTimeout> | undefined;
  let profile: "shtabium" | "byok" = (() => {
    try {
      return view.localStorage.getItem("shtabium.bridge.profile") === "byok"
        ? "byok"
        : "shtabium";
    } catch {
      return "shtabium";
    }
  })();
  function saveProfile(next: "shtabium" | "byok") {
    profile = next;
    try {
      view.localStorage.setItem("shtabium.bridge.profile", next);
    } catch {
      /* optional preference */
    }
  }
  const settingsMenu = mountSettingsMenu(
    document,
    () => ({
      busy,
      signedIn: shtabiumSession,
      profile,
      hosted: backendMode === "hosted",
    }),
    {
      changeConnection() {
        if (busy) return;
        stopped = true;
        if (hideTimer) clearTimeout(hideTimer);
        logged = false;
        ++launchEpoch;
        screen = "";
        accountForm();
        stopped = false;
        app.querySelector<HTMLButtonElement>("#profile-shtabium")?.focus();
      },
      logout() {
        void signOut();
      },
      manageSessions() {
        void invoke("session_manage_sessions").catch((e) => showError(e));
      },
      changed() {
        scheduleHide();
      },
    },
  );
  function closeSupport() {
    supportView?.dispose();
    supportView = undefined;
    supportEmojiCleanup?.();
    supportEmojiCleanup = undefined;
    supportComposerCleanup?.();
    supportComposerCleanup = undefined;
    supportDatePillCleanup?.();
    supportDatePillCleanup = undefined;
    stopSupportScrollbarHover?.();
    stopSupportScrollbarHover = null;
    for (const url of supportPreviewUrls.values()) URL.revokeObjectURL(url);
    supportPreviewUrls.clear();
    document
      .querySelector<HTMLElement>(".support-emoji-panel-portal")
      ?.remove();
    supportDialog?.remove();
    supportDialog = null;
    const shell = document.querySelector<HTMLElement>(".shell");
    if (shell) shell.inert = false;
    supportReturnFocus?.focus();
    supportReturnFocus = null;
    scheduleHide();
  }
  async function showSupport() {
    settingsMenu.close();
    if (supportDialog) return;
    if (hideTimer) clearTimeout(hideTimer);
    supportReturnFocus =
      document.activeElement instanceof view.HTMLElement
        ? document.activeElement
        : document.querySelector<HTMLElement>("#support");
    const shell = document.querySelector<HTMLElement>(".shell");
    if (shell) shell.inert = true;
    const dialog = document.createElement("div");
    supportDialog = dialog;
    dialog.className = "support-modal-backdrop";
    dialog.innerHTML = `<style>${supportAttachmentStyles}${supportComposerStyles}</style><section class="support-modal" role="dialog" aria-modal="true" aria-labelledby="support-title" aria-describedby="support-intro">
      <div class="support-modal-head"><h2 id="support-title" data-i18n="message.how.can.we.help">How can we help?</h2>
      <button class="support-close" type="button" aria-label="Close support" title="Close" data-i18n-aria-label="message.close.support"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="m6 6 12 12M18 6 6 18"/></svg></button></div>
      <p id="support-intro" class="support-intro" data-i18n="support.replyExpectation">We're a small team. Replies may take up to 12–36 hours; every case is reviewed manually, without AI.</p>
      <div class="support-messages launcher-support-messages bridge-scroll-surface" role="log" aria-live="polite" aria-relevant="additions text"><button class="support-history-divider" type="button" hidden aria-expanded="false"></button></div>
      <div class="attachment-names support-file-list" aria-live="polite"></div>
      <p class="support-result" role="status" hidden></p>
      <div class="view-navigation support-composer-nav">
      <form id="support-composer" class="support-composer support-form support-nav-composer support-composer-surface support-launcher-composer">
        <textarea id="support-message" class="support-composer-input" rows="1" maxlength="20000" placeholder="Tell us what happened" aria-label="Tell us what happened" data-i18n-placeholder="message.tell.us.what.happened" data-i18n-aria-label="message.tell.us.what.happened"></textarea>
        <div class="support-composer-actions">
          <button class="support-icon-button support-attach-button" type="button" aria-label="Attach files or images" data-i18n-aria-label="message.attach.files.or.images"><svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m8.5 12.8 6.7-6.7a3.2 3.2 0 0 1 4.5 4.5l-7.9 7.9a5 5 0 0 1-7.1-7.1l7.6-7.6" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/></svg></button>
          <button class="support-icon-button support-emoji-button" type="button" aria-label="Add emoji" aria-expanded="false" data-i18n-aria-label="message.add.emoji"><svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><circle cx="12" cy="12" r="8.5" stroke="currentColor" stroke-width="1.6"/><path d="M8.5 14.2c1 1.2 2.2 1.8 3.5 1.8s2.5-.6 3.5-1.8M8.8 9.6h.1m6.2 0h.1" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg></button>
          <input id="support-files" type="file" multiple hidden>
          <button class="support-send-button" type="submit" aria-label="Send message" data-i18n-aria-label="message.send.message" disabled><svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m4 5 16 7-16 7 3-7-3-7Z" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/><path d="M7 12h13" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/></svg></button>
        </div>
        <div class="support-emoji-panel" role="grid" hidden></div>
      </form>
      </div>
    </section>`;
    bindMarkup(dialog);
    document.body.append(dialog);
    const emojiPanel = dialog.querySelector<HTMLElement>(
      ".support-emoji-panel",
    )!;
    emojiPanel.classList.add("support-emoji-panel-portal");
    emojiPanel.hidden = false;
    document.body.append(emojiPanel);
    stopSupportScrollbarHover = mountScrollbarHover(
      dialog,
      ".bridge-scroll-surface",
    );
    dialog
      .querySelector(".support-close")!
      .addEventListener("click", closeSupport);
    dialog.addEventListener("click", (event) => {
      if (event.target === dialog) closeSupport();
    });
    dialog.addEventListener("keydown", (event) => {
      if (event.key === "Escape") {
        event.preventDefault();
        closeSupport();
        return;
      }
      if (event.key !== "Tab") return;
      const focusable = Array.from(
        dialog.querySelectorAll<HTMLElement>(
          'button:not([disabled]), textarea:not([disabled]), input:not([disabled]), [href], [tabindex]:not([tabindex="-1"])',
        ),
      ).filter((element) => !element.hidden && !element.closest("[hidden]"));
      const first = focusable[0];
      const last = focusable.at(-1);
      if (!first || !last) return;
      if (event.shiftKey && document.activeElement === first) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && document.activeElement === last) {
        event.preventDefault();
        first.focus();
      }
    });

    const input =
      dialog.querySelector<HTMLTextAreaElement>("#support-message")!;
    input.classList.add("bridge-scroll-surface");
    const composerSurface =
      dialog.querySelector<HTMLFormElement>(".support-composer")!;
    const supportComposer = mountSupportComposer(input, composerSurface);
    supportComposerCleanup = supportComposer.dispose;
    const resizeSupportInput = supportComposer.resize;
    const fileInput = dialog.querySelector<HTMLInputElement>("#support-files")!;
    const list = dialog.querySelector<HTMLElement>(".support-file-list")!;
    const messages = dialog.querySelector<HTMLElement>(
      ".launcher-support-messages",
    )!;
    const historyToggle = dialog.querySelector<HTMLButtonElement>(
      ".support-history-divider",
    )!;
    const datePill = document.createElement("span");
    datePill.className = "support-date-pill";
    datePill.setAttribute("aria-hidden", "true");
    messages.append(datePill);
    supportDatePillCleanup = bindSupportDatePill(messages, datePill);
    const result = dialog.querySelector<HTMLElement>(".support-result")!;
    const send = dialog.querySelector<HTMLButtonElement>(
      ".support-send-button",
    )!;
    const attach = dialog.querySelector<HTMLButtonElement>(
      ".support-attach-button",
    )!;
    const emoji = dialog.querySelector<HTMLButtonElement>(
      ".support-emoji-button",
    )!;
    const emojiAnchor = document.createElement("span");
    emojiAnchor.className = "support-emoji-anchor";
    emoji.before(emojiAnchor);
    emojiAnchor.append(emoji);
    const showSupportError = (text: TextValue) => {
      bindText(result, () => readText(text));
      result.dataset.kind = "error";
      result.hidden = !readText(text);
    };
    const announceDownloadStarted = () => {
      bindText(result, () => t("support.downloadStarted"));
      result.dataset.kind = "success";
      result.hidden = false;
    };
    fileInput.accept = supportWidgetExtensions
      .map((ext) => "." + ext)
      .join(",");
    fileInput.disabled = true;
    input.disabled = true;
    attach.disabled = true;
    attach.addEventListener("click", () => fileInput.click());
    const emojiPicker = mountSupportEmojiPicker({
      document,
      host: document.body,
      panel: emojiPanel,
      trigger: emoji,
      input,
      boundary: dialog.querySelector<HTMLElement>(".support-modal")!,
    });
    supportEmojiCleanup = () => emojiPicker.dispose();
    const updateSendState = () => {
      send.disabled =
        input.disabled || (!input.value.trim() && !draftFiles.length);
    };
    let draftFiles: File[] = [];
    try {
      const owner = await invoke<string>("launcher_support_session");
      if (supportDialog !== dialog) return;
      supportOwner = owner;
      const draft = supportDrafts.get(owner) ?? { text: "", files: [] };
      supportDrafts.set(owner, draft);
      draftFiles = draft.files;
      input.value = draft.text;
      resizeSupportInput();
      input.disabled = fileInput.disabled = false;
      attach.disabled = false;
      input.addEventListener("input", () => {
        draft.text = input.value;
        resizeSupportInput();
        updateSendState();
      });
      const renderFiles = () => {
        draftFiles = draft.files;
        list.replaceChildren(
          ...draft.files.map((file, index) => {
            const chip = document.createElement("span");
            chip.className = "attachment-chip";
            if (file.type.startsWith("image/")) {
              let url = supportPreviewUrls.get(file);
              if (!url) {
                url = URL.createObjectURL(file);
                supportPreviewUrls.set(file, url);
              }
              const thumbnail = document.createElement("img");
              thumbnail.src = url;
              thumbnail.alt = "";
              chip.append(thumbnail);
            }
            const label = document.createElement("strong");
            label.textContent = file.name;
            const meta = document.createElement("small");
            meta.textContent = `${Math.max(1, Math.round(file.size / 1024))} KB`;
            const remove = document.createElement("button");
            remove.type = "button";
            remove.className = "attachment-remove";
            bindAttribute(remove, "aria-label", () =>
              t("message.remove.p0.2", { p0: file.name }),
            );
            remove.textContent = "×";
            remove.onclick = () => {
              const url = supportPreviewUrls.get(file);
              if (url) URL.revokeObjectURL(url);
              supportPreviewUrls.delete(file);
              draft.files.splice(index, 1);
              renderFiles();
              (
                list.querySelector<HTMLButtonElement>(".attachment-remove") ??
                attach
              ).focus();
            };
            chip.append(label, meta, remove);
            return chip;
          }),
        );
        updateSendState();
      };
      renderFiles();
      fileInput.addEventListener("change", () => {
        const incoming = Array.from(fileInput.files ?? []);
        fileInput.value = "";
        const accepted: File[] = [];
        let rejected = false;
        for (const file of incoming) {
          const countExceeded =
            draft.files.length + accepted.length >=
            SUPPORT_LIMITS.maxAttachmentsPerMessage;
          const sizeExceeded =
            file.size < 1 || file.size > SUPPORT_LIMITS.maxAttachmentBytes;
          const totalExceeded =
            [...draft.files, ...accepted].reduce(
              (sum, item) => sum + item.size,
              file.size,
            ) > SUPPORT_LIMITS.maxTotalAttachmentBytes;
          const typeUnsupported = !supportWidgetExtensions.includes(
            file.name.split(".").at(-1)?.toLowerCase() ?? "",
          );
          if (
            countExceeded ||
            sizeExceeded ||
            totalExceeded ||
            typeUnsupported
          ) {
            rejected = true;
            continue;
          }
          accepted.push(file);
        }
        draft.files.push(...accepted);
        showSupportError(
          rejected
            ? t("message.selected.files.exceed.current.support.policy")
            : "",
        );
        renderFiles();
      });
      supportView = bindHostedSupport({
        client: supportClient,
        context: {
          installation_id: "launcher",
          host_id: "launcher",
          thread_id: null,
          session_id: null,
          process_generation: 0,
        },
        customerId: owner,
        document,
        active: () => supportDialog === dialog && supportOwner === owner,
        sessionActive: () => supportOwner === owner,
        messages,
        input,
        send,
        showError: showSupportError,
        downloadStarted: announceDownloadStarted,
        selectedFiles: () => draft.files,
        clearDraft: () => {
          draft.text = input.value = "";
          resizeSupportInput();
          for (const file of draft.files) {
            const url = supportPreviewUrls.get(file);
            if (url) URL.revokeObjectURL(url);
            supportPreviewUrls.delete(file);
          }
          draft.files = [];
          renderFiles();
          updateSendState();
        },
        datePill,
        historyToggle,
        message(text, side, time, extra) {
          const row = document.createElement("article");
          row.className = `support-message support-message-${side} launcher-support-message launcher-support-message-${side}`;
          const stamp = document.createElement("time");
          stamp.textContent = time;
          row.append(stamp);
          const body = document.createElement("div");
          body.className = "launcher-support-message-body";
          body.textContent = text;
          row.append(body);
          if (extra) row.append(extra);
          return row;
        },
        fileCard(name, meta) {
          const card = document.createElement("div");
          card.className = "support-file-card";
          const label = document.createElement("strong");
          label.textContent = name;
          card.append(label);
          if (meta) {
            const size = document.createElement("small");
            size.textContent = meta;
            card.append(size);
          }
          return card;
        },
      });
      dialog.querySelector<HTMLFormElement>(".support-composer")!.onsubmit = (
        event,
      ) => {
        event.preventDefault();
        void supportView?.send();
      };
      input.addEventListener("keydown", (event) => {
        if (event.key === "Enter" && !event.shiftKey && !event.isComposing) {
          event.preventDefault();
          if (!send.disabled) send.click();
        }
      });
      updateSendState();
      input.focus();
    } catch (error) {
      if (supportDialog === dialog)
        showSupportError(() =>
          managerErrorText(error, () =>
            t("message.support.is.temporarily.unavailable.try.again.shortly"),
          ),
        );
    }
  }
  const autoCloseToggle =
    document.querySelector<HTMLButtonElement>("#auto-close");
  const autoRestartToggle =
    document.querySelector<HTMLButtonElement>("#auto-restart");
  autoRestartToggle?.setAttribute("aria-checked", String(autoRestart));
  autoRestartToggle?.addEventListener("click", () => {
    autoRestart = !autoRestart;
    autoRestartToggle.setAttribute("aria-checked", String(autoRestart));
    try {
      view.localStorage.setItem(autoRestartKey, String(autoRestart));
    } catch {
      /* Restricted preview storage. */
    }
    if (autoRestart && !busy && decision?.decision === "restart_required") {
      decision = null;
      void launch();
    }
  });
  autoCloseToggle?.addEventListener("click", () => {
    autoClose = !autoClose;
    autoCloseToggle.setAttribute("aria-checked", String(autoClose));
    scheduleHide();
  });
  document
    .querySelector<HTMLButtonElement>("#support")
    ?.addEventListener("click", showSupport);
  const onSupportClick = (event: MouseEvent) => {
    const target = event.target;
    if (
      target &&
      "closest" in target &&
      (target as Element).closest<HTMLButtonElement>("#support")
    )
      void showSupport();
  };
  document.addEventListener("click", onSupportClick);
  document
    .querySelector<HTMLButtonElement>("#close-launcher")
    ?.addEventListener("click", () => {
      void invoke("dismiss_launcher").catch((reason) => showError(reason));
    });
  for (const region of document.querySelectorAll<HTMLElement>(
    ".drag-strip, .brand-bar",
  )) {
    region.addEventListener("pointerdown", (event) => {
      if (
        event.button !== 0 ||
        !transport ||
        dragging ||
        supportDialog ||
        (event.target as Element).closest("button, input, a")
      )
        return;
      event.preventDefault();
      dragging = true;
      void transport
        .invoke("start_dragging")
        .catch(() => {})
        .finally(() => {
          dragging = false;
        });
    });
  }
  function showError(message: unknown) {
    error = message;
    const box = app.querySelector<HTMLElement>("#error");
    if (box) {
      box.hidden = !message;
      bindText(box, () => managerErrorText(message));
    }
  }
  function accountForm() {
    settingsMenu.close();
    settingsMenu.refresh();
    if (screen === "account") return;
    screen = "account";
    const navigationArrow =
      '<svg class="navigation-icon" viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m9 6 6 6-6 6"/></svg>';
    ((app.innerHTML = `<section class="card launcher-card connection-card"><div id="connection-choices"><h1 class="title"><span data-i18n="message.any.model.any.provider.still.codex">Any model. Any provider. Still Codex.</span></h1><p class="copy"><span data-i18n="message.halfway.through.a.task.and.codex.hits.you.with.the.5h.limit.again">Halfway through a task and Codex hits you with the 5h limit again? </span><br></br><span data-i18n="message.yeah.that.sucks.that.s.why.we.fixed.it">Yeah, that sucks. That's why we fixed it. </span></br></br><span data-i18n="message.just.press.switch.and.keep.using.the.same.sol.or.astra.through.shtabium.in.the"> Just press "Switch" and keep using the same Sol or Astra through Shtabium in the same chat – far below official API prices, no second subscription needed. </span><br/><br><span data-i18n="message.or.just.wanna.try.opus.5.5.right.inside.codex.go.for.it.got.your.own.keys.brin"> Or just wanna try Opus 5.5 right inside Codex? Go for it. Got your own keys? Bring them. Pick models, switch routes, track spending – all through the UI Codex should've had all along. It's your Codex, after all.</span></p><div class="connection-options" role="group" aria-label="Connection mode" data-i18n-aria-label="message.connection.mode"><button type="button" class="connection-option connection-shtabium" id="profile-shtabium"><span class="connection-option-heading"><strong>Shtabium</strong><span class="connection-badge"><span data-i18n="message.recommended">Recommended</span></span></span><span class="connection-pitch"><span data-i18n="message.start.with.free.test.credits">Start with free test credits.</span></span><span class="connection-detail"><span data-i18n="message.same.models.lower.prices.one.balance.no.api.setup">Same models, lower prices. One balance, no API setup.</span></span><span class="connection-cta">Get started ${navigationArrow}</span></button><button type="button" class="connection-option connection-byok" id="profile-byok"><span class="connection-option-heading"><strong>BYOK</strong><span class="connection-detail"><span data-i18n="message.bring.your.own.api.keys">Bring Your Own API keys</span></span><span class="connection-arrow">${navigationArrow}</span></span><span class="connection-detail"><span data-i18n="message.your.keys.your.providers.pay.them.directly.no.login.for.free">Your keys, your providers. Pay them directly. No login. For free.</span></span></button></div></div><div id="profile-content" hidden></div></section><p class="footer"><span data-i18n="message.your.codex.account.and.existing.chats.stay.available">Your Codex account and existing chats stay available.</span></p>`),
      bindMarkup(app));
    const choices = app.querySelector<HTMLElement>("#connection-choices")!;
    const content = app.querySelector<HTMLElement>("#profile-content")!;
    const back = () => {
      if (busy) return;
      const selected = content.dataset.profile;
      // Drop credential fields when leaving authentication; never cache passwords.
      content.replaceChildren();
      content.hidden = true;
      choices.hidden = false;
      showError("");
      app.querySelector<HTMLButtonElement>(`#profile-${selected}`)?.focus();
    };
    const renderProfile = (next: "shtabium" | "byok") => {
      if (busy) return;
      saveProfile(next);
      if (next === "shtabium" && shtabiumSession) {
        logged = true;
        void launch();
        return;
      }
      choices.hidden = true;
      content.hidden = false;
      content.dataset.profile = next;
      const backButton =
        '<button type="button" id="profile-back" class="connection-back" aria-label="Back to connection choices" data-i18n-aria-label="message.back.to.connection.choices"><svg class="navigation-icon" viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="M19 12H5m6-6-6 6 6 6"/></svg><span><span data-i18n="message.back">Back</span></span></button>';
      ((content.innerHTML =
        next === "byok"
          ? `${backButton}<div class="connection-heading"><h1 class="title" tabindex="-1"><span data-i18n="message.bring.your.own.keys">Bring your own keys</span></h1><p class="copy"><span data-i18n="message.use.the.providers.you.already.trust">Use the providers you already trust.</span></p></div><div class="byok-steps"><p><span>1</span><span data-i18n="message.launch.codex.with.bridge">Launch Codex with Bridge.</span></p><p><span>2</span><span data-i18n="message.open.models.to.add.your.providers.and.keys">Open Models to add your providers and keys.</span></p></div><p class="connection-detail"><span data-i18n="message.no.shtabium.account.needed.your.providers.handle.billing">No Shtabium account needed. Your providers handle billing.</span></p><button id="continue-byok" class="primary" type="button"><span data-i18n="message.launch.codex">Launch Codex</span></button><div id="error" class="error" role="alert" hidden></div>`
          : `${backButton}<div class="connection-heading"><h1 class="title" tabindex="-1"><span data-i18n="message.get.started.with.shtabium">Get started with Shtabium</span></h1><p class="copy"><span data-i18n="message.your.task.doesn.t.care.about.a.quota.timer.start.with.free.test.credits.get.di">Your task doesn’t care about a quota timer. Start with free test credits, get discounted models in Codex, and keep usage and spending in sight. One account, one balance. Less setup, more shipping.</span></p></div><div class="tabs account-tabs" role="group" aria-label="Account mode" data-i18n-aria-label="message.account.mode"><button type="button" id="register" aria-pressed="false"><span data-i18n="message.create.account">Create account</span></button><button type="button" id="signin" aria-pressed="true"><span data-i18n="message.log.in">Log in</span></button></div><form id="account-form"><label class="field"><span data-i18n="message.login">Login</span><input id="login" name="login" autocomplete="username" required maxlength="80"></label><label class="field"><span data-i18n="message.password">Password</span><input id="password" name="password" type="password" autocomplete="current-password" required maxlength="200"></label><button id="continue" class="primary" type="submit">Log in &amp; launch</button><div id="error" class="error" role="alert" hidden></div></form>`),
        bindMarkup(content));
      if (next === "shtabium" && backendMode === "hosted") {
        ((content.innerHTML = `${backButton}<div class="connection-heading"><h1 class="title" tabindex="-1"><span data-i18n="message.sign.in.to.shtabium">Sign in to Shtabium</span></h1><p class="copy"><span data-i18n="message.continue.in.your.browser.to.sign.in.or.create.an.account.your.codex.account.st">Continue in your browser to sign in or create an account. Your Codex account stays separate.</span></p></div><form id="account-form"><button id="continue" class="primary" type="submit"><span data-i18n="message.continue.in.browser">Continue in browser</span></button><div id="error" class="error" role="alert" hidden></div></form>`),
          bindMarkup(content));
      }
      content.querySelector("#profile-back")!.addEventListener("click", back);
      if (next === "byok") {
        content
          .querySelector("#continue-byok")!
          .addEventListener("click", () => {
            if (busy) return;
            logged = true;
            void launch();
          });
      } else if (backendMode === "hosted") {
        content
          .querySelector("#account-form")!
          .addEventListener("submit", (event) => {
            event.preventDefault();
            if (!busy) void signIn("", "");
          });
      } else {
        const changeMode = (nextMode: typeof mode) => {
          if (busy) return;
          mode = nextMode;
          content
            .querySelector("#signin")!
            .setAttribute("aria-pressed", String(mode === "login"));
          content
            .querySelector("#register")!
            .setAttribute("aria-pressed", String(mode === "register"));
          bindText(
            content.querySelector<HTMLButtonElement>("#continue")!,
            () =>
              mode === "login"
                ? t("message.log.in.launch")
                : t("message.use.test.account.launch"),
          );
          content.querySelector<HTMLInputElement>("#password")!.autocomplete =
            mode === "login" ? "current-password" : "new-password";
          showError("");
        };
        content
          .querySelector("#signin")!
          .addEventListener("click", () => changeMode("login"));
        content
          .querySelector("#register")!
          .addEventListener("click", () => changeMode("register"));
        content
          .querySelector("#account-form")!
          .addEventListener("submit", (event) => {
            event.preventDefault();
            if (busy) return;
            const login =
              content.querySelector<HTMLInputElement>("#login")!.value;
            const field = content.querySelector<HTMLInputElement>("#password")!;
            const password = field.value;
            field.value = "";
            void signIn(login, password);
          });
        changeMode("register");
      }
      content.querySelector<HTMLElement>("h1")?.focus();
    };
    app
      .querySelector("#profile-shtabium")!
      .addEventListener("click", () => renderProfile("shtabium"));
    app
      .querySelector("#profile-byok")!
      .addEventListener("click", () => renderProfile("byok"));
  }
  function progress() {
    if (screen !== "progress") {
      screen = "progress";
      ((app.innerHTML = `<section class="card"><h1 class="title" id="phase" role="status"></h1><p class="copy" id="phase-detail"></p><div class="status-list">${processStages()
        .map(
          ([label], i) =>
            `<div class="status" data-step="${i}"><span class="dot"></span><span class="status-label">${label}</span></div>`,
        )
        .join(
          "",
        )}</div><div id="connection-choice" hidden></div><button id="go-to-shtabium" class="secondary go-to-shtabium" type="button">${profile === "byok" ? t("message.go.to.codex") : t("message.go.to.shtabium")}</button><div id="error" class="error" role="alert" hidden></div><button id="reconcile" class="secondary" hidden><span data-i18n="message.try.again">Try again</span></button></section><p class="footer"><span data-i18n="message.your.account.is.remembered.on.this.device">Your account is remembered on this device.</span><br><span data-i18n="message.changing.mode.never.reroutes.an.existing.conversation">Changing mode never reroutes an existing conversation.</span></p>`),
        bindMarkup(app));
      app.querySelector("#reconcile")!.addEventListener("click", () => {
        accessPendingSince = 0;
        void reconcile();
      });
      app.querySelector("#go-to-shtabium")?.addEventListener("click", () => {
        if (busy || stopped || !logged) return;
        focusAfterLaunch = true;
        if (phase !== "ready") {
          void launch();
          return;
        }
        busy = true;
        handoffPending = true;
        error = "";
        progress();
        void invoke<Decision | undefined>("go_to_shtabium", {
          options: { activate_only: true },
        })
          .then((result) => {
            if (result?.decision) {
              decision = result;
              phase = "decision";
            } else focusAfterLaunch = false;
          })
          .catch((reason) => {
            error = reason;
          })
          .finally(() => {
            handoffPending = false;
            busy = false;
            if (!stopped) progress();
          });
      });
    }
    const state = stages[phase] ?? stages.runtime;
    const transitionText = (node: HTMLElement, value: string) => {
      if (node.textContent === value) return;
      const sequence = String(Number(node.dataset.transition ?? "0") + 1);
      node.dataset.transition = sequence;
      bindText(node, () => value);
      node.classList.add("status-changing");
      view.setTimeout(() => {
        if (node.dataset.transition !== sequence) return;
        node.classList.remove("status-changing");
      }, 120);
    };
    const helperLabel = helperPhaseCopy[phase as keyof typeof helperPhaseCopy];
    transitionText(
      app.querySelector<HTMLElement>("#phase")!,
      helperLabel ? t(helperLabel) : state.title,
    );
    transitionText(
      app.querySelector<HTMLElement>("#phase-detail")!,
      phase === "access_pending"
        ? t(
            "message.your.shtabium.access.is.being.prepared.bridge.will.check.it.automatically",
          )
        : helperLabel
          ? t("launcher.localSetup")
          : phase === "ready"
            ? t("message.shtabium.is.ready.in.codex")
            : phase === "closed"
              ? t("message.show.shtabium.to.open.codex.in.debug.mode")
              : phase === "decision"
                ? t("message.your.existing.windows.stay.open.until.you.choose")
                : phase === "waiting"
                  ? t(
                      "message.open.a.local.chat.in.codex.so.its.message.input.is.visible",
                    )
                  : phase === "failed"
                    ? t(
                        "message.review.the.connection.message.below.then.check.again",
                      )
                    : phase === "runtime"
                      ? t(
                          "message.starting.the.local.helper.and.loading.saved.bridge.state",
                        )
                      : phase === "detecting"
                        ? t(
                            "message.checking.the.installed.codex.build.and.debug.endpoints",
                          )
                        : phase === "detected"
                          ? t(
                              "message.checking.available.codex.windows.and.choosing.a.safe.target",
                            )
                          : phase === "debug_ready"
                            ? t("launcher.reusingDebug")
                            : phase === "restarting" || phase === "relaunching"
                              ? t(
                                  "message.closing.only.the.reviewed.non.debug.codex.process",
                                )
                              : phase === "launching"
                                ? t(
                                    "message.starting.codex.with.a.local.debug.endpoint",
                                  )
                                : phase === "injecting"
                                  ? t(
                                      "message.waiting.for.the.composer.then.installing.bridge.controls",
                                    )
                                  : t("message.working.in.the.background"),
    );
    for (const row of app.querySelectorAll<HTMLElement>("[data-step]")) {
      const step = Number(row.dataset.step);
      const label = row.querySelector<HTMLElement>(".status-label");
      row.classList.toggle("active", state.step === step);
      row.classList.toggle("done", state.step > step);
      if (label) {
        const [, active, done] = processStages()[step];
        transitionText(
          label,
          state.step > step
            ? done
            : state.step === step
              ? phase === "restarting" && step === 2
                ? t("message.restarting.codex")
                : active
              : processStages()[step][0],
        );
      }
    }
    const go = app.querySelector<HTMLButtonElement>("#go-to-shtabium");
    if (go) {
      go.disabled = !logged || busy || decision !== null;
      bindText(go, () =>
        phase === "closed"
          ? t("message.open.codex")
          : t("message.go.to.shtabium"),
      );
    }
    renderDecision();
    settingsMenu.refresh();
    const retry = app.querySelector<HTMLButtonElement>("#reconcile")!;
    retry.hidden = phase !== "failed";
    retry.disabled = busy;
    showError(error);
  }
  let renderedDecision: Decision | null = null;
  function renderDecision() {
    const box = app.querySelector<HTMLElement>("#connection-choice");
    if (!box) return;
    box.hidden = !decision;
    if (renderedDecision === decision) return;
    renderedDecision = decision;
    box.replaceChildren();
    if (!decision) return;
    const chosenDecision = decision;
    const title = document.createElement("h2");
    bindText(title, () =>
      chosenDecision.decision === "restart_required"
        ? t("message.restart.codex")
        : t("message.choose.a.codex.window"),
    );
    const copy = document.createElement("p");
    const closeWindows = decision.close_windows ?? decision.instances ?? 0;
    const keepWindows = decision.keep_windows ?? 0;
    const openWindows = decision.open_windows ?? (keepWindows > 0 ? 0 : 1);
    const closeInstances = decision.close_instances ?? decision.instances ?? 0;
    const totalWindows = decision.total_windows ?? closeWindows + keepWindows;
    const trayOnly =
      decision.decision === "restart_required" &&
      totalWindows === 0 &&
      closeWindows === 0 &&
      closeInstances > 0;
    bindText(copy, () =>
      chosenDecision.decision === "restart_required"
        ? trayOnly
          ? t("launcher.trayRestart", { count: closeInstances })
          : t("launcher.windowRestart", {
              total: totalWindows,
              close: closeWindows,
              keep: keepWindows,
              background:
                closeWindows === 0 && chosenDecision.close_instances
                  ? "yes"
                  : "no",
              open: openWindows ? "yes" : "no",
            })
        : t(
            "message.shtabium.connects.to.the.window.you.choose.other.windows.stay.untouched",
          ),
    );
    box.append(title, copy);
    const actions = document.createElement("div");
    actions.className = "connection-actions";
    const choose = (label: TextValue, options: Record<string, unknown>) => {
      const button = document.createElement("button");
      button.className = "secondary";
      bindText(button, () => readText(label));
      button.onclick = () => {
        decision = null;
        renderedDecision = null;
        void launch(options);
      };
      actions.append(button);
    };
    if (decision.decision === "restart_required")
      choose(
        () =>
          keepWindows > 0
            ? t("message.close.non.debug.windows")
            : t("message.restart.all"),
        {
          restart_inventory: decision.restart_inventory,
        },
      );
    else
      for (const item of decision.windows ?? [])
        choose(item.label, { port: item.port, target_id: item.target_id });
    const cancel = document.createElement("button");
    cancel.className = "small-button";
    bindText(cancel, () => t("message.not.now"));
    cancel.onclick = () => {
      decision = null;
      renderedDecision = null;
      phase = "decision";
      focusAfterLaunch = false;
      progress();
    };
    actions.append(cancel);
    box.append(actions);
  }
  async function invoke<T>(
    name: string,
    args?: Record<string, unknown>,
  ): Promise<T> {
    if (!transport)
      throw new ManagerMessageError(() =>
        t(
          "message.open.the.windows.shtabium.bridge.app.to.connect.this.browser.preview.cannot.la",
        ),
      );
    return transport.invoke<T>(name, args);
  }
  let readingNavigation = false;
  let navigationWake = false;
  function showNavigation(kind: "account" | "payment", revision: number) {
    clearTimeout(navigationRefresh);
    navigationDialog?.remove();
    if (hideTimer) clearTimeout(hideTimer);
    const dialog = document.createElement("dialog");
    navigationDialog = dialog;
    dialog.className = "launcher-navigation card";
    dialog.setAttribute("aria-labelledby", "bridge-navigation-title");
    dialog.innerHTML = `<h2 class="title" id="bridge-navigation-title"></h2><p class="copy" role="status"></p><div class="launcher-navigation-actions"><button class="primary" type="button"></button><button type="button" class="secondary" data-i18n="message.close">Close</button></div>`;
    const title = dialog.querySelector("h2")!;
    const copy = dialog.querySelector("p")!;
    const [action, close] = dialog.querySelectorAll("button");
    const closeDialog = () => {
      if (navigationDialog !== dialog) return;
      navigationDialog = null;
      dialog.remove();
      clearTimeout(navigationRefresh);
      void invoke("launcher_navigation_close", { revision }).catch(() => {});
    };
    close.addEventListener("click", () => dialog.close());
    dialog.addEventListener("close", closeDialog);
    bindMarkup(dialog);

    if (kind === "account") {
      bindText(title, () => t("message.sign.in.to.shtabium"));
      bindText(copy, () =>
        t(
          "message.continue.in.your.browser.to.sign.in.or.create.an.account.your.codex.account.st",
        ),
      );
      bindText(action, () => t("message.continue.in.browser"));
      const displaySession = () => {
        if (shtabiumSession) {
          bindText(title, () => t("navigation.alreadySignedIn"));
          copy.hidden = true;
          action.hidden = true;
        }
      };
      displaySession();
      action.addEventListener("click", async () => {
        action.disabled = true;
        try {
          await invoke("launcher_navigation_login");
          if (navigationDialog !== dialog) return;
          shtabiumSession = await invoke<boolean>("session_status");
          if (navigationDialog !== dialog) return;
          settingsMenu.refresh();
          displaySession();
        } catch {
          if (navigationDialog === dialog)
            bindText(copy, () =>
              t("message.sign.in.could.not.be.confirmed.try.again"),
            );
        } finally {
          action.disabled = false;
        }
      });
    } else {
      bindText(action, () => t("checkout.retry"));
      const expires = Date.now() + 120_000;
      const refresh = async (initial = false) => {
        clearTimeout(navigationRefresh);
        if (navigationDialog !== dialog || action.disabled) return;
        action.disabled = true;
        if (initial) bindText(title, () => t("message.checking"));
        try {
          const status = await invoke<string>("launcher_payment_return", {
            revision,
          });
          if (navigationDialog !== dialog) return;
          switch (status) {
            case "credited":
              bindText(title, () => t("checkout.success"));
              copy.hidden = true;
              action.hidden = true;
              return;
            case "credit_pending":
              bindText(title, () => t("checkout.received"));
              bindText(copy, () => t("checkout.receivedHelp"));
              break;
            case "needs_review":
              bindText(title, () => t("checkout.reviewNeeded"));
              bindText(copy, () => t("checkout.reviewNeededHelp"));
              break;
            case "expired":
            case "cancelled":
              bindText(title, () =>
                t(
                  status === "expired"
                    ? "checkout.paymentExpired"
                    : "checkout.cancelled",
                ),
              );
              bindText(copy, () => t("checkout.endedHelp"));
              break;
            default:
              bindText(title, () => t("navigation.checkingPayment"));
              bindText(copy, () => t("checkout.recoverHelp"));
          }
          if (
            ["awaiting_payment", "invoice_pending", "credit_pending"].includes(
              status,
            ) &&
            Date.now() < expires
          ) {
            navigationRefresh = setTimeout(() => void refresh(), 5_000);
          }
        } catch {
          if (navigationDialog !== dialog) return;
          bindText(title, () => t("checkout.unavailable"));
          bindText(copy, () => t("navigation.paymentUnavailable"));
        } finally {
          action.disabled = false;
        }
      };
      action.addEventListener("click", () => void refresh());
      void refresh(true);
    }
    document.body.append(dialog);
    dialog.showModal();
  }
  async function readNavigation(): Promise<boolean> {
    if (!transport || stopped || readingNavigation)
      return navigationDialog !== null;
    readingNavigation = true;
    try {
      do {
        navigationWake = false;
        const opened = await invoke<{
          kind: "account" | "payment";
          revision: number;
        } | null>("launcher_navigation");
        if (stopped) return false;
        if (opened?.kind === "account" || opened?.kind === "payment")
          showNavigation(opened.kind, opened.revision);
      } while (navigationWake);
    } catch {
      // Older or preview transports have no system navigation.
    } finally {
      readingNavigation = false;
    }
    return navigationDialog !== null;
  }
  const onNavigation = () => {
    navigationWake = true;
    if (initialized) void readNavigation();
  };
  view.addEventListener("bridge-navigation", onNavigation);
  async function signIn(login: string, password: string) {
    busy = true;
    showError("");
    const button = app.querySelector<HTMLButtonElement>("#continue")!;
    button.disabled = true;
    bindText(button, () => t("message.signing.in"));
    const controls = app.querySelectorAll<HTMLInputElement | HTMLButtonElement>(
      "#profile-back, .account-tabs button, #account-form input",
    );
    controls.forEach((control) => {
      control.disabled = true;
    });
    try {
      if (backendMode === "hosted") await invoke("session_browser_login");
      else await invoke("session_login", { login, password });
      const confirmed = await invoke<boolean>("session_status");
      if (!confirmed)
        throw new ManagerMessageError(() =>
          t("message.sign.in.could.not.be.confirmed.try.again"),
        );
      // A successful Shtabium sign-in always returns to the hosted connection.
      // BYOK remains available as an explicit choice from the launcher.
      saveProfile("shtabium");
      shtabiumSession = true;
      logged = true;
      busy = false;
      await launch();
    } catch (e) {
      busy = false;
      showError(e);
      button.disabled = false;
      controls.forEach((control) => {
        control.disabled = false;
      });
      bindText(button, () =>
        backendMode === "hosted"
          ? t("message.continue.in.browser")
          : mode === "login"
            ? t("message.log.in.launch")
            : t("message.use.test.account.launch"),
      );
    }
  }
  async function signOut() {
    if (busy || !shtabiumSession) return;
    busy = true;
    const button = document.querySelector<HTMLButtonElement>("#logout")!;
    bindText(button, () => t("message.signing.out"));
    settingsMenu.refresh();
    button.disabled = true;
    if (hideTimer) clearTimeout(hideTimer);
    ++launchEpoch;
    try {
      await invoke("session_logout");
      bindText(button, () => t("message.log.out"));
      shtabiumSession = false;
      logged = false;
      ++launchEpoch;
      error = "";
      busy = false;
      screen = "";
      accountForm();
    } catch (e) {
      busy = false;
      showError(e);
      bindText(button, () => t("message.log.out"));
      button.disabled = false;
      settingsMenu.refresh();
    }
  }
  function ready() {
    snapshotFailure = false;
    error = "";
    phase = "ready";
    busy = false;
    progress();
    scheduleHide();
  }
  function scheduleHide() {
    if (hideTimer) clearTimeout(hideTimer);
    if (
      !autoClose ||
      stopped ||
      !logged ||
      busy ||
      phase !== "ready" ||
      supportDialog ||
      navigationDialog ||
      settingsMenu.isOpen() ||
      languageMenu.isOpen()
    )
      return;
    hideTimer = setTimeout(() => {
      if (
        autoClose &&
        !stopped &&
        logged &&
        !busy &&
        !supportDialog &&
        !navigationDialog &&
        !settingsMenu.isOpen() &&
        !languageMenu.isOpen() &&
        phase === "ready" &&
        screen === "progress"
      )
        void invoke("dismiss_launcher").catch(() => {});
    }, 1100);
  }
  async function launch(options?: Record<string, unknown>) {
    if (busy || stopped) return;
    snapshotFailure = false;
    const epoch = ++launchEpoch;
    const launchId = view.crypto.randomUUID();
    let checkingHostedAccess = false;
    busy = true;
    phase = "runtime";
    error = "";
    progress();
    try {
      if (!client)
        throw new ManagerMessageError(() =>
          t("message.open.the.windows.shtabium.bridge.app.to.connect"),
        );
      const launchOptions: Record<string, unknown> = { ...options };
      launchOptions.profile = profile;
      if (autoRestart) launchOptions.auto_restart = true;
      else delete launchOptions.auto_restart;
      if (profile === "shtabium" && backendMode === "hosted") {
        phase = "access_pending";
        progress();
        checkingHostedAccess = true;
        const access = await invoke<{
          state: string;
          credential_stored: boolean;
        }>("session_access");
        checkingHostedAccess = false;
        if (epoch !== launchEpoch || stopped || !logged) return;
        if (!access?.credential_stored) {
          if (!["pending", "running", "unknown"].includes(access?.state))
            throw new ManagerMessageError(() =>
              t("message.shtabium.access.is.p0", {
                p0: access?.state ?? "unavailable",
              }),
            );
          if (!accessPendingSince) accessPendingSince = Date.now();
          if (Date.now() - accessPendingSince > 45_000)
            throw new ManagerMessageError(() =>
              t(
                "message.shtabium.access.is.still.pending.in.core.wait.a.moment.then.try.again",
              ),
            );
          busy = false;
          progress();
          // Retain the original helper journal and allow logout between reads.
          view.setTimeout(() => {
            if (epoch === launchEpoch && !busy && !stopped && logged)
              void launch();
          }, 5000);
          return;
        }
        accessPendingSince = 0;
      }
      // A signed-out launch may still be unwinding its IPC. Wait for that
      // existing command, then start only the current login's authorized launch.
      await client.waitUntilIdle();
      if (epoch !== launchEpoch || stopped || !logged) return;
      let result: Decision | undefined;
      try {
        result = (await client.launch(launchOptions, launchId)) as
          | Decision
          | undefined;
      } catch (reason) {
        // The native command may have completed even if its IPC reply was
        // lost. Reconcile only this attempt before making an error visible.
        const observed = await invoke<LaunchSnapshot>("launch_snapshot").catch(
          () => undefined,
        );
        if (observed?.launch_id !== launchId || observed.busy) throw reason;
        // Only a successful command is recorded with its launch ID.
        result = observed.decision ?? undefined;
      }
      if (logged && !stopped && epoch === launchEpoch) {
        if (result?.decision) {
          if (
            result.decision === "restart_required" &&
            autoRestart &&
            launchOptions.auto_restart !== true
          ) {
            busy = false;
            await launch();
            return;
          }
          decision = result;
          phase = "decision";
          busy = false;
          progress();
          return;
        }
        decision = null;
        if (focusAfterLaunch) {
          await invoke("go_to_shtabium", { options: { activate_only: true } });
          focusAfterLaunch = false;
        }
        ready();
      }
    } catch (e) {
      if (checkingHostedAccess && !stopped && logged && epoch === launchEpoch) {
        const observed = await invoke<LaunchSnapshot>("launch_snapshot").catch(
          () => undefined,
        );
        if (observed && !observed.signed_in) {
          shtabiumSession = false;
          logged = false;
          ++launchEpoch;
          busy = false;
          handoffPending = false;
          decision = null;
          focusAfterLaunch = false;
          saveProfile("shtabium");
          error = "";
          phase = "runtime";
          screen = "";
          accountForm();
          return;
        }
      }
      if (!stopped && logged && epoch === launchEpoch) {
        busy = false;
        phase = "failed";
        error = e;
        progress();
      }
    }
  }
  async function reconcile() {
    if (busy || stopped) return;
    if (profile === "shtabium" && backendMode === "hosted") {
      await launch();
      return;
    }
    snapshotFailure = false;
    busy = true;
    error = "";
    progress();
    try {
      const result = await invoke<Decision | undefined>("reconcile_startup");
      if (!stopped) {
        if (result?.decision) {
          decision = result;
          phase = "decision";
          busy = false;
          progress();
        } else ready();
      }
    } catch (e) {
      if (stopped) return;
      busy = false;
      phase = "failed";
      error = e;
      progress();
    }
  }
  async function poll() {
    if (!initialized || polling || stopped || !transport) return;
    polling = true;
    const polledEpoch = launchEpoch;
    try {
      const result = await invoke<LaunchSnapshot>("launch_snapshot");
      void language.refresh().catch(() => {});
      if (stopped || polledEpoch !== launchEpoch) return;
      // A snapshot taken before managed_startup selects BYOK still describes
      // the old profile. It cannot cancel the user's newer launch intent.
      const explicitSignOut = (result.sign_out_revision ?? 0) > signOutRevision;
      if (
        busy &&
        result.profile &&
        result.profile !== profile &&
        !explicitSignOut
      )
        return;
      signOutRevision = result.sign_out_revision ?? signOutRevision;
      if (result.appearance) {
        sharedAppearance = result.appearance;
        applyTheme();
      }
      // The connection step owns an unsubmitted choice. Native state still
      // describes the previous launch until managed_startup accepts this one.
      if (
        screen !== "account" &&
        (result.profile === "shtabium" || result.profile === "byok")
      )
        saveProfile(result.profile);
      shtabiumSession =
        result.shtabium_signed_in ?? (profile !== "byok" && result.signed_in);
      settingsMenu.refresh();
      if (
        logged &&
        (explicitSignOut || (profile === "shtabium" && !shtabiumSession))
      ) {
        logged = false;
        ++launchEpoch;
        busy = false;
        handoffPending = false;
        decision = null;
        focusAfterLaunch = false;
        saveProfile("shtabium");
        error = "";
        snapshotFailure = false;
        if (hideTimer) clearTimeout(hideTimer);
        screen = "";
        accountForm();
      } else if (phase === "access_pending") {
        // session_access owns this gate; startup snapshots may describe a
        // previous runtime and cannot mark pending credentials ready.
      } else if (
        logged &&
        !busy &&
        result.decision &&
        !decision &&
        phase !== "decision"
      ) {
        if (snapshotFailure) error = "";
        snapshotFailure = false;
        decision = result.decision;
        phase = "decision";
        progress();
      } else if (
        logged &&
        !busy &&
        !result.busy &&
        result.phase === "failed" &&
        result.error &&
        !decision
      ) {
        const sameFailure =
          typeof error === "object" &&
          error !== null &&
          "code" in error &&
          "message" in error &&
          error.code === result.error.code &&
          error.message === result.error.message;
        if (phase !== "failed" || (snapshotFailure && !sameFailure)) {
          snapshotFailure = true;
          phase = "failed";
          error = result.error;
          progress();
        } else if (sameFailure) {
          snapshotFailure = true;
        }
      } else if (
        logged &&
        !busy &&
        result.phase === "closed" &&
        phase !== "closed" &&
        !decision
      ) {
        if (snapshotFailure) error = "";
        snapshotFailure = false;
        phase = "closed";
        progress();
      } else if (
        logged &&
        !busy &&
        !handoffPending &&
        !result.busy &&
        result.phase === "ready" &&
        (phase !== "failed" || snapshotFailure) &&
        phase !== "ready"
      ) {
        ready();
      } else if (
        logged &&
        !busy &&
        !result.busy &&
        snapshotFailure &&
        result.phase === "runtime"
      ) {
        snapshotFailure = false;
        error = "";
        phase = "runtime";
        progress();
      } else if (
        logged &&
        result.busy &&
        phase !== "ready" &&
        phaseRank[result.phase] >= (phaseRank[phase] ?? 0)
      ) {
        phase = result.phase;
        progress();
      }
    } catch {
      /* Keep the last acknowledged state; the operation reply reports failures. */
    } finally {
      polling = false;
    }
  }
  void (async () => {
    const initialAppearance = invoke<LaunchSnapshot["appearance"]>(
      "appearance_get",
    )
      .then((appearance) => {
        if (stopped || !appearance) return;
        sharedAppearance = appearance;
        applyTheme();
      })
      .catch(() => {});
    try {
      const selectedMode = await invoke<string>("backend_mode");
      if (selectedMode === "demo") backendMode = "demo";
      const remembered = await invoke<string>("launch_profile");
      if (remembered === "shtabium" || remembered === "byok")
        saveProfile(remembered);
      shtabiumSession = await invoke<boolean>("session_status");
    } catch (e) {
      if (transport) error = e;
    }
    // A saved BYOK launch is independent of hosted session availability.
    logged = profile === "byok" || shtabiumSession;
    await Promise.all([initialLanguage, initialAppearance]);
    if (stopped) return;
    accountForm();
    const navigated = await readNavigation();
    if (stopped) return;
    if (logged && !navigated) {
      // Preserve the explicitly selected profile. Hosted sign-in must not
      // silently replace a user's remembered BYOK connection.
      void launch();
    }
    stopFit = fitContent(
      document,
      document.querySelector<HTMLElement>(".shell") ?? app,
      transport,
      true,
    );
    initialized = true;
  })();
  const requestSignIn = () => {
    if (busy) return;
    screen = "";
    accountForm();
    app.querySelector<HTMLButtonElement>("#profile-shtabium")?.click();
  };
  view.addEventListener("bridge-request-sign-in", requestSignIn);
  const onFocus = () => {
    onNavigation();
    // Focus is a read-only UI event. Reconnecting here caused a ready launcher
    // to start a second attach cycle every time the window regained focus.
    if (logged && !busy) void poll();
  };
  view.addEventListener("focus", onFocus);
  let lastPollAt = 0;
  const timer = view.setInterval(() => {
    const now = Date.now();
    const hidden = view.document.visibilityState === "hidden";
    if (hidden && now - lastPollAt < 2000) return;
    lastPollAt = now;
    void poll();
  }, 180);
  return () => {
    stopped = true;
    stopLanguage();
    language.dispose();
    languageMenu.dispose();
    closeSupport();
    navigationDialog?.remove();
    clearTimeout(navigationRefresh);
    view.removeEventListener("bridge-navigation", onNavigation);
    settingsMenu.dispose();
    stopFit();
    view.removeEventListener("focus", onFocus);
    view.removeEventListener("bridge-request-sign-in", requestSignIn);
    view.removeEventListener("storage", onThemeStorage);
    colorScheme?.removeEventListener?.("change", applyTheme);
    view.clearInterval(timer);
    document.removeEventListener("click", onSupportClick);
    if (hideTimer) clearTimeout(hideTimer);
  };
}
