import test from "node:test";
import assert from "node:assert/strict";
import { Window } from "happy-dom";
import {
  compactNumber,
  animateNumber,
  formatMoneyAmount,
} from "../src/numbers.js";

test("currency formatting keeps two meaningful fractional digits", () => {
  assert.equal(formatMoneyAmount(0.00025566), "0.00026");
  assert.equal(formatMoneyAmount(0.00025), "0.00025");
  assert.equal(formatMoneyAmount(12.3456), "12.35");
});

test("token formatting carries cleanly from tokens to thousands and millions", () => {
  for (const [value, expected] of [
    [0, "0"],
    [999, "999"],
    [1000, "1K"],
    [1250, "1.3K"],
    [999949, "999.9K"],
    [999950, "1M"],
    [1000000, "1M"],
    [12500000, "12.5M"],
  ] as const)
    assert.equal(compactNumber(value), expected);
  assert.equal(compactNumber(12500000, ""), "12.5M");
});
test("number transitions retain the real final accessible text and animate only changes", async () => {
  const window = new Window();
  const node = window.document.createElement(
    "strong",
  ) as unknown as HTMLElement;
  animateNumber(node, "999K");
  assert.equal(node.classList.contains("is-changing"), false);
  animateNumber(node, "1M");
  assert.equal(node.textContent, "1M");
  assert.equal(node.dataset.previousNumber, "999K");
  assert.equal(node.classList.contains("is-changing"), true);
  const child = node.firstChild;
  animateNumber(node, "1M");
  assert.equal(node.firstChild, child);
  animateNumber(node, "1.1M");
  assert.equal(node.dataset.previousNumber, "1M");
  assert.equal(node.textContent, "1.1M");
  await new Promise((resolve) => setTimeout(resolve, 480));
  assert.equal(node.dataset.previousNumber, undefined);
  assert.equal(node.classList.contains("is-changing"), false);
  await window.happyDOM.close();
});
