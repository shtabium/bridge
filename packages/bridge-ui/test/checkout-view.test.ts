import test from "node:test";
import assert from "node:assert/strict";
import {
  Window,
  type HTMLElement,
  type HTMLButtonElement,
  type HTMLInputElement,
  type HTMLLabelElement,
} from "happy-dom";
import { HostedCheckout, exactCheckoutCents } from "../src/checkout.js";
import { mountCheckoutView } from "../src/checkout-view.js";
import { checkoutStyles } from "../src/checkout-styles.js";
import { MOCK_CONTEXT } from "../src/development.js";
import type {
  BridgeClient,
  SupportResult,
  CheckoutJournalView,
} from "../../bridge-contracts/src/index.js";
const tick = () => new Promise((resolve) => setTimeout(resolve, 15));
function setup(
  initial?: string,
  expires = Date.now() + 900000,
  recovered = false,
  expireOrderOnce = false,
  beta = false,
  custom?: { paid: string; credited: string; bonus: string },
) {
  const w = new Window();
  w.document.body.innerHTML =
    '<div class="overlay"><div class="dialog"></div><div class="view-navigation"></div></div>';
  const box = w.document.querySelector<HTMLElement>(".dialog")!;
  let journal: CheckoutJournalView | null = initial
    ? {
        currency: "USD",
        amount: "20.00",
        quoteId: "quote-original",
        tosRevision: "terms-1",
        orderId: "order-original",
        expectedRevision: 1,
      }
    : null;
  let state = initial ?? "awaiting_payment";
  let attempt = !!initial && !recovered;
  let attemptState = "open";
  let checkoutReady = true;
  let fail = "";
  let holdRead = false;
  const calls: string[] = [];
  let edits = 0,
    credits = 0,
    done = 0;
  const paid = custom?.paid ?? "20.00";
  const credited = custom?.credited ?? "21.000000000000000001";
  const order = (): Extract<SupportResult, { kind: "topup_attempt" }> => ({
    kind: "topup_attempt",
    operation_id: null,
    attempt_state: attempt ? attemptState : null,
    order_id: "order-original",
    attempt_id: attempt ? "attempt-original" : null,
    state,
    checkout_url:
      attempt && checkoutReady
        ? "https://pay.shtabium.com/checkout/secret"
        : null,
    revision: 1,
    paid_usd: "20",
    credit_usd: credited,
    payment_currency: "USD",
    payment_amount: paid,
    expires_at: new Date(expires).toISOString(),
  });
  const client = {
    support: async (
      request: Parameters<NonNullable<BridgeClient["support"]>>[0],
    ) => {
      const action = request.action;
      calls.push(action.action);
      if (fail === action.action) throw Error("Connection lost");
      let result: SupportResult;
      switch (action.action) {
        case "topup_recovery":
          result = {
            kind: "topup_recovery",
            journal,
            candidates:
              recovered && !journal
                ? [
                    {
                      id: "order-original",
                      state,
                      revision: 1,
                      createdAt: new Date().toISOString(),
                      paymentCurrency: "USD",
                      paymentAmount: "20.00",
                    },
                  ]
                : [],
          };
          break;
        case "topup_select":
          journal = {
            currency: "USD",
            amount: "20.00",
            quoteId: null,
            tosRevision: "recovered",
            orderId: "order-original",
            expectedRevision: null,
          };
          result = { kind: "topup_recovery", journal, candidates: [] };
          break;
        case "topup_policy":
          result = {
            kind: "topup_policy",
            usd_enabled: !beta,
            ...(beta ? { beta_payment_enabled: true } : {}),
            rub_enabled: false,
            tos_revision: "terms-1",
            tos_url: "https://shtabium.com/terms",
            checkout_origin: "https://pay.shtabium.com",
            min_paid_usd: "1",
            max_paid_usd: "1000",
          };
          break;
        case "topup_quote":
          assert.equal(action.beta_payment === true, beta);
          journal = {
            currency: "USD",
            amount: action.amount,
            ...(beta ? { betaPayment: true } : {}),
            quoteId: "quote-original",
            tosRevision: null,
            orderId: null,
            expectedRevision: null,
          };
          result = {
            kind: "topup_quote",
            operation_id: "quote-op",
            quote_id: "quote-original",
            paid_usd: custom?.paid ?? "20",
            credit_usd: credited,
            bonus_usd: custom?.bonus,
            payment_currency: "USD",
            payment_amount: paid,
            ...(beta ? { beta_payment: true } : {}),
            expires_at: new Date(expires).toISOString(),
            policy_revision: "policy-1",
            tos_revision: "terms-1",
          };
          break;
        case "topup_order":
          journal!.tosRevision = action.tos_revision;
          if (expireOrderOnce) {
            expireOrderOnce = false;
            throw Error("Core rejected this order (Core code: quote_expired).");
          }
          journal!.orderId = "order-original";
          result = {
            kind: "topup_order",
            operation_id: "order-op",
            order_id: "order-original",
          };
          break;
        case "topup_attempt":
          attempt = true;
          if (beta) state = "awaiting_payment";
          result = order();
          break;
        case "topup_read":
          if (holdRead) await new Promise(() => {});
          result = order();
          break;
        case "topup_open":
          result = order();
          break;
        case "topup_forget":
          journal = null;
          result = { kind: "topup_recovery", journal: null, candidates: [] };
          break;
        default:
          throw Error("Unexpected action");
      }
      return {
        api_version: 1,
        customer_id: request.customer_id,
        request_id: request.request_id,
        result,
      };
    },
  } as unknown as BridgeClient;
  const checkout = new HostedCheckout(
    client,
    MOCK_CONTEXT,
    "customer",
    "USD",
    undefined,
    () => box.isConnected,
  );
  const cleanup = mountCheckoutView({
    box: box as unknown as globalThis.HTMLElement,
    checkout,
    amount: paid,
    active: () => box.isConnected,
    edit: () => edits++,
    done: () => done++,
    support: () => {},
    credited: () => credits++,
  });
  const primary = () =>
    w.document.querySelector<HTMLButtonElement>(".checkout-primary")!;
  return {
    w,
    box,
    checkout,
    calls,
    primary,
    setState: (value: string) => {
      state = value;
    },
    setPayment: (status: string, ready: boolean) => {
      attemptState = status;
      checkoutReady = ready;
    },
    setFail: (value: string) => {
      fail = value;
    },
    setHold: (value: boolean) => {
      holdRead = value;
    },
    counts: () => ({ edits, credits, done }),
    cleanup: () => {
      cleanup.dispose();
      w.happyDOM.abort();
    },
  };
}

