import test from "node:test";
import assert from "node:assert/strict";
import { NotificationInbox } from "../src/notification-inbox.js";
import type {
  HostedFeed,
  FeedNotice,
} from "../../bridge-contracts/src/index.js";
import type { HostedFeedClient } from "../src/hosted-feed.js";
const notice = (n: number): FeedNotice => ({
  id: String(n),
  sequence: String(n),
  type: "support.reply",
  sourceOutcome: `support.reply:${n}`,
  readAt: null,
  createdAt: "2026-11-06T00:00:00Z",
  target: { screen: "support", ticketId: "ticket" },
});
const feed: HostedFeed = {
  customerId: "owner",
  notices: [],
  news: [],
  lastSequence: "0",
  moreNotices: false,
  moreNews: false,
  observedAt: "2026-11-06T00:00:00Z",
  stale: false,
  newsStale: false,
};
test("inbox includes old unread rows beyond snapshot and groups observed support replies without losing new arrivals", async () => {
  const inbox = new NotificationInbox();
  let calls = 0;
  await inbox.load(
    {
      notices: async (after: string | null) => {
        calls++;
        return after === null
          ? { items: [notice(1)], next_cursor: "1", last_sequence: "1" }
          : { items: [notice(2)], next_cursor: null, last_sequence: "2" };
      },
    } as HostedFeedClient,
    () => {},
  );
  assert.equal(calls, 2);
  assert.equal(inbox.groups(feed).length, 1);
  assert.equal(inbox.groups(feed)[0].members.length, 2);
  const readAt = "2026-11-06T01:00:00Z";
  inbox.acknowledge({
    kind: "notice_states",
    items: [
      { id: "1", readAt },
      { id: "2", readAt },
    ],
  });
  const stale = structuredClone(feed);
  stale.notices = [
    { ...notice(2), noticeType: "support.reply" },
    { ...notice(3), noticeType: "support.reply" },
  ];
  const group = inbox.groups(stale)[0];
  assert.equal(group.members.filter((n) => !n.readAt).length, 1);
  assert.equal(group.item.id, "3");
  assert.equal(stale.notices[0].readAt, readAt);
});

test("routine access and internal service events stay out of the customer inbox", () => {
  const inbox = new NotificationInbox();
  const visibleFeed = structuredClone(feed);
  for (const [index, type] of [
    "access.updated",
    "support.file.updated",
    "unknown.internal",
    "credit.applied",
    "support.reply",
    "access.revoked",
  ].entries()) {
    const item = { ...notice(index + 1), type };
    inbox.notices.set(item.id, item);
  }
  assert.deepEqual(
    inbox
      .groups(visibleFeed)
      .map((g) => g.item.type)
      .sort(),
    ["access.revoked", "credit.applied", "support.reply"],
  );
});

test("account invalidation during an inbox load fetches the newer page before settling", async () => {
  const inbox = new NotificationInbox();
  let release!: () => void;
  const paused = new Promise<void>((resolve) => {
    release = resolve;
  });
  let calls = 0;
  const api = {
    notices: async () => {
      const call = ++calls;
      if (call === 1) await paused;
      return {
        items: [notice(call)],
        next_cursor: null,
        last_sequence: String(call),
      };
    },
  } as unknown as HostedFeedClient;
  const first = inbox.load(api, () => {});
  const burst = inbox.load(api, () => {}, true);
  assert.equal(first, burst);
  release();
  await burst;
  assert.equal(calls, 2);
  assert.equal(inbox.groups(feed)[0].item.id, "2");
});

test("canonical support reads dismiss the group and a later reply creates a new unread group", () => {
  const inbox = new NotificationInbox();
  inbox.notices.set("1", notice(1));
  const visible = () =>
    inbox
      .groups(feed)
      .filter(
        (group) =>
          group.item.type !== "support.reply" ||
          group.members.some((row) => row.readAt === null),
      );
  assert.equal(visible().length, 1);
  inbox.acknowledge({
    kind: "notice_states",
    items: [{ id: "1", readAt: "2026-11-15T10:00:00Z" }],
  });
  assert.equal(visible().length, 0);
  inbox.notices.set("2", notice(2));
  assert.equal(visible().length, 1);
  assert.equal(
    visible()[0].members.filter((row) => row.readAt === null).length,
    1,
  );
});
