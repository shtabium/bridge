import test from "node:test";
import assert from "node:assert/strict";
import { Window } from "happy-dom";
import { subscribePreview } from "./live.mjs";
const flush = () => new Promise((resolve) => setImmediate(resolve));
function fixture() {
  const view = new Window({ url: "http://localhost:5173/" });
  const timers = new Map();
  let id = 0;
  view.setTimeout = (callback, delay) => {
    timers.set(++id, { callback, delay });
    return id;
  };
  view.clearTimeout = (id) => timers.delete(id);
  return { view, timers };
}
test("embedded previews use no network and accept only their own parent's state", async () => {
  const { view, timers } = fixture();
  const requests = [];
  const parent = { postMessage: (data) => requests.push(data) };
  Object.defineProperty(view, "parent", { value: parent });
  let fetches = 0,
    updates = 0;
  view.fetch = async () => {
    fetches++;
    throw Error("Iframe must not fetch");
  };
  const close = subscribePreview(view, { state: () => updates++ });
  assert.equal(fetches, 0);
  assert.equal(timers.size, 0);
  assert.equal(requests[0].type, "bridge-preview-ready");
  const send = (origin, source) =>
    view.dispatchEvent(
      new view.MessageEvent("message", {
        origin,
        source,
        data: {
          type: "bridge-preview-state",
          state: { versions: { launcher: 1 } },
        },
      }),
    );
  send("https://unrelated.example", parent);
  send(view.location.origin, {});
  assert.equal(updates, 0);
  send(view.location.origin, parent);
  assert.equal(updates, 1);
  close();
  send(view.location.origin, parent);
  assert.equal(updates, 1);
  await view.happyDOM.abort();
});
test("one top-level short request feeds all its frames and answers late frame readiness", async () => {
  const { view, timers } = fixture();
  let fetches = 0;
  const state = {
    versions: { launcher: 1, tray: 1, injected: 1 },
    instance: "one",
    workbench: 0,
    error: "",
  };
  view.fetch = async () => {
    fetches++;
    return { ok: true, json: async () => state };
  };
  const received = [];
  const frame = view.document.createElement("iframe");
  const target = { postMessage: (data) => received.push(data) };
  Object.defineProperty(frame, "contentWindow", { value: target });
  view.document.body.append(frame);
  const close = subscribePreview(view, {});
  await flush();
  assert.equal(fetches, 1);
  assert.equal(received.length, 1);
  assert.equal(received[0].type, "bridge-preview-state");
  assert.equal([...timers.values()].length, 1);
  view.dispatchEvent(
    new view.MessageEvent("message", {
      origin: view.location.origin,
      source: target,
      data: { type: "bridge-preview-ready" },
    }),
  );
  assert.equal(received.length, 2);
  assert.equal(fetches, 1);
  close();
  assert.equal(timers.size, 0);
  await view.happyDOM.abort();
});
test("server outages back off without losing automatic recovery", async () => {
  const { view, timers } = fixture();
  let requests = 0,
    unavailable = 0,
    updates = 0,
    offline = false;
  const state = { instance: "original", versions: { landing: 1 } };
  view.fetch = async () => {
    requests++;
    if (offline) throw Error("offline");
    return { ok: true, json: async () => ({ ...state }) };
  };
  const close = subscribePreview(view, {
    state: () => updates++,
    stopped: () => unavailable++,
  });
  const tick = async () => {
    const [id, timer] = [...timers.entries()][0];
    timers.delete(id);
    timer.callback();
    await flush();
  };
  await flush();
  assert.equal(updates, 1);
  offline = true;
  for (let i = 0; i < 8; i++) await tick();
  assert.equal(unavailable, 1);
  assert.equal(timers.size, 1);
  assert.equal([...timers.values()][0].delay, 10000);
  offline = false;
  await tick();
  assert.equal(updates, 2, "unchanged state still clears the unavailable UI");
  state.instance = "restarted";
  await tick();
  assert.equal(updates, 3, "a new server instance is delivered for reload");
  assert.equal([...timers.values()][0].delay, 500);
  close();
  assert.equal(timers.size, 0);
  const count = requests;
  view.dispatchEvent(
    new view.MessageEvent("message", {
      data: { type: "bridge-preview-ready" },
    }),
  );
  assert.equal(requests, count);
  await view.happyDOM.abort();
});

test("an embedded Landing relays state and recovery to its nested demo without fetching", async () => {
  const { view, timers } = fixture();
  const parent = { postMessage() {} };
  Object.defineProperty(view, "parent", { value: parent });
  view.fetch = async () => {
    throw Error("An embedded view must not fetch");
  };
  const received = [];
  const child = { postMessage: (data) => received.push(data) };
  const frame = view.document.createElement("iframe");
  Object.defineProperty(frame, "contentWindow", { value: child });
  view.document.body.append(frame);
  const close = subscribePreview(view, {});
  const send = (source, data, origin = view.location.origin) =>
    view.dispatchEvent(
      new view.MessageEvent("message", { source, origin, data }),
    );
  const state = { instance: "one", versions: { "landing-demo": 2 } };
  send(parent, { type: "bridge-preview-state", state });
  assert.equal(received.length, 1);
  send(child, { type: "bridge-preview-ready" });
  assert.equal(received.length, 2, "late nested frames receive cached state");
  send({}, { type: "bridge-preview-ready" });
  send(
    parent,
    { type: "bridge-preview-state", state: {} },
    "https://unrelated.example",
  );
  assert.equal(received.length, 2);
  send(parent, { type: "bridge-preview-stopped" });
  assert.equal(received[2].type, "bridge-preview-stopped");
  send(parent, { type: "bridge-preview-state", state });
  assert.equal(received[3].type, "bridge-preview-state");
  assert.equal(timers.size, 0);
  close();
  await view.happyDOM.abort();
});
