import test from "node:test";
import assert from "node:assert/strict";
import { HostedCheckout, decimalAtoms, checkoutUrl } from "../src/checkout.js";
import type {
  BridgeClient,
  SupportRequest,
  SupportResult,
} from "../../bridge-contracts/src/index.js";
import { MOCK_CONTEXT } from "../src/development.js";

const customer = "11111111-1111-4111-8111-111111111111";
const quoteId = "22222222-2222-4222-8222-222222222222";
const orderId = "33333333-3333-4333-8333-333333333333";
const op = "44444444-4444-4444-8444-444444444444";
const policy: SupportResult = {
  kind: "topup_policy",
  rub_enabled: true,
  usd_enabled: true,
  tos_revision: "2026-10",
  tos_url: "https://shtabium.com/terms",
  checkout_origin: "https://pay.shtabium.com",
  min_paid_usd: "2",
  max_paid_usd: "100000",
};
const quote: Extract<SupportResult, { kind: "topup_quote" }> = {
  kind: "topup_quote",
  operation_id: op,
  quote_id: quoteId,
  paid_usd: "20",
  credit_usd: "20",
  payment_currency: "USD",
  payment_amount: "20.00",
  expires_at: new Date(Date.now() + 900000).toISOString(),
  policy_revision: "policy-1",
  tos_revision: "2026-10",
};
const order = (
  attempt = false,
): Extract<SupportResult, { kind: "topup_attempt" }> => ({
  kind: "topup_attempt",
  operation_id: null,
  order_id: orderId,
  attempt_id: attempt ? op : null,
  attempt_state: attempt ? "unknown" : null,
  state: "awaiting_payment",
  checkout_url: null,
  revision: 7,
  paid_usd: "20",
  credit_usd: "20",
  payment_currency: "USD",
  payment_amount: "20.00",
  expires_at: quote.expires_at,
});
type Journal = NonNullable<
  Extract<SupportResult, { kind: "topup_recovery" }>["journal"]
>;
function setup(
  handler?: (
    request: SupportRequest,
    normal: (request: SupportRequest) => Promise<SupportResult>,
  ) => Promise<SupportResult>,
) {
  const calls: SupportRequest[] = [];
  const data = new Map<string, string>();
  let journal: Journal | null = null;
  let attempt = false;
  let active = true;
  const storage = {
    getItem: (key: string) => data.get(key) ?? null,
    setItem: (_key: string, _value: string) => {
      throw Error("renderer must not write checkout storage");
    },
    removeItem: (key: string) => {
      data.delete(key);
    },
  };
  async function normal(request: SupportRequest): Promise<SupportResult> {
    const action = request.action;
    switch (action.action) {
      case "topup_recovery":
        if (!journal && action.legacy) {
          try {
            const old = JSON.parse(action.legacy);
            if (
              old.version === 1 &&
              old.customerId === request.customer_id &&
              old.currency === action.currency &&
              old.quoteRequest
            )
              journal = {
                currency: old.currency,
                amount: old.amount,
                quoteId: old.quoteId ?? null,
                tosRevision: old.tosRevision ?? null,
                orderId: old.orderId ?? null,
                expectedRevision: old.expectedRevision ?? null,
              };
          } catch {
            /* Core list is authoritative when old storage is damaged. */
          }
        }
        return { kind: "topup_recovery", journal, candidates: [] };
      case "topup_policy":
        return policy;
      case "topup_quote":
        if (
          journal &&
          (journal.amount !== action.amount ||
            journal.currency !== action.currency)
        )
          throw Error("original checkout amount changed");
        journal ??= {
          currency: action.currency,
          amount: action.amount,
          quoteId: null,
          tosRevision: null,
          orderId: null,
          expectedRevision: null,
        };
        journal.quoteId = quoteId;
        return {
          ...quote,
          payment_currency: action.currency,
          payment_amount: action.amount,
        };
      case "topup_order":
        assert(journal);
        journal.tosRevision = action.tos_revision;
        journal.orderId = orderId;
        return { kind: "topup_order", operation_id: op, order_id: orderId };
      case "topup_attempt":
        assert(journal);
        journal.expectedRevision = action.expected_revision;
        attempt = true;
        return order(true);
      case "topup_read":
        return order(attempt);
      case "topup_forget":
        journal = null;
        return { kind: "topup_recovery", journal: null, candidates: [] };
      default:
        throw Error("Unexpected request");
    }
  }
  const client = {
    support: async (request: SupportRequest) => {
      calls.push(structuredClone(request));
      const result = handler
        ? await handler(request, normal)
        : await normal(request);
      return {
        customer_id: request.customer_id,
        request_id: request.request_id,
        result,
      };
    },
  } as BridgeClient;
  const make = (
    id = customer,
    currency: "RUB" | "USD" = "USD",
    store: typeof storage | undefined = storage,
  ) =>
    new HostedCheckout(client, MOCK_CONTEXT, id, currency, store, () => active);
  return {
    calls,
    data,
    storage,
    make,
    normal,
    journal: () => journal,
    deactivate: () => {
      active = false;
    },
  };
}

