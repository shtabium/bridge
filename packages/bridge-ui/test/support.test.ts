import test from "node:test";
import assert from "node:assert/strict";
import { Window } from "happy-dom";
import { HostedSupportClient, bindHostedSupport } from "../src/support.js";
import type {
  BridgeClient,
  SupportRequest,
  SupportResult,
  SupportTicket,
} from "../../bridge-contracts/src/index.js";
import { MOCK_CONTEXT } from "../src/development.js";
const customer = "11111111-1111-4111-8111-111111111111";
const ticketId = "22222222-2222-4222-8222-222222222222";
const messageId = "33333333-3333-4333-8333-333333333333";
const ticket: SupportTicket = {
  id: ticketId,
  state: "open",
  revision: 3,
  channel: "chat",
  createdAt: "2026-10-23T10:00:00Z",
  resolvedAt: null,
  readSequence: "0",
  unreadCount: "1",
};
const sent: SupportResult = {
  kind: "sent",
  operation_id: messageId,
  ticket_id: ticketId,
  message_id: messageId,
  sequence: "1",
};
function fixture(
  handler?: (request: SupportRequest) => Promise<SupportResult>,
) {
  const calls: SupportRequest[] = [];
  const values = new Map<string, string>();
  const storage = {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => {
      values.set(key, value);
    },
    removeItem: (key: string) => {
      values.delete(key);
    },
  };
  let active = true;
  const client = {
    support: async (request: SupportRequest) => {
      calls.push(structuredClone(request));
      const result = handler ? await handler(request) : await normal(request);
      return { customer_id: customer, request_id: request.request_id, result };
    },
  } as BridgeClient;
  async function normal(request: SupportRequest): Promise<SupportResult> {
    switch (request.action.action) {
      case "feed":
        return {
          kind: "feed",
          value: { kind: "session", scope: "core-" + "a".repeat(32) },
        };
      case "files":
        if (request.action.request.action === "policy")
          return {
            kind: "files",
            value: {
              kind: "policy",
              limits: {
                text_characters: 8000,
                files_per_message: 8,
                file_bytes: 10485760,
                total_file_bytes: 26214400,
              },
              allowed_extensions: ["txt", "png"],
              expected_response_hours: 24,
            },
          };
        throw Error("Unexpected file action");
      case "send":
        return sent;
      case "recover_send":
        return sent;
      case "ticket":
      case "tickets":
        return { kind: "tickets", items: [ticket], next_cursor: null };
      case "messages":
        return {
          kind: "messages",
          ticket_id: ticketId,
          items: [
            {
              id: messageId,
              sequence: "1",
              authorType: "staff",
              text: "Private support reply",
              createdAt: ticket.createdAt,
              deliveryState: "received",
              attachments: [],
            },
          ],
          next_cursor: null,
        };
      case "read":
      case "change":
        return { kind: "accepted", operation_id: messageId };
      default:
        throw Error("Unexpected action");
    }
  }
  return {
    calls,
    values,
    storage,
    client,
    normal,
    deactivate: () => {
      active = false;
    },
    make: (id = customer) =>
      new HostedSupportClient(client, MOCK_CONTEXT, id, storage, () => active),
  };
}

function mountHostedSupport(options: {
  box: HTMLElement;
  document: Document;
  client: BridgeClient;
  context: typeof MOCK_CONTEXT;
  customerId: string;
  active: () => boolean;
  initialTicketId?: string;
  refreshIntervalMs?: number;
  selectedFiles?: () => File[];
  preexistingFooter?: boolean;
}) {
  const { document, box } = options;
  const messages = document.createElement("div"),
    input = document.createElement("textarea"),
    send = document.createElement("button"),
    status = document.createElement("small"),
    historyToggle = document.createElement("button");
  historyToggle.textContent = "Show history";
  send.setAttribute("aria-label", "Send message");
  box.append(messages, input, send, status);
  const binding = bindHostedSupport({
    ...options,
    messages,
    input,
    send,
    historyToggle: historyToggle as unknown as HTMLButtonElement,
    showError: (text) => {
      status.textContent = text;
    },
    message: (text, side, time, extra) => {
      const row = document.createElement("article");
      row.className = `support-message support-message-${side}`;
      const stamp = document.createElement("time");
      stamp.textContent = time;
      const body = document.createElement("div");
      body.className = "support-message-body";
      body.textContent = text;
      row.append(body);
      if (options.preexistingFooter && side === "user") {
        const footer = document.createElement("div");
        footer.className = "support-delivery-footer";
        const indicator = document.createElement("span");
        indicator.className = "support-delivery-indicator";
        footer.append(stamp, indicator);
        row.append(footer);
      } else row.prepend(stamp);
      if (extra) row.append(extra);
      return row;
    },
    fileCard: (text) => {
      const row = document.createElement("div");
      row.textContent = text;
      return row;
    },
    selectedFiles: options.selectedFiles ?? (() => []),
    clearDraft: () => {
      input.value = "";
      input.dispatchEvent(
        new document.defaultView!.Event("input", { bubbles: true }),
      );
    },
  });
  send.onclick = () => {
    void binding.send();
  };
  // These adapter fixtures do not own a popup lifecycle.
  setTimeout(binding.dispose, 1000).unref();
  return binding;
}

