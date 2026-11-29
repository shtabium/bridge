import type {
  BridgeClient,
  CheckoutJournalView,
  SupportResult,
} from "../../packages/bridge-contracts/src/index.js";
import {
  decimalAtoms,
  defaultUsdTopupOptions,
} from "../../packages/bridge-ui/src/checkout.js";

// Sample limits and promotion tiers match the checked-in Core policy example.
const minimum = "2";
const maximum = "100000";
const promotionTiers = [
  ["80000", 750n],
  ["50000", 700n],
  ["10000", 650n],
  ["5000", 600n],
  ["2000", 550n],
  ["500", 500n],
  ["200", 300n],
  ["50", 250n],
  ["3", 200n],
] as const;

export function checkoutPreview(
  origin: string,
  policyMode?: string | null,
  orderScenario?: string | null,
  orderState?: string | null,
) {
  const customerId = "11111111-1111-4111-8111-111111111111";
  const amountOptions = [...defaultUsdTopupOptions];
  const history = [
    {
      id: "22222222-2222-4222-8222-222222222222",
      source: "paid_topup",
      amountUsd: "20.00",
      state: "applied",
      createdAt: "2026-11-19T10:00:00Z",
      receiptId: null,
      appliedAt: null,
      payment: {
        amount: "20.00",
        currency: "USD",
        orderState: "credited",
        orderCreatedAt: "2026-11-19T09:58:00Z",
      },
    },
    {
      id: "33333333-3333-4333-8333-333333333333",
      source: "paid_topup",
      amountUsd: "10.00",
      state: "pending",
      createdAt: "2026-11-18T14:30:00Z",
      receiptId: null,
      appliedAt: null,
      payment: {
        amount: "900.00",
        currency: "RUB",
        orderState: "credit_pending",
        orderCreatedAt: "2026-11-18T14:25:00Z",
      },
    },
  ] satisfies Extract<SupportResult, { kind: "topup_history" }>["items"];
  const tosRevision = "preview";
  let journal: CheckoutJournalView | null = null;
  let expires = "";
  let paidUsd = "";
  let creditUsd = "";
  type Order = Extract<SupportResult, { kind: "topup_attempt" }>;
  const orders = new Map<string, { order: Order; createdAt: string }>();
  function addOrder(
    id: string,
    paid: string,
    credit: string,
    state: string,
    offset = 0,
    withAttempt = true,
  ) {
    const createdAt = new Date(Date.now() - offset).toISOString();
    const invoiceExpires = new Date(
      Date.parse(createdAt) + 15 * 60_000,
    ).toISOString();
    const open = withAttempt && state === "awaiting_payment";
    const order: Order = {
      kind: "topup_attempt",
      operation_id: null,
      order_id: id,
      revision: 1,
      state,
      attempt_id: withAttempt ? `attempt-${id}` : null,
      attempt_state: withAttempt ? (open ? "open" : "paid") : null,
      checkout_url: open
        ? `${origin}/injected/?view=topup-payment&order=${encodeURIComponent(id)}&amount=${encodeURIComponent(paid)}`
        : null,
      payment_currency: "USD",
      payment_amount: paid,
      paid_usd: paid,
      credit_usd: credit,
      expires_at: expires || invoiceExpires,
      invoice_expires_at: withAttempt ? invoiceExpires : undefined,
    };
    orders.set(id, { order, createdAt });
    return order;
  }
  if (orderScenario === "one" || orderScenario === "many")
    addOrder(
      "11111111-1111-4111-8111-111111111120",
      "20.00",
      "20.40",
      "awaiting_payment",
      60000,
    );
  if (orderScenario === "many") {
    addOrder(
      "11111111-1111-4111-8111-111111111150",
      "50.00",
      "51.25",
      "awaiting_payment",
      180000,
    );
    addOrder(
      "11111111-1111-4111-8111-111111111100",
      "100.00",
      "102.50",
      "credit_pending",
      300000,
    );
  }
  let expireQuoteOnce = orderState === "quote-expired";
  const lifecycleStarted = Date.now();
  const sampleId = "11111111-1111-4111-8111-111111111121";
  if (
    orderState &&
    [
      "preparing",
      "unknown",
      "ready",
      "lifecycle",
      "limit",
      "credit_pending",
      "credited",
      "expired",
      "cancelled",
      "needs_review",
    ].includes(orderState)
  ) {
    const original = addOrder(
      sampleId,
      "20.00",
      "20.40",
      ["preparing", "unknown", "ready", "lifecycle", "limit"].includes(
        orderState,
      )
        ? "awaiting_payment"
        : orderState,
      0,
      orderState !== "limit",
    );
    if (orderState === "preparing" || orderState === "unknown") {
      original.state = "invoice_pending";
      original.attempt_state =
        orderState === "unknown" ? "unknown" : "creating";
      original.checkout_url = null;
      delete original.invoice_expires_at;
    }
    journal = {
      amount: "20.00",
      currency: "USD",
      quoteId: null,
      orderId: sampleId,
      tosRevision,
      expectedRevision: null,
    };
  }
  function findOrder(id: string) {
    const saved = orders.get(id);
    if (!saved) throw Error("No preview order");
    if (id === sampleId && orderState === "lifecycle") {
      const elapsed = Date.now() - lifecycleStarted;
      if (elapsed >= 9000)
        return {
          ...saved.order,
          revision: 3,
          state: "credited",
          attempt_state: "paid",
          checkout_url: null,
        };
      if (elapsed >= 4000)
        return {
          ...saved.order,
          revision: 2,
          state: "credit_pending",
          attempt_state: "paid",
          checkout_url: null,
        };
    }
    return saved.order;
  }
  const support: NonNullable<BridgeClient["support"]> = async ({
    action,
    request_id,
    customer_id,
  }) => {
    if (customer_id !== customerId) throw Error("Unknown preview customer");
    let result: SupportResult;
    switch (action.action) {
      case "topup_policy":
        if (policyMode === "offline") throw Error("Preview policy unavailable");
        result = {
          kind: "topup_policy",
          rub_enabled: true,
          usd_enabled: policyMode !== "disabled",
          beta_payment_enabled: policyMode === "beta",
          min_paid_usd: minimum,
          max_paid_usd: maximum,
          ...(policyMode === "legacy" ? {} : { amount_options: amountOptions }),
          tos_revision: tosRevision,
          tos_url: `${origin}/injected/?view=topup-terms`,
          checkout_origin: origin,
        };
        break;
      case "topup_history":
        result = { kind: "topup_history", items: history, next_cursor: null };
        break;
      case "topup_recovery":
        result = { kind: "topup_recovery", journal, candidates: [] };
        break;
      case "topup_quote": {
        const { amount, currency } = action;
        const beta = action.beta_payment === true;
        if (currency !== "USD") throw Error("New top-ups use USD");
        const paid = decimalAtoms(amount);
        if (paid < decimalAtoms(minimum) || paid > decimalAtoms(maximum))
          throw Error("Amount is outside the sample checkout limits");
        journal = {
          amount,
          currency,
          quoteId: "preview-quote",
          betaPayment: beta,
          tosRevision: null,
          orderId: null,
          expectedRevision: null,
        };
        expires = new Date(
          Date.now() + (expireQuoteOnce ? -1000 : 15 * 60_000),
        ).toISOString();
        expireQuoteOnce = false;
        paidUsd = amount;
        const rate =
          promotionTiers.find(
            ([threshold]) => paid >= decimalAtoms(threshold),
          )?.[1] ?? 0n;
        const bonus = (paid * rate) / 10000n;
        const decimal = (atoms: bigint) => {
          const scale = 10n ** 18n;
          const fraction = String(atoms % scale)
            .padStart(18, "0")
            .replace(/0+$/, "");
          return fraction
            ? `${atoms / scale}.${fraction}`
            : String(atoms / scale);
        };
        creditUsd = decimal(paid + bonus);
        result = {
          kind: "topup_quote",
          operation_id: request_id,
          quote_id: journal.quoteId!,
          paid_usd: paidUsd,
          credit_usd: creditUsd,
          bonus_usd: decimal(bonus),
          beta_payment: beta,
          payment_currency: currency,
          payment_amount: amount,
          expires_at: expires,
          policy_revision: tosRevision,
          tos_revision: tosRevision,
        };
        break;
      }
      case "topup_order":
        if (!journal?.quoteId) throw Error("No preview quote");
        journal = { ...journal, tosRevision, orderId: crypto.randomUUID() };
        addOrder(
          journal.orderId!,
          paidUsd,
          creditUsd,
          "awaiting_payment",
          0,
          false,
        );
        result = {
          kind: "topup_order",
          operation_id: request_id,
          order_id: journal.orderId!,
        };
        break;
      case "topup_attempt": {
        if (orderState === "limit")
          throw Error(
            "Invoice limit reached (Core code: too_many_open_invoices)",
          );
        const original = findOrder(action.order_id);
        result = original.attempt_id
          ? original
          : addOrder(
              action.order_id,
              original.paid_usd,
              original.credit_usd,
              "awaiting_payment",
            );
        break;
      }
      case "topup_read":
        result = findOrder(action.order_id);
        break;
      case "topup_select": {
        const order = findOrder(action.order_id);
        journal = {
          currency: order.payment_currency,
          amount: order.payment_amount,
          quoteId: null,
          tosRevision,
          orderId: order.order_id,
          expectedRevision: null,
        };
        result = { kind: "topup_recovery", journal, candidates: [] };
        break;
      }
      case "topup_open": {
        const order = findOrder(action.order_id);
        if (!order.checkout_url)
          throw Error("Preview order is no longer payable");
        window.open(order.checkout_url, "_blank", "noopener,noreferrer");
        result = order;
        break;
      }
      case "topup_list":
        if (orderState === "list-unavailable")
          throw Error("Preview order list unavailable");
        result = {
          kind: "topup_list",
          items: [...orders.values()]
            .map(({ order, createdAt }) => ({
              order: findOrder(order.order_id),
              createdAt,
            }))
            .filter(
              ({ order }) =>
                !["expired", "cancelled", "credited"].includes(order.state),
            )
            .sort((a, b) => b.createdAt.localeCompare(a.createdAt))
            .map(({ order, createdAt }) => ({
              id: order.order_id,
              state: order.state,
              revision: order.revision,
              paymentAmount: order.payment_amount,
              paymentCurrency: order.payment_currency,
              createdAt,
            })),
          next_cursor: null,
        };
        break;
      case "topup_leave":
        if (journal?.orderId !== action.order_id)
          throw Error("Preview order changed");
        journal = null;
        result = { kind: "topup_recovery", journal, candidates: [] };
        break;
      case "topup_forget":
        journal = null;
        result = { kind: "topup_recovery", journal, candidates: [] };
        break;
      default:
        throw Error("Unavailable in the checkout preview");
    }
    return { customer_id, request_id, result };
  };
  return { customerId, support };
}
