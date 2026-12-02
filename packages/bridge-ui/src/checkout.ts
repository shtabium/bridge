import {
  t,
  bindText,
  withText,
  bindAttribute,
  bindProperty,
  bindMarkup,
  currentLocale,
} from "../../bridge-i18n/src/index.js";
import type {
  BridgeClient,
  Context,
  SupportAction,
  SupportResult,
  TopupAmountOption,
} from "../../bridge-contracts/src/index.js";

type Result<K extends SupportResult["kind"]> = Extract<
  SupportResult,
  { kind: K }
>;
type Journal = {
  currency: "RUB" | "USD";
  amount: string;
  betaPayment?: boolean;
  quoteId?: string;
  tosRevision?: string;
  orderId?: string;
  expectedRevision?: number;
};

export const defaultUsdTopupOptions: readonly TopupAmountOption[] = [
  ["3", "0.06", "3.06"],
  ["5", "0.10", "5.10"],
  ["10", "0.20", "10.20"],
  ["20", "0.40", "20.40"],
  ["50", "1.25", "51.25"],
  ["100", "2.50", "102.50"],
  ["200", "6", "206"],
  ["500", "25", "525"],
].map(([amountUsd, bonusUsd, creditUsd]) => ({
  amountUsd: amountUsd!,
  bonusUsd: bonusUsd!,
  creditUsd: creditUsd!,
}));

export function formatCheckoutAmount(value: string, showCents = false) {
  const [whole, fraction = ""] = value.split(".");
  const locale = currentLocale();
  const integer = new Intl.NumberFormat(locale).format(BigInt(whole!));
  const decimals = fraction.replace(/0+$/, "");
  if (!decimals && !showCents) return integer;
  const separator = locale === "en" || locale === "zh-Hans" ? "." : ",";
  return integer + separator + decimals.padEnd(2, "0");
}

export function decimalAtoms(value: string): bigint {
  if (!/^(0|[1-9][0-9]{0,19})(?:\.[0-9]{1,18})?$/.test(value))
    throw Error(
      t("message.enter.a.decimal.usd.amount.with.at.most.18.decimal.places"),
    );
  const [whole, fraction = ""] = value.split(".");
  return BigInt(whole) * 10n ** 18n + BigInt(fraction.padEnd(18, "0"));
}
export function exactCheckoutCents(value: string): string | undefined {
  if (!/^(?:[0-9]+(?:\.[0-9]{1,2})?|\.[0-9]{1,2})$/.test(value))
    return undefined;
  const [whole, fraction = ""] = value.split(".");
  const integer = whole!.replace(/^0+/, "") || "0";
  if (integer.length > 20 || (integer === "0" && !/[1-9]/.test(fraction)))
    return undefined;
  return `${integer}.${fraction.padEnd(2, "0")}`;
}
export function coreCheckoutError(error: unknown, code: string): boolean {
  return (
    error instanceof Error &&
    (error.message.includes(`(Core code: ${code})`) ||
      error.message.includes(`(Core code: ${code};`))
  );
}
export function checkoutUrl(value: string, origin?: string): string {
  const url = new URL(value);
  if (
    !(
      url.protocol === "https:" ||
      (url.protocol === "http:" &&
        ["localhost", "127.0.0.1"].includes(url.hostname))
    ) ||
    url.username ||
    url.password ||
    (origin && url.origin !== origin)
  )
    throw Error(t("message.untrusted.payment.destination"));
  return url.href;
}