test("lost support reply recovers by original key after renderer restart without retaining or resending text", async () => {
  const x = fixture(async (request) => {
    if (request.action.action === "send") throw Error("lost reply");
    return x.normal(request);
  });
  await assert.rejects(x.make().send(null, "My private message"), /lost reply/);
  assert.doesNotMatch([...x.values.values()].join(""), /My private message/);
  const pendingId = x.calls[0]!.request_id;
  const recovered = await x.make().recover();
  assert.equal(recovered?.kind, "sent");
  const recovery = x.calls[1]!.action;
  assert.equal(
    recovery.action === "recover_send" && recovery.submission_key,
    pendingId,
  );
  assert.equal(x.calls.filter((c) => c.action.action === "send").length, 1);
  assert.equal(x.values.size, 0);
});

test("unaccepted send retries only its original normalized payload and identity", async () => {
  let first = true;
  const x = fixture(async (request) => {
    if (request.action.action === "send" && first) {
      first = false;
      throw Error("offline");
    }
    return x.normal(request);
  });
  await assert.rejects(x.make().send(ticketId, "first\r\nsecond"), /offline/);
  await assert.rejects(
    x.make().send(ticketId, "different"),
    /original message/,
  );
  await x.make().send(ticketId, "first\nsecond");
  const sends = x.calls.filter((c) => c.action.action === "send");
  assert.equal(sends.length, 2);
  assert.deepEqual(sends[0]!.action, sends[1]!.action);
  assert.equal(sends[0]!.request_id, sends[1]!.request_id);
});

test("storage failure and closed account context block sends; recovery is account-scoped", async () => {
  const x = fixture();
  x.storage.setItem = () => {
    throw Error("storage unavailable");
  };
  await assert.rejects(x.make().send(null, "private"), /storage unavailable/);
  assert.equal(x.calls.length, 0);
  const y = fixture(async () => {
    throw Error("lost reply");
  });
  await assert.rejects(y.make().send(null, "private"));
  assert.equal(
    y.make("55555555-5555-4555-8555-555555555555").pending,
    undefined,
  );
  y.deactivate();
  await assert.rejects(y.make().recover(), /account or view/);
  assert.equal(y.calls.length, 1);
});

test("ticket state retries use the same original revision and identity", async () => {
  const x = fixture();
  await x.make().change(ticket, "resolved");
  await x.make().change(ticket, "resolved");
  assert.equal(x.calls[0]!.request_id, x.calls[1]!.request_id);
  assert.equal(
    x.calls[0]!.action.action === "change" &&
      x.calls[0]!.action.expected_revision,
    3,
  );
});

test("support view opens as a chat and keeps read state explicit", async () => {
  const w = new Window();
  const d = w.document;
  const box = d.createElement("div");
  d.body.append(box);
  const x = fixture();
  mountHostedSupport({
    box: box as unknown as HTMLElement,
    document: d as unknown as Document,
    client: x.client,
    context: MOCK_CONTEXT,
    customerId: customer,
    active: () => box.isConnected,
  });
  const settle = () => new Promise((resolve) => setTimeout(resolve, 10));
  const click = (text: string) => {
    const b = [...box.querySelectorAll("button")].find((b) =>
      b.textContent?.includes(text),
    );
    assert.ok(b, text);
    b.click();
  };
  try {
    await settle();
    assert.match(box.textContent, /Private support reply/);
    assert.match(
      box.querySelector("article")?.textContent ?? "",
      /Private support reply/,
    );
    assert.equal(
      x.calls.filter((c) => c.action.action === "read").length,
      0,
      "a fixture without visible geometry never acknowledges replies",
    );
    assert.equal(box.textContent?.includes("New conversation"), false);
    assert.equal(box.textContent?.includes("Refresh support"), false);
  } finally {
    w.happyDOM.abort();
  }
});

