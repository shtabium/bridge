import type { FileResult } from "../../bridge-contracts/src/index.js";
import test from "node:test";
import assert from "node:assert/strict";
import { Window } from "happy-dom";
import {
  SupportOutbox,
  acquireSupportOutbox,
  clearSupportOutboxes,
} from "../src/support-outbox.js";
import { MOCK_CONTEXT } from "../src/development.js";
import type {
  BridgeClient,
  SupportRequest,
  SupportResult,
} from "../../bridge-contracts/src/index.js";
const customer = "11111111-1111-4111-8111-111111111111";
const ticket = "22222222-2222-4222-8222-222222222222";
const message = "33333333-3333-4333-8333-333333333333";
const sent: SupportResult = {
  kind: "sent",
  operation_id: message,
  ticket_id: ticket,
  message_id: message,
  sequence: "1",
};
const settle = async (condition: () => boolean) => {
  const deadline = Date.now() + 2000;
  while (!condition()) {
    assert(Date.now() < deadline, "support operation failed to settle");
    await new Promise((resolve) => setTimeout(resolve, 2));
  }
};
function fixture(
  handler: (r: SupportRequest) => Promise<SupportResult>,
  timeout = 100,
) {
  const win = new Window();
  const requests: SupportRequest[] = [];
  let active = true;
  const options = {
    client: {
      support: async (r: SupportRequest) => {
        requests.push(structuredClone(r));
        return {
          customer_id: customer,
          request_id: r.request_id,
          result: await handler(r),
        };
      },
    } as BridgeClient,
    context: MOCK_CONTEXT,
    customerId: customer,
    storage: win.localStorage as unknown as Storage,
    active: () => active,
    changed: () => {},
    confirmed: () => {},
    requestTimeoutMs: timeout,
  };
  const box = new SupportOutbox(options);
  return {
    win,
    options,
    box,
    requests,
    close: () => {
      active = false;
      win.happyDOM.abort();
    },
  };
}

test("a stalled send does not block later messages; retry reconciles instead of duplicating", async () => {
  let sends = 0;
  const x = fixture(async (r) => {
    if (r.action.action === "send") {
      if (++sends === 1) return new Promise(() => {});
      return sent;
    }
    if (r.action.action === "recover_send") return sent;
    throw Error("unexpected operation");
  }, 25);
  try {
    const first = x.box.enqueue(ticket, "first private text", []);
    const second = x.box.enqueue(ticket, "second private text", []);
    await settle(() => second.phase === "sent");
    await settle(() => first.phase === "unknown");
    assert.match(first.error!, /not confirmed/);
    const raw = Array.from(
      { length: x.win.localStorage.length },
      (_, i) => x.win.localStorage.getItem(x.win.localStorage.key(i)!)!,
    ).join("");
    assert.doesNotMatch(raw, /first private text|second private text/);
    x.box.retry(first);
    await settle(() => first.phase === "sent");
    assert.equal(sends, 2);
    const original = x.requests.find((r) => r.action.action === "send")!;
    const recovered = x.requests.find(
      (r) => r.action.action === "recover_send",
    )!;
    assert.equal(
      recovered.action.action === "recover_send" &&
        recovered.action.submission_key,
      original.request_id,
    );
  } finally {
    x.close();
  }
});

test("an unaccepted retry keeps its original identity while a different message sends independently", async () => {
  let firstSend = true;
  const x = fixture(async (r) => {
    if (r.action.action === "recover_send")
      return { kind: "pending_send", state: "not_found" };
    if (r.action.action === "send") {
      if (firstSend) {
        firstSend = false;
        throw Error("offline");
      }
      return sent;
    }
    throw Error("unexpected operation");
  });
  try {
    const first = x.box.enqueue(ticket, "original", []);
    await settle(() => first.phase === "unknown");
    const second = x.box.enqueue(ticket, "different", []);
    await settle(() => second.phase === "sent");
    x.box.retry(first);
    await settle(() => first.phase === "sent");
    const sends = x.requests.filter((r) => r.action.action === "send");
    assert.equal(sends[0]!.request_id, sends[2]!.request_id);
    assert.deepEqual(sends[0]!.action, sends[2]!.action);
    assert.notEqual(sends[0]!.request_id, sends[1]!.request_id);
  } finally {
    x.close();
  }
});