test("lost quote and order replies recover from helper journal without renderer writes", async () => {
  let loseQuote = true,
    loseOrder = true;
  const x = setup(async (request, normal) => {
    const result = await normal(request);
    if (request.action.action === "topup_quote" && loseQuote) {
      loseQuote = false;
      throw Error("lost quote reply");
    }
    if (request.action.action === "topup_order" && loseOrder) {
      loseOrder = false;
      throw Error("lost order reply");
    }
    return result;
  });
  let checkout = x.make();
  await assert.rejects(checkout.getQuote("20.00"), /lost quote/);
  checkout = x.make();
  await checkout.getQuote("99.00");
  assert.equal(checkout.journal?.amount, "20.00");
  await assert.rejects(checkout.pay(true), /lost order/);
  checkout = x.make();
  await checkout.initialize();
  const paid = await checkout.pay(false);
  assert.equal(paid.attempt_id, op);
  assert.equal(
    x.calls.filter((c) => c.action.action === "topup_attempt").length,
    1,
  );
  assert.equal(x.data.size, 0);
});

test("opening an attempt reads a newly accepted order only once", async () => {
  const x = setup();
  const checkout = x.make();
  await checkout.getQuote("20.00");
  const start = x.calls.length;
  await checkout.pay(true);
  assert.deepEqual(
    x.calls.slice(start).map(({ action }) => action.action),
    ["topup_order", "topup_read", "topup_attempt"],
  );
});

test("definitively expired order releases its journal and permits a fresh quote", async () => {
  let expired = true;
  const x = setup(async (request, normal) => {
    if (request.action.action === "topup_order" && expired) {
      expired = false;
      throw Error("Core rejected this order (Core code: quote_expired).");
    }
    return normal(request);
  });
  const checkout = x.make();
  await checkout.getQuote("20.00");
  await assert.rejects(checkout.pay(true), /quote_expired/);
  assert.equal(checkout.journal, undefined);
  assert.equal(
    x.calls.filter((request) => request.action.action === "topup_forget")
      .length,
    1,
  );
  const fresh = x.make();
  await fresh.getQuote("30.00");
  assert.equal(fresh.journal?.amount, "30.00");
});

test("an uncertain order error keeps the original journal", async () => {
  const x = setup(async (request, normal) => {
    if (request.action.action === "topup_order") throw Error("Connection lost");
    return normal(request);
  });
  const checkout = x.make();
  await checkout.getQuote("20.00");
  await assert.rejects(checkout.pay(true), /Connection lost/);
  assert.equal(checkout.journal?.quoteId, quoteId);
  assert.equal(checkout.journal?.tosRevision, "2026-10");
  assert.equal(
    x.calls.filter((request) => request.action.action === "topup_forget")
      .length,
    0,
  );
});

