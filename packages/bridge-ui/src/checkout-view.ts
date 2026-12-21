import {
  t,
  bindText,
  bindAttribute,
  currentLocale,
  onLanguageChange,
} from "../../bridge-i18n/src/index.js";
import {
  HostedCheckout,
  checkoutUrl,
  coreCheckoutError,
  decimalAtoms,
  formatCheckoutAmount,
} from "./checkout.js";
import { animateNumber } from "./numbers.js";
import type { MessageArguments } from "../../bridge-i18n/src/messages.js";

type Copy = {
  [K in keyof MessageArguments]: MessageArguments[K] extends Record<
    string,
    never
  >
    ? K
    : never;
}[keyof MessageArguments];
type Order = NonNullable<HostedCheckout["order"]>;
export const canOpenPayment = (order: Order) =>
  order.attempt_state === "open" &&
  !!order.attempt_id &&
  !!order.checkout_url &&
  order.state === "awaiting_payment";
const finished = (order?: Order) =>
  !!order && ["credited", "expired", "cancelled"].includes(order.state);

/** Presentation owns no payment identity, price, settlement or routing decisions. */
export function mountCheckoutView(options: {
  box: HTMLElement;
  checkout: HostedCheckout;
  amount?: string;
  draft?: HTMLElement;
  transition?: (update: () => void) => void;
  active: () => boolean;
  edit: () => void;
  done: () => void;
  support: () => void;
  credited: () => void;
  orderChanged?: (order: Order) => void;
  amountFocused?: () => void;
}) {
  const { box, checkout, active, draft } = options;
  const document = box.ownerDocument;
  const window = document.defaultView!;
  const make = <K extends keyof HTMLElementTagNameMap>(
    tag: K,
    className = "",
  ) => {
    const node = document.createElement(tag);
    node.className = className;
    return node;
  };
  const copy = (tag: "span" | "p" | "strong", key: Copy, className = "") =>
    bindText(make(tag, className), () => t(key));
  const action = (key: Copy, handler: () => void, className = "") => {
    const node = bindText(make("button", className), () => t(key));
    node.type = "button";
    node.onclick = handler;
    return node;
  };
  box.classList.add("checkout-view");
  const progress = make("ol", "checkout-progress");
  bindAttribute(progress, "aria-label", () => t("checkout.flow"));
  const steps = (
    [
      "checkout.step.review",
      "checkout.step.pay",
      "checkout.step.credit",
    ] as const
  ).map((key) => {
    const item = make("li");
    item.append(copy("span", key));
    progress.append(item);
    return item;
  });
  const heading = make("div", "checkout-heading");
  const mark = make("span", "checkout-mark");
  mark.setAttribute("aria-hidden", "true");
  const headingText = make("div");
  const title = make("h3");
  title.tabIndex = -1;
  title.setAttribute("aria-live", "polite");
  const description = make("p");
  headingText.append(title, description);
  heading.append(mark, headingText);
  const summary = make("div", "checkout-summary");
  const payable = make("strong");
  const credit = make("strong");
  const creditLabel = copy("span", "checkout.creditAmount");
  const bonus = make("small", "checkout-bonus");
  const bonusCalculating = copy(
    "span",
    "topup.quoteBonusHint",
    "checkout-bonus-calculating",
  );
  const paymentStatusSlot = make("div", "checkout-payment-status-slot");
  paymentStatusSlot.append(bonusCalculating);
  const bonusSlot = make("div", "checkout-bonus-slot");
  bonusSlot.append(bonus);
  const paymentColumn = make("div");
  paymentColumn.append(
    copy("span", "checkout.paymentAmount"),
    payable,
    paymentStatusSlot,
  );
  const creditColumn = make("div", "checkout-credit");
  creditColumn.append(creditLabel, credit, bonusSlot);
  summary.append(paymentColumn, creditColumn);
  const expiry = make("p", "checkout-expiry");
  const consent = make("label", "checkout-consent");
  const accepted = make("input");
  accepted.type = "checkbox";
  const consentText = make("span");
  const terms = make("a");
  terms.target = "_blank";
  terms.rel = "noopener noreferrer";
  bindText(terms, () => t("message.shtabium.top.up.terms"));
  consentText.append(
    copy("span", "message.i.accept.the"),
    document.createTextNode(" "),
    terms,
  );
  consent.append(accepted, consentText);
  const recovery = make("div", "checkout-recovery");
  const diagnostics = make("details", "checkout-diagnostics");
  const diagnosticsLabel = make("summary");
  bindText(diagnosticsLabel, () => t("message.detailed"));
  const diagnosticText = make("p");
  diagnostics.append(diagnosticsLabel, diagnosticText);
  const secondary = make("div", "checkout-secondary");
  const changeConfirmation = make("section", "checkout-change-confirmation");
  changeConfirmation.hidden = true;
  changeConfirmation.setAttribute("role", "alertdialog");
  const confirmationTitle = copy("strong", "checkout.changeConfirmTitle");
  confirmationTitle.id = "checkout-change-title";
  const confirmationMessage = copy("p", "checkout.changeConfirmMessage");
  confirmationMessage.id = "checkout-change-description";
  changeConfirmation.setAttribute("aria-labelledby", confirmationTitle.id);
  changeConfirmation.setAttribute("aria-describedby", confirmationMessage.id);
  const confirmationActions = make("div", "checkout-confirm-actions");
  const confirmChange = action(
    "checkout.changeConfirmContinue",
    () =>
      void perform(async () => {
        changeConfirmation.hidden = true;
        await checkout.startAnother();
        options.edit();
      }),
    "checkout-confirm-primary",
  );
  const cancelChange = action(
    "checkout.changeConfirmCancel",
    () => {
      changeConfirmation.hidden = true;
      edit.focus();
    },
    "checkout-confirm-cancel",
  );
  confirmationActions.append(cancelChange, confirmChange);
  changeConfirmation.append(
    confirmationTitle,
    confirmationMessage,
    confirmationActions,
  );
  const overlay = box.closest<HTMLElement>(".overlay")!;
  const footer = overlay.querySelector(".view-navigation")!;
  const paymentActions = make("div", "checkout-payment-actions");
  const backToAmount = action(
    "checkout.backToAmount",
    () => void perform(backToDraft),
    "checkout-back-to-amount",
  );
  const primary = action(
    "checkout.loading",
    () => void primaryAction(),
    "primary-action view-action checkout-primary",
  );
  const edit = action(
    "checkout.changeAmount",
    () => {
      changeConfirmation.hidden = false;
      confirmChange.focus();
    },
    "checkout-text-action",
  );
  const refresh = action(
    "checkout.checkStatus",
    () => void perform(readOrder),
    "checkout-text-action",
  );
  const open = action(
    "message.open.payment.page",
    () => void perform(openWhenReady),
    "checkout-text-action",
  );
  const help = action(
    "message.support",
    options.support,
    "checkout-text-action",
  );
  secondary.append(edit, refresh, open, help);
  const result = make("div", "checkout-result");
  result.append(heading, summary);
  const content = make("section", "checkout-content");
  content.append(
    progress,
    result,
    expiry,
    consent,
    recovery,
    changeConfirmation,
    diagnostics,
    secondary,
  );
  box.append(content);
  paymentActions.append(backToAmount, primary);
  footer.append(paymentActions);
  let busy = false;
  let stopped = false;
  let error = "";
  let atOpenLimit = false;
  const credited = new Set<string>();
  let lastObservedOrder = "";
  type Phase = "draft" | "loading" | "review" | "recover" | "order" | "error";
  let phase: Phase = "loading";
  let phaseBeforeBusy: Phase = phase;
  let amountDraft = options.amount;
  let payableDraft = amountDraft;
  let quotedDraft: string | undefined;
  let previousQuote: HostedCheckout["quote"];
  let hidden = false;
  let initialized = false;
  let openingRequested = !draft;
  let quoteTimer: number | undefined;
  let pollFailed = false;
  let poll: Promise<void> | undefined;
  let nextReadAt = Infinity;
  const autoOpenedAttempts = new Set<string>();
  let primaryAction: () => Promise<void> = async () => {};
  const live = () => !stopped && active();
  const isExpired = () =>
    !!checkout.quote && !(Date.parse(checkout.quote.expires_at) > Date.now());
  const setCopy = (node: HTMLElement, key: Copy) =>
    bindText(node, () => t(key));
  function present(
    titleKey: Copy,
    descriptionKey: Copy,
    icon: string,
    tone = "neutral",
  ) {
    setCopy(title, titleKey);
    setCopy(description, descriptionKey);
    mark.textContent = icon;
    box.dataset.tone = tone;
  }
  async function perform(operation: () => Promise<void>) {
    if (busy || !live()) return;
    busy = true;
    phaseBeforeBusy = phase;
    error = "";
    atOpenLimit = false;
    render();
    try {
      if (poll) await poll;
      if (!live()) return;
      await operation();
    } catch (reason) {
      if (!live()) return;
      error =
        reason instanceof Error ? reason.message : t("checkout.unavailable");
      atOpenLimit = coreCheckoutError(reason, "too_many_open_invoices");
      // A mutation may have committed despite a lost reply. Recovery must run
      // before any later action, even if this renderer has no journal yet.
      phase = "error";
    } finally {
      busy = false;
      if (live()) {
        render();
        scheduleQuote();
      }
    }
  }
  function scheduleQuote() {
    if (
      !draft ||
      hidden ||
      busy ||
      !amountDraft ||
      amountDraft === quotedDraft ||
      (phase !== "draft" && phase !== "review")
    )
      return;
    window.clearTimeout(quoteTimer);
    quoteTimer = window.setTimeout(() => {
      if (hidden || (phase !== "draft" && phase !== "review")) return;
      const amount = amountDraft;
      if (amount) void perform(() => reviewAmount(amount));
    }, 500);
  }
  function observeOrder(order: Order) {
    phase = "order";
    if (order.state === "credited" && !credited.has(order.order_id)) {
      credited.add(order.order_id);
      options.credited();
    }
    const observed = `${order.order_id}:${order.revision}:${order.state}`;
    if (observed !== lastObservedOrder) {
      lastObservedOrder = observed;
      options.orderChanged?.(order);
    }
    nextReadAt =
      finished(order) || order.state === "needs_review"
        ? Infinity
        : Date.now() + 5000;
  }
  async function openPayment(order: Order) {
    if (!canOpenPayment(order)) return;
    autoOpenedAttempts.add(order.attempt_id!);
    try {
      observeOrder(await checkout.open());
    } catch (reason) {
      if (!live()) return;
      error =
        reason instanceof Error ? reason.message : t("checkout.unavailable");
      // Keep the owned order visible so the customer can try opening it again.
      phase = "order";
    }
  }
  async function showOrder(order: Order) {
    pollFailed = false;
    observeOrder(order);
    if (
      openingRequested &&
      !hidden &&
      canOpenPayment(order) &&
      !autoOpenedAttempts.has(order.attempt_id!)
    ) {
      openingRequested = false;
      await openPayment(order);
    }
  }
  async function readOrder() {
    await showOrder(await checkout.refresh());
  }
  async function openWhenReady() {
    const order = await checkout.refresh();
    pollFailed = false;
    observeOrder(order);
    await openPayment(order);
  }
  async function resume(order: Order) {
    // The existing order already records consent. Resume its original attempt
    // instead of leaving a recovered, not-yet-invoiced order stuck on polling.
    await showOrder(
      order.state === "awaiting_payment" && !order.attempt_id
        ? await checkout.pay(false)
        : order,
    );
  }
  async function backToDraft() {
    openingRequested = false;
    await checkout.leaveOrder();
    accepted.checked = false;
    quotedDraft = undefined;
    previousQuote = undefined;
    nextReadAt = Infinity;
    phase = "draft";
    render();
    options.amountFocused?.();
  }
  async function prepare() {
    await checkout.initialize();
    initialized = true;
    if (checkout.candidates.length && !draft) {
      phase = "recover";
      return;
    }
    if (checkout.journal?.tosRevision) {
      try {
        await showOrder(await checkout.pay(false));
      } catch (error) {
        if (!checkout.journal) return prepare();
        throw error;
      }
      return;
    }
    if (checkout.journal?.orderId) {
      const order = await checkout.refresh();
      if (order.attempt_id || order.state !== "awaiting_payment") {
        await showOrder(order);
        return;
      }
    }
    if (!amountDraft || draft) {
      phase = "draft";
      return;
    }
    await reviewAmount(amountDraft);
  }
  async function reviewAmount(amount: string) {
    if (
      checkout.journal &&
      !checkout.journal.tosRevision &&
      !checkout.journal.orderId &&
      (checkout.journal.currency !== checkout.currency ||
        checkout.journal.amount !== amount ||
        isExpired())
    ) {
      await checkout.startAnother();
    }
    // Recovery may have discovered an accepted order in another window.
    if (checkout.journal?.tosRevision || checkout.journal?.orderId) {
      await prepare();
      return;
    }
    const policy = checkout.policy ?? (await checkout.loadPolicy());
    await checkout.getQuote(amount);
    terms.href = checkoutUrl(policy.tos_url);
    quotedDraft = amount;
    phase = "review";
  }
  function draftVisible() {
    return (
      !!draft &&
      (phase === "loading" || phase === "draft" || phase === "review")
    );
  }
  function render(animate = true) {
    if (!live()) return;
    const status = !!draft && !draftVisible() && !hidden;
    if (
      animate &&
      options.transition &&
      status !== overlay.hasAttribute("data-checkout-status")
    )
      options.transition(() => render(false));
    else renderContent(status);
  }
  let displayedExpired = false;
  function renderContent(status: boolean) {
    const order = checkout.order;
    const expired = phase === "review" && isExpired();
    displayedExpired = expired;
    const matchesDraft =
      !draft || (!!amountDraft && amountDraft === quotedDraft);
    const drafting = draftVisible();
    content.hidden = hidden;
    if (draft) {
      overlay.toggleAttribute("data-checkout-status", status);
      draft.hidden = hidden || !drafting;
      progress.hidden = drafting;
      heading.hidden = drafting && !expired;
    }
    if (phase !== "review" || expired) changeConfirmation.hidden = true;
    const canReturnToAmount = phase === "order" && order && !finished(order);
    backToAmount.hidden =
      !draft ||
      hidden ||
      !(canReturnToAmount || (phase === "error" && checkout.journal?.orderId));
    backToAmount.disabled = busy;
    const expiredOrder =
      !!draft && phase === "order" && order?.state === "expired";
    const waiting =
      phase === "order" &&
      !!order &&
      !finished(order) &&
      order.state !== "needs_review";
    box.setAttribute("aria-busy", String(busy));
    const step =
      phase === "order" && order
        ? ["credit_pending", "credited", "needs_review"].includes(order.state)
          ? 2
          : 1
        : 0;
    steps.forEach((item, index) => {
      item.classList.toggle(
        "is-complete",
        index < step || order?.state === "credited",
      );
      if (index === step) item.setAttribute("aria-current", "step");
      else item.removeAttribute("aria-current");
    });
    const inlineSummary = !!draft && drafting;
    const quote = checkout.quote;
    const currentQuote = matchesDraft && !expired ? quote : undefined;
    if (currentQuote && inlineSummary) previousQuote = currentQuote;
    const staleQuote =
      inlineSummary && amountDraft && !currentQuote ? previousQuote : undefined;
    const confirmed = order ?? currentQuote;
    summary.hidden = !inlineSummary && !confirmed;
    result.hidden = heading.hidden && summary.hidden;
    summary.toggleAttribute("data-inline", inlineSummary);
    creditColumn.toggleAttribute("data-previous", !!staleQuote);
    if (draft) draft.dataset.checkoutSummary = String(inlineSummary);
    setCopy(
      creditLabel,
      staleQuote ? "topup.previousCredit" : "checkout.creditAmount",
    );
    const payableAmount = confirmed?.payment_amount ?? payableDraft;
    const payableCurrency = confirmed?.payment_currency ?? checkout.currency;
    animateNumber(
      payable,
      payableAmount
        ? formatCheckoutAmount(payableAmount, true) + " " + payableCurrency
        : "—",
    );
    const creditAmount = confirmed?.credit_usd ?? staleQuote?.credit_usd;
    animateNumber(
      credit,
      creditAmount ? formatCheckoutAmount(creditAmount, true) + " USD" : "—",
    );
    const bonusTerms = confirmed ?? staleQuote;
    const bonusAtoms = bonusTerms
      ? decimalAtoms(bonusTerms.credit_usd) - decimalAtoms(bonusTerms.paid_usd)
      : 0n;
    const bonusUsd =
      bonusAtoms > 0n
        ? `${bonusAtoms / 10n ** 18n}.${String(bonusAtoms % 10n ** 18n).padStart(18, "0")}`
        : undefined;
    const hasBonus = !!bonusUsd && /[1-9]/.test(bonusUsd);
    const calculatingCredit =
      inlineSummary &&
      !!amountDraft &&
      !currentQuote &&
      !expired &&
      phase !== "error";
    bonus.hidden = !hasBonus;
    bonusCalculating.hidden = !calculatingCredit;
    bonusSlot.hidden = !inlineSummary && !hasBonus;
    paymentStatusSlot.hidden = !inlineSummary && !calculatingCredit;
    const wasEmpty = bonusSlot.hasAttribute("data-empty");
    bonusSlot.toggleAttribute("data-empty", !hasBonus);
    bonusSlot.setAttribute("aria-hidden", String(!hasBonus));
    paymentStatusSlot.toggleAttribute("data-empty", !calculatingCredit);
    paymentStatusSlot.setAttribute("aria-hidden", String(!calculatingCredit));
    if (hasBonus) {
      if (wasEmpty) delete bonus.dataset.numberValue;
      animateNumber(
        bonus,
        t("topup.quoteBonus", { bonus: "$" + formatCheckoutAmount(bonusUsd) }),
      );
    }

    const canConsent = phase === "review" && !!currentQuote;
    // Keep the terms visible as soon as the amount form opens. The checkbox
    // remains unavailable until a current, validated quote exists.
    consent.hidden = !inlineSummary && !canConsent;
    consent.classList.remove("is-reserved");
    accepted.disabled = busy || !canConsent;
    const deadline =
      phase === "order" && order && canOpenPayment(order)
        ? order.invoice_expires_at
        : undefined;
    expiry.hidden = !deadline && !inlineSummary;
    expiry.classList.toggle(
      "is-reserved",
      inlineSummary && (!amountDraft || !!currentQuote || expired),
    );
    bindText(expiry, () =>
      deadline
        ? t("checkout.paymentDeadline", {
            time: new Date(deadline).toLocaleString(currentLocale(), {
              dateStyle: "medium",
              timeStyle: "short",
            }),
          })
        : "",
    );
    recovery.hidden = phase !== "recover";
    edit.hidden =
      !expiredOrder &&
      (!!draft || !(phase === "review" && !checkout.journal?.tosRevision));
    setCopy(edit, expiredOrder ? "checkout.newTopup" : "checkout.changeAmount");
    edit.onclick = expiredOrder
      ? () =>
          void perform(async () => {
            await checkout.startAnother();
            options.edit();
          })
      : () => {
          changeConfirmation.hidden = false;
          confirmChange.focus();
        };
    refresh.hidden = !waiting;
    help.hidden =
      phase !== "error" &&
      !(
        phase === "order" &&
        order &&
        ["needs_review", "expired", "cancelled"].includes(order.state)
      );
    diagnostics.hidden = !error;
    if (error) diagnosticText.textContent = error;
    if (busy) {
      confirmChange.disabled = true;
      cancelChange.disabled = true;
    } else {
      confirmChange.disabled = false;
      cancelChange.disabled = false;
    }
    primary.hidden = false;
    primary.disabled = busy;
    primaryAction = async () => {};
    if (phase === "draft" || (phase === "review" && !matchesDraft)) {
      primary.hidden =
        !inlineSummary && !busy && (!amountDraft || !initialized);
      setCopy(
        primary,
        amountDraft ? "checkout.loading" : "message.continue.to.payment",
      );
      primary.disabled = true;
    } else if (phase === "loading") {
      present("checkout.loading", "checkout.loadingHelp", "…");
      setCopy(primary, "checkout.loading");
      primary.disabled = true;
    } else if (phase === "error") {
      present(
        atOpenLimit ? "checkout.openLimitTitle" : "checkout.unavailable",
        atOpenLimit ? "checkout.openLimitHelp" : "checkout.recoverHelp",
        "!",
        "warning",
      );
      setCopy(primary, "checkout.retry");
      primaryAction = () => perform(prepare);
    } else if (phase === "recover") {
      present("checkout.recoverTitle", "checkout.recoverHelp", "↺");
      primary.hidden = true;
      if (!recovery.childElementCount)
        for (const candidate of checkout.candidates) {
          const choice = make("button", "checkout-recovery-item");
          choice.type = "button";
          const value = make("strong");
          value.textContent =
            candidate.paymentAmount + " " + candidate.paymentCurrency;
          const date = make("span");
          date.textContent = new Date(candidate.createdAt).toLocaleString(
            currentLocale(),
          );
          choice.append(value, date, copy("span", "checkout.resume"));
          choice.onclick = () =>
            void perform(async () => {
              openingRequested = true;
              await resume(await checkout.select(candidate.id));
            });
          choice.disabled = busy;
          recovery.append(choice);
        }
      recovery.querySelectorAll("button").forEach((node) => {
        node.disabled = busy;
      });
    } else if (phase === "review") {
      if (expired) {
        present(
          "checkout.quoteExpired",
          "checkout.quoteExpiredHelp",
          "↺",
          "warning",
        );
        setCopy(primary, "checkout.newQuote");
        primaryAction = () =>
          perform(async () => {
            await checkout.startAnother();
            accepted.checked = false;
            quotedDraft = undefined;
            if (amountDraft) await reviewAmount(amountDraft);
          });
      } else {
        present("checkout.reviewTitle", "checkout.reviewHelp", "→");
        setCopy(primary, "message.continue.to.payment");
        primary.disabled = busy || !accepted.checked;
        primaryAction = () =>
          perform(async () => {
            if (
              (draft && (!amountDraft || amountDraft !== quotedDraft)) ||
              isExpired()
            )
              return;
            openingRequested = true;
            let order: Order;
            try {
              order = await checkout.pay(accepted.checked);
            } catch (error) {
              if (!checkout.journal) {
                accepted.checked = false;
                await prepare();
                return;
              }
              throw error;
            }
            await showOrder(order);
          });
      }
    } else if (phase === "order" && order) {
      if (order.state === "credited") {
        present("checkout.success", "checkout.successHelp", "✓", "success");
        setCopy(primary, "checkout.done");
        primaryAction = async () => options.done();
      } else if (["expired", "cancelled"].includes(order.state)) {
        present(
          order.state === "expired"
            ? "checkout.paymentExpired"
            : "checkout.cancelled",
          "checkout.endedHelp",
          "↺",
          "warning",
        );
        setCopy(
          primary,
          expiredOrder ? "message.support" : "checkout.newTopup",
        );
        if (expiredOrder) help.hidden = true;
        primaryAction = expiredOrder
          ? async () => options.support()
          : () =>
              perform(async () => {
                await checkout.startAnother();
                options.edit();
              });
      } else if (order.state === "needs_review") {
        present(
          "checkout.reviewNeeded",
          "checkout.reviewNeededHelp",
          "!",
          "warning",
        );
        setCopy(primary, "message.support");
        help.hidden = true;
        primaryAction = async () => options.support();
      } else if (order.state === "credit_pending") {
        present("checkout.received", "checkout.receivedHelp", "✓", "success");
        setCopy(primary, draft ? "checkout.done" : "checkout.checkStatus");
        primaryAction = draft
          ? async () => options.done()
          : () => perform(readOrder);
        refresh.hidden = true;
      } else if (canOpenPayment(order)) {
        present("checkout.waiting", "checkout.waitingHelp", "↗");
        setCopy(primary, "message.open.payment.page");
        primaryAction = () => perform(() => openPayment(order));
      } else {
        const waitingForLink =
          !order.checkout_url &&
          ["awaiting_payment", "invoice_pending"].includes(order.state);
        const linkUnknown =
          pollFailed || (waitingForLink && order.attempt_state === "unknown");
        present(
          linkUnknown
            ? "checkout.linkUnknown"
            : waitingForLink
              ? "checkout.linkPending"
              : "checkout.preparing",
          linkUnknown
            ? "checkout.linkUnknownHelp"
            : waitingForLink
              ? "checkout.linkPendingHelp"
              : "checkout.recoverHelp",
          "…",
        );
        setCopy(primary, "checkout.checkStatus");
        primaryAction = () => perform(readOrder);
        refresh.hidden = true;
      }
    }
    open.hidden =
      !!draft ||
      phase !== "order" ||
      !order ||
      !["awaiting_payment", "invoice_pending"].includes(order.state) ||
      canOpenPayment(order);
    secondary.hidden =
      edit.hidden && refresh.hidden && open.hidden && help.hidden;
    for (const node of [edit, refresh, open, help]) node.disabled = busy;
    if (busy && phaseBeforeBusy !== "loading" && !draft)
      setCopy(primary, "checkout.working");
    if (hidden) primary.hidden = true;
    paymentActions.hidden = primary.hidden && backToAmount.hidden;
  }
  accepted.onchange = () => render();
  const stopLanguage = onLanguageChange(() => render());
  const timer = window.setInterval(() => {
    if (!live()) {
      window.clearInterval(timer);
      return;
    }
    if (busy || poll) return;
    if (phase === "review" && isExpired() !== displayedExpired) render();
    if (phase === "order" && Date.now() >= nextReadAt) {
      nextReadAt = Infinity;
      if (!draft) {
        void perform(readOrder);
        return;
      }
      poll = readOrder()
        .catch(() => {
          pollFailed = true;
          nextReadAt = Date.now() + 5000;
        })
        .finally(() => {
          poll = undefined;
          if (live()) render();
        });
    }
  }, 1000);
  render();
  const prepared = perform(prepare);
  return {
    changeCurrency(currency: "USD" | "RUB") {
      if (busy || checkout.journal?.tosRevision || checkout.journal?.orderId)
        return false;
      window.clearTimeout(quoteTimer);
      checkout.currency = currency;
      checkout.quote = undefined;
      quotedDraft = undefined;
      previousQuote = undefined;
      accepted.checked = false;
      phase = "draft";
      return true;
    },
    setAmount(amount: string | undefined, canQuote: boolean) {
      const nextDraft = canQuote ? amount : undefined;
      if (payableDraft === amount && amountDraft === nextDraft) return;
      payableDraft = amount;
      amountDraft = nextDraft;
      accepted.checked = false;
      window.clearTimeout(quoteTimer);
      render();
      scheduleQuote();
    },
    async resumeOrder(orderId: string) {
      await prepared;
      return perform(async () => {
        if (checkout.journal?.orderId && checkout.journal.orderId !== orderId)
          await checkout.leaveOrder();
        const order =
          checkout.journal?.orderId === orderId
            ? await checkout.refresh()
            : await checkout.select(orderId);
        openingRequested = true;
        await resume(order);
      });
    },
    setHidden(value: boolean) {
      hidden = value;
      render(false);
      scheduleQuote();
    },
    setTermsUrl(value: string) {
      terms.href = checkoutUrl(value);
    },
    dispose() {
      stopped = true;
      stopLanguage();
      window.clearTimeout(quoteTimer);
      window.clearInterval(timer);
      paymentActions.remove();
    },
  };
}
