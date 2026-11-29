import test from "node:test";
import assert from "node:assert/strict";
import { Window } from "happy-dom";
import {
  supportHistory,
  clearSupportHistory,
  supportRefreshStart,
} from "../src/support-history.js";
import { MOCK_CONTEXT } from "../src/development.js";
import type {
  BridgeClient,
  SupportRequest,
  SupportTicket,
  SupportMessage,
} from "../../bridge-contracts/src/index.js";
test("history survives view replacement, isolates account and service, and clears on sign-out", async () => {
  const win = new Window();
  let scope = "core-" + "a".repeat(32);
  const client = {
    support: async (q: SupportRequest) => ({
      customer_id: q.customer_id,
      request_id: q.request_id,
      result: { kind: "feed", value: { kind: "session", scope } },
    }),
  } as BridgeClient;
  const options = {
    client,
    document: win.document as unknown as Document,
    context: MOCK_CONTEXT,
    customerId: "owner",
    active: () => true,
  };
  const cache = supportHistory(options);
  await cache.load();
  const ticket: SupportTicket = {
    id: "ticket",
    state: "open",
    channel: "chat",
    createdAt: "2026-11-06T00:00:00Z",
    resolvedAt: null,
    revision: 1,
    unreadCount: "1",
    readSequence: "0",
  };
  cache.save([ticket], {
    ticket: [
      {
        id: "message",
        text: "retained reply",
        sequence: "1",
        createdAt: ticket.createdAt,
        authorType: "staff",
        deliveryState: "received",
        attachments: [],
      },
    ],
  });
  assert.equal(
    supportHistory(options).current()?.pages.ticket[0].text,
    "retained reply",
  );
  assert.equal(
    supportHistory({ ...options, customerId: "other" }).current(),
    undefined,
  );
  scope = "core-" + "b".repeat(32);
  const changed = supportHistory(options);
  await changed.load();
  assert.equal(changed.current(), undefined);
  cache.save([ticket], {});
  clearSupportHistory(client, options.document);
  assert.equal(supportHistory(options).current(), undefined);
  await win.happyDOM.abort();
});

test("old pending and failed-fetch attachments refresh beyond the latest history page and settle", () => {
  const rows: SupportMessage[] = Array.from({ length: 120 }, (_, index) => ({
    id: `message-${index}`,
    sequence: String(index + 1),
    text: "reply",
    authorType: "staff",
    createdAt: "2026-11-07T00:00:00Z",
    deliveryState: "received",
    attachments: [],
  }));
  assert.equal(supportRefreshStart(rows, true), 70);
  const file = {
    id: "file",
    filename: "original.mp4",
    expectedBytes: "33595",
    contentType: "video/mp4",
    detectedType: null,
    rejectionCode: null,
    state: "pending",
  };
  rows[4]!.attachments = [file];
  assert.equal(supportRefreshStart(rows, true), 4);
  file.state = "fetch_failed";
  assert.equal(supportRefreshStart(rows, true), 4);
  file.state = "ready";
  assert.equal(supportRefreshStart(rows, true), 70);
  assert.equal(supportRefreshStart(rows, false), 0);
});

test("automatic support preparation uses memory without opening persistent history storage", async () => {
  const { warmSupportHistory } = await import("../src/support-history.js");
  const win = new Window();
  let opens = 0;
  Object.defineProperty(win, "indexedDB", {
    value: {
      open() {
        opens++;
        throw Error("blocked storage");
      },
    },
  });
  const ticket: SupportTicket = {
    id: "ticket",
    state: "open",
    channel: "chat",
    createdAt: "2026-11-15T00:00:00Z",
    resolvedAt: null,
    revision: 1,
    readSequence: "0",
    unreadCount: "0",
  };
  const client = {
    support: async (q: SupportRequest) => ({
      customer_id: q.customer_id,
      request_id: q.request_id,
      result:
        q.action.action === "feed"
          ? {
              kind: "feed",
              value: { kind: "session", scope: "core-" + "a".repeat(32) },
            }
          : q.action.action === "tickets"
            ? { kind: "tickets", items: [ticket], next_cursor: null }
            : {
                kind: "messages",
                ticket_id: ticket.id,
                items: [],
                next_cursor: null,
              },
    }),
  } as BridgeClient;
  const options = {
    client,
    document: win.document as unknown as Document,
    context: MOCK_CONTEXT,
    customerId: "owner",
    active: () => true,
  };
  try {
    await warmSupportHistory(options);
    assert.equal(opens, 0);
    assert.equal(supportHistory(options).current()?.tickets[0].id, ticket.id);
  } finally {
    await win.happyDOM.abort();
  }
});

test("background preparation reaches the newest page beyond 500 messages while retaining a bounded tail", async () => {
  const { warmSupportHistory } = await import("../src/support-history.js");
  const win = new Window();
  const ticket: SupportTicket = {
    id: "ticket",
    state: "open",
    channel: "chat",
    createdAt: "2026-11-15T00:00:00Z",
    resolvedAt: null,
    revision: 1,
    readSequence: "0",
    unreadCount: "0",
  };
  let pages = 0;
  const client = {
    support: async (q: SupportRequest) => {
      const action = q.action;
      let result;
      if (action.action === "feed")
        result = {
          kind: "feed",
          value: { kind: "session", scope: "core-" + "a".repeat(32) },
        };
      else if (action.action === "tickets")
        result = { kind: "tickets", items: [ticket], next_cursor: null };
      else if (action.action === "messages") {
        pages++;
        const start = Number(action.after ?? 0),
          end = Math.min(600, start + 250);
        result = {
          kind: "messages",
          ticket_id: ticket.id,
          next_cursor: end < 600 ? String(end) : null,
          items: Array.from({ length: end - start }, (_, i) => ({
            id: `row-${start + i + 1}`,
            sequence: String(start + i + 1),
            authorType: "staff",
            text: "reply",
            createdAt: ticket.createdAt,
            deliveryState: "received",
            attachments: [],
          })),
        };
      } else throw Error("Unexpected mutation");
      return { customer_id: q.customer_id, request_id: q.request_id, result };
    },
  } as BridgeClient;
  const options = {
    client,
    document: win.document as unknown as Document,
    context: MOCK_CONTEXT,
    customerId: "owner",
    active: () => true,
  };
  try {
    await warmSupportHistory(options);
    const rows = supportHistory(options).current()!.pages.ticket;
    assert.equal(pages, 3);
    assert.equal(rows.length, 500);
    assert.equal(rows[0].sequence, "101");
    assert.equal(rows.at(-1)!.sequence, "600");
  } finally {
    await win.happyDOM.abort();
  }
});