test("unavailable or malformed localStorage reconciles with Core before quote", async () => {
  const x = setup();
  x.storage.getItem = () => {
    throw Error("storage unavailable");
  };
  const checkout = x.make();
  await checkout.getQuote("20.00");
  assert.equal(x.calls[0]?.action.action, "topup_recovery");
  assert.equal(
    x.calls.find((c) => c.action.action === "topup_quote")?.action.action,
    "topup_quote",
  );
  const y = setup();
  const broken = y.make();
  y.data.set(broken.storageKey, "{invalid");
  await broken.getQuote("20.00");
  assert.equal(y.data.get(broken.storageKey), "{invalid");
});

test("a readable old journal imports once and removes only the readable copy", async () => {
  const x = setup();
  const checkout = x.make();
  x.data.set(
    checkout.storageKey,
    JSON.stringify({
      version: 1,
      customerId: customer,
      currency: "USD",
      amount: "20.00",
      quoteRequest: "topup-quote-123456789012345678901234",
      orderRequest: "topup-order-123456789012345678901234",
      attemptRequest: "topup-attempt-123456789012345678901234",
      quoteId,
    }),
  );
  await checkout.initialize();
  assert.equal(checkout.journal?.quoteId, quoteId);
  assert.equal(x.data.size, 0);
});

test("a parseable but incomplete old journal stays available for review", async () => {
  const x = setup();
  const checkout = x.make();
  const incomplete = JSON.stringify({
    version: 1,
    customerId: customer,
    currency: "USD",
    amount: "20.00",
    quoteRequest: "topup-quote-123456789012345678901234",
  });
  x.data.set(checkout.storageKey, incomplete);
  await checkout.initialize();
  assert.equal(x.data.get(checkout.storageKey), incomplete);
});

test("active orders across pages remain selectable while a new quote is available", async () => {
  const original = {
    id: orderId,
    state: "awaiting_payment",
    revision: 7,
    createdAt: "2026-11-08T12:00:00Z",
    paymentCurrency: "USD",
    paymentAmount: "20.00",
  };
  const older = {
    id: op,
    state: "credit_pending",
    revision: 8,
    createdAt: "2026-11-07T12:00:00Z",
    paymentCurrency: "RUB",
    paymentAmount: "500.00",
  };
  const x = setup(async (request, normal) => {
    if (request.action.action === "topup_list")
      return request.action.cursor
        ? { kind: "topup_list", items: [older], next_cursor: null }
        : { kind: "topup_list", items: [original], next_cursor: orderId };
    if (request.action.action === "topup_select")
      return {
        kind: "topup_recovery",
        journal: {
          currency: "USD",
          amount: "20.00",
          quoteId: null,
          tosRevision: "recovered",
          orderId,
          expectedRevision: null,
        },
        candidates: [],
      };
    if (request.action.action === "topup_leave") {
      assert.equal(request.action.order_id, orderId);
      return { kind: "topup_recovery", journal: null, candidates: [] };
    }
    return normal(request);
  });
  const checkout = x.make();
  assert.deepEqual(await checkout.listActiveOrders(), [original, older]);
  await checkout.initialize();
  const selected = await checkout.select(orderId);
  assert.equal(selected.order_id, orderId);
  await checkout.leaveOrder();
  assert.equal(checkout.journal, undefined);
  assert.equal((await checkout.getQuote("20.00")).payment_amount, "20.00");
});

test("Core unavailability blocks new payment, while account changes suppress follow-up", async () => {
  const x = setup(async (request, normal) => {
    if (request.action.action === "topup_recovery")
      throw Error("Core recovery unavailable");
    return normal(request);
  });
  await assert.rejects(x.make().getQuote("20.00"), /recovery unavailable/);
  assert.equal(
    x.calls.filter((c) => c.action.action === "topup_quote").length,
    0,
  );
  const y = setup(async (request, normal) => {
    const result = await normal(request);
    if (request.action.action === "topup_order") y.deactivate();
    return result;
  });
  const checkout = y.make();
  await checkout.getQuote("20.00");
  await assert.rejects(checkout.pay(true), /context changed/);
  assert.equal(
    y.calls.filter((c) => c.action.action === "topup_attempt").length,
    0,
  );
});

