import { supportViewport } from "./support-timeline.js";
import { supportHistory } from "./support-history.js";
import { currentLocale } from "../../bridge-i18n/src/index.js";
import {
  t,
  bindText,
  withText,
  bindAttribute,
  bindProperty,
  bindMarkup,
} from "../../bridge-i18n/src/index.js";
import { HostedSupportFiles } from "./support-files.js";
import type {
  BridgeClient,
  Context,
  SupportAction,
  SupportMessage,
  SupportResult,
  SupportTicket,
} from "../../bridge-contracts/src/index.js";

import { HostedSupportClient } from "./support-client.js";
export { HostedSupportClient } from "./support-client.js";
import { SupportPreviews } from "./support-preview.js";
export const SUPPORT_EMOJI_VALUES =
  "😀 😃 😄 😁 😆 😅 😂 🤣 😊 😇 🙂 🙃 😉 😌 😍 🥰 😘 😗 😙 😚 😋 😛 😝 😜 🤪 🤨 🧐 🤓 😎 🤩 🥳 😏 😒 😞 😔 😟 😕 🙁 ☹️ 😣 😖 😫 😩 🥺 😢 😭 😤 😠 😡 🤬 🤯 😳 🥵 🥶 😱 😨 😰 😥 😓 🤗 🤔 🫣 🤭 🤫 🤥 😶 😐 😑 😬 🙄 😯 😦 😧 😮 😲 🥱 😴 🤤 😪 😵 🤐 🤑 🤠 😈 👿 👹 👺 🤡 💩 👻 💀 ☠️ 👽 👾 🤖 🎃 😺 😸 😹 😻 😼 😽 🙀 😿 😾 👍 👎 👌 ✌️ 🤞 🤟 🤘 🤙 👈 👉 👆 👇 ☝️ ✋ 🤚 🖐️ 🖖 👋 🤏 💪 🙏 👏 🙌 👐 🤝 ❤️ 🧡 💛 💚 💙 💜 🖤 🤍 🤎 💔 ❣️ 💕 💞 💓 💗 💖 💘 💝 💟 ✨ ⭐ 🌟 🔥 🎉 🎊 ✅ ⚠️ 💡 🐛 🚀 🛠️ 📎 📷 📝 💬".split(
    " ",
  );

export function bindSupportDatePill(messages: HTMLElement, pill: HTMLElement) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const showWhileScrolling = () => {
    pill.classList.remove("is-idle");
    pill.classList.add("is-scrolling");
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => {
      pill.classList.remove("is-scrolling");
      pill.classList.add("is-idle");
    }, 1800);
  };
  messages.addEventListener("scroll", showWhileScrolling, { passive: true });
  return () => {
    messages.removeEventListener("scroll", showWhileScrolling);
    if (timer) clearTimeout(timer);
  };
}

export function mountSupportDeliveryTooltips(messages: HTMLElement) {
  const document = messages.ownerDocument;
  const root = messages.getRootNode();
  const host = root.nodeType === 11 ? (root as ShadowRoot) : document.body;
  const tooltip = document.createElement("div");
  tooltip.className = "support-delivery-tooltip";
  tooltip.setAttribute("role", "tooltip");
  tooltip.hidden = true;
  host.append(tooltip);
  let target: HTMLElement | null = null;
  const hide = () => {
    target = null;
    tooltip.hidden = true;
  };
  const show = (node: HTMLElement) => {
    const text = node.dataset.tooltip;
    if (!text) return hide();
    target = node;
    tooltip.textContent = text;
    tooltip.hidden = false;
    const rect = node.getBoundingClientRect();
    const view = document.defaultView!;
    const width = tooltip.getBoundingClientRect().width;
    tooltip.style.left = `${Math.max(8, Math.min(view.innerWidth - width - 8, rect.left + rect.width / 2 - width / 2))}px`;
    tooltip.style.top = `${Math.min(view.innerHeight - 8, rect.bottom + 8)}px`;
  };
  const closest = (event: Event) => {
    const node = event.target;
    return node instanceof document.defaultView!.Element
      ? node.closest<HTMLElement>("[data-tooltip]")
      : null;
  };
  const onPointerOver = (event: Event) => {
    const node = closest(event);
    const related = (event as PointerEvent).relatedTarget as Node | null;
    if (node && !node.contains(related)) show(node);
  };
  const onPointerOut = (event: Event) => {
    const node = closest(event);
    const related = (event as PointerEvent).relatedTarget as Node | null;
    if (node && !node.contains(related)) hide();
  };
  const onFocusIn = (event: Event) => {
    const node = closest(event);
    if (node) show(node);
  };
  const onFocusOut = (event: Event) => {
    const node = closest(event);
    const related = (event as FocusEvent).relatedTarget as Node | null;
    if (node && !node.contains(related)) hide();
  };
  const onScroll = () => hide();
  messages.addEventListener("pointerover", onPointerOver);
  messages.addEventListener("pointerout", onPointerOut);
  messages.addEventListener("focusin", onFocusIn);
  messages.addEventListener("focusout", onFocusOut);
  messages.addEventListener("scroll", onScroll, { passive: true });
  document.defaultView!.addEventListener("resize", onScroll);
  return () => {
    hide();
    tooltip.remove();
    messages.removeEventListener("pointerover", onPointerOver);
    messages.removeEventListener("pointerout", onPointerOut);
    messages.removeEventListener("focusin", onFocusIn);
    messages.removeEventListener("focusout", onFocusOut);
    messages.removeEventListener("scroll", onScroll);
    document.defaultView?.removeEventListener("resize", onScroll);
  };
}