/** Only operation identities/inputs persist; never checkout URLs, credentials or content. */
export class HostedCheckout {
  readonly storageKey: string;
  private initialized = false;
  journal?: Journal;
  candidates: Result<"topup_list">["items"] = [];
  history: Array<
    Extract<SupportResult, { kind: "topup_history" }>["items"][number]
  > = [];
  historyCursor: string | null = null;
  policy?: Result<"topup_policy">;
  quote?: Result<"topup_quote">;
  order?: Result<"topup_attempt">;
  constructor(
    private readonly client: Pick<BridgeClient, "support">,
    private readonly context: Context,
    readonly customerId: string,
    public currency: "RUB" | "USD",
    private readonly storage:
      | Pick<Storage, "getItem" | "setItem" | "removeItem">
      | undefined,
    private readonly active: () => boolean,
  ) {
    this.storageKey = `shtabium.bridge.checkout.v1.${context.installation_id}.${context.host_id}.${customerId}`;
  }
  async initialize() {
    let legacy: string | null = null;
    try {
      legacy = this.storage?.getItem(this.storageKey) ?? null;
    } catch {
      /* Core reconciliation is required below. */
    }
    const result = await this.request({
      action: "topup_recovery",
      currency: this.currency,
      legacy,
    });
    if (result.kind !== "topup_recovery")
      throw Error(t("message.checkout.is.unresolved"));
    if (legacy && result.journal) {
      try {
        const old = JSON.parse(legacy) as {
          version?: number;
          customerId?: string;
          currency?: string;
          amount?: string;
          quoteRequest?: string;
          orderRequest?: string;
          attemptRequest?: string;
          quoteId?: string;
          orderId?: string;
        };
        if (
          old.version === 1 &&
          old.customerId === this.customerId &&
          old.currency === result.journal.currency &&
          old.amount === result.journal.amount &&
          [old.quoteRequest, old.orderRequest, old.attemptRequest].every(
            (key) =>
              typeof key === "string" && /^[A-Za-z0-9_-]{22,128}$/.test(key),
          ) &&
          (old.quoteId ?? null) === result.journal.quoteId &&
          (old.orderId ?? null) === result.journal.orderId
        )
          this.storage?.removeItem(this.storageKey);
      } catch {
        /* Preserve a damaged legacy journal for review. */
      }
    }
    this.journal = result.journal
      ? {
          currency: result.journal.currency as "RUB" | "USD",
          amount: result.journal.amount,
          betaPayment: result.journal.betaPayment,
          quoteId: result.journal.quoteId ?? undefined,
          tosRevision: result.journal.tosRevision ?? undefined,
          orderId: result.journal.orderId ?? undefined,
          expectedRevision: result.journal.expectedRevision ?? undefined,
        }
      : undefined;
    if (this.journal) this.currency = this.journal.currency;
    this.candidates = result.candidates;
    this.initialized = true;
    return result;
  }
  async select(orderId: string) {
    const result = await this.request({
      action: "topup_select",
      order_id: orderId,
    });
    if (result.kind !== "topup_recovery" || !result.journal)
      throw Error(t("message.checkout.is.unresolved"));
    this.journal = {
      currency: result.journal.currency as "RUB" | "USD",
      amount: result.journal.amount,
      betaPayment: result.journal.betaPayment,
      quoteId: result.journal.quoteId ?? undefined,
      tosRevision: result.journal.tosRevision ?? undefined,
      orderId: result.journal.orderId ?? undefined,
      expectedRevision: result.journal.expectedRevision ?? undefined,
    };
    this.currency = this.journal.currency;
    this.candidates = [];
    return this.refresh();
  }
  private async request(
    action: SupportAction,
    requestId = `topup-read-${crypto.randomUUID()}`,
  ) {
    if (!this.active() || !this.client.support)
      throw Error(t("message.checkout.context.changed"));
    const reply = await this.client.support({
      api_version: 1,
      context: this.context,
      customer_id: this.customerId,
      request_id: requestId,
      action,
    });
    if (reply.customer_id !== this.customerId || reply.request_id !== requestId)
      throw Error(t("message.checkout.reply.identity.mismatch"));
    if (!this.active()) throw Error(t("message.checkout.context.changed"));
    return reply.result;
  }
  async loadPolicy() {
    const result = await this.request({ action: "topup_policy" });
    if (result.kind !== "topup_policy")
      throw Error(t("message.invalid.top.up.policy"));
    checkoutUrl(result.tos_url);
    checkoutUrl(result.checkout_origin);
    if (result.usd_enabled || result.beta_payment_enabled === true) {
      decimalAtoms(result.min_paid_usd!);
      decimalAtoms(result.max_paid_usd!);
    }
    this.policy = result;
    if (
      this.currency === "RUB"
        ? !result.rub_enabled
        : !result.usd_enabled && result.beta_payment_enabled !== true
    )
      throw Error(
        t("message.p0.top.ups.are.currently.unavailable", {
          p0: this.currency,
        }),
      );
    return result;
  }
  async loadHistory(after: string | null = null) {
    const result = await this.request({
      action: "topup_history",
      after,
    });
    if (result.kind !== "topup_history")
      throw Error(t("topup.historyUnavailable"));
    this.history = after ? [...this.history, ...result.items] : result.items;
    this.historyCursor = result.next_cursor;
    return result;
  }
  async getQuote(amount: string) {
    if (!this.initialized) await this.initialize();
    if (!this.policy) await this.loadPolicy();
    const policy = this.policy!;
    const beta = this.journal
      ? this.journal.betaPayment === true
      : this.currency === "USD" && policy.beta_payment_enabled === true;
    if (!this.journal) {
      const atoms = decimalAtoms(amount);
      if (
        (this.currency === "USD" &&
          atoms < decimalAtoms(policy.min_paid_usd!)) ||
        (this.currency === "USD" &&
          atoms > decimalAtoms(policy.max_paid_usd!)) ||
        atoms % 10n ** 16n !== 0n
      )
        throw Error(
          t("message.enter.an.exact.cent.amount.between.p0.and.p1", {
            p0: policy.min_paid_usd,
            p1: policy.max_paid_usd,
          }),
        );
    }
    const journal = this.journal ?? { currency: this.currency, amount };
    let result: SupportResult;
    try {
      result = await this.request({
        action: "topup_quote",
        currency: journal.currency,
        amount: journal.amount,
        ...(beta ? { beta_payment: true } : {}),
      });
    } catch (error) {
      if (beta && coreCheckoutError(error, "quote_expired")) {
        await this.startAnother();
        this.policy = undefined;
      }
      throw error;
    }
    if (
      result.kind !== "topup_quote" ||
      result.payment_currency !== journal.currency ||
      decimalAtoms(result.payment_amount) !== decimalAtoms(journal.amount) ||
      (result.beta_payment === true) !== beta ||
      ((beta || result.bonus_usd !== undefined) &&
        decimalAtoms(result.paid_usd) +
          decimalAtoms(result.bonus_usd ?? "0") !==
          decimalAtoms(result.credit_usd))
    )
      throw Error(t("message.quote.amount.mismatch"));
    this.journal = {
      ...journal,
      betaPayment: result.beta_payment,
      quoteId: result.quote_id,
    };
    this.quote = result;
    return result;
  }
  async pay(accepted: boolean) {
    if (!this.initialized) await this.initialize();
    const journal = this.journal;
    if (!journal) throw Error(t("message.get.a.quote.first"));
    if (!journal.tosRevision) {
      if (!this.quote || !this.policy)
        throw Error(t("message.get.a.quote.first"));
      if (!accepted)
        throw Error(t("message.accept.the.published.terms.before.continuing"));
      if (!(Date.parse(this.quote.expires_at) > Date.now()))
        throw Error(t("message.this.quote.has.expired"));
      journal.tosRevision = this.quote.tos_revision;
    }
    if (!journal.orderId) {
      let result: SupportResult;
      try {
        result = await this.request({
          action: "topup_order",
          quote_id: journal.quoteId!,
          tos_revision: journal.tosRevision,
        });
      } catch (error) {
        if (
          error instanceof Error &&
          (coreCheckoutError(error, "quote_expired") ||
            error.message.startsWith(
              "This quote expired before Core accepted the order.",
            ))
        ) {
          // The helper replays the original order ID before releasing the journal.
          await this.startAnother();
        }
        throw error;
      }
      if (result.kind !== "topup_order")
        throw Error(t("message.order.remains.unresolved"));
      journal.orderId = result.order_id;
    }
    const current = await this.refresh();
    // A known attempt is reconciled by reads, never replaced by another invoice.
    if (current.attempt_id || current.state !== "awaiting_payment")
      return current;
    journal.expectedRevision ??= current.revision;
    const result = await this.request({
      action: "topup_attempt",
      order_id: journal.orderId,
      expected_revision: journal.expectedRevision,
    });
    if (result.kind !== "topup_attempt")
      throw Error(t("message.payment.attempt.remains.unresolved"));
    this.order = result;
    return result;
  }
  async listActiveOrders() {
    const orders = new Map<string, Result<"topup_list">["items"][number]>();
    let cursor: string | null = null;
    const visited = new Set<string>();
    do {
      const page = await this.request({ action: "topup_list", cursor });
      if (page.kind !== "topup_list") throw Error(t("topup.ordersUnavailable"));
      for (const order of page.items) orders.set(order.id, order);
      cursor = page.next_cursor;
      if (cursor && (visited.has(cursor) || visited.size >= 100))
        throw Error(t("topup.ordersUnavailable"));
      if (cursor) visited.add(cursor);
    } while (cursor);
    return [...orders.values()];
  }
  async readOrder(orderId: string) {
    return this.requestOrder("topup_read", orderId);
  }
  async openOrder(orderId: string) {
    return this.requestOrder("topup_open", orderId);
  }
  private async requestOrder(
    action: "topup_read" | "topup_open",
    orderId: string,
  ) {
    const result = await this.request({ action, order_id: orderId });
    if (result.kind !== "topup_attempt" || result.order_id !== orderId)
      throw Error(t("message.invalid.payment.status"));
    return result;
  }
  async refresh() {
    if (!this.initialized) await this.initialize();
    if (!this.journal?.orderId)
      throw Error(
        t("message.resume.the.original.checkout.to.recover.its.order"),
      );
    return (this.order = await this.readOrder(this.journal.orderId));
  }
  async open() {
    if (!this.initialized) await this.initialize();
    if (!this.journal?.orderId)
      throw Error(t("message.no.payment.order.is.ready"));
    return (this.order = await this.openOrder(this.journal.orderId));
  }
  async leaveOrder() {
    if (!this.journal?.orderId)
      throw Error(t("message.no.payment.order.is.ready"));
    const result = await this.request({
      action: "topup_leave",
      order_id: this.journal.orderId,
    });
    if (result.kind !== "topup_recovery" || result.journal)
      throw Error(t("message.checkout.is.unresolved"));
    this.journal = undefined;
    this.quote = undefined;
    this.order = undefined;
    this.currency = "USD";
  }
  async startAnother() {
    if (
      this.journal?.tosRevision &&
      this.journal.orderId &&
      !["credited", "expired", "cancelled"].includes(this.order?.state ?? "")
    )
      throw Error(
        t("message.resolve.the.current.payment.before.starting.another"),
      );
    await this.clearResolved();
  }
  async clearResolved() {
    const result = await this.request({ action: "topup_forget" });
    if (result.kind !== "topup_recovery")
      throw Error(t("message.checkout.is.unresolved"));
    // A different window may have advanced the journal while this view was open.
    // Only a confirmed empty recovery result permits a new checkout.
    if (result.journal) {
      await this.initialize();
      throw Error(
        t("message.resolve.the.current.payment.before.starting.another"),
      );
    }
    this.journal = undefined;
    this.quote = undefined;
    this.order = undefined;
  }
}
