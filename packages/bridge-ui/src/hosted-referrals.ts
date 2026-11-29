import { currentLocale } from "../../bridge-i18n/src/index.js";
import {
  t,
  bindText,
  withText,
  bindAttribute,
  bindProperty,
  bindMarkup,
} from "../../bridge-i18n/src/index.js";
import type {
  BridgeClient,
  Context,
  ReferralAction,
  ReferralResult,
  ReferralOverview,
  ReferralLimits,
  ReferralTransfer,
  ReferralWithdrawal,
} from "../../bridge-contracts/src/index.js";
import { decimalAtoms } from "./checkout.js";

type Mutation = Extract<
  ReferralAction,
  { action: "transfer" | "withdraw" | "cancel" }
>;
type Pending = {
  version: 1;
  attempts: number;
  scope: string;
  customerId: string;
  requestId: string;
  request: Mutation;
};
const uuid = (v: string) =>
  /^[a-f0-9]{8}-[a-f0-9]{4}-[1-8][a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}$/i.test(
    v,
  );
export function validateTransfer(amount: string, limits: ReferralLimits) {
  const atoms = decimalAtoms(amount),
    increment = decimalAtoms(limits.incrementUsd);
  if (
    !limits.canTransfer ||
    increment <= 0n ||
    atoms < decimalAtoms(limits.minimumUsd) ||
    atoms > decimalAtoms(limits.maximumUsd) ||
    atoms % increment !== 0n
  )
    throw Error(
      t(
        "message.use.an.amount.within.core.s.limits.and.exact.transfer.increment",
      ),
    );
}
function validateMutation(value: Mutation) {
  if (
    !value ||
    !["transfer", "withdraw", "cancel"].includes(value.action) ||
    !Number.isSafeInteger(value.expected_revision) ||
    value.expected_revision < 1
  )
    throw Error(t("message.invalid.referral.recovery.revision"));
  const id =
    value.action === "transfer"
      ? value.transfer_id
      : value.action === "withdraw"
        ? value.withdrawal_id
        : value.id;
  if (!uuid(id)) throw Error(t("message.invalid.referral.recovery.identity"));
  if (value.action === "cancel") {
    if (!["transfers", "withdrawals"].includes(value.resource))
      throw Error(t("message.invalid.referral.resource"));
  } else {
    if (decimalAtoms(value.amount_usd) <= 0n)
      throw Error(t("message.enter.a.positive.usd.amount"));
    if (
      value.action === "withdraw" &&
      (!/^0x[a-fA-F0-9]{40}$/.test(value.address) ||
        /^0x0{40}$/i.test(value.address) ||
        !/^[1-9][0-9]{0,19}$/.test(value.chain_id) ||
        !value.asset_id ||
        value.asset_id.length > 128 ||
        value.network_asset_confirmed !== true)
    )
      throw Error(t("message.confirm.a.valid.address.network.and.asset"));
  }
}
export class HostedReferralClient {
  readonly storageKey: string;
  pending?: Pending;
  private busy = false;
  private fresh = false;
  constructor(
    private readonly client: BridgeClient,
    private readonly context: Context,
    readonly customerId: string,
    readonly scope: string,
    private readonly storage: Pick<
      Storage,
      "getItem" | "setItem" | "removeItem"
    >,
    private readonly active: () => boolean,
  ) {
    if (!/^core-[a-f0-9]{32}$/.test(scope))
      throw Error(t("message.invalid.referral.service.scope"));
    this.storageKey =
      "shtabium.bridge.referral.v1." +
      scope +
      "." +
      context.installation_id +
      "." +
      context.host_id +
      "." +
      customerId;
    const saved = storage.getItem(this.storageKey);
    if (saved) {
      const p = JSON.parse(saved) as Pending;
      if (
        p.version !== 1 ||
        !Number.isSafeInteger(p.attempts) ||
        p.attempts < 0 ||
        p.scope !== scope ||
        p.customerId !== customerId ||
        !/^[A-Za-z0-9_-]{22,128}$/.test(p.requestId)
      )
        throw Error(t("message.invalid.referral.recovery.record"));
      validateMutation(p.request);
      this.pending = p;
    }
  }
  private async request(
    action: ReferralAction,
    requestId = "referral-read-" + crypto.randomUUID(),
  ) {
    if (!this.active() || !this.client.support)
      throw Error(t("message.referral.account.or.view.changed"));
    const reply = await this.client.support({
      api_version: 1,
      context: this.context,
      customer_id: this.customerId,
      request_id: requestId,
      action: { action: "referral", request: action },
    });
    if (!this.active())
      throw Error(t("message.referral.account.or.view.changed"));
    if (
      reply.customer_id !== this.customerId ||
      reply.request_id !== requestId ||
      reply.result.kind !== "referral"
    )
      throw Error(t("message.referral.response.identity.mismatch"));
    return reply.result.value;
  }
  async overview() {
    const r = await this.request({ action: "overview" });
    if (r.kind !== "overview")
      throw Error(t("message.invalid.referral.overview"));
    return r.value;
  }
  async limits() {
    const r = await this.request({ action: "limits" });
    if (r.kind !== "limits") throw Error(t("message.invalid.transfer.limits"));
    return r.value;
  }
  async transfers(after: string | null = null) {
    const r = await this.request({ action: "transfers", after });
    if (r.kind !== "transfers")
      throw Error(t("message.invalid.transfer.history"));
    return r;
  }
  async withdrawals(after: string | null = null) {
    const r = await this.request({ action: "withdrawals", after });
    if (r.kind !== "withdrawals")
      throw Error(t("message.invalid.withdrawal.history"));
    return r;
  }
  async invitees(after: string | null = null) {
    const r = await this.request({ action: "invitees", after });
    if (r.kind !== "invitees")
      throw Error(t("message.invalid.invitee.history"));
    return r;
  }
  async reauthenticate() {
    this.fresh = false;
    const r = await this.request({ action: "reauthenticate" });
    if (r.kind !== "reauthenticated")
      throw Error(t("message.fresh.sign.in.was.not.confirmed"));
    this.fresh = true;
  }
  private async submit(request: Mutation) {
    if (!this.active())
      throw Error(t("message.referral.account.or.view.changed"));
    if (this.busy || this.pending || this.storage.getItem(this.storageKey))
      throw Error(t("message.recover.the.original.referral.request.first"));
    validateMutation(request);
    const pending: Pending = {
      version: 1,
      attempts: 0,
      scope: this.scope,
      customerId: this.customerId,
      requestId: "referral-write-" + crypto.randomUUID(),
      request: structuredClone(request),
    };
    // A failed storage write must prevent the financial request.
    this.storage.setItem(this.storageKey, JSON.stringify(pending));
    this.pending = pending;
    return this.retry();
  }
  async transfer(amount: string, limits: ReferralLimits) {
    validateTransfer(amount, limits);
    return this.submit({
      action: "transfer",
      transfer_id: crypto.randomUUID(),
      amount_usd: amount,
      expected_revision: limits.revision,
    });
  }
  async withdraw(
    amount: string,
    address: string,
    view: ReferralOverview,
    confirmed: boolean,
  ) {
    if (!this.fresh)
      throw Error(t("message.confirm.fresh.shtabium.sign.in.first"));
    const value = decimalAtoms(amount),
      policy = view.withdrawal;
    if (
      !confirmed ||
      value <= 0n ||
      value < decimalAtoms(policy.minimumUsd) ||
      value > decimalAtoms(view.availableUsd) ||
      (policy.maximumUsd !== null && value > decimalAtoms(policy.maximumUsd))
    )
      throw Error(
        t(
          "message.confirm.the.asset.network.and.use.an.amount.within.the.withdrawal.limits",
        ),
      );
    this.fresh = false;
    return this.submit({
      action: "withdraw",
      withdrawal_id: crypto.randomUUID(),
      amount_usd: amount,
      address,
      expected_revision: view.revision,
      chain_id: policy.chainId,
      asset_id: policy.assetId,
      network_asset_confirmed: true,
    });
  }
  async cancel(
    resource: "transfers" | "withdrawals",
    id: string,
    revision: number,
  ) {
    return this.submit({
      action: "cancel",
      resource,
      id,
      expected_revision: revision,
    });
  }
  async retry() {
    if (this.busy || !this.pending)
      throw Error(t("message.no.available.referral.request.to.resume"));
    this.busy = true;
    const p = structuredClone(this.pending);
    try {
      p.attempts += 1;
      this.storage.setItem(this.storageKey, JSON.stringify(p));
      this.pending = p;
      const r = await this.request(p.request, p.requestId);
      if (r.kind === "rejected") {
        // Only an explicit refusal of the first attempt proves non-submission.
        if (p.attempts === 1) {
          this.storage.removeItem(this.storageKey);
          this.pending = undefined;
        }
        throw Error(t("errors.referralRejected", { code: r.code }));
      }
      if (r.kind !== "accepted")
        throw Error(t("message.core.has.not.confirmed.the.referral.request"));
      return r;
    } finally {
      this.busy = false;
    }
  }
  async recover() {
    if (!this.pending) return null;
    const p = this.pending,
      action = p.request;
    const resource =
      action.action === "transfer"
        ? "transfers"
        : action.action === "withdraw"
          ? "withdrawals"
          : action.resource;
    const id =
      action.action === "transfer"
        ? action.transfer_id
        : action.action === "withdraw"
          ? action.withdrawal_id
          : action.id;
    const r = await this.request({ action: "recover", resource, id });
    if (r.kind !== "recovered" || r.resource !== resource || r.id !== id)
      throw Error(t("message.referral.recovery.identity.mismatch"));
    const record = resource === "transfers" ? r.transfer : r.withdrawal;
    if (!record) return r; // Unobserved is unresolved; retain the original identity and payload.
    if (
      action.action === "transfer" &&
      (!r.transfer ||
        decimalAtoms(r.transfer.amountUsd) !== decimalAtoms(action.amount_usd))
    )
      throw Error(t("message.recovered.transfer.amount.mismatch"));
    if (
      action.action === "withdraw" &&
      (!r.withdrawal ||
        decimalAtoms(r.withdrawal.reservation.amountUsd) !==
          decimalAtoms(action.amount_usd) ||
        r.withdrawal.address.toLowerCase() !== action.address.toLowerCase() ||
        r.withdrawal.chainId !== action.chain_id ||
        r.withdrawal.assetId !== action.asset_id)
    )
      throw Error(t("message.recovered.withdrawal.target.mismatch"));
    // Creation is now durably observed. This does not mean credit or payout completed.
    // Cancellation stays unresolved until the resource itself confirms cancellation.
    const cancellationClosed =
      action.action === "cancel" &&
      ((r.transfer !== null &&
        r.transfer.reservationRevision > action.expected_revision &&
        r.transfer.reservationState !== "held") ||
        (r.withdrawal !== null &&
          r.withdrawal.revision > action.expected_revision &&
          !["requested", "approved"].includes(r.withdrawal.state)));
    if (
      action.action !== "cancel" ||
      record.state === "cancelled" ||
      cancellationClosed
    ) {
      if (this.pending !== p)
        throw Error(t("message.referral.request.changed.during.recovery"));
      this.storage.removeItem(this.storageKey);
      this.pending = undefined;
    }
    return r;
  }
}
/** Read-only projection consumed by the shared Landing referral view. */
export async function loadHostedReferralPresentation(options: {
  client: BridgeClient;
  context: Context;
  customerId: string;
  active: () => boolean;
}) {
  const { client, context, customerId, active } = options;
  if (!client.support || !context || !customerId || !active())
    throw Error(t("message.sign.in.to.load.referrals"));
  async function request(action: ReferralAction) {
    const requestId = "referral-read-" + crypto.randomUUID();
    const reply = await client.support!({
      api_version: 1,
      context,
      customer_id: customerId,
      request_id: requestId,
      action: { action: "referral", request: action },
    });
    if (
      !active() ||
      reply.customer_id !== customerId ||
      reply.request_id !== requestId ||
      reply.result.kind !== "referral"
    )
      throw Error(t("message.referral.account.changed"));
    return reply.result.value;
  }
  const [result, firstPage] = await Promise.all([
    request({ action: "overview" }),
    request({ action: "invitees", after: null }),
  ]);
  if (result.kind !== "overview")
    throw Error(t("message.referral.link.is.unavailable"));
  const overview = result.value;
  const cents = (value: string) => {
    const atoms = decimalAtoms(value);
    const whole = atoms / 10n ** 16n;
    if (whole > BigInt(Number.MAX_SAFE_INTEGER))
      throw Error(t("message.referral.amount.exceeds.display.range"));
    return Number(whole) + Number(atoms % 10n ** 16n) / 1e16;
  };
  const referrals: {
    id: string;
    topUps: number | null;
    earnedCents: number | null;
  }[] = [];
  let after: string | null = null;
  const cursors = new Set<string>();
  do {
    const page: ReferralResult =
      after === null ? firstPage : await request({ action: "invitees", after });
    if (page.kind !== "invitees")
      throw Error(t("message.referral.list.is.unavailable"));
    // Core currently exposes identity/date only. Never fabricate per-person money/counts.
    referrals.push(
      ...page.items.map((item) => ({
        id: item.id,
        topUps: item.topUps ?? null,
        earnedCents: item.earnedUsd == null ? null : cents(item.earnedUsd),
      })),
    );
    after = page.next_cursor;
    if (after && cursors.has(after))
      throw Error(t("message.referral.pagination.did.not.advance"));
    if (after) cursors.add(after);
  } while (after);
  const schedule = overview.rateSchedule;
  const cutoff = () =>
    new Date(
      schedule.cutoff_local.split("T")[0] + "T00:00:00Z",
    ).toLocaleDateString(currentLocale(), {
      month: "long",
      day: "numeric",
      year: "numeric",
      timeZone: "UTC",
    });
  return {
    revision: overview.revision,
    link: overview.link ?? "",
    balanceCents: cents(overview.availableUsd),
    totalEarnedCents: cents(overview.earnedUsd),
    referrals,
    earnings: [],
    invitedCount: overview.invitedCount,
    paidTopupCap: overview.paidTopupCap,
    get description() {
      return t(
        "message.earn.p0.on.each.invited.person.s.first.p1.top.ups.until.p2.then.p3.that.s.our.",
        {
          p0: Number(schedule.before_fraction) * 100,
          p1: overview.paidTopupCap,
          p2: cutoff(),
          p3: Number(schedule.at_or_after_fraction) * 100,
        },
      );
    },
  };
}