test("support chat loads all history pages and sends into the active conversation", async () => {
  let resolved = false;
  const x = fixture(async (request) => {
    if (request.action.action === "messages") {
      const second = request.action.after === "1";
      return {
        kind: "messages",
        ticket_id: ticketId,
        items: [
          {
            id: second ? customer : messageId,
            sequence: second ? "2" : "1",
            authorType: "staff",
            text: second ? "Second page reply" : "First page reply",
            createdAt: ticket.createdAt,
            deliveryState: "received",
            attachments: [],
          },
        ],
        next_cursor: second ? null : "1",
      };
    }
    if (request.action.action === "change") {
      resolved = request.action.state === "resolved";
      return { kind: "accepted", operation_id: messageId };
    }
    if (
      request.action.action === "tickets" ||
      request.action.action === "ticket"
    )
      return {
        kind: "tickets",
        items: [
          {
            ...ticket,
            state: resolved ? "resolved" : "reopened",
            revision: resolved ? 4 : 5,
          },
        ],
        next_cursor: null,
      };
    return x.normal(request);
  });
  const w = new Window();
  const d = w.document;
  const box = d.createElement("div");
  d.body.append(box);
  mountHostedSupport({
    box: box as unknown as HTMLElement,
    document: d as unknown as Document,
    client: x.client,
    context: MOCK_CONTEXT,
    customerId: customer,
    active: () => box.isConnected,
  });
  const settle = () => new Promise((resolve) => setTimeout(resolve, 10));
  const click = (label: string) => {
    const b = [...box.querySelectorAll("button")].find((b) =>
      b.textContent?.includes(label),
    );
    assert.ok(b, label);
    b.click();
  };
  try {
    await settle();
    assert.match(box.textContent, /First page reply/);
    assert.match(box.textContent, /Second page reply/);
    const pages = x.calls.filter((c) => c.action.action === "messages");
    assert.equal(
      pages[1]!.action.action === "messages" && pages[1]!.action.after,
      "1",
    );
    const send = () =>
      [...d.querySelectorAll("button")].find(
        (b) => b.getAttribute("aria-label") === "Send message",
      )!;
    assert.equal(send().disabled, true, "empty drafts cannot be sent");
    const input = box.querySelector("textarea")!;
    input.value = "New customer message";
    input.dispatchEvent(new d.defaultView!.Event("input", { bubbles: true }));
    send().click();
    await settle();
    const submission = x.calls.find((c) => c.action.action === "send")!;
    assert.equal(
      submission.action.action === "send" && submission.action.ticket_id,
      ticketId,
    );
    assert.equal(box.textContent?.includes("New conversation"), false);
    assert.equal(box.textContent?.includes("Refresh support"), false);
  } finally {
    box.remove();
    w.happyDOM.abort();
  }
});

test("support prepends older history, removes its exhausted control and retains current rows", async () => {
  const closedId = "44444444-4444-4444-8444-444444444444";
  const closed: SupportTicket = {
    ...ticket,
    id: closedId,
    state: "resolved",
    createdAt: "2026-10-20T10:00:00Z",
    readSequence: "2",
    unreadCount: "0",
  };
  const x = fixture(async (request) => {
    if (request.action.action === "tickets")
      return { kind: "tickets", items: [ticket, closed], next_cursor: null };
    if (request.action.action === "messages") {
      const closedMessage = request.action.ticket_id === closedId;
      return {
        kind: "messages",
        ticket_id: request.action.ticket_id,
        items: [
          {
            id: closedMessage ? closedId : messageId,
            sequence: closedMessage ? "2" : "1",
            authorType: closedMessage ? "staff" : "customer",
            text: closedMessage
              ? "Archived operator reply"
              : "Current user message",
            createdAt: closedMessage ? closed.createdAt : ticket.createdAt,
            deliveryState: "received",
            attachments: [],
          },
        ],
        next_cursor: null,
      };
    }
    return x.normal(request);
  });
  const w = new Window();
  const d = w.document;
  const box = d.createElement("div");
  d.body.append(box);
  mountHostedSupport({
    box: box as unknown as HTMLElement,
    document: d as unknown as Document,
    client: x.client,
    context: MOCK_CONTEXT,
    customerId: customer,
    active: () => box.isConnected,
  });
  for (
    let i = 0;
    i < 40 &&
    ![...box.querySelectorAll("button")].some((button) =>
      button.textContent?.includes("Show history"),
    );
    i++
  )
    await new Promise((resolve) => setTimeout(resolve, 5));
  // Read acknowledgement is part of opening the support view.
  try {
    const history = [...box.querySelectorAll("button")].find((button) =>
      button.textContent?.includes("Show history"),
    )!;
    assert.doesNotMatch(box.textContent ?? "", /Hello!/);
    const current = [...box.querySelectorAll("article")].find((row) =>
      row.textContent?.includes("Current user message"),
    )!;
    assert(
      history.compareDocumentPosition(current) &
        w.Node.DOCUMENT_POSITION_FOLLOWING,
    );
    assert.match(box.textContent, /Current user message/);
    assert.doesNotMatch(box.textContent ?? "", /Archived operator reply/);
    history.click();
    assert.match(box.textContent, /Archived operator reply/);
    assert.equal(history.isConnected, false);
    assert.equal(history.hidden, true);
    const articles = [...box.querySelectorAll("article")];
    assert.match(articles[0]!.textContent!, /Archived operator reply/);
    assert.equal(
      articles.at(-1),
      current,
      "opening history retains the existing message node",
    );
  } finally {
    box.remove();
    await w.happyDOM.close();
  }
});