test("checkout reviews exact server amounts once, requires consent, opens original invoice and refreshes confirmed credit", async () => {
  const x = setup();
  try {
    await tick();
    assert.equal(x.box.querySelectorAll("input[type=text]").length, 0);
    assert.match(
      x.box.querySelector(".checkout-summary")!.textContent!,
      /21.000000000000000001 USD/,
    );
    assert.equal(x.primary().disabled, true);
    const consent = x.box.querySelector<HTMLInputElement>(
      "input[type=checkbox]",
    )!;
    consent.checked = true;
    consent.dispatchEvent(new x.w.Event("change"));
    assert.equal(x.primary().disabled, false);
    x.primary().click();
    await tick();
    assert.equal(x.calls.filter((v) => v === "topup_order").length, 1);
    assert.equal(x.calls.filter((v) => v === "topup_attempt").length, 1);
    assert.equal(x.calls.filter((v) => v === "topup_open").length, 1);
    assert.match(
      x.box.querySelector(".checkout-summary")!.textContent!,
      /Top-up amount20.00 USD/,
    );
    assert.equal(x.box.querySelector(".checkout-networks"), null);
    x.setState("credit_pending");
    x.box
      .querySelector<HTMLButtonElement>(
        ".checkout-secondary button:nth-child(2)",
      )!
      .click();
    await tick();
    assert.match(x.box.textContent!, /Payment received/);
    assert.equal(x.calls.filter((v) => v === "topup_order").length, 1);
    x.setState("credited");
    x.primary().click();
    await tick();
    assert.match(x.box.textContent!, /balance has been topped up/);
    assert.equal(x.counts().credits, 1);
    x.primary().click();
    assert.equal(x.counts().done, 1);
  } finally {
    x.cleanup();
  }
});

