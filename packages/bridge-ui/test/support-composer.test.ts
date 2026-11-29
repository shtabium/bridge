import test from "node:test";
import assert from "node:assert/strict";
import { Window } from "happy-dom";
import {
  mountSupportComposer,
  supportComposerStyles,
  supportComposerSize,
} from "../src/support-composer.js";

test("composer sizing stays centered, grows upward, and enables scrolling at its cap", () => {
  assert.deepEqual(supportComposerSize(30), {
    inputHeight: 30,
    surfaceHeight: 34,
    scrollable: false,
  });
  assert.deepEqual(supportComposerSize(66), {
    inputHeight: 66,
    surfaceHeight: 70,
    scrollable: false,
  });
  assert.deepEqual(supportComposerSize(108), {
    inputHeight: 108,
    surfaceHeight: 112,
    scrollable: false,
  });
  assert.deepEqual(supportComposerSize(126), {
    inputHeight: 116,
    surfaceHeight: 120,
    scrollable: true,
  });
});

test("composer styles constrain nav width, keep launcher inset, and retain 1px unread rules", () => {
  assert.match(
    supportComposerStyles,
    /flex:1 1 0!important;width:auto!important/,
  );
  assert.match(supportComposerStyles, /padding:2px 6px 2px 8px!important/);
  assert.match(supportComposerStyles, /padding:5px 8px!important/);
  assert.match(
    supportComposerStyles,
    /\.support-modal\{padding-bottom:20px!important\}/,
  );
  assert.match(
    supportComposerStyles,
    /border-top:1px solid var\(--bridge-support-divider,var\(--bridge-line\)\)!important/,
  );
  assert.match(supportComposerStyles, /\.support-icon-button:hover/);
  assert.match(supportComposerStyles, /width:26px!important/);
});

test("composer measurement updates height, contracts after deletion, and disposes its clone", async () => {
  const win = new Window();
  const { document } = win;
  const surface = document.createElement("form");
  const input = document.createElement("textarea");
  input.className = "support-composer-input";
  Object.defineProperty(input, "getBoundingClientRect", {
    value: () => ({ width: 280 }),
  });
  Object.defineProperty(win.HTMLTextAreaElement.prototype, "scrollHeight", {
    configurable: true,
    get() {
      return this.value.split("\n").length * 18 + 12;
    },
  });
  surface.append(input);
  document.body.append(surface);

  const composer = mountSupportComposer(
    input as unknown as HTMLTextAreaElement,
    surface as unknown as HTMLElement,
  );
  composer.resize();
  assert.equal(
    surface.style.getPropertyValue("--support-composer-height"),
    "34px",
  );
  assert.equal(surface.dataset.composerScrollable, "false");

  input.value = Array.from({ length: 7 }, (_, index) => `line ${index}`).join(
    "\n",
  );
  composer.resize();
  assert.equal(
    surface.style.getPropertyValue("--support-composer-height"),
    "120px",
  );
  assert.equal(surface.dataset.composerScrollable, "true");
  assert.equal(
    input.style.getPropertyValue("--support-composer-input-height"),
    "116px",
  );
  assert.equal(surface.querySelector(".support-composer-input-measure"), null);

  input.value = "short again";
  composer.resize();
  assert.equal(
    surface.style.getPropertyValue("--support-composer-height"),
    "34px",
  );
  assert.equal(surface.dataset.composerScrollable, "false");
  assert.ok(document.querySelector(".support-composer-input-measure"));

  composer.dispose();
  assert.equal(document.querySelector(".support-composer-input-measure"), null);
  assert.equal(surface.dataset.composerReady, undefined);
  await win.happyDOM.abort();
});