/** Mount the shared Support emoji picker for any Bridge support composer. */
export function mountSupportEmojiPicker(options: {
  document: Document;
  host: ParentNode;
  panel: HTMLElement;
  trigger: HTMLButtonElement;
  input: HTMLTextAreaElement;
  boundary?: HTMLElement;
}) {
  const { document, host, panel, trigger, input, boundary } = options;
  const view = document.defaultView;
  panel.classList.add("support-emoji-panel", "support-emoji-panel-portal");
  panel.setAttribute("role", "grid");
  panel.removeAttribute("hidden");
  host.append(panel);

  for (const value of SUPPORT_EMOJI_VALUES) {
    const choice = document.createElement("button");
    choice.type = "button";
    choice.textContent = value;
    choice.setAttribute("role", "gridcell");
    bindAttribute(choice, "aria-label", () =>
      t("message.add.p0", { p0: value }),
    );
    choice.addEventListener("click", () => {
      const start = input.selectionStart ?? input.value.length;
      const end = input.selectionEnd ?? start;
      input.value =
        input.value.slice(0, start) + value + input.value.slice(end);
      input.setSelectionRange(start + value.length, start + value.length);
      input.dispatchEvent(new Event("input", { bubbles: true }));
      close(true);
    });
    panel.append(choice);
  }

  const position = () => {
    if (!panel.classList.contains("is-visible")) return;
    const triggerRect = trigger.getBoundingClientRect();
    const boundaryRect = boundary?.getBoundingClientRect();
    const viewportWidth =
      view?.innerWidth ?? document.documentElement.clientWidth;
    const viewportHeight =
      view?.innerHeight ?? document.documentElement.clientHeight;
    const leftEdge = Math.max(
      8,
      boundaryRect?.width ? boundaryRect.left + 8 : 8,
    );
    const rightEdge = Math.min(
      viewportWidth - 8,
      boundaryRect?.width ? boundaryRect.right - 8 : viewportWidth - 8,
    );
    const available = Math.max(54, rightEdge - leftEdge);
    const columns = Math.max(
      1,
      Math.min(8, Math.floor((available - 26 + 4) / 32)),
    );
    const width = Math.min(available, columns * 28 + (columns - 1) * 4 + 26);
    panel.style.setProperty("--support-emoji-columns", String(columns));
    panel.style.setProperty("--support-emoji-width", `${width}px`);
    panel.style.setProperty(
      "max-height",
      `${Math.max(28, Math.min(220, viewportHeight - 16))}px`,
      "important",
    );
    const height =
      panel.getBoundingClientRect().height || Math.min(220, panel.scrollHeight);
    const left = Math.max(
      leftEdge,
      Math.min(triggerRect.left, rightEdge - width),
    );
    const above = Math.max(0, triggerRect.top - 16);
    const below = Math.max(0, viewportHeight - triggerRect.bottom - 16);
    const placeAbove = above >= Math.min(220, below);
    const top = placeAbove
      ? triggerRect.top - height - 8
      : triggerRect.bottom + 8;
    panel.style.setProperty("left", `${left}px`, "important");
    panel.style.setProperty(
      "top",
      `${Math.max(8, Math.min(top, viewportHeight - height - 8))}px`,
      "important",
    );
  };
  const open = () => {
    panel.classList.add("is-visible");
    panel.style.setProperty("display", "grid", "important");
    panel.style.setProperty("visibility", "visible", "important");
    panel.style.setProperty("pointer-events", "auto", "important");
    trigger.setAttribute("aria-expanded", "true");
    panel.scrollTop = 0;
    position();
    panel.querySelector<HTMLButtonElement>("button")?.focus();
  };
  const close = (restoreFocus = false) => {
    panel.classList.remove("is-visible");
    panel.style.setProperty("display", "none", "important");
    panel.style.setProperty("visibility", "hidden", "important");
    panel.style.setProperty("pointer-events", "none", "important");
    trigger.setAttribute("aria-expanded", "false");
    if (restoreFocus) trigger.focus();
  };
  const onTrigger = () =>
    trigger.getAttribute("aria-expanded") === "true" ? close(true) : open();
  const onOutside = (event: PointerEvent) => {
    const path = event.composedPath();
    if (
      panel.classList.contains("is-visible") &&
      !path.includes(panel) &&
      !path.includes(trigger)
    )
      close();
  };
  const onKeydown = (event: KeyboardEvent) => {
    if (event.key === "Escape" && panel.classList.contains("is-visible")) {
      event.preventDefault();
      event.stopPropagation();
      close(true);
    }
  };
  trigger.setAttribute("aria-expanded", "false");
  trigger.addEventListener("click", onTrigger);
  panel.addEventListener("pointerdown", (event) => event.stopPropagation());
  panel.addEventListener("keydown", onKeydown);
  document.addEventListener("pointerdown", onOutside, true);
  view?.addEventListener("resize", position);
  document.addEventListener("scroll", position, true);
  const resizeObserver = view?.ResizeObserver
    ? new view.ResizeObserver(position)
    : null;
  if (boundary) resizeObserver?.observe(boundary);
  close();

  return {
    close,
    dispose() {
      trigger.removeEventListener("click", onTrigger);
      document.removeEventListener("pointerdown", onOutside, true);
      view?.removeEventListener("resize", position);
      document.removeEventListener("scroll", position, true);
      resizeObserver?.disconnect();
      panel.remove();
    },
  };
}
import {
  acquireSupportOutbox,
  boundedSupportClient,
} from "./support-outbox.js";