test("RUB quote preserves exact price and locked credit", async () => {
  const x = setup(async (request, normal) => {
    const result = await normal(request);
    if (
      request.action.action === "topup_quote" &&
      result.kind === "topup_quote"
    )
      return { ...result, paid_usd: "6.25", credit_usd: "6.25" };
    return result;
  });
  const checkout = x.make(customer, "RUB");
  const result = await checkout.getQuote("500.00");
  assert.equal(result.payment_amount, "500.00");
  assert.equal(result.credit_usd, "6.25");
});

test("money stays exact and links require HTTPS and the configured origin", () => {
  assert.equal(decimalAtoms("100000.01"), 100000010000000000000000n);
  for (const invalid of [
    "1e2",
    "2.2.2",
    ".2",
    "-2",
    "02",
    "2.0000000000000000001",
  ])
    assert.throws(() => decimalAtoms(invalid));
  for (const url of [
    "javascript:alert(1)",
    "http://pay.shtabium.com",
    "https://pay.shtabium.com.evil.com",
    "https://user:pass@pay.shtabium.com",
  ])
    assert.throws(() => checkoutUrl(url, "https://pay.shtabium.com"));
});

test("new checkout requires a confirmed empty journal after another window advanced it", async () => {
  const x = setup(async (request, normal) => {
    if (request.action.action === "topup_forget") {
      const recovered = await normal({
        ...request,
        action: { action: "topup_recovery", currency: "USD", legacy: null },
      });
      return recovered;
    }
    return normal(request);
  });
  const checkout = x.make();
  await checkout.getQuote("20.00");
  await assert.rejects(checkout.startAnother(), /Resolve the current payment/);
  assert.equal(checkout.journal?.quoteId, quoteId);
});

test("top-up history appends validated server pages without deriving payment data", async () => {
  const pages: SupportResult[] = [
    {
      kind: "topup_history",
      items: [
        {
          id: "55555555-5555-4555-8555-555555555555",
          source: "paid_topup",
          amountUsd: "19.75",
          state: "applied",
          createdAt: "2026-11-19T10:00:00.000Z",
          receiptId: "receipt-1",
          appliedAt: "2026-11-19T10:00:02.000Z",
          payment: {
            currency: "RUB",
            amount: "1250.00",
            orderState: "credited",
            orderCreatedAt: "2026-11-19T09:59:00.000Z",
          },
        },
      ],
      next_cursor: "66666666-6666-4666-8666-666666666666",
    },
    {
      kind: "topup_history",
      items: [
        {
          id: "77777777-7777-4777-8777-777777777777",
          source: "beta_credit",
          amountUsd: "5.00",
          state: "applied",
          createdAt: "2026-11-18T10:00:00.000Z",
          receiptId: null,
          appliedAt: null,
          payment: null,
        },
      ],
      next_cursor: null,
    },
  ];
  const x = setup(async (request, normal) =>
    request.action.action === "topup_history"
      ? pages.shift()!
      : normal(request),
  );
  const checkout = x.make();
  const first = await checkout.loadHistory();
  assert.equal(first.items[0]?.payment?.amount, "1250.00");
  assert.equal(checkout.historyCursor, "66666666-6666-4666-8666-666666666666");
  await checkout.loadHistory(checkout.historyCursor);
  assert.deepEqual(
    checkout.history.map((item) => item.id),
    [
      "55555555-5555-4555-8555-555555555555",
      "77777777-7777-4777-8777-777777777777",
    ],
  );
  assert.equal(checkout.history[0]?.payment?.currency, "RUB");
  assert.equal(checkout.history[1]?.payment, null);
  assert.deepEqual(
    x.calls
      .filter((call) => call.action.action === "topup_history")
      .map((call) =>
        call.action.action === "topup_history" ? call.action.after : null,
      ),
    [null, "66666666-6666-4666-8666-666666666666"],
  );
});