test("support opens the aggregated history and acknowledges displayed messages", async () => {
  const w = new Window(),
    d = w.document,
    box = d.createElement("div");
  d.body.append(box);
  const x = fixture();
  mountHostedSupport({
    box: box as unknown as HTMLElement,
    document: d as unknown as Document,
    client: x.client,
    context: MOCK_CONTEXT,
    customerId: customer,
    initialTicketId: ticket.id,
    active: () => box.isConnected,
  });
  for (
    let i = 0;
    i < 40 && !box.textContent?.includes("Private support reply");
    i++
  )
    await new Promise((resolve) => setTimeout(resolve, 5));
  assert.match(box.textContent, /Private support reply/);
  const detail = x.calls.find((c) => c.action.action === "tickets");
  assert.equal(detail?.action.action === "tickets", true);
  await w.happyDOM.close();
});

test("attachment-only messages retain original attachment IDs across unknown sends", async () => {
  const x = fixture(async (request) => {
    if (request.action.action === "send") throw Error("lost reply");
    return x.normal(request);
  });
  await assert.rejects(x.make().send(ticketId, "", [messageId]), /lost reply/);
  assert.deepEqual(x.make().pending?.attachmentIds, [messageId]);
  await assert.rejects(
    x.make().send(ticketId, "", [customer]),
    /original message/,
  );
  const result = await x.make().recover();
  assert.equal(result?.kind, "sent");
  assert.equal(x.calls.filter((c) => c.action.action === "send").length, 1);
});

test("attachment cleanup failure keeps the original send receipt recoverable", async () => {
  const x = fixture();
  let fail = true;
  const api = new HostedSupportClient(
    x.client,
    MOCK_CONTEXT,
    customer,
    x.storage,
    () => true,
    () => {
      if (fail) throw Error("cleanup storage denied");
    },
  );
  await assert.rejects(
    api.send(ticketId, "", [messageId]),
    /cleanup storage denied/,
  );
  assert.ok(api.pending);
  assert.equal(x.make().pending?.requestId, api.pending?.requestId);
  fail = false;
  await api.recover();
  assert.equal(api.pending, undefined);
  assert.equal(x.calls.filter((c) => c.action.action === "send").length, 1);
});

test("stalled history does not hold the composer and consecutive sends have independent status rows", async () => {
  let sends = 0;
  const x = fixture(async (request) => {
    if (request.action.action === "messages") return new Promise(() => {});
    if (request.action.action === "send") {
      if (++sends === 1) throw Error("offline");
      return sent;
    }
    return x.normal(request);
  });
  const w = new Window();
  const d = w.document;
  const box = d.createElement("div");
  d.body.append(box);
  mountHostedSupport({
    box: box as unknown as HTMLElement,
    document: d as unknown as Document,
    client: x.client,
    context: MOCK_CONTEXT,
    customerId: customer,
    active: () => box.isConnected,
  });
  try {
    await new Promise((resolve) => setTimeout(resolve, 15));
    const input = box.querySelector("textarea")!;
    const send = box.querySelector(
      '[aria-label="Send message"]',
    )! as unknown as HTMLButtonElement;
    assert.equal(send.disabled, true, "empty drafts cannot be sent");
    input.value = "first message";
    input.dispatchEvent(new w.Event("input", { bubbles: true }));
    send.click();
    await new Promise((resolve) => setTimeout(resolve, 15));
    assert.equal(
      send.disabled,
      true,
      "sending clears and disables an empty draft",
    );
    assert.ok(box.querySelector('[data-delivery-state="unknown"]'));
    assert.ok(box.querySelector('button[aria-label="Delete"]:not([hidden])'));
    assert.ok(
      box.querySelector(
        '[data-delivery-state="unknown"] [data-appearance="progress"]',
      ),
    );
    input.value = "second message";
    input.dispatchEvent(new w.Event("input", { bubbles: true }));
    send.click();
    await new Promise((resolve) => setTimeout(resolve, 15));
    assert.equal(sends, 2);
    assert.equal(
      send.disabled,
      true,
      "sending clears and disables an empty draft",
    );
    assert.ok(
      box.querySelector(
        '[data-delivery-state="sent"] [data-appearance="sent"] svg',
      ),
    );
    assert.equal(box.querySelectorAll(".support-outgoing").length, 2);
  } finally {
    box.remove();
    w.happyDOM.abort();
  }
});