test("restored outbox reconciles receipt metadata without storing or replaying bodies", async () => {
  let sends = 0;
  const x = fixture(async (r) => {
    if (r.action.action === "send") {
      sends++;
      throw Error("lost reply");
    }
    if (r.action.action === "recover_send") return sent;
    throw Error("unexpected operation");
  });
  try {
    const original = x.box.enqueue(ticket, "private body", []);
    await settle(() => original.phase === "unknown");
    const restored = new SupportOutbox(x.options);
    assert.equal(restored.items.length, 1);
    assert.equal(restored.items[0]!.text, undefined);
    restored.retry(restored.items[0]!);
    await settle(() => restored.items[0]!.phase === "sent");
    assert.equal(sends, 1);
  } finally {
    x.close();
  }
});

test("a rejected upload is a visible per-item failure and does not contaminate the next message", async () => {
  const uploadId = "44444444-4444-4444-8444-444444444444";
  const x = fixture(async (r) => {
    if (r.action.action === "send") {
      assert.deepEqual(r.action.attachment_ids, []);
      return sent;
    }
    if (r.action.action !== "files") throw Error("unexpected operation");
    const action = r.action.request;
    if (action.action === "policy")
      return {
        kind: "files",
        value: {
          kind: "policy",
          allowed_extensions: [],
          expected_response_hours: 24,
          limits: {
            text_characters: 8000,
            files_per_message: 8,
            file_bytes: 10485760,
            total_file_bytes: 26214400,
          },
        },
      };
    if (action.action === "initiate")
      return {
        kind: "files",
        value: {
          kind: "upload",
          upload: {
            id: uploadId,
            state: "rejected",
            filename: action.filename,
            expectedBytes: action.bytes,
            sha256: action.sha256,
            contentType: action.content_type,
            rejectionCode: "file_type_mismatch",
            expiresAt: "2099-01-01T00:00:00Z",
            contentPath: `/v1/support/uploads/${uploadId}/content`,
            statusPath: `/v1/support/uploads/${uploadId}`,
          },
        },
      };
    throw Error("unexpected file operation");
  });
  try {
    const file = new File(["test"], "movie.mp4");
    const first = x.box.enqueue(ticket, "", [file]);
    await settle(() => first.phase === "failed");
    assert.match(first.failureReason!, /contents do not match/);
    const second = x.box.enqueue(ticket, "text still works", []);
    await settle(() => second.phase === "sent");
  } finally {
    x.close();
  }
});

test("restored original draft retries the same request and rejects different text", async () => {
  let first = true;
  const x = fixture(async (r) => {
    if (r.action.action === "send") {
      if (first) {
        first = false;
        throw Error("offline");
      }
      return sent;
    }
    if (r.action.action === "recover_send")
      return { kind: "pending_send", state: "not_found" };
    throw Error("unexpected operation");
  });
  try {
    const item = x.box.enqueue(ticket, "original\r\ntext", []);
    await settle(() => item.phase === "unknown");
    const restored = new SupportOutbox(x.options);
    const recovered = restored.items[0]!;
    await assert.rejects(
      restored.restoreAndRetry(recovered, "different", []),
      /does not match/,
    );
    assert.equal(
      x.requests.filter((r) => r.action.action === "send").length,
      1,
    );
    assert.equal(
      await restored.restoreAndRetry(recovered, "original\ntext", []),
      true,
    );
    await settle(() => recovered.phase === "sent");
    const requests = x.requests.filter((r) => r.action.action === "send");
    assert.equal(requests[0]!.request_id, requests[1]!.request_id);
    assert.deepEqual(requests[0]!.action, requests[1]!.action);
  } finally {
    x.close();
  }
});

