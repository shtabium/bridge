import test from "node:test";
import assert from "node:assert/strict";
import { Window } from "happy-dom";
import {
  HostedReferralClient,
  validateTransfer,
  loadHostedReferralPresentation,
} from "../src/hosted-referrals.js";
import { MOCK_CONTEXT } from "../src/development.js";
import type {
  BridgeClient,
  SupportRequest,
  ReferralAction,
  ReferralResult,
  ReferralOverview,
  ReferralLimits,
} from "../../bridge-contracts/src/index.js";
const customer = "11111111-1111-4111-8111-111111111111";
const scope = "core-" + "a".repeat(32);
const operation = "22222222-2222-4222-8222-222222222222";
const address = "0x" + "1".repeat(40);
const overview: ReferralOverview = {
  linkCode: null,
  link: null,
  invitedCount: 2,
  earnedUsd: "8.000000000000000123",
  availableUsd: "7.000000000000000123",
  reservedUsd: "1",
  revision: 4,
  paidTopupCap: 7,
  rateSchedule: {
    timezone: "Europe/Moscow",
    cutoff_local: "2027-02-01T00:00:00",
    before_fraction: "0.25",
    at_or_after_fraction: "0.15",
  },
  withdrawal: {
    minimumUsd: "5",
    maximumUsd: null,
    mode: "manual_support",
    chainId: "56",
    assetId: "bsc_usdt",
  },
  policyRevision: "policy-1",
};
const limits: ReferralLimits = {
  minimumUsd: "1",
  maximumUsd: "7.00000000000000012",
  incrementUsd: "0.00000000000000001",
  canTransfer: true,
  revision: 4,
  conversionRevision: "conversion-1",
};
function setup(
  handler: (
    action: ReferralAction,
    request: SupportRequest,
  ) => Promise<ReferralResult>,
) {
  const data = new Map<string, string>();
  const calls: SupportRequest[] = [];
  const storage = {
    getItem: (k: string) => data.get(k) ?? null,
    setItem: (k: string, v: string) => {
      data.set(k, v);
    },
    removeItem: (k: string) => {
      data.delete(k);
    },
  };
  let active = true;
  const client = {
    support: async (request: SupportRequest) => {
      calls.push(structuredClone(request));
      if (request.action.action !== "referral")
        throw Error("Unexpected action");
      return {
        customer_id: request.customer_id,
        request_id: request.request_id,
        result: {
          kind: "referral",
          value: await handler(request.action.request, request),
        },
      };
    },
  } as BridgeClient;
  const make = (id = customer, service = scope) =>
    new HostedReferralClient(
      client,
      MOCK_CONTEXT,
      id,
      service,
      storage,
      () => active,
    );
  return {
    data,
    storage,
    calls,
    client,
    make,
    deactivate: () => {
      active = false;
    },
  };
}
const accepted: ReferralResult = {
  kind: "accepted",
  operation_id: operation,
  state: "pending",
};
test("lost transfer response resumes original immutable ID and payload after restart", async () => {
  let first = true;
  const x = setup(async (action) => {
    if (action.action === "transfer") {
      if (first) {
        first = false;
        throw Error("lost reply");
      }
      return accepted;
    }
    if (action.action === "recover")
      return {
        kind: "recovered",
        resource: action.resource,
        id: action.id,
        transfer: null,
        withdrawal: null,
      };
    throw Error("Unexpected action");
  });
  const a = x.make();
  await assert.rejects(a.transfer(limits.maximumUsd, limits), /lost reply/);
  const original = structuredClone(x.calls[0]);
  const b = x.make();
  await b.recover();
  assert.ok(b.pending);
  await assert.rejects(b.transfer("2", limits), /original/);
  await b.retry();
  assert.deepEqual(x.calls.at(-1)?.action, original.action);
  assert.equal(x.calls.at(-1)?.request_id, original.request_id);
  assert.ok(b.pending);
});
test("recovery verifies immutable amount and only server observation releases request journal", async () => {
  let amount = "2";
  const x = setup(async (action) => {
    if (action.action === "transfer") return accepted;
    if (action.action === "recover")
      return {
        kind: "recovered",
        resource: action.resource,
        id: action.id,
        transfer: {
          id: action.id,
          state: "unknown",
          amountUsd: amount,
          reservationRevision: 2,
          reservationState: "unknown",
          operationId: operation,
          createdAt: "2026-10-23T00:00:00Z",
        },
        withdrawal: null,
      };
    throw Error("Unexpected action");
  });
  const api = x.make();
  await api.transfer("1.00000000000000001", limits);
  await assert.rejects(api.recover(), /amount mismatch/);
  assert.ok(api.pending);
  amount = "1.000000000000000010";
  const r = await api.recover();
  assert.equal(r?.transfer?.state, "unknown");
  assert.equal(api.pending, undefined);
});
test("Max and increments use exact decimal atoms without rounding", () => {
  validateTransfer(limits.maximumUsd, limits);
  assert.throws(() => validateTransfer("7.00000000000000013", limits));
  assert.throws(() => validateTransfer("1.000000000000000001", limits));
  assert.throws(() => validateTransfer("0.999999999999999999", limits));
});
test("storage failure prevents money requests and journal is scoped to service and account", async () => {
  const x = setup(async () => accepted);
  const api = x.make();
  x.storage.setItem = () => {
    throw Error("storage unavailable");
  };
  await assert.rejects(api.transfer("2", limits), /storage unavailable/);
  assert.equal(x.calls.length, 0);
  const y = setup(async () => accepted);
  await y.make().transfer("2", limits);
  assert.equal(
    y.make("33333333-3333-4333-8333-333333333333").pending,
    undefined,
  );
  assert.equal(y.make(customer, "core-" + "b".repeat(32)).pending, undefined);
});
test("withdrawal requires fresh browser authentication and exact target confirmation", async () => {
  const x = setup(async (action) => {
    if (action.action === "reauthenticate") return { kind: "reauthenticated" };
    return accepted;
  });
  const api = x.make();
  await assert.rejects(api.withdraw("5", address, overview, true), /fresh/);
  assert.equal(x.calls.length, 0);
  await api.reauthenticate();
  await assert.rejects(api.withdraw("5", address, overview, false), /Confirm/);
  await api.withdraw("5", address, overview, true);
  const action = x.calls.at(-1)?.action;
  assert.equal(action?.action, "referral");
  if (action?.action === "referral" && action.request.action === "withdraw") {
    assert.equal(action.request.chain_id, "56");
    assert.equal(action.request.address, address);
    assert.equal(action.request.expected_revision, 4);
  } else assert.fail();
  await assert.rejects(
    x.make().withdraw("5", address, overview, true),
    /fresh/,
  );
});
test("cancellation uses reservation revision and holds recovery until cancellation is observed", async () => {
  let state = "credit_queued";
  const x = setup(async (action) =>
    action.action === "recover"
      ? {
          kind: "recovered",
          resource: action.resource,
          id: action.id,
          transfer: {
            id: action.id,
            state,
            amountUsd: "2",
            reservationRevision: state === "cancelled" ? 9 : 8,
            reservationState: state === "cancelled" ? "released" : "held",
            operationId: operation,
            createdAt: "2026-10-23T00:00:00Z",
          },
          withdrawal: null,
        }
      : accepted,
  );
  const api = x.make();
  await api.cancel("transfers", operation, 8);
  let a = x.calls[0]?.action;
  assert.equal(a?.action, "referral");
  if (a?.action === "referral" && a.request.action === "cancel")
    assert.equal(a.request.expected_revision, 8);
  else assert.fail();
  await api.recover();
  assert.ok(api.pending);
  state = "cancelled";
  await api.recover();
  assert.equal(api.pending, undefined);
});
test("late replies after account change cannot clear original recovery metadata", async () => {
  let release: (r: ReferralResult) => void = () => {};
  const x = setup(async (action) =>
    action.action === "recover"
      ? await new Promise<ReferralResult>((resolve) => {
          release = resolve;
        })
      : accepted,
  );
  const api = x.make();
  await api.transfer("2", limits);
  const pending = api.recover();
  x.deactivate();
  release({
    kind: "recovered",
    resource: "transfers",
    id:
      api.pending!.request.action === "transfer"
        ? api.pending!.request.transfer_id
        : "",
    transfer: null,
    withdrawal: null,
  });
  await assert.rejects(pending, /changed/);
  assert.ok(api.pending);
  assert.equal(x.data.size, 1);
});
test("hosted screen displays real fractional money and opaque invitees without fabricated totals", async () => {
  const win = new Window();
  const doc = win.document as unknown as Document;
  const box = doc.createElement("section");
  doc.body.append(box);
  const x = setup(async (action) => {
    switch (action.action) {
      case "session":
        return { kind: "session", scope };
      case "overview":
        return { kind: "overview", value: overview };
      case "limits":
        return { kind: "limits", value: limits };
      case "transfers":
        return { kind: "transfers", items: [], next_cursor: null };
      case "withdrawals":
        return { kind: "withdrawals", items: [], next_cursor: null };
      case "invitees":
        return {
          kind: "invitees",
          items: [
            {
              id: operation,
              createdAt: "2026-10-23T00:00:00Z",
              topUps: null,
              earnedUsd: null,
            },
          ],
          next_cursor: null,
        };
      default:
        throw Error("Unexpected action");
    }
  });
  const value = await loadHostedReferralPresentation({
    client: x.client,
    context: MOCK_CONTEXT,
    customerId: customer,
    active: () => box.isConnected,
  });
  assert.equal(value.balanceCents, Number(overview.availableUsd) * 100);
  assert.equal(value.referrals[0]!.id, operation);
  assert.equal(value.referrals[0]!.topUps, null);
  assert.equal(value.referrals[0]!.earnedCents, null);
  assert.equal(value.invitedCount, overview.invitedCount);
  await win.happyDOM.close();
});

test("first-attempt revision/cancel refusal permits fresh details; refusal after a lost reply preserves original IDs", async () => {
  let drop = false;
  const x = setup(async () => {
    if (drop) {
      drop = false;
      throw Error("lost reply");
    }
    return { kind: "rejected", code: "revision_conflict" };
  });
  const api = x.make();
  await assert.rejects(api.transfer("2", limits), /revision_conflict/);
  assert.equal(api.pending, undefined);
  assert.equal(x.data.size, 0);
  drop = true;
  await assert.rejects(api.cancel("transfers", operation, 8), /lost reply/);
  const original = x.calls.at(-1)!;
  const restarted = x.make();
  await assert.rejects(restarted.retry(), /revision_conflict/);
  assert.ok(restarted.pending);
  assert.equal(x.calls.at(-1)?.request_id, original.request_id);
  assert.deepEqual(x.calls.at(-1)?.action, original.action);
});