test("the visible chat polls from its latest cursor while ticket refresh and send are stalled", async () => {
  let blockTickets = false;
  let hasReply = false;
  const x = fixture(async (request) => {
    if (request.action.action === "send" || request.action.action === "read")
      return new Promise(() => {});
    if (request.action.action === "tickets" && blockTickets)
      return new Promise(() => {});
    if (request.action.action === "messages")
      return {
        kind: "messages",
        ticket_id: ticketId,
        next_cursor: null,
        items:
          !request.action.after || (request.action.after === "1" && hasReply)
            ? [
                {
                  id: request.action.after
                    ? "44444444-4444-4444-8444-444444444444"
                    : messageId,
                  sequence: request.action.after ? "2" : "1",
                  authorType: "staff",
                  text: request.action.after
                    ? "New operator reply"
                    : "Earlier reply",
                  createdAt: ticket.createdAt,
                  deliveryState: "received",
                  attachments: [],
                },
              ]
            : [],
      };
    return x.normal(request);
  });
  const w = new Window(),
    box = w.document.createElement("div");
  w.document.body.append(box);
  let visibility: DocumentVisibilityState = "visible";
  Object.defineProperty(w.document, "visibilityState", {
    get: () => visibility,
  });
  const binding = mountHostedSupport({
    box: box as unknown as HTMLElement,
    document: w.document as unknown as Document,
    client: x.client,
    context: MOCK_CONTEXT,
    customerId: customer,
    active: () => box.isConnected,
    refreshIntervalMs: 10,
  });
  try {
    for (let i = 0; i < 40 && !box.textContent?.includes("Earlier reply"); i++)
      await new Promise((resolve) => setTimeout(resolve, 5));
    blockTickets = true;
    w.document.dispatchEvent(new w.Event("visibilitychange"));
    hasReply = true;
    box.querySelector("textarea")!.value = "Stalled outgoing message";
    box
      .querySelector("textarea")!
      .dispatchEvent(new w.Event("input", { bubbles: true }));
    (
      box.querySelector(
        '[aria-label="Send message"]',
      )! as unknown as HTMLButtonElement
    ).click();
    for (
      let i = 0;
      i < 80 && !box.textContent?.includes("New operator reply");
      i++
    )
      await new Promise((resolve) => setTimeout(resolve, 5));
    assert.match(box.textContent!, /New operator reply/);
    assert.match(box.textContent!, /Earlier reply/);
    assert.equal(
      x.calls.filter((c) => c.action.action === "tickets").length,
      2,
    );
    assert.ok(
      x.calls.some(
        (c) => c.action.action === "messages" && c.action.after === "1",
      ),
    );
    assert.match(box.textContent!, /Stalled outgoing message/);
    assert(box.querySelector('[data-delivery-state="sending"]'));
    assert.equal(x.calls.filter((c) => c.action.action === "send").length, 1);
    const checks = () =>
      x.calls.filter((c) => c.action.action === "messages").length;
    visibility = "hidden";
    w.document.dispatchEvent(new w.Event("visibilitychange"));
    const hiddenCount = checks();
    await new Promise((resolve) => setTimeout(resolve, 40));
    assert.equal(checks(), hiddenCount);
    visibility = "visible";
    w.document.dispatchEvent(new w.Event("visibilitychange"));
    await new Promise((resolve) => setTimeout(resolve, 10));
    assert.ok(checks() > hiddenCount);
  } finally {
    binding.dispose();
    box.remove();
    w.happyDOM.abort();
  }
});

