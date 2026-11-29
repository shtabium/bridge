import test from "node:test";
import assert from "node:assert/strict";
import { AccountReads } from "../src/account-reads.js";
import { MOCK_CONTEXT } from "../src/development.js";
import type {
  BridgeClient,
  SupportRequest,
  SupportReply,
} from "../../bridge-contracts/src/index.js";
const owner = "11111111-1111-4111-8111-111111111111";
const request = (id: string): SupportRequest => ({
  api_version: 1,
  context: MOCK_CONTEXT,
  customer_id: owner,
  request_id: id,
  action: { action: "tickets", after: null },
});
const reply = (r: SupportRequest): SupportReply => ({
  customer_id: r.customer_id,
  request_id: r.request_id,
  result: { kind: "tickets", items: [], next_cursor: null },
});
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
test("concurrent read consumers share work and cached replies preserve each identity", async () => {
  let finish!: () => void,
    calls = 0;
  const data = new AccountReads({
    support: async (r: SupportRequest) => {
      calls++;
      await new Promise<void>((resolve) => (finish = resolve));
      return reply(r);
    },
  } as BridgeClient);
  data.scope(MOCK_CONTEXT, owner);
  const one = data.client.support!(request("one")),
    two = data.client.support!(request("two"));
  await tick();
  assert.equal(calls, 1);
  finish();
  assert.equal((await one).request_id, "one");
  assert.equal((await two).request_id, "two");
  assert.equal(
    (await data.client.support!(request("cached"))).request_id,
    "cached",
  );
  assert.equal(calls, 1);
});
test("account changes reject queued reads and old replies cannot populate the next owner", async () => {
  const releases: (() => void)[] = [];
  let calls = 0;
  const data = new AccountReads({
    support: async (r: SupportRequest) => {
      calls++;
      await new Promise<void>((resolve) => releases.push(resolve));
      return reply(r);
    },
  } as BridgeClient);
  data.scope(MOCK_CONTEXT, owner);
  const first = data.client.support!(request("old"));
  await tick();
  data.scope(MOCK_CONTEXT, "22222222-2222-4222-8222-222222222222");
  releases.shift()!();
  await first;
  const second = data.client.support!(request("new"));
  await tick();
  assert.equal(calls, 2);
  releases.shift()!();
  await second;
});
test("read lanes are bounded while a send bypasses slow background work", async () => {
  const releases: (() => void)[] = [];
  let running = 0,
    max = 0,
    sends = 0;
  const data = new AccountReads({
    support: async (r: SupportRequest) => {
      if (r.action.action === "send") {
        sends++;
        return reply(r);
      }
      running++;
      max = Math.max(max, running);
      await new Promise<void>((resolve) => releases.push(resolve));
      running--;
      return reply(r);
    },
  } as BridgeClient);
  data.scope(MOCK_CONTEXT, owner);
  const reads = Array.from({ length: 5 }, (_, i) =>
    data.client.support!({
      ...request(String(i)),
      action: { action: "tickets", after: String(i) },
    }),
  );
  await tick();
  assert.equal(running, 3);
  await data.client.support!({
    ...request("send"),
    action: {
      action: "send",
      ticket_id: null,
      text: "hello",
      attachment_ids: [],
    },
  });
  assert.equal(sends, 1);
  while (releases.length) {
    releases.shift()!();
    await tick();
  }
  await Promise.all(reads);
  assert.equal(max, 3);
});

test("uncached feed summaries and file observations do not evict prepared account views", async () => {
  let tickets = 0;
  const data = new AccountReads({
    support: async (r: SupportRequest) => {
      if (r.action.action === "tickets") tickets++;
      return reply(r);
    },
  } as BridgeClient);
  data.scope(MOCK_CONTEXT, owner);
  await data.client.support!(request("warm"));
  await data.client.support!({
    ...request("summary"),
    action: { action: "feed", request: { action: "summary" } },
  });
  await data.client.support!({
    ...request("status"),
    action: {
      action: "files",
      request: { action: "status", upload_id: owner },
    },
  });
  await data.client.support!(request("open"));
  assert.equal(tickets, 1);
});

test("the read layer preserves the original Desktop client's method receiver", async () => {
  const source = {
    async snapshot() {
      assert.equal(this, source);
      return {} as never;
    },
    async invoke() {
      assert.equal(this, source);
      return {} as never;
    },
    subscribe() {
      assert.equal(this, source);
      return () => {};
    },
    dispose() {
      assert.equal(this, source);
    },
  } as unknown as BridgeClient;
  const data = new AccountReads(source);
  await data.client.snapshot(MOCK_CONTEXT);
  await data.client.invoke({} as never);
  data.client.subscribe(() => {})();
  data.client.dispose();
});

test("server wakeup invalidates cached support immediately and fences older responses", async () => {
  let calls = 0;
  const data = new AccountReads({
    support: async (r: SupportRequest) => {
      calls++;
      return reply(r);
    },
  } as BridgeClient);
  data.scope(MOCK_CONTEXT, owner);
  await data.client.support!(request("initial"));
  await data.client.support!(request("cached"));
  assert.equal(calls, 1);
  data.invalidate("support", "feed");
  await data.client.support!(request("after-wakeup"));
  assert.equal(
    calls,
    2,
    "a server event must bypass the prior freshness window",
  );
});
