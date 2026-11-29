import test from "node:test";
import assert from "node:assert/strict";
import { Window } from "happy-dom";
import { supportViewport } from "../src/support-timeline.js";

test("history prepends and delayed media retain the reading anchor; new arrivals follow only the bottom", async () => {
  const win = new Window(),
    messages = win.document.createElement("div"),
    row = win.document.createElement("article");
  row.dataset.supportRow = "reply";
  messages.append(row);
  win.document.body.append(messages);
  let height = 600,
    top = 100,
    offset = 120,
    resized!: () => void;
  Object.defineProperties(messages, {
    clientHeight: { get: () => 100 },
    scrollHeight: { get: () => height },
    scrollTop: {
      get: () => top,
      set: (value: number) => {
        top = Math.max(0, Math.min(value, height - 100));
      },
    },
  });
  messages.getBoundingClientRect = () => new win.DOMRect(0, 0, 400, 100);
  row.getBoundingClientRect = () => new win.DOMRect(0, offset - top, 300, 40);
  Object.defineProperty(win, "ResizeObserver", {
    value: class {
      constructor(callback: () => void) {
        resized = callback;
      }
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  });
  const viewport = supportViewport(messages as unknown as HTMLElement);
  try {
    const saved = viewport.capture();
    height += 80;
    offset += 80;
    viewport.restore(saved, true);
    assert.equal(top, 180, "prepend preserves the visible message offset");
    height += 50;
    offset += 50;
    resized();
    assert.equal(top, 230, "late media above the reader preserves the anchor");
    height += 70;
    resized();
    assert.equal(top, 230, "new arrivals below do not pull the reader down");
    top = height - 100;
    messages.dispatchEvent(new win.Event("scroll"));
    height += 40;
    resized();
    assert.equal(
      top,
      height - 100,
      "reader at the bottom follows arrivals and media",
    );
  } finally {
    viewport.dispose();
    await win.happyDOM.abort();
  }
});
