import { bindText, t } from "../../bridge-i18n/src/index.js";
import { formatCheckoutAmount, type HostedCheckout } from "./checkout.js";
import { canOpenPayment } from "./checkout-view.js";

type Summary = HostedCheckout["candidates"][number];
type Order = Awaited<ReturnType<HostedCheckout["readOrder"]>>;
const pageSize = 8;
const closed = new Set(["credited", "expired", "cancelled"]);

export function mountCheckoutOrders(options: {
  document: Document;
  checkout?: HostedCheckout;
  active: () => boolean;
  countChanged: (count: number | undefined, unavailable: boolean) => void;
  dateLabel: (value: string) => string;
  back: () => void;
  resume: (id: string) => Promise<void>;
  support: () => void;
}) {
  const { document, checkout, dateLabel } = options;
  const make = <K extends keyof HTMLElementTagNameMap>(
    tag: K,
    className = "",
  ) => {
    const element = document.createElement(tag);
    element.className = className;
    return element;
  };
  const button = (label: () => string, click: () => void) => {
    const element = bindText(make("button", "topup-history-more"), label);
    element.type = "button";
    element.onclick = click;
    return element;
  };
  const panel = make("section", "topup-history topup-orders");
  panel.hidden = true;
  panel.id = "topup-orders";
  const notice = make("p", "topup-history-message");
  notice.setAttribute("role", "status");
  const list = make("div", "topup-history-list");
  const retry = button(
    () => t("topup.historyRetry"),
    () => void refresh(),
  );
  const more = button(
    () => t("topup.ordersMore"),
    () => {
      limit += pageSize;
      void refresh();
    },
  );
  const back = button(() => t("checkout.backToAmount"), options.back);
  panel.append(notice, list, retry, more, back);

  let summaries: Summary[] | undefined;
  let details = new Map<string, Order>();
  let rows = new Map<string, { revision: string; node: HTMLElement }>();
  let limit = pageSize;
  let unavailable = false;
  let openFailed = false;
  let opening: string | undefined;
  let loading: Promise<void> | undefined;
  let refreshPending = false;
  let disposed = false;
  const active = () => !disposed && options.active();

  function card(summary: Summary, order?: Order) {
    const row = make("article", "topup-history-item topup-order");
    const meta = make("div", "topup-history-meta");
    const state = order?.state ?? summary.state;
    const ready = !!order && canOpenPayment(order);
    const canResume = order?.state === "awaiting_payment" && !order.attempt_id;
    const status =
      state === "needs_review"
        ? "topup.orderReview"
        : state === "credit_pending"
          ? "topup.orderCrediting"
          : ready
            ? "topup.orderAwaiting"
            : canResume
              ? "topup.orderCreated"
              : order?.attempt_state === "unknown"
                ? "checkout.linkUnknown"
                : order
                  ? "checkout.linkPending"
                  : "topup.stateUnknown";
    const stateNode = bindText(make("span", "topup-history-state"), () =>
      t(status),
    );
    stateNode.classList.add(`is-${state}`);
    stateNode.classList.toggle("is-pending", state === "needs_review");
    const created = bindText(make("time"), () => dateLabel(summary.createdAt));
    created.dateTime = summary.createdAt;
    meta.append(stateNode, created);

    const amounts = make("dl", "topup-history-amounts");
    const addAmount = (
      label: () => string,
      value: string,
      currency: string,
    ) => {
      const group = make("div");
      group.append(
        bindText(make("dt"), label),
        bindText(
          make("dd"),
          () => formatCheckoutAmount(value, true) + " " + currency,
        ),
      );
      amounts.append(group);
    };
    addAmount(
      () => t("checkout.paymentAmount"),
      summary.paymentAmount,
      summary.paymentCurrency,
    );
    if (order)
      addAmount(() => t("checkout.creditAmount"), order.credit_usd, "USD");
    row.append(meta, amounts);

    const actions = make("div", "topup-order-actions");
    const deadline = order?.invoice_expires_at;
    if (deadline && state === "awaiting_payment") {
      const time = bindText(make("time"), () =>
        t("checkout.paymentDeadline", { time: dateLabel(deadline) }),
      );
      time.dateTime = deadline;
      actions.append(time);
    }
    if (ready || canResume || state === "needs_review") {
      const action = button(
        () =>
          t(
            ready
              ? "message.open.payment.page"
              : canResume
                ? "message.continue.to.payment"
                : "message.support",
          ),
        () => {
          if (state === "needs_review") options.support();
          else void run(summary.id, ready);
        },
      );
      action.classList.add("topup-order-action");
      actions.append(action);
    }
    if (actions.childElementCount) row.append(actions);

    return row;
  }
  function render() {
    if (!active()) return;
    options.countChanged(summaries?.length, unavailable);
    if (panel.hidden) return;
    const visible = summaries?.slice(0, limit) ?? [];
    const nextRows = new Map<string, { revision: string; node: HTMLElement }>();
    for (const summary of visible) {
      const snapshot = details.get(summary.id);
      const order =
        snapshot && snapshot.revision >= summary.revision
          ? snapshot
          : undefined;
      const revision = JSON.stringify([
        summary,
        order?.revision,
        order?.state,
        order?.attempt_state,
        !!order?.checkout_url,
        order?.invoice_expires_at,
      ]);
      const current = rows.get(summary.id);
      nextRows.set(
        summary.id,
        current?.revision === revision
          ? current
          : { revision, node: card(summary, order) },
      );
    }
    const focused = (panel.getRootNode() as Document | ShadowRoot)
      .activeElement;
    const oldFocus = [...rows].find(
      ([, row]) => focused && row.node.contains(focused),
    );
    for (const [id, row] of rows)
      if (nextRows.get(id) !== row) row.node.remove();
    [...nextRows.values()].forEach(({ node }, index) => {
      const current = list.children[index] ?? null;
      if (node !== current) list.insertBefore(node, current);
    });
    if (oldFocus && !focused?.isConnected)
      nextRows
        .get(oldFocus[0])
        ?.node.querySelector<HTMLElement>("button, summary")
        ?.focus({ preventScroll: true });
    rows = nextRows;
    list
      .querySelectorAll<HTMLButtonElement>(".topup-order-action")
      .forEach((action) => {
        action.disabled = !!opening;
      });

    const message = openFailed
      ? "topup.orderOpenFailed"
      : unavailable
        ? "topup.ordersUnavailable"
        : summaries?.length === 0
          ? "topup.ordersEmpty"
          : !summaries
            ? "topup.ordersLoading"
            : undefined;
    notice.hidden = !message;
    bindText(notice, () => (message ? t(message) : ""));
    retry.hidden = !unavailable;
    more.hidden = !summaries || summaries.length <= limit;
    back.hidden = summaries?.length !== 0;
  }
  async function run(id: string, ready: boolean) {
    if (!checkout || opening || !active()) return;
    openFailed = false;
    opening = id;
    render();
    try {
      if (ready) await checkout.openOrder(id);
      else await options.resume(id);
    } catch {
      openFailed = true;
    } finally {
      opening = undefined;
      if (openFailed) void refresh();
      render();
    }
  }
  function refresh() {
    if (!active()) return;
    if (!checkout) {
      options.countChanged(undefined, true);
      return;
    }
    if (loading) {
      refreshPending = true;
      return;
    }
    loading = (async () => {
      try {
        const result = await checkout.listActiveOrders();
        summaries = result;
        unavailable = false;
        render();
        if (panel.hidden) return;
        const visible = result.slice(0, limit);
        for (
          let start = 0;
          start < visible.length && !panel.hidden && active();
          start += pageSize
        ) {
          const batch = visible.slice(start, start + pageSize);
          const next = await Promise.allSettled(
            batch.map(({ id }) => checkout.readOrder(id)),
          );
          next.forEach((reply, index) => {
            const id = batch[index]!.id;
            if (reply.status === "fulfilled") details.set(id, reply.value);
            else details.delete(id);
          });
        }
        summaries = result.filter(
          ({ id }) => !closed.has(details.get(id)?.state ?? ""),
        );
        const activeIds = new Set(summaries.map(({ id }) => id));
        details = new Map([...details].filter(([id]) => activeIds.has(id)));
      } catch {
        unavailable = true;
      } finally {
        loading = undefined;
        render();
        if (refreshPending) {
          refreshPending = false;
          refresh();
        }
      }
    })();
    render();
  }
  const timer = checkout ? setInterval(refresh, 15_000) : undefined;
  return {
    panel,
    refresh,
    setVisible(visible: boolean) {
      panel.hidden = !visible;
      if (visible) {
        render();
        refresh();
      }
    },
    dispose() {
      disposed = true;
      clearInterval(timer);
    },
  };
}