const glyphPaths = {
  queued: "M7 4v3l2 1.5M12.5 7a5.5 5.5 0 1 1-11 0 5.5 5.5 0 0 1 11 0",
  sent: "m2.5 7 3 3 6-6",
  warning: "M7 4v3.5m0 2.5h.01M12.5 7a5.5 5.5 0 1 1-11 0 5.5 5.5 0 0 1 11 0",
  retry: "M12 5a5.3 5.3 0 1 0 .2 3.5M12 2v3.5H8.5",
  delete: "M2.5 4h9m-6-2h3m-5 2 .5 8h6l.5-8M6 6.5v3m2-3v3",
} as const;

function supportGlyph(document: Document, glyph: keyof typeof glyphPaths) {
  const namespace = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(namespace, "svg");
  svg.setAttribute("viewBox", "0 0 14 14");
  svg.setAttribute("width", "12");
  svg.setAttribute("height", "12");
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS(namespace, "path");
  path.setAttribute("d", glyphPaths[glyph]);
  svg.append(path);
  return svg;
}

type DeliveryAppearance =
  | "progress"
  | "queued"
  | "sent"
  | "unconfirmed"
  | "failed";

function deliveryIndicator(document: Document) {
  const node = document.createElement("span");
  node.className = "support-delivery-indicator";
  const label = document.createElement("span");
  label.className = "support-delivery-label";
  label.setAttribute("role", "status");
  const icon = document.createElement("span");
  icon.className = "support-delivery-glyph";
  icon.setAttribute("aria-hidden", "true");
  node.append(label, icon);
  return {
    node,
    update(appearance: DeliveryAppearance, description: () => string) {
      bindText(label, description);
      bindAttribute(node, "data-tooltip", description);
      bindAttribute(node, "aria-label", description);
      if (node.dataset.appearance === appearance) return;
      node.dataset.appearance = appearance;
      icon.replaceChildren(
        ...(appearance === "progress"
          ? []
          : [
              supportGlyph(
                document,
                appearance === "queued" || appearance === "sent"
                  ? appearance
                  : "warning",
              ),
            ]),
      );
    },
  };
}

function deliveryFooter(row: HTMLElement, ...children: HTMLElement[]) {
  const time = row.querySelector("time");
  // Message factories may retain a footer when a row is rebuilt. Remove it
  // before creating the canonical footer so a refresh can never duplicate the
  // timestamp or delivery indicator.
  for (const child of Array.from(row.children))
    if (child.classList.contains("support-delivery-footer")) child.remove();
  const footer = row.ownerDocument.createElement("div");
  footer.className = "support-delivery-footer";
  if (time) footer.append(time);
  footer.append(...children);
  row.append(footer);
  const delivery = footer.querySelector<HTMLElement>(
    ".support-delivery-indicator[data-appearance=sent]",
  );
  const label = delivery?.querySelector<HTMLElement>(".support-delivery-label");
  if (time && label)
    bindAttribute(time, "data-tooltip", () => label.textContent ?? "");
}