test("simultaneous views preserve independent recovery markers and legacy Telegram metadata is discarded", async () => {
  const x = fixture(async () => {
    throw Error("offline");
  });
  try {
    const other = new SupportOutbox(x.options);
    const first = x.box.enqueue(ticket, "view one", []);
    const second = other.enqueue(ticket, "view two", []);
    await settle(() => first.phase === "unknown" && second.phase === "unknown");
    x.win.localStorage.setItem(
      `shtabium.bridge.support-send.v1.${MOCK_CONTEXT.installation_id}.${MOCK_CONTEXT.host_id}.${customer}`,
      "broken",
    );
    const restored = new SupportOutbox(x.options);
    assert.equal(restored.items.length, 2);
    assert.equal(restored.recoveryErrors.length, 0);
    assert.deepEqual(
      new Set(restored.items.map((i) => i.id)),
      new Set([first.id, second.id]),
    );
    const third = restored.enqueue(ticket, "new message", []);
    await settle(() => third.phase === "unknown");
    assert.equal(
      x.requests.filter((r) => r.action.action === "send").length,
      3,
    );
  } finally {
    x.close();
  }
});

test("a lost send is reconciled automatically with no second send", async () => {
  let sends = 0;
  const x = fixture(async (r) => {
    if (r.action.action === "send") {
      sends++;
      return new Promise(() => {});
    }
    if (r.action.action === "recover_send") return sent;
    throw Error("unexpected action");
  }, 25);
  try {
    const box = new SupportOutbox({ ...x.options, retryDelayMs: 5 });
    const item = box.enqueue(ticket, "automatically recovered", []);
    await settle(() => item.phase === "sent");
    assert.equal(sends, 1);
    assert.equal(
      x.requests.filter((r) => r.action.action === "recover_send").length,
      1,
    );
  } finally {
    x.close();
  }
});

test("view replacement retains an outgoing body and its original send identity", async () => {
  let finish!: () => void;
  const wait = new Promise<void>((r) => {
    finish = r;
  });
  const x = fixture(async (r) => {
    if (r.action.action === "send") {
      await wait;
      return sent;
    }
    throw Error("unexpected action");
  }, 1000);
  try {
    const first = acquireSupportOutbox(x.options);
    const item = first.enqueue(ticket, "retain until accepted", []);
    await settle(() => x.requests.length === 1);
    const second = acquireSupportOutbox({ ...x.options, changed: () => {} });
    assert.equal(second, first);
    assert.equal(second.items[0]?.text, "retain until accepted");
    finish();
    await settle(() => item.phase === "sent");
    assert.equal(
      x.requests.filter((r) => r.action.action === "send").length,
      1,
    );
  } finally {
    clearSupportOutboxes(x.options.client);
    x.close();
  }
});

test("an unaccepted legacy item can be deleted without resending or leaving recovery markers", async () => {
  const x = fixture(async (r) => {
    if (r.action.action === "send") throw Error("lost reply");
    if (r.action.action === "recover_send")
      return { kind: "pending_send", state: "not_found" };
    if (r.action.action === "discard_send")
      return { kind: "accepted", operation_id: message };
    throw Error("unexpected action");
  });
  try {
    const original = x.box.enqueue(
      ticket,
      "old body unavailable after process restart",
      [],
    );
    await settle(() => original.phase === "unknown");
    const restored = new SupportOutbox(x.options),
      item = restored.items[0]!;
    restored.retry(item);
    await settle(() => item.phase === "failed");
    await restored.discard(item);
    assert.equal(restored.items.length, 0);
    assert.equal(x.win.localStorage.length, 0);
    assert.equal(
      x.requests.filter((r) => r.action.action === "send").length,
      1,
    );
  } finally {
    x.close();
  }
});

test("repeated deletion cannot remove a different pending message", async () => {
  const x = fixture(async (r) => {
    if (r.action.action === "send") throw Error("offline");
    if (r.action.action === "discard_send")
      return { kind: "accepted", operation_id: message };
    throw Error("unexpected action");
  });
  try {
    const first = x.box.enqueue(ticket, "first", []),
      second = x.box.enqueue(ticket, "second", []);
    await settle(() => first.phase === "unknown" && second.phase === "unknown");
    await Promise.all([x.box.discard(first), x.box.discard(first)]);
    assert.deepEqual(x.box.items, [second]);
    assert.equal(
      x.requests.filter((r) => r.action.action === "discard_send").length,
      1,
    );
  } finally {
    x.close();
  }
});