test("the first support message reaches Core while ticket history is stalled", async () => {
  let release!: () => void;
  const gate = new Promise<void>((resolve) => (release = resolve));
  const x = fixture(async (request) => {
    if (request.action.action === "tickets") await gate;
    return x.normal(request);
  });
  const w = new Window(),
    d = w.document,
    box = d.createElement("div");
  d.body.append(box);
  const binding = mountHostedSupport({
    box: box as unknown as HTMLElement,
    document: d as unknown as Document,
    client: x.client,
    context: MOCK_CONTEXT,
    customerId: customer,
    active: () => box.isConnected,
  });
  try {
    const send = box.querySelector(
      '[aria-label="Send message"]',
    )! as unknown as HTMLButtonElement;
    assert.equal(send.disabled, true, "empty drafts cannot be sent");
    assert.match(box.textContent!, /Tell us what you need help with/);
    box.querySelector("textarea")!.value =
      "Message written before history loaded";
    box
      .querySelector("textarea")!
      .dispatchEvent(new w.Event("input", { bubbles: true }));
    send.click();
    for (
      let i = 0;
      i < 30 && !x.calls.some((c) => c.action.action === "send");
      i++
    )
      await new Promise((resolve) => setTimeout(resolve, 5));
    const sent = x.calls.find((c) => c.action.action === "send");
    assert.ok(sent);
    assert.equal(sent.action.action === "send" && sent.action.ticket_id, null);
  } finally {
    release();
    binding.dispose();
    box.remove();
    await w.happyDOM.abort();
  }
});

test("persisted support messages expose delivery icons and accessible labels", async () => {
  const x = fixture(async (request) =>
    request.action.action === "messages"
      ? {
          kind: "messages",
          ticket_id: ticketId,
          next_cursor: null,
          items: ["queued", "sending", "sent", "blocked", "unknown"].map(
            (state, index) => ({
              id: `${index}3333333-3333-4333-8333-333333333333`,
              sequence: String(index + 1),
              authorType: "customer",
              text: `fixture ${state}`,
              createdAt: "2026-11-15T10:00:00Z",
              deliveryState: state,
              attachments: [],
            }),
          ),
        }
      : x.normal(request),
  );
  const w = new Window();
  const box = w.document.createElement("div");
  w.document.body.append(box);
  mountHostedSupport({
    box: box as unknown as HTMLElement,
    document: w.document as unknown as Document,
    client: x.client,
    context: MOCK_CONTEXT,
    customerId: customer,
    active: () => box.isConnected,
  });
  try {
    await new Promise((resolve) => setTimeout(resolve, 25));
    const rows = box.querySelectorAll("[data-delivery-state]");
    assert.equal(rows.length, 5);
    for (const [state, appearance] of [
      ["sent", "sent"],
      ["queued", "queued"],
      ["sending", "progress"],
      ["blocked", "failed"],
      ["unknown", "unconfirmed"],
    ]) {
      const icon = box.querySelector(
        `[data-delivery-state="${state}"] [data-appearance="${appearance}"]`,
      );
      assert.ok(icon);
      assert.ok(icon.getAttribute("data-tooltip"));
      assert.ok(
        icon.querySelector(".support-delivery-label[role=status]")?.textContent,
      );
      assert.equal(!!icon.querySelector("svg"), appearance !== "progress");
    }
    assert.match(
      box.querySelector('[data-delivery-state="blocked"] .support-limit-error')!
        .textContent!,
      /HelpDesk rejected the message/,
    );
    const delivered = box.querySelector('[data-delivery-state="sent"]')!;
    assert.equal(
      delivered
        .querySelector(".support-delivery-indicator")
        ?.getAttribute("data-tooltip"),
      "Delivered",
    );
    assert.equal(
      delivered
        .querySelector(".support-delivery-indicator")
        ?.hasAttribute("title"),
      false,
    );
    const deliveredIcon = delivered.querySelector(
      ".support-delivery-indicator",
    ) as unknown as HTMLElement;
    deliveredIcon.dispatchEvent(
      new w.Event("pointerover", { bubbles: true }) as unknown as Event,
    );
    const tooltip = w.document.querySelector(
      ".support-delivery-tooltip",
    ) as unknown as HTMLElement;
    assert.equal(tooltip.hidden, false);
    assert.equal(tooltip.textContent, "Delivered");
    deliveredIcon.dispatchEvent(
      new w.Event("pointerout", { bubbles: true }) as unknown as Event,
    );
    assert.equal(tooltip.hidden, true);
    assert.equal(x.calls.filter((c) => c.action.action === "send").length, 0);
  } finally {
    box.remove();
    w.happyDOM.abort();
  }
});