test("checkout shows exact custom quote bonuses and hides a zero bonus", async () => {
  for (const [paid, credited, bonus] of [
    ["2.99", "2.99", "0"],
    ["3.00", "3.06", "0.06"],
    ["3.01", "3.0702", "0.0602"],
  ]) {
    const x = setup(undefined, undefined, false, false, false, {
      paid: paid!,
      credited: credited!,
      bonus: bonus!,
    });
    try {
      await tick();
      const line = x.box.querySelector<HTMLElement>(".checkout-bonus")!;
      assert.equal(line.hidden, bonus === "0");
      if (bonus !== "0")
        assert.equal(line.textContent, `Includes $${bonus} bonus`);
      assert.ok(
        x.box
          .querySelector(".checkout-summary")!
          .textContent!.includes(`${credited} USD`),
      );
      assert.equal(x.calls.includes("topup_order"), false);
      assert.equal(
        x.box.querySelector<HTMLElement>(".checkout-expiry")!.hidden,
        true,
      );
    } finally {
      x.cleanup();
    }
  }
});

test("credit calculation stays under the payment amount beside the credit and bonus column", async () => {
  const x = setup();
  try {
    const summary = x.box.querySelector<HTMLElement>(".checkout-summary")!;
    const paymentColumn = summary.children[0] as HTMLElement;
    const creditColumn = summary.children[1] as HTMLElement;
    const calculating = summary.querySelector<HTMLElement>(
      ".checkout-payment-status-slot",
    )!;
    assert.equal(calculating.parentElement, paymentColumn);
    assert.equal(paymentColumn.lastElementChild, calculating);
    assert.equal(
      creditColumn.querySelector(".checkout-bonus-slot")?.parentElement,
      creditColumn,
    );
    assert.match(calculating.textContent!, /Calculating credit and bonus/);
    assert.equal(
      x.box.querySelector<HTMLElement>(".checkout-expiry")!.textContent,
      "",
    );
    await tick();
    assert.equal(calculating.hidden, true);
    assert.equal(calculating.parentElement?.hidden, false);
    assert.match(
      checkoutStyles,
      /\.checkout-summary\[data-inline\] \.checkout-payment-status-slot\{height:18px;min-height:18px;max-height:18px;overflow:hidden/,
    );
    assert.match(
      checkoutStyles,
      /\.checkout-bonus-calculating\{display:block;max-width:100%;overflow:hidden;[^}]*white-space:nowrap/,
    );
  } finally {
    x.cleanup();
  }
});

test("changing an unpaid quote requires an explicit confirmation", async () => {
  const x = setup();
  try {
    await tick();
    const change = x.box.querySelector<HTMLButtonElement>(
      ".checkout-secondary button",
    )!;
    change.click();
    const confirmation = x.box.querySelector<HTMLElement>(
      ".checkout-change-confirmation",
    )!;
    assert.equal(confirmation.hidden, false);
    assert.match(confirmation.textContent!, /unpaid quote/);
    confirmation
      .querySelector<HTMLButtonElement>(".checkout-confirm-cancel")!
      .click();
    assert.equal(confirmation.hidden, true);
    assert.equal(x.counts().edits, 0);
    change.click();
    confirmation
      .querySelector<HTMLButtonElement>(".checkout-confirm-primary")!
      .click();
    await tick();
    assert.equal(x.counts().edits, 1);
    assert.equal(x.calls.filter((call) => call === "topup_forget").length, 1);
  } finally {
    x.cleanup();
  }
});

test("a promoted beta quote opens the normal Pay page and waits for Core settlement", async () => {
  const x = setup(undefined, undefined, false, false, true, {
    paid: "25.50",
    credited: "30.60",
    bonus: "5.10",
  });
  try {
    await tick();
    assert.equal(x.primary().textContent, "Continue to payment");
    assert.match(
      x.box.querySelector(".checkout-summary")!.textContent!,
      /25\.50 USD/,
    );
    assert.match(
      x.box.querySelector(".checkout-summary")!.textContent!,
      /30\.60 USD/,
    );
    assert.equal(x.primary().disabled, true);
    const consent = x.box.querySelector<HTMLInputElement>(
      "input[type=checkbox]",
    )!;
    consent.checked = true;
    consent.dispatchEvent(new x.w.Event("change"));
    x.primary().click();
    await tick();
    assert.equal(x.calls.filter((call) => call === "topup_attempt").length, 1);
    assert.equal(x.calls.filter((call) => call === "topup_open").length, 1);
    assert.equal(x.counts().credits, 0);
    assert.match(x.box.textContent!, /Ready to pay/);
  } finally {
    x.cleanup();
  }
});

test("a beta amount outside the Core USD range does not request a quote", async () => {
  const x = setup(undefined, undefined, false, false, true, {
    paid: "1000.01",
    credited: "1000.01",
    bonus: "0",
  });
  try {
    await tick();
    assert.equal(x.calls.includes("topup_quote"), false);
    assert.ok(x.box.textContent!.includes("between $1 and $1000"));
  } finally {
    x.cleanup();
  }
});

test("closed-beta custom input preserves cents without JavaScript floating-point conversion", () => {
  assert.equal(
    exactCheckoutCents("99999999999999999999.99"),
    "99999999999999999999.99",
  );
  assert.equal(exactCheckoutCents(".5"), "0.50");
  assert.equal(exactCheckoutCents("0.00"), undefined);
  assert.equal(exactCheckoutCents("2.001"), undefined);
});

test("checking payment offers a manual browser action that opens the invoice once ready", async () => {
  const x = setup("awaiting_payment");
  x.setPayment("creating", false);
  try {
    await tick();
    assert.match(x.box.textContent!, /Waiting for payment link/);
    assert.match(x.box.textContent!, /link is not ready/);
    const open = x.box.querySelector<HTMLButtonElement>(
      ".checkout-secondary button:nth-child(3)",
    )!;
    assert.equal(open.hidden, false);
    open.click();
    await tick();
    assert.equal(x.calls.filter((action) => action === "topup_open").length, 0);
    x.setPayment("open", true);
    open.click();
    await tick();
    assert.equal(x.calls.filter((action) => action === "topup_open").length, 1);
    assert.match(x.primary().textContent!, /Open payment page/);
    x.primary().click();
    await tick();
    assert.equal(x.calls.filter((action) => action === "topup_open").length, 2);
  } finally {
    x.cleanup();
  }
});

test("unknown invoice result shows uncertainty while checking the original order", async () => {
  const x = setup("invoice_pending");
  x.setPayment("unknown", false);
  try {
    await tick();
    assert.match(x.box.textContent!, /Payment link is unavailable/);
    assert.match(x.box.textContent!, /original order/);
    assert.match(x.primary().textContent!, /Check status/);
    x.primary().click();
    await tick();
    assert.equal(x.calls.filter((action) => action === "topup_open").length, 0);
  } finally {
    x.cleanup();
  }
});

test("a payment page becoming ready on status refresh opens automatically once", async () => {
  const x = setup("awaiting_payment");
  x.setPayment("creating", false);
  try {
    await tick();
    x.setPayment("open", true);
    x.primary().click();
    await tick();
    assert.equal(x.calls.filter((action) => action === "topup_open").length, 1);
    x.box
      .querySelector<HTMLButtonElement>(
        ".checkout-secondary button:nth-child(2)",
      )!
      .click();
    await tick();
    assert.equal(x.calls.filter((action) => action === "topup_open").length, 1);
  } finally {
    x.cleanup();
  }
});

test("automatic browser failure keeps manual opening available", async () => {
  const x = setup("awaiting_payment");
  x.setFail("topup_open");
  try {
    await tick();
    assert.equal(x.calls.filter((action) => action === "topup_open").length, 1);
    assert.match(x.primary().textContent!, /Open payment page/);
    x.setFail("");
    x.primary().click();
    await tick();
    assert.equal(x.calls.filter((action) => action === "topup_open").length, 2);
  } finally {
    x.cleanup();
  }
});

test("expired quote before order acceptance automatically starts a new review", async () => {
  const x = setup(undefined, Date.now() + 900000, false, true);
  try {
    await tick();
    const consent = x.box.querySelector<HTMLInputElement>(
      "input[type=checkbox]",
    )!;
    consent.checked = true;
    consent.dispatchEvent(new x.w.Event("change"));
    x.primary().click();
    await tick();
    assert.equal(
      x.calls.filter((action) => action === "topup_forget").length,
      1,
    );
    assert.equal(
      x.calls.filter((action) => action === "topup_quote").length,
      2,
    );
    assert.equal(
      x.calls.filter((action) => action === "topup_attempt").length,
      0,
    );
    assert.equal(x.checkout.journal?.orderId, undefined);
    assert.equal(x.primary().disabled, true);
  } finally {
    x.cleanup();
  }
});

test("expired quote replaces the payment action and cannot create an order", async () => {
  const x = setup(undefined, Date.now() - 1000);
  try {
    await tick();
    assert.match(x.primary().textContent!, /Refresh terms/);
    assert.equal(
      x.box.querySelector<HTMLLabelElement>(".checkout-consent")!.hidden,
      true,
    );
    assert.equal(x.calls.includes("topup_order"), false);
    x.primary().click();
    await tick();
    assert.equal(x.calls.filter((v) => v === "topup_forget").length, 1);
    assert.equal(x.calls.includes("topup_order"), false);
  } finally {
    x.cleanup();
  }
});

test("a displayed quote expiring while consent is checked removes the payment action", async () => {
  const x = setup();
  try {
    await tick();
    const consent = x.box.querySelector<HTMLInputElement>(
      "input[type=checkbox]",
    )!;
    consent.checked = true;
    consent.dispatchEvent(new x.w.Event("change"));
    assert.equal(x.primary().disabled, false);
    x.checkout.quote!.expires_at = new Date(Date.now() - 1000).toISOString();
    await new Promise((resolve) => setTimeout(resolve, 1100));
    assert.match(x.primary().textContent!, /Refresh terms/);
    assert.equal((consent.closest("label") as HTMLLabelElement).hidden, true);
    x.primary().click();
    await tick();
    assert.equal(x.calls.includes("topup_order"), false);
  } finally {
    x.cleanup();
  }
});

test("unknown read offers reconciliation of the same order and never another payment", async () => {
  const x = setup("credit_pending");
  try {
    await tick();
    x.setFail("topup_read");
    x.primary().click();
    await tick();
    assert.match(x.primary().textContent!, /Check again/);
    assert.match(x.box.textContent!, /Don’t pay again/);
    x.setFail("");
    x.primary().click();
    await tick();
    assert.match(x.box.textContent!, /Payment received/);
    assert.equal(x.calls.includes("topup_order"), false);
    assert.equal(x.calls.includes("topup_attempt"), false);
  } finally {
    x.cleanup();
  }
});

test("expired and cancelled orders provide a new top-up while review remains support-only", async () => {
  for (const state of ["expired", "cancelled", "needs_review"]) {
    const x = setup(state);
    try {
      await tick();
      if (state === "needs_review") {
        assert.equal(x.primary().textContent, "Support");
        assert.equal(
          x.box.querySelector<HTMLButtonElement>(".checkout-secondary button")!
            .hidden,
          true,
        );
      } else {
        assert.match(x.primary().textContent!, /new top-up/);
        x.primary().click();
        await tick();
        assert.equal(x.counts().edits, 1);
      }
      assert.equal(x.calls.includes("topup_attempt"), false);
    } finally {
      x.cleanup();
    }
  }
});

test("a recovered accepted order without an invoice resumes its original attempt", async () => {
  const x = setup(undefined, Date.now() + 900000, true);
  try {
    await tick();
    assert.match(x.box.textContent!, /Continue an earlier payment/);
    assert.match(x.box.textContent!, /20\.00 USD/);
    assert.equal(x.calls.includes("topup_select"), false);
    assert.equal(x.calls.includes("topup_attempt"), false);
    x.box.querySelector<HTMLButtonElement>(".checkout-recovery-item")!.click();
    await tick();
    assert.equal(x.calls.filter((v) => v === "topup_attempt").length, 1);
    assert.equal(x.calls.includes("topup_quote"), false);
    assert.equal(x.calls.includes("topup_order"), false);
    assert.equal(x.calls.filter((v) => v === "topup_open").length, 1);
    assert.match(x.primary().textContent!, /Open payment page/);
    x.primary().click();
    await tick();
    assert.equal(x.calls.filter((v) => v === "topup_attempt").length, 1);
    assert.equal(x.calls.filter((v) => v === "topup_open").length, 2);
  } finally {
    x.cleanup();
  }
});

test("checkout cleanup removes actions and stops polling even during an unresolved read", async () => {
  const x = setup("awaiting_payment");
  await tick();
  x.setHold(true);
  x.box
    .querySelector<HTMLButtonElement>(
      ".checkout-secondary button:nth-child(2)",
    )!
    .click();
  await tick();
  const count = x.calls.length;
  x.cleanup();
  assert.equal(x.primary(), null);
  await tick();
  assert.equal(x.calls.length, count);
});
