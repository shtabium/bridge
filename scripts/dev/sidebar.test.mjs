import test from "node:test";
import assert from "node:assert/strict";
import { Window } from "happy-dom";
import { enhanceSelects } from "./sidebar.mjs";

test("sidebar menus use keyboard selection, escape and disabled state without native popups", () => {
  const window = new Window();
  const document = window.document;
  document.body.innerHTML =
    '<div class="controls"><label>Fixture<select id="fixture"><option>Ready</option><option>Error</option><option>Pending</option></select></label></div>';
  const menus = enhanceSelects(document);
  const select = document.querySelector("select"),
    button = document.querySelector('[role="combobox"]');
  let changes = 0;
  select.addEventListener("change", () => changes++);
  assert.equal(select.hidden, true);
  button.focus();
  button.dispatchEvent(
    new window.KeyboardEvent("keydown", { key: "ArrowDown" }),
  );
  assert.equal(button.getAttribute("aria-expanded"), "true");
  button.dispatchEvent(
    new window.KeyboardEvent("keydown", { key: "ArrowDown" }),
  );
  button.dispatchEvent(new window.KeyboardEvent("keydown", { key: "Enter" }));
  assert.equal(select.value, "Error");
  assert.equal(changes, 1);
  assert.equal(button.getAttribute("aria-expanded"), "false");
  assert.equal(document.activeElement, button);
  button.click();
  button.dispatchEvent(new window.KeyboardEvent("keydown", { key: "Escape" }));
  assert.equal(button.getAttribute("aria-expanded"), "false");
  select.disabled = true;
  menus.refresh();
  assert.equal(button.disabled, true);
  window.happyDOM.abort();
});

test("long sidebar menus stay within the viewport, open upward and scroll independently", () => {
  const window = new Window({ width: 800, height: 800 });
  const document = window.document;
  document.body.innerHTML =
    '<div class="controls"><label>Fixture<select id="fixture"></select></label></div>';
  const select = document.querySelector("select");
  for (let i = 0; i < 60; i++) {
    const option = document.createElement("option");
    option.textContent = "A long fixture description " + i;
    option.value = "fixture-" + i;
    select.add(option);
  }
  enhanceSelects(document);
  const button = document.querySelector('[role="combobox"]');
  button.getBoundingClientRect = () => ({
    left: 700,
    right: 790,
    top: 740,
    bottom: 770,
    width: 90,
    height: 30,
  });
  button.click();
  const menu = document.querySelector('[role="listbox"]');
  assert.equal(menu.parentElement, document.body);
  assert.equal(menu.hidden, false);
  assert.equal(menu.children.length, 60);
  assert.equal(menu.style.top, "auto");
  assert.ok(parseFloat(menu.style.left) >= 8);
  assert.ok(parseFloat(menu.style.left) + parseFloat(menu.style.width) <= 792);
  assert.ok(parseFloat(menu.style.maxHeight) <= 300);
  menu.dispatchEvent(new window.Event("scroll", { bubbles: false }));
  assert.equal(menu.hidden, false);
  document
    .querySelector(".controls")
    .dispatchEvent(new window.Event("scroll", { bubbles: false }));
  assert.equal(menu.hidden, true);
  window.happyDOM.abort();
});
