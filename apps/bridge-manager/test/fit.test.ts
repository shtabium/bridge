import test from "node:test";
import assert from "node:assert/strict";
import { Window } from "happy-dom";
import { fitContent } from "../src/fit.js";

test("content fitting follows changes, deduplicates stable height and stops after disposal", async () => {
  const window = new Window();
  const document = window.document as unknown as Document;
  document.body.innerHTML = "<main></main>";
  const surface = document.querySelector("main")!;
  let height = 310.4;
  surface.getBoundingClientRect = () => ({ height }) as DOMRect;
  const calls: number[] = [];
  const stop = fitContent(document, surface, {
    async invoke<T>(command: string, args?: Record<string, unknown>) {
      assert.equal(command, "fit_window");
      calls.push(Number(args?.height));
      return undefined as T;
    },
  });
  const settle = () => new Promise((resolve) => setTimeout(resolve, 120));
  try {
    await settle();
    assert.deepEqual(calls, [311]);
    surface.textContent = "Still same height";
    await settle();
    assert.deepEqual(calls, [311]);
    height = 428;
    surface.textContent = "An error adds content";
    await settle();
    assert.deepEqual(calls, [311, 428]);
    stop();
    height = 610;
    surface.textContent = "Disposed";
    await settle();
    assert.deepEqual(calls, [311, 428]);
  } finally {
    stop();
    await window.happyDOM.close();
  }
});

test("content changes during a pending fit are applied after completion", async () => {
  const window = new Window();
  const document = window.document as unknown as Document;
  const surface = document.createElement("main");
  document.body.append(surface);
  let height = 310;
  surface.getBoundingClientRect = () => ({ height }) as DOMRect;
  const calls: number[] = [];
  let finish: (() => void) | undefined;
  const stop = fitContent(document, surface, {
    async invoke<T>() {
      calls.push(height);
      if (calls.length === 1)
        await new Promise<void>((resolve) => {
          finish = resolve;
        });
      return undefined as T;
    },
  });
  try {
    await new Promise((resolve) => setTimeout(resolve, 100));
    height = 460;
    surface.textContent = "Updated while fitting";
    await new Promise((resolve) => setTimeout(resolve, 100));
    assert.deepEqual(calls, [310]);
    finish!();
    await new Promise((resolve) => setTimeout(resolve, 120));
    assert.deepEqual(calls, [310, 460]);
  } finally {
    finish?.();
    stop();
    await window.happyDOM.close();
  }
});

test("failed hidden-window fitting retries on focus and a disposed pending fit never schedules again", async () => {
  const window = new Window();
  const document = window.document as unknown as Document;
  const surface = document.createElement("main");
  document.body.append(surface);
  surface.getBoundingClientRect = () => ({ height: 340 }) as DOMRect;
  let calls = 0;
  let finish!: () => void;
  const stop = fitContent(document, surface, {
    async invoke<T>() {
      calls++;
      if (calls === 1) throw Error("Hidden");
      await new Promise<void>((resolve) => {
        finish = resolve;
      });
      return undefined as T;
    },
  });
  const settle = () => new Promise((resolve) => setTimeout(resolve, 120));
  try {
    await settle();
    window.dispatchEvent(new window.Event("focus"));
    await settle();
    assert.equal(calls, 2);
    surface.textContent = "Dirty while pending";
    await settle();
    stop();
    finish();
    await settle();
    window.dispatchEvent(new window.Event("focus"));
    await settle();
    assert.equal(calls, 2);
  } finally {
    finish?.();
    stop();
    await window.happyDOM.close();
  }
});