test("an unconfirmed first message does not block a second message in a new HelpDesk conversation", async () => {
  let firstRequestId: string | undefined;
  let recoveredRequestId: string | undefined;
  const x = fixture(async (request) => {
    if (request.action.action === "recover_send") {
      recoveredRequestId = request.action.submission_key;
      return sent;
    }
    if (request.action.action === "send") {
      assert.equal(request.action.ticket_id, null);
      if (request.action.text === "first") {
        firstRequestId = request.request_id;
        throw Error("lost creation receipt");
      }
      return sent;
    }
    throw Error("unexpected");
  });
  try {
    const first = x.box.enqueue(null, "first", []);
    const second = x.box.enqueue(null, "second", []);
    await settle(() => first.phase === "unknown" && second.phase === "sent");
    assert.ok(firstRequestId);
    x.box.retry(first);
    await settle(() => first.phase === "sent");
    assert.equal(recoveredRequestId, firstRequestId);
    assert.equal(
      x.requests.filter((request) => request.action.action === "send").length,
      2,
    );
  } finally {
    x.close();
  }
});

test("transient attachment failures stop after three attempts and retain a safe reason", async () => {
  const x = fixture(async () => {
    throw Error("Secret response text (code: helpdesk_unavailable).");
  });
  Object.assign(x.options, { retryDelayMs: 5 });
  try {
    const item = x.box.enqueue(ticket, "", [new File(["test"], "support.txt")]);
    await settle(() => item.phase === "failed");
    assert.equal(item.attempts, 3);
    assert.equal(x.requests.length, 3);
    assert.match(item.failureReason!, /could not upload/);
    assert.doesNotMatch(item.failureReason!, /Secret/);
  } finally {
    x.close();
  }
});

test("attachments send using a successful commit receipt even when file status is unavailable", async () => {
  const id = "44444444-4444-4444-8444-444444444444";
  let upload: Extract<FileResult, { kind: "upload" }>["upload"] | undefined;
  const x = fixture(async (request) => {
    if (request.action.action === "send") {
      assert.deepEqual(request.action.attachment_ids, [id]);
      assert.equal(request.action.text, "");
      return sent;
    }
    assert.equal(request.action.action, "files");
    const action = request.action.request;
    let value: FileResult;
    switch (action.action) {
      case "policy":
        value = {
          kind: "policy",
          limits: {
            text_characters: 20000,
            files_per_message: 10,
            file_bytes: 10485760,
            total_file_bytes: 104857600,
          },
          allowed_extensions: ["txt"],
          expected_response_hours: 24,
        };
        break;
      case "initiate":
        upload = {
          id,
          state: "pending",
          filename: action.filename,
          expectedBytes: action.bytes,
          sha256: action.sha256,
          contentType: action.content_type,
          rejectionCode: null,
          expiresAt: "2099-01-01T00:00:00Z",
          contentPath: `/v1/support/widget/uploads/${id}/content`,
          statusPath: `/v1/support/widget/uploads/${id}`,
        };
        value = { kind: "upload", upload };
        break;
      case "chunk":
        value = {
          kind: "offset",
          upload_id: id,
          offset: action.offset + action.hex.length / 2,
        };
        break;
      case "commit":
        value = { kind: "upload", upload: { ...upload!, state: "ready" } };
        break;
      default:
        throw Error("File status unavailable");
    }
    return { kind: "files", value };
  });
  try {
    const item = x.box.enqueue(ticket, "", [
      new File(["attachment only"], "support.txt"),
    ]);
    await settle(() => item.phase === "sent");
    assert.equal(
      x.requests.some(
        (request) =>
          request.action.action === "files" &&
          request.action.request.action === "status",
      ),
      false,
    );
  } finally {
    x.close();
  }
});