test("support message timestamps sit in the bottom footer and use a 24-hour clock", async () => {
  const x = fixture(async (request) =>
    request.action.action === "messages"
      ? {
          kind: "messages",
          ticket_id: ticketId,
          next_cursor: null,
          items: ["customer", "operator"].map((authorType, index) => ({
            id: `${index + 4}3333333-3333-4333-8333-333333333333`,
            sequence: String(index + 1),
            authorType,
            text: `${authorType} message`,
            createdAt: "2026-11-15T17:05:00Z",
            deliveryState: "sent",
            attachments: [],
          })),
        }
      : x.normal(request),
  );
  const w = new Window();
  const box = w.document.createElement("div");
  w.document.body.append(box);
  const binding = mountHostedSupport({
    box: box as unknown as HTMLElement,
    document: w.document as unknown as Document,
    client: x.client,
    context: MOCK_CONTEXT,
    customerId: customer,
    active: () => box.isConnected,
    preexistingFooter: true,
  });
  try {
    await new Promise((resolve) => setTimeout(resolve, 25));
    const customerRow = box.querySelector(".support-message-user")!;
    const operatorRow = box.querySelector(".support-message-operator")!;
    for (const row of [customerRow, operatorRow]) {
      assert.equal(
        row.lastElementChild?.classList.contains("support-delivery-footer"),
        true,
      );
      const time = row.querySelector(".support-delivery-footer time")!;
      assert.equal(
        time.textContent,
        new Date("2026-11-15T17:05:00Z").toLocaleTimeString("en", {
          hour: "2-digit",
          minute: "2-digit",
          hourCycle: "h23",
        }),
      );
    }
    assert.equal(
      customerRow.querySelector("time")?.hasAttribute("data-tooltip"),
      true,
    );
    assert.equal(
      operatorRow.querySelector("time")?.hasAttribute("data-tooltip"),
      false,
    );
    assert.equal(
      customerRow.querySelectorAll(".support-delivery-indicator").length,
      1,
    );
  } finally {
    binding.dispose();
    box.remove();
    await w.happyDOM.abort();
  }
});

test("support read cursor waits for visible incoming messages and never consumes hidden history", async () => {
  const x = fixture();
  const w = new Window();
  const d = w.document;
  const box = d.createElement("div");
  d.body.append(box);
  let focused = false,
    inView = false;
  Object.defineProperty(d, "hasFocus", { value: () => focused });
  Object.defineProperty(d, "visibilityState", { get: () => "visible" });
  const messages = d.createElement("div"),
    input = d.createElement("textarea"),
    send = d.createElement("button");
  box.append(messages, input, send);
  messages.getBoundingClientRect = () => new w.DOMRect(0, 0, 400, 200);
  const binding = bindHostedSupport({
    client: x.client,
    context: MOCK_CONTEXT,
    customerId: customer,
    document: d as unknown as Document,
    active: () => box.isConnected,
    messages: messages as unknown as HTMLElement,
    input: input as unknown as HTMLTextAreaElement,
    send: send as unknown as HTMLButtonElement,
    showError: () => {},
    message: (text) => {
      const row = d.createElement("article");
      row.textContent = text;
      row.getBoundingClientRect = () =>
        new w.DOMRect(0, inView ? 20 : 500, 300, 40);
      return row as unknown as HTMLElement;
    },
    fileCard: () => d.createElement("div") as unknown as HTMLElement,
    selectedFiles: () => [],
    clearDraft: () => {},
  });
  try {
    await new Promise((r) => setTimeout(r, 80));
    assert.match(messages.textContent, /Private support reply/);
    assert.equal(
      x.calls.filter((c) => c.action.action === "read").length,
      0,
      "background window is not a read",
    );
    focused = true;
    w.dispatchEvent(new w.Event("focus"));
    await new Promise((r) => setTimeout(r, 40));
    assert.equal(
      x.calls.filter((c) => c.action.action === "read").length,
      0,
      "offscreen reply is not a read",
    );
    inView = true;
    messages.dispatchEvent(new w.Event("scroll"));
    await new Promise((r) => setTimeout(r, 50));
    const reads = x.calls.filter((c) => c.action.action === "read");
    assert.equal(reads.length, 1);
    assert.deepEqual(reads[0]!.action, {
      action: "read",
      ticket_id: ticketId,
      sequence: "1",
    });
  } finally {
    binding.dispose();
    w.happyDOM.abort();
  }
});

