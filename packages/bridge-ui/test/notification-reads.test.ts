import test from "node:test";
import assert from "node:assert/strict";
import { NotificationReads } from "../src/notification-reads.js";
import { MOCK_CONTEXT } from "../src/development.js";
import type {
  BridgeClient,
  FeedResult,
  SupportRequest,
} from "../../bridge-contracts/src/index.js";
const owner = "11111111-1111-4111-8111-111111111111";
const first = "22222222-2222-4222-8222-222222222222";
const second = "33333333-3333-4333-8333-333333333333";
function fixture() {
  const values = new Map<string, string>(),
    calls: SupportRequest[] = [];
  let active = true,
    scope = "core-" + "a".repeat(32),
    drop = false;
  const storage = {
    get length() {
      return values.size;
    },
    key: (index: number) => [...values.keys()][index] ?? null,
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => {
      values.set(key, value);
    },
    removeItem: (key: string) => {
      values.delete(key);
    },
  } as Storage;
  const client = {
    support: async (request: SupportRequest) => {
      calls.push(structuredClone(request));
      assert.equal(request.action.action, "feed");
      const action =
        request.action.action === "feed" ? request.action.request : null;
      let value: FeedResult;
      if (action?.action === "session") value = { kind: "session", scope };
      else if (action?.action === "read") {
        if (drop) {
          drop = false;
          throw Error("lost acknowledgement");
        }
        value = {
          kind: "acknowledged",
          operation_id: owner,
          resource: action.resource,
          ids: action.ids,
        };
      } else throw Error("Unexpected action");
      return {
        customer_id: request.customer_id,
        request_id: request.request_id,
        result: { kind: "feed", value },
      };
    },
  } as BridgeClient;
  const make = () =>
    new NotificationReads({
      client,
      context: MOCK_CONTEXT,
      customerId: owner,
      storage,
      active: () => active,
      changed: () => {},
      observe: () => {},
      retryDelayMs: 5,
    });
  return {
    make,
    calls,
    values,
    active: (value: boolean) => {
      active = value;
    },
    drop: () => {
      drop = true;
    },
    scope: (value: string) => {
      scope = value;
    },
  };
}
async function wait(check: () => boolean) {
  for (let i = 0; i < 100 && !check(); i++)
    await new Promise((resolve) => setTimeout(resolve, 2));
  assert(check());
}
test("opening locally marks read immediately and background sync retains the original lost-reply identity", async () => {
  const x = fixture();
  x.drop();
  const queue = x.make();
  try {
    queue.open("notifications", [first]);
    assert(queue.has("notifications", first));
    queue.open("news", [second]);
    assert(queue.has("news", second));
    await wait(
      () =>
        x.calls.filter(
          (r) =>
            r.action.action === "feed" && r.action.request.action === "read",
        ).length === 3,
    );
    const reads = x.calls.filter(
      (r) => r.action.action === "feed" && r.action.request.action === "read",
    );
    assert.equal(reads[0]!.request_id, reads[1]!.request_id);
    assert.deepEqual(reads[0]!.action, reads[1]!.action);
    assert.notEqual(reads[1]!.request_id, reads[2]!.request_id);
    assert(
      !queue.has("notifications", second),
      "later unrelated arrivals remain unread",
    );
    assert.doesNotMatch(
      [...x.values.values()].join(""),
      /readAt|acknowledgement|message text/,
    );
  } finally {
    x.active(false);
    queue.dispose();
  }
});
test("local read flags survive remount and isolate a different Core service", async () => {
  const x = fixture();
  const queue = x.make();
  queue.open("notifications", [first]);
  await wait(() =>
    [...x.values.values()].some((value) => value.includes('"pending":false')),
  );
  queue.dispose();
  const reopened = x.make();
  await wait(() => reopened.has("notifications", first));
  reopened.dispose();
  x.scope("core-" + "b".repeat(32));
  const another = x.make();
  try {
    await new Promise((resolve) => setTimeout(resolve, 15));
    assert(!another.has("notifications", first));
    assert.equal(
      x.calls.filter(
        (r) => r.action.action === "feed" && r.action.request.action === "read",
      ).length,
      1,
    );
  } finally {
    x.active(false);
    another.dispose();
  }
});
