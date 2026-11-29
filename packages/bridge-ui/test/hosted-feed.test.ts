import test from "node:test";
import assert from "node:assert/strict";
import { Window } from "happy-dom";
import {
  HostedFeedClient,
  mountHostedFeedHistory,
  observeFeed,
  unreadSummary,
} from "../src/hosted-feed.js";
import { MOCK_CONTEXT } from "../src/development.js";
import type {
  BridgeClient,
  SupportRequest,
  FeedAction,
  FeedResult,
  HostedFeed,
  FeedNotice,
  FeedNews,
} from "../../bridge-contracts/src/index.js";
const customer = "11111111-1111-4111-8111-111111111111",
  id = "22222222-2222-4222-8222-222222222222",
  other = "33333333-3333-4333-8333-333333333333",
  operation = "44444444-4444-4444-8444-444444444444",
  scope = "core-" + "a".repeat(32);
const notice: FeedNotice = {
  id,
  sequence: "9007199254740993",
  type: "support.reply",
  sourceOutcome: "received",
  createdAt: "2026-10-23T00:00:00Z",
  readAt: null,
  target: { screen: "support", ticketId: other },
};
const news: FeedNews = {
  id: other,
  current: true,
  currentItemId: other,
  title: "News",
  text: "<script>plain announcement text</script>",
  format: "plain_text",
  category: "default",
  link: "https://shtabium.com/news",
  publishedAt: "2026-10-23T00:00:00Z",
  readAt: null,
};
function setup(
  handler?: (
    action: FeedAction,
    normal: (action: FeedAction) => FeedResult,
  ) => Promise<FeedResult>,
) {
  const calls: SupportRequest[] = [],
    data = new Map<string, string>();
  let active = true,
    read = false;
  const storage = {
    getItem: (key: string) => data.get(key) ?? null,
    setItem: (key: string, value: string) => {
      data.set(key, value);
    },
    removeItem: (key: string) => {
      data.delete(key);
    },
  };
  function normal(action: FeedAction): FeedResult {
    switch (action.action) {
      case "session":
        return { kind: "session", scope };
      case "summary":
        return {
          kind: "summary",
          value: {
            serviceUnread: read ? "0" : "9007199254740993",
            newsUnread: null,
            newsSourceStale: true,
          },
        };
      case "notice":
        return {
          kind: "notice",
          value: {
            ...notice,
            id: action.id,
            readAt: read ? "2026-10-23T01:00:00Z" : null,
          },
        };
      case "news_item":
        return {
          kind: "news_item",
          value: { ...news, readAt: read ? "2026-10-23T01:00:00Z" : null },
        };
      case "notices":
        return {
          kind: "notices",
          items: [structuredClone(notice)],
          next_cursor: null,
          last_sequence: notice.sequence,
        };
      case "news":
        return {
          kind: "news",
          items: [structuredClone(news)],
          next_cursor: null,
          stale: false,
        };
      case "notice_states":
        return {
          kind: "notice_states",
          items: action.ids.map((id) => ({
            id,
            readAt: read ? "2026-10-23T01:00:00Z" : null,
          })),
        };
      case "read":
        read = true;
        return {
          kind: "acknowledged",
          operation_id: operation,
          resource: action.resource,
          ids: action.ids,
        };
    }
  }
  const client = {
    support: async (request: SupportRequest) => {
      calls.push(structuredClone(request));
      if (request.action.action !== "feed")
        throw Error("Unexpected support mutation");
      const value =
        request.action.request.action === "session"
          ? normal(request.action.request)
          : handler
            ? await handler(request.action.request, normal)
            : normal(request.action.request);
      return {
        customer_id: request.customer_id,
        request_id: request.request_id,
        result: { kind: "feed", value },
      };
    },
  } as BridgeClient;
  const make = (owner = customer) =>
    HostedFeedClient.create(client, MOCK_CONTEXT, owner, storage, () => active);
  return {
    client,
    calls,
    data,
    storage,
    make,
    deactivate: () => {
      active = false;
    },
  };
}
test("opening details and querying summaries never acknowledges notifications or support", async () => {
  const x = setup(),
    api = await x.make();
  await api.notice(id);
  await api.newsItem(other);
  const summary = await api.summary();
  assert.equal(summary.serviceUnread, "9007199254740993");
  assert.match(unreadSummary(summary), /9007199254740993/);
  assert.match(unreadSummary(summary), /unavailable/);
  assert.equal(
    x.calls.filter(
      (r) => r.action.action === "feed" && r.action.request.action === "read",
    ).length,
    0,
  );
});
test("lost read acknowledgement resumes exact IDs and payload after renderer restart", async () => {
  let drop = true;
  const x = setup(async (a, normal) => {
    if (a.action === "read" && drop) {
      drop = false;
      normal(a);
      throw Error("lost reply");
    }
    return normal(a);
  });
  const api = await x.make();
  await assert.rejects(api.read("notifications", [id]), /lost reply/);
  const original = x.calls.at(-1)!;
  const restarted = await x.make();
  assert.ok(restarted.pending);
  await assert.rejects(restarted.read("news", [other]), /original/);
  await restarted.resume();
  assert.equal(restarted.pending, undefined);
  assert.equal(x.calls.at(-1)?.request_id, original.request_id);
  assert.deepEqual(x.calls.at(-1)?.action, original.action);
  assert.equal(x.data.size, 0);
});
test("read acknowledgement storage failure prevents mutations and journals isolate accounts/services", async () => {
  const x = setup(),
    api = await x.make();
  x.storage.setItem = () => {
    throw Error("storage unavailable");
  };
  await assert.rejects(api.read("notifications", [id]), /storage/);
  assert.equal(x.calls.length, 1);
  const y = setup(async (a, normal) => {
    if (a.action === "read") throw Error("offline");
    return normal(a);
  });
  await assert.rejects((await y.make()).read("news", [other]));
  assert.equal((await y.make(other)).pending, undefined);
  const key = Array.from(y.data.keys())[0]!;
  assert.ok(key.includes(scope));
  assert.equal(y.data.size, 1);
  const otherService = {
    support: async (request: SupportRequest) => ({
      customer_id: request.customer_id,
      request_id: request.request_id,
      result: {
        kind: "feed",
        value: { kind: "session", scope: "core-" + "b".repeat(32) },
      },
    }),
  } as BridgeClient;
  assert.equal(
    (
      await HostedFeedClient.create(
        otherService,
        MOCK_CONTEXT,
        customer,
        y.storage,
        () => true,
      )
    ).pending,
    undefined,
  );
});
test("mismatched receipts and late account changes retain original read recovery identity", async () => {
  const x = setup(async (a, normal) =>
    a.action === "read"
      ? {
          kind: "acknowledged",
          operation_id: operation,
          resource: "news",
          ids: [other],
        }
      : normal(a),
  );
  const api = await x.make();
  await assert.rejects(api.read("notifications", [id]), /original/);
  assert.ok(api.pending);
  let release: (r: FeedResult) => void = () => {};
  const y = setup(async (a, normal) =>
    a.action === "read"
      ? await new Promise<FeedResult>((resolve) => {
          release = resolve;
        })
      : normal(a),
  );
  const second = await y.make();
  const request = second.read("news", [other]);
  y.deactivate();
  release({
    kind: "acknowledged",
    operation_id: operation,
    resource: "news",
    ids: [other],
  });
  await assert.rejects(request, /changed/);
  assert.ok(second.pending);
});
test("observed reads are monotonic and accepted operations do not invent read timestamps", () => {
  const feed: HostedFeed = {
    customerId: customer,
    notices: [
      {
        id,
        sequence: "1",
        noticeType: "support.reply",
        sourceOutcome: "received",
        createdAt: notice.createdAt,
        readAt: null,
      },
    ],
    news: [],
    lastSequence: "1",
    moreNotices: false,
    moreNews: false,
    observedAt: notice.createdAt,
    stale: false,
    newsStale: false,
  };
  observeFeed(feed, {
    kind: "acknowledged",
    operation_id: operation,
    resource: "notifications",
    ids: [id],
  });
  assert.equal(feed.notices[0]?.readAt, null);
  observeFeed(feed, {
    kind: "notice_states",
    items: [{ id, readAt: "2026-10-23T01:00:00Z" }],
  });
  observeFeed(feed, { kind: "notice_states", items: [{ id, readAt: null }] });
  assert.equal(feed.notices[0]?.readAt, "2026-10-23T01:00:00Z");
});
test("history uses server page cursors and full plain-text news; only explicit action marks read", async () => {
  const win = new Window(),
    document = win.document as unknown as Document,
    box = document.createElement("section");
  document.body.append(box);
  const creditNotice: FeedNotice = {
    ...notice,
    id: other,
    sequence: "9007199254740994",
    type: "credit.completed",
    sourceOutcome: "credited",
    target: { screen: "credits", creditId: other },
  };
  let page = 0;
  const x = setup(async (a, normal) => {
    if (a.action === "notices") {
      page++;
      return {
        kind: "notices",
        items: [page === 1 ? { ...notice } : { ...creditNotice }],
        next_cursor: page === 1 ? notice.sequence : null,
        last_sequence: page === 1 ? notice.sequence : creditNotice.sequence,
      };
    }
    const result = normal(a);
    if (result.kind === "notice" && result.value.id === creditNotice.id)
      return {
        kind: "notice",
        value: { ...creditNotice, readAt: result.value.readAt },
      };
    return result;
  });
  const targets: unknown[] = [],
    observed: FeedResult[] = [];
  mountHostedFeedHistory({
    box,
    document,
    client: x.client,
    context: MOCK_CONTEXT,
    customerId: customer,
    active: () => box.isConnected,
    navigate: (t) => targets.push(t),
    observe: (r) => observed.push(r),
  });
  const ready = async (predicate: () => boolean) => {
    for (let i = 0; i < 80 && !predicate(); i++)
      await new Promise((resolve) => setTimeout(resolve, 5));
    assert.ok(predicate());
  };
  const button = (label: string) =>
    Array.from(box.querySelectorAll("button")).find(
      (b) => b.textContent === label,
    )!;
  await ready(() => !!button("More history"));
  assert.equal(
    x.calls.filter(
      (r) => r.action.action === "feed" && r.action.request.action === "read",
    ).length,
    0,
  );
  button("More history").click();
  await ready(
    () =>
      page === 2 &&
      !!button("Open related screen") &&
      !button("Open related screen").disabled &&
      !button("More history"),
  );
  const request = x.calls
    .filter(
      (r) =>
        r.action.action === "feed" && r.action.request.action === "notices",
    )
    .at(-1)!;
  if (
    request.action.action === "feed" &&
    request.action.request.action === "notices"
  )
    assert.equal(request.action.request.after, notice.sequence);
  else assert.fail();
  button("Open related screen").click();
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.deepEqual(targets, [notice.target]);
  const markRead = Array.from(box.querySelectorAll("button")).filter(
    (b) => b.textContent === "Mark notification read",
  );
  assert.equal(markRead.length, 2);
  assert.equal(markRead[0].disabled, true);
  assert.equal(markRead[1].disabled, false);
  markRead[1].click();
  await ready(() =>
    observed.some(
      (result) =>
        result.kind === "notice" &&
        result.value.id === creditNotice.id &&
        result.value.readAt !== null,
    ),
  );
  assert.doesNotMatch(box.textContent ?? "", /Core|acknowledgement/);
  assert.ok(
    observed.some((r) => r.kind === "notice" && r.value.readAt !== null),
  );
  button("Published news").click();
  await ready(() => box.textContent?.includes(news.text) ?? false);
  assert.equal(box.querySelector("script"), null);
  assert.equal(
    box.querySelector("a")?.getAttribute("rel"),
    "noopener noreferrer",
  );
  await win.happyDOM.close();
});