test("support hides resolved conversations behind Show history and keeps numeric order", async () => {
  const x = fixture(async (request) => {
    if (request.action.action === "tickets")
      return {
        kind: "tickets",
        items: [{ ...ticket, state: "resolved" }],
        next_cursor: null,
      };
    if (request.action.action === "messages")
      return {
        kind: "messages",
        ticket_id: ticketId,
        next_cursor: null,
        items: ["10", "2", "1"].map((sequence) => ({
          id: `row-${sequence}`,
          sequence,
          authorType: "staff",
          text: `Reply ${sequence}`,
          createdAt: ticket.createdAt,
          deliveryState: "received",
          attachments: [],
        })),
      };
    return x.normal(request);
  });
  const w = new Window(),
    box = w.document.createElement("div");
  w.document.body.append(box);
  const binding = mountHostedSupport({
    box: box as unknown as HTMLElement,
    document: w.document as unknown as Document,
    client: x.client,
    context: MOCK_CONTEXT,
    customerId: customer,
    active: () => box.isConnected,
    refreshIntervalMs: 20,
  });
  try {
    await new Promise((r) => setTimeout(r, 35));
    assert.match(
      box.textContent!,
      /Hi! Tell us what you need help with, and our team will take a look\./,
      "an archive-only account gets the friendly new-support greeting",
    );
    const history = [...box.querySelectorAll("button")].find(
      (b) => b.textContent === "Show history",
    )!;
    assert.ok(history);
    history.click();
    assert.deepEqual(
      [...box.querySelectorAll(".support-message-body")].map(
        (row) => row.textContent,
      ),
      ["Reply 1", "Reply 2", "Reply 10"],
    );
    const first = box.querySelector("article");
    await new Promise((r) => setTimeout(r, 40));
    assert.equal(
      box.querySelector("article"),
      first,
      "polling retains existing rows",
    );
    assert.equal(box.querySelectorAll("article").length, 3);
    assert.equal(history.isConnected, false);
  } finally {
    binding.dispose();
    box.remove();
    await w.happyDOM.abort();
  }
});

test("retrying a history failure keeps the draft and hides internal request instructions", async () => {
  let failed = true;
  const x = fixture(async (request) => {
    if (request.action.action === "messages" && failed)
      throw Error(
        "Support request was not confirmed; retry with the same request ID",
      );
    return x.normal(request);
  });
  const w = new Window(),
    box = w.document.createElement("div");
  w.document.body.append(box);
  const binding = mountHostedSupport({
    box: box as unknown as HTMLElement,
    document: w.document as unknown as Document,
    client: x.client,
    context: MOCK_CONTEXT,
    customerId: customer,
    active: () => box.isConnected,
    refreshIntervalMs: 1000,
  });
  try {
    await new Promise((r) => setTimeout(r, 15));
    const status = box.querySelector(
      ".support-history-status",
    )! as unknown as HTMLElement;
    assert.equal(status.hidden, false);
    assert.doesNotMatch(box.textContent!, /request ID/);
    box.querySelector("textarea")!.value = "Preserved draft";
    failed = false;
    status.querySelector("button")!.click();
    await new Promise((r) => setTimeout(r, 60));
    assert.match(box.textContent!, /Private support reply/);
    assert.equal(status.hidden, true);
    assert.equal(status.textContent, "");
    assert.equal(box.querySelector("textarea")!.value, "Preserved draft");
    assert.equal(
      x.calls.some((q) => q.action.action === "send"),
      false,
    );
  } finally {
    binding.dispose();
    box.remove();
    await w.happyDOM.abort();
  }
});

test("an attachment refusal displays the reason next to the unsent message", async () => {
  const x = fixture(async (request) => {
    if (
      request.action.action === "files" &&
      request.action.request.action === "initiate"
    ) {
      const init = request.action.request;
      return {
        kind: "files",
        value: {
          kind: "upload",
          upload: {
            id: ticketId,
            state: "rejected",
            filename: init.filename,
            expectedBytes: init.bytes,
            sha256: init.sha256,
            contentType: init.content_type,
            rejectionCode: "file_type_mismatch",
            expiresAt: "2099-01-01T00:00:00Z",
            contentPath: `/v1/support/widget/uploads/${ticketId}/content`,
            statusPath: `/v1/support/widget/uploads/${ticketId}`,
          },
        },
      };
    }
    return x.normal(request);
  });
  const w = new Window();
  const d = w.document;
  const box = d.createElement("div");
  d.body.append(box);
  const binding = mountHostedSupport({
    box: box as unknown as HTMLElement,
    document: d as unknown as Document,
    client: x.client,
    context: MOCK_CONTEXT,
    customerId: customer,
    active: () => box.isConnected,
    selectedFiles: () => [new File(["incorrect format"], "screenshot.png")],
  });
  try {
    await binding.send();
    for (
      let i = 0;
      i < 40 && !box.querySelector('[data-delivery-state="failed"]');
      i++
    )
      await new Promise((resolve) => setTimeout(resolve, 5));
    const row = box.querySelector('[data-delivery-state="failed"]');
    assert.ok(row);
    assert.ok(row.querySelector('[data-appearance="failed"] svg'));
    assert.match(
      row.querySelector('[role="alert"]')!.textContent!,
      /contents do not match/,
    );
    assert(!x.calls.some((request) => request.action.action === "send"));
  } finally {
    binding.dispose();
    box.remove();
    await w.happyDOM.abort();
  }
});