function deliveryAction(
  document: Document,
  icon: "delete" | "retry",
  label: () => string,
  action: () => void,
) {
  const button = document.createElement("button");
  button.type = "button";
  button.className = "support-delivery-action";
  bindAttribute(button, "aria-label", label);
  bindAttribute(button, "title", label);
  button.append(supportGlyph(document, icon));
  button.onclick = action;
  return button;
}

/** Bind the hosted transport to the exact Landing support controls. No alternate view. */
export function bindHostedSupport(options: {
  client: BridgeClient;
  context: Context;
  customerId: string;
  document: Document;
  active: () => boolean;
  sessionActive?: () => boolean;
  initialTicketId?: string;
  refreshIntervalMs?: number;
  messages: HTMLElement;
  input: HTMLTextAreaElement;
  send: HTMLButtonElement;
  showError: (text: string) => void;
  downloadStarted?: () => void;
  message: (
    text: string,
    side: "user" | "operator" | "system",
    time: string,
    extra?: HTMLElement,
  ) => HTMLElement;
  fileCard: (name: string, meta: string) => HTMLElement;
  selectedFiles: () => File[];
  clearDraft: () => void;
  historyToggle?: HTMLButtonElement;
  readMessages?: (ids: string[]) => Promise<void>;
  datePill?: HTMLElement;
  newDivider?: HTMLElement;
}) {
  const { document, messages, input, send, showError } = options;
  const updateSendState = () => {
    send.disabled =
      input.disabled ||
      (!input.value.trim() && options.selectedFiles().length === 0);
  };
  const viewport = supportViewport(messages);
  let disposed = false,
    refreshing = false;
  let refreshPending = false;
  let refreshTicketsPending = false;
  let ticket: SupportTicket | undefined;
  let tickets: SupportTicket[] = [];
  let messagePages: Record<string, SupportMessage[]> = {};
  let hydrated = false;
  let ticketsObserved = false;
  let ticketCacheDirty = false;
  let historyGeneration = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const active = () => !disposed && options.active();
  const isResolvedTicket = (item: SupportTicket) => item.state === "resolved";
  const historyStatus = document.createElement("div");
  historyStatus.className = "support-history-status";
  const historyStatusLabel = document.createElement("span");
  historyStatusLabel.setAttribute("role", "status");
  historyStatus.append(
    historyStatusLabel,
    deliveryAction(
      document,
      "retry",
      () => t("message.retry.loading.history"),
      () => {
        nextFullHistory = 0;
        void refresh(true);
      },
    ),
  );
  historyStatus.hidden = true;
  messages.before(historyStatus);
  const cache = supportHistory(options);
  const cached = cache.current();
  if (cached) {
    tickets = structuredClone(cached.tickets);
    messagePages = structuredClone(cached.pages);
    ticket = tickets.find((item) => !isResolvedTicket(item)) ?? tickets[0];
  }
  const storage = document.defaultView!.localStorage;
  const transport = boundedSupportClient(options.client, active);
  const readStorage = {
    getItem: () => null,
    setItem: () => {
      throw Error("Read-only support client");
    },
    removeItem: () => {},
  };
  const files = new HostedSupportFiles(
    transport,
    options.context,
    options.customerId,
    readStorage,
    active,
  );
  const api = new HostedSupportClient(
    transport,
    options.context,
    options.customerId,
    readStorage,
    active,
  );
  const readApi = new HostedSupportClient(
    boundedSupportClient(options.client, options.sessionActive ?? active),
    options.context,
    options.customerId,
    readStorage,
    options.sessionActive ?? active,
  );
  const previews = new SupportPreviews({
    document,
    active,
    download: (file) => files.download(file.id, file.expectedBytes),
    downloaded: options.downloadStarted,
  });
  const disposeDeliveryTooltips = mountSupportDeliveryTooltips(messages);
  // Remove the old persistent content cache; operation metadata remains recoverable.
  try {
    storage.removeItem(
      `shtabium.bridge.support-history.v1.${options.context.installation_id}.${options.context.host_id}.${options.customerId}`,
    );
  } catch {}
  const outgoing = document.createElement("div");
  outgoing.className = "support-outbox";
  const outgoingRows = new Map<
    string,
    {
      row: HTMLElement;
      status: ReturnType<typeof deliveryIndicator>;
      reason: HTMLElement;
      remove: HTMLButtonElement;
      retry: HTMLButtonElement;
      text?: string;
    }
  >();
  const renderOutgoing = () => {
    if (!active()) return;
    const position = viewport.capture();
    const observed = new Set(
      Object.values(messagePages)
        .flat()
        .map((row) => row.id),
    );
    for (let i = outbox.items.length - 1; i >= 0; i--) {
      const item = outbox.items[i]!;
      if (
        item.phase === "sent" &&
        item.receipt &&
        observed.has(item.receipt.message_id)
      )
        outbox.items.splice(i, 1);
    }
    const visible = new Set(outbox.items.map((item) => item.id));
    for (const [id, parts] of outgoingRows)
      if (!visible.has(id)) {
        parts.row.remove();
        outgoingRows.delete(id);
      }
    for (const item of outbox.items) {
      if (item.receipt && observed.has(item.receipt.message_id)) continue;
      let parts = outgoingRows.get(item.id);
      if (parts && parts.text !== item.text) {
        parts.row.remove();
        outgoingRows.delete(item.id);
        parts = undefined;
      }
      if (!parts) {
        const row = options.message(
          item.text ?? t("support.pendingMessage"),
          "user",
          t("message.now"),
        );
        row.classList.add("support-outgoing");
        row.dataset.supportRow = item.id;
        for (const file of item.selected ?? [])
          row.append(options.fileCard(file.name, ""));
        const status = deliveryIndicator(document);
        const reason = document.createElement("p");
        reason.className = "support-limit-error";
        reason.setAttribute("role", "alert");
        const remove = deliveryAction(
          document,
          "delete",
          () => t("support.delete"),
          () => {
            void outbox.discard(item).catch((error) => fail(error));
          },
        );
        const retry = deliveryAction(
          document,
          "retry",
          () => t("message.retry"),
          () => {
            outbox.retry(item);
          },
        );
        row.append(reason);
        deliveryFooter(row, status.node, retry, remove);
        outgoing.append(row);
        parts = { row, status, reason, remove, retry, text: item.text };
        outgoingRows.set(item.id, parts);
      }
      const { row, status, reason, remove, retry } = parts;
      row.dataset.supportRow = item.receipt?.message_id ?? item.id;
      row.dataset.deliveryState = item.phase;
      const stopped = item.phase === "unknown" && !!item.automaticChecksStopped;
      const appearance =
        item.phase === "sent" ||
        item.phase === "failed" ||
        item.phase === "queued"
          ? item.phase
          : stopped
            ? "unconfirmed"
            : "progress";
      status.update(appearance, () =>
        item.phase === "sent"
          ? t("support.sent")
          : item.phase === "uploading"
            ? item.progress
              ? t("support.uploadProgress", {
                  percent: Math.floor(
                    (100 * item.progress.loaded) / item.progress.total,
                  ),
                })
              : t("support.uploading")
            : item.phase === "failed"
              ? t("support.notSent")
              : item.phase === "queued"
                ? t("support.queued")
                : item.phase === "unknown"
                  ? item.automaticChecksStopped
                    ? t("message.support.has.not.confirmed.this.message")
                    : t("support.deliveryUnknown")
                  : t("message.sending"),
      );
      reason.textContent = item.failureReason ?? "";
      reason.hidden = !item.failureReason;
      remove.hidden = item.phase === "sent";
      retry.hidden = !stopped;
    }
    if (outgoing.parentElement !== messages) messages.append(outgoing);
    viewport.restore(position);
  };
  const outbox = acquireSupportOutbox({
    client: options.client,
    context: options.context,
    customerId: options.customerId,
    storage,
    active: options.sessionActive ?? active,
    changed: renderOutgoing,
    confirmed: (receipt) => {
      // A new-ticket receipt is enough to route the next message; history is independent.
      if (!ticket)
        ticket = {
          id: receipt.ticket_id,
          state: "open",
          revision: 1,
          channel: "chat",
          createdAt: new Date().toISOString(),
          resolvedAt: null,
          readSequence: "0",
          unreadCount: "0",
        };
      void refresh(true);
    },
  });
  const renderedIncoming = new Map<string, { node: HTMLElement }>();
  const seenIncoming = new Set<string>();
  let readScheduled = false;
  const scheduleRead = () => {
    if (readScheduled || !active()) return;
    readScheduled = true;
    document.defaultView!.requestAnimationFrame(() => {
      readScheduled = false;
      void markRead().catch(() => {});
    });
  };
  let allHistory = false;
  const greeting = options.message(
    t("support.welcome"),
    "operator",
    t("message.now"),
  );
  const renderedRows = new Map<
    string,
    { node: HTMLElement; signature: string }
  >();
  const dates = new Map<string, HTMLElement>();
  const fail = (error: unknown) => {
    if (active())
      showError(
        error instanceof Error
          ? error.message
          : t("message.support.is.unavailable.try.again"),
      );
  };
  const orderedRows = () =>
    tickets
      .flatMap((item) =>
        (messagePages[item.id] ?? []).map((message) => ({
          ticketId: item.id,
          ticket: item,
          message,
        })),
      )
      .filter((item) => item.message.authorType !== "system")
      .sort((a, b) => {
        // Core's per-ticket sequence is canonical, including identical timestamps.
        if (a.ticketId === b.ticketId) {
          const x = BigInt(a.message.sequence),
            y = BigInt(b.message.sequence);
          return x < y ? -1 : x > y ? 1 : 0;
        }
        return (
          a.message.createdAt.localeCompare(b.message.createdAt) ||
          a.ticketId.localeCompare(b.ticketId)
        );
      });
  const history = async (prepend = false) => {
    if (!active()) return;
    const position = viewport.capture();
    const rows = orderedRows();
    // Resolved conversations are archive material. Keep them out of the active
    // stream regardless of their creation date; Show history is the explicit
    // opt-in for revealing the complete timeline.
    const visible = allHistory
      ? rows
      : rows.filter((item) => !isResolvedTicket(item.ticket));
    const children: HTMLElement[] = [];
    if (options.historyToggle) {
      const toggle = options.historyToggle;
      bindText(toggle, () =>
        allHistory ? t("message.previous.messages") : t("message.show.history"),
      );
      bindAttribute(toggle, "aria-label", () =>
        allHistory ? t("message.previous.messages") : t("message.show.history"),
      );
      toggle.setAttribute("aria-expanded", String(allHistory));
      toggle.hidden = allHistory || visible.length === rows.length;
      if (!toggle.hidden) children.push(toggle);
    }
    if (options.newDivider) options.newDivider.hidden = true;
    // A synthetic welcome is useful whenever there is no active conversation,
    // including an account whose only conversations are already resolved.
    if (!visible.length) children.push(greeting);
    renderedIncoming.clear();
    let previousDate = "";
    for (const { message: value } of visible) {
      const date = new Date(value.createdAt);
      const day = `${date.getFullYear()}-${date.getMonth()}-${date.getDate()}`;
      if (day !== previousDate) {
        let pill = dates.get(day);
        if (!pill) {
          pill =
            dates.size === 0 && options.datePill
              ? options.datePill
              : document.createElement("span");
          pill.className = "support-date-pill";
          bindText(pill, () =>
            date.toLocaleDateString(currentLocale(), {
              year: "numeric",
              month: "long",
              day: "numeric",
            }),
          );
          dates.set(day, pill);
        }
        children.push(pill);
        previousDate = day;
      }
      const signature = JSON.stringify(value);
      let parts = renderedRows.get(value.id);
      if (!parts || parts.signature !== signature) {
        const row = options.message(
          value.text,
          value.authorType === "customer" ? "user" : "operator",
          date.toLocaleTimeString(currentLocale(), {
            hour: "2-digit",
            minute: "2-digit",
            hourCycle: "h23",
          }),
        );
        row.dataset.supportRow = value.id;
        const time = row.querySelector("time");
        if (time) {
          time.dateTime = value.createdAt;
          bindText(time, () =>
            date.toLocaleTimeString(currentLocale(), {
              hour: "2-digit",
              minute: "2-digit",
              hourCycle: "h23",
            }),
          );
        }
        for (const file of value.attachments)
          row.append(previews.attachment(file));
        if (value.authorType === "customer") {
          const delivery = deliveryIndicator(document);
          row.dataset.deliveryState = value.deliveryState;
          switch (value.deliveryState) {
            case "sent":
              delivery.update("sent", () => t("support.sent"));
              break;
            case "queued":
              delivery.update("queued", () => t("support.queued"));
              break;
            case "sending":
              delivery.update("progress", () => t("message.sending"));
              break;
            case "blocked":
            case "failed": {
              const blocked = value.deliveryState === "blocked";
              const label = () =>
                blocked ? t("support.messageRejected") : t("support.notSent");
              delivery.update("failed", label);
              if (blocked) {
                const reason = document.createElement("p");
                reason.className = "support-limit-error";
                bindText(reason, label);
                row.append(reason);
              }
              break;
            }
            default:
              delivery.update("unconfirmed", () =>
                t("message.support.has.not.confirmed.this.message"),
              );
          }
          deliveryFooter(row, delivery.node);
        } else deliveryFooter(row);
        parts = { node: row, signature };
        renderedRows.set(value.id, parts);
      }
      children.push(parts.node);
      if (value.authorType !== "customer")
        renderedIncoming.set(value.id, { node: parts.node });
    }
    children.push(outgoing);
    // Move only changed siblings; retain media, focus, selection and animations.
    const desired = new Set(children);
    for (const child of Array.from(messages.children))
      if (!desired.has(child as HTMLElement)) child.remove();
    let cursor = messages.firstElementChild;
    for (const child of children) {
      if (child === cursor) cursor = cursor.nextElementSibling;
      else messages.insertBefore(child, cursor);
    }
    const retained = new Set(rows.map((item) => item.message.id));
    for (const id of renderedRows.keys())
      if (!retained.has(id)) renderedRows.delete(id);
    renderOutgoing();
    viewport.restore(position, prepend);
    scheduleRead();
  };
  if (options.historyToggle)
    options.historyToggle.onclick = () => {
      if (allHistory) return;
      allHistory = true;
      void history(true);
    };
  const fetchMessages = async (full: boolean) => {
    const generation = ++historyGeneration;
    const queue = [...tickets];
    let cursor = 0;
    let changed = false;
    const worker = async () => {
      while (cursor < queue.length) {
        const item = queue[cursor++];
        const previous = messagePages[item.id] ?? [];
        const latest = full ? null : (previous.at(-1)?.sequence ?? null);
        const rows = new Map<string, SupportMessage>();
        let after = latest;
        const cursors = new Set<string>();
        if (after) cursors.add(after);
        do {
          const page = await api.messages(item.id, after);
          if (!active() || generation !== historyGeneration) return;
          for (const message of page.items) rows.set(message.id, message);
          after = page.next_cursor;
          if (after && cursors.has(after))
            throw Error(t("message.support.history.could.not.be.loaded"));
          if (after) cursors.add(after);
        } while (after);
        if (!full && messagePages[item.id] && !rows.size) continue;
        const merged = new Map(
          (latest ? previous : []).map((message) => [message.id, message]),
        );
        for (const [id, message] of rows) merged.set(id, message);
        messagePages[item.id] = [...merged.values()].sort((a, b) =>
          a.sequence === b.sequence
            ? 0
            : BigInt(a.sequence) < BigInt(b.sequence)
              ? -1
              : 1,
        );
        changed = true;
        // A different history page may still be waiting or fail independently.
        await history();
      }
    };
    await Promise.all(
      Array.from({ length: Math.min(4, queue.length) }, () => worker()),
    );
    hydrated = true;
    return changed;
  };
  const fetchAllTickets = async () => {
    const result: SupportTicket[] = [];
    let after: string | null = null;
    const cursors = new Set<string>();
    do {
      const page = await api.tickets(after);
      if (!active()) return;
      result.push(...page.items.filter((item) => item.channel === "chat"));
      after = page.next_cursor;
      if (after && cursors.has(after))
        throw Error(t("message.support.conversations.could.not.be.loaded"));
      if (after) cursors.add(after);
    } while (after);
    ticketsObserved = true;
    result.sort((a, b) => b.createdAt.localeCompare(a.createdAt));
    const changed = JSON.stringify(tickets) !== JSON.stringify(result);
    tickets = result;
    ticket = tickets.find((item) => !isResolvedTicket(item)) ?? tickets[0];
    if (
      options.initialTicketId &&
      tickets.some(
        (item) => item.id === options.initialTicketId && isResolvedTicket(item),
      )
    )
      allHistory = true;
    return changed;
  };
  let reading = false;
  const markRead = async () => {
    if (
      reading ||
      !hydrated ||
      !active() ||
      document.visibilityState !== "visible" ||
      !document.hasFocus()
    )
      return;
    const viewport = messages.getBoundingClientRect();
    if (viewport.width <= 0 || viewport.height <= 0) return;
    for (const [id, { node }] of renderedIncoming) {
      const rect = node.getBoundingClientRect();
      if (
        node.isConnected &&
        rect.width > 0 &&
        rect.height > 0 &&
        Math.min(rect.bottom, viewport.bottom) -
          Math.max(rect.top, viewport.top) >=
          Math.min(rect.height, viewport.height) * 0.6 &&
        rect.left < viewport.right &&
        rect.right > viewport.left
      )
        seenIncoming.add(id);
    }
    reading = true;
    try {
      for (const item of tickets) {
        if (!active()) return;
        const incoming = (messagePages[item.id] ?? [])
          .filter(
            (row) =>
              row.authorType !== "customer" && row.authorType !== "system",
          )
          .sort((a, b) => (BigInt(a.sequence) < BigInt(b.sequence) ? -1 : 1));
        let newest = item.readSequence;
        // A ticket cursor cannot jump over an incoming message the customer
        // has not exposed. Hidden archive rows never enter seenIncoming.
        for (const row of incoming) {
          if (BigInt(row.sequence) <= BigInt(item.readSequence)) continue;
          if (!seenIncoming.has(row.id)) break;
          newest = row.sequence;
        }
        const exposed = incoming
          .filter((row) => BigInt(row.sequence) <= BigInt(newest))
          .map((row) => row.id);
        if (BigInt(newest) > BigInt(item.readSequence)) {
          await readApi.read(item.id, newest);
          item.readSequence = newest;
        }
        if (
          active() &&
          options.readMessages &&
          exposed.some((id) => seenIncoming.has(id))
        )
          await options.readMessages(
            exposed.filter((id) => seenIncoming.has(id)),
          );
      }
    } finally {
      reading = false;
    }
  };
  const visible = () => active() && document.visibilityState !== "hidden";
  let ticketRefresh: Promise<void> | undefined;
  let nextTicketCheck = 0;
  let nextFullHistory = 0;
  let cacheLoaded = false;
  let failedRefreshes = 0;
  function syncTickets() {
    if (ticketRefresh) return ticketRefresh;
    nextTicketCheck = Date.now() + 4000;
    const known = new Set(tickets.map((item) => item.id));
    ticketRefresh = fetchAllTickets()
      .then((changed) => {
        if (!active()) return;
        if (changed) {
          ticketCacheDirty = true;
          void history();
        }
        if (
          tickets.some((item) => !known.has(item.id) && !messagePages[item.id])
        )
          void refresh();
      })
      .finally(() => {
        ticketRefresh = undefined;
      });
    return ticketRefresh;
  }
  function initialize() {
    cacheLoaded = true;
    // Restore old history independently; local storage cannot gate server reads.
    void cache
      .load()
      .then((saved) => {
        if (
          !active() ||
          !saved ||
          hydrated ||
          ticketsObserved ||
          tickets.length
        )
          return;
        tickets = structuredClone(saved.tickets);
        messagePages = structuredClone(saved.pages);
        ticket = tickets.find((item) => !isResolvedTicket(item)) ?? tickets[0];
        void history();
      })
      .catch(() => {});
  }
  async function refresh(forceTickets = false) {
    if (!visible()) return;
    if (refreshing) {
      refreshPending = true;
      refreshTicketsPending ||= forceTickets;
      return;
    }
    refreshing = true;
    if (timer) clearTimeout(timer);
    try {
      if (!cacheLoaded) initialize();
      if (forceTickets || !ticketsObserved || Date.now() >= nextTicketCheck) {
        const check = syncTickets();
        // Once we know the conversation, a slow Tools history request must
        // not hold up new messages already delivered to Core by webhook.
        if (tickets.length) void check.catch(() => {});
        else await check;
      }
      const full = Date.now() >= nextFullHistory;
      const messagesChanged = await fetchMessages(full);
      if (!active()) return;
      if (full) nextFullHistory = Date.now() + 30000;
      if (full || messagesChanged || ticketCacheDirty) {
        cache.save(tickets, messagePages);
        ticketCacheDirty = false;
      }
      scheduleRead();
      failedRefreshes = 0;
      historyStatus.hidden = true;
      bindText(historyStatusLabel, () => "");
    } catch {
      failedRefreshes = Math.min(failedRefreshes + 1, 4);
      if (active()) {
        bindText(historyStatusLabel, () =>
          t("message.support.history.could.not.be.loaded"),
        );
        historyStatus.hidden = false;
      }
    } finally {
      refreshing = false;
      if (visible()) {
        updateSendState();
        const force = refreshTicketsPending;
        timer = setTimeout(
          () => {
            void refresh(force);
          },
          refreshPending && !failedRefreshes
            ? 0
            : Math.min(
                60000,
                (options.refreshIntervalMs ?? 2000) * 2 ** failedRefreshes,
              ),
        );
      }
      refreshPending = refreshTicketsPending = false;
    }
  }
  const accountChanged = options.client.subscribe?.((event) => {
    if (event.event_id.startsWith("account-") && active()) void refresh();
  });
  const onVisibility = () => {
    if (visible()) {
      scheduleRead();
      void refresh(true);
    } else if (timer) clearTimeout(timer);
  };
  messages.addEventListener("scroll", scheduleRead, { passive: true });
  document.addEventListener("visibilitychange", onVisibility);
  document.defaultView!.addEventListener("focus", scheduleRead);
  input.addEventListener("input", updateSendState);
  updateSendState();
  void history();
  if (outbox.recoveryErrors.length) showError(outbox.recoveryErrors.join(" "));
  renderOutgoing();
  for (const item of outbox.items)
    if (item.phase === "unknown") outbox.retry(item);
  void refresh();
  return {
    dispose() {
      historyStatus.remove();
      viewport.dispose();
      previews.dispose();
      disposeDeliveryTooltips();
      disposed = true;
      accountChanged?.();
      messages.removeEventListener("scroll", scheduleRead);
      input.removeEventListener("input", updateSendState);
      document.removeEventListener("visibilitychange", onVisibility);
      document.defaultView?.removeEventListener("focus", scheduleRead);
      if (timer) clearTimeout(timer);
    },
    async send() {
      if (!active()) return;
      try {
        const selected = [...options.selectedFiles()];
        const text = input.value;
        outbox.enqueue(
          tickets.find((item) => !isResolvedTicket(item))?.id ?? null,
          text,
          selected,
        );
        options.clearDraft();
        updateSendState();
        showError("");
      } catch (error) {
        fail(error);
      }
    },
  };
}
