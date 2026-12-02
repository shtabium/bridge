import test from "node:test";
import assert from "node:assert/strict";
import { hostedDisplayRates } from "../src/hosted-prices.js";
import type { HostedModel } from "../../bridge-contracts/src/index.js";

function model(expression: string, multiplier = "0.5"): HostedModel {
  return {
    id: "claude-opus-4-8",
    price: {
      state: "conditional",
      unit: "expression",
      currency: "USD",
      billingModel: "claude-opus-4-8",
      components: {},
      baseComponents: {},
      groupMultiplier: multiplier,
      expression,
      expressionSemantics: "newapi_token_expression_v1",
      conditions: [],
      limitations: [],
    },
    protocols: ["openai-response"],
    parameters: [],
    contextLimit: null,
    outputLimit: null,
    limitations: [],
  };
}
const display = (m: HostedModel) =>
  hostedDisplayRates(m, "catalog", "2026-11-03T00:00:00Z");
test("hosted prices use configured expressions for models absent from bundled presets", () => {
  const r = display(
    model('tier("standard", p * 5 + c * 25 + cr * 0.5 + cc * 6.25)'),
  )!;
  assert.equal(r.input.decimal, "2.5");
  assert.equal(r.output.decimal, "12.5");
  assert.equal(r.cached_input?.decimal, "0.25");
  assert.equal(r.maximum, undefined);
  assert.equal(
    display(model('tier("free", p * 5 + c * 25)', "0"))?.input.decimal,
    "0",
  );
});
test("hosted context and time tiers display conservative configured ranges", () => {
  for (const condition of [
    "len <= 272000",
    'weekday("Asia/Shanghai") >= 1 && hour("Asia/Shanghai") < 18',
  ]) {
    const r = display(
      model(
        condition +
          ' ? tier("standard", p * 2 + c * 10 + cr * 0.1) : tier("long", p * 4 + c * 15 + cr * 0.2)',
      ),
    )!;
    assert.equal(r.input.decimal, "1");
    assert.equal(r.maximum?.input.decimal, "2");
    assert.equal(r.maximum?.output.decimal, "7.5");
    assert.equal(r.maximum?.cached_input?.decimal, "0.1");
  }
  const r = display(
    model(
      'v1:((len < 10 ? tier("a", p * 1 + c * 2) : len < 20 ? tier("b", p * 3 + c * 4) : tier("c", p * 5 + c * 6)))',
    ),
  )!;
  assert.equal(r.input.decimal, "0.5");
  assert.equal(r.maximum?.output.decimal, "3");
});
test("hosted unsupported, invalid or missing prices never fall back to bundled official prices", () => {
  for (const expression of [
    'tier("x", p * 2 + c * 10) * 2',
    'tier("x", fixed(0.01))',
    'tier("x", p * -1 + c * 10)',
    'tier("x", p * 1e999 + c * 1)',
    'tier("x", p * 1 + c * 1) +',
    'len < 1 ? tier("x", p * 1 + c * 1) : fixed(1)',
    'tier("x", u("seconds") * 2)',
    'tier("x", p * 1 + c * 1) garbage',
  ]) {
    const m = model(expression);
    m.id = "claude-opus-5-5";
    assert.equal(display(m), null, expression);
  }
  const m = model('tier("x", p * 1 + c * 1)');
  m.price.state = "unknown";
  assert.equal(display(m), null);
  m.price.state = "conditional";
  m.price.expressionSemantics = "future";
  assert.equal(display(m), null);
});
test("hosted token components retain legacy effective pricing and authoritative base rates", () => {
  const m = model("");
  m.price.state = "known";
  m.price.unit = "per_million_tokens";
  m.price.components = { input: "9", output: "18", cachedInput: "0" };
  assert.equal(display(m)?.input.decimal, "9");
  assert.equal(display(m)?.cached_input?.decimal, "0");
  m.price.baseComponents = { input: "2", output: "8", cachedInput: "0.2" };
  assert.equal(display(m)?.input.decimal, "1");
  assert.equal(display(m)?.output.decimal, "4");
  assert.equal(display(m)?.cached_input?.decimal, "0.1");
});

test("context tiers retain exact inclusive boundaries and reject invented ranges for schedule conditions", () => {
  const r = display(
    model(
      'len <= 272000 ? tier("standard", p * 2 + c * 10 + cr * 0.1) : tier("long", p * 4 + c * 15 + cr * 0.2)',
    ),
  )!;
  assert.deepEqual(
    r.tiers?.map((t) => t.context),
    [
      { minimum: 0, maximum: 272000 },
      { minimum: 272001, maximum: null },
    ],
  );
  assert.deepEqual(
    r.tiers?.map((t) => t.rates.input.decimal),
    ["1", "2"],
  );
  const nested = display(
    model(
      'len < 10 ? tier("a", p * 1 + c * 1) : len < 20 ? tier("b", p * 2 + c * 2) : tier("c", p * 3 + c * 3)',
    ),
  )!;
  assert.deepEqual(
    nested.tiers?.map((t) => t.context),
    [
      { minimum: 0, maximum: 9 },
      { minimum: 10, maximum: 19 },
      { minimum: 20, maximum: null },
    ],
  );
  const timed = display(
    model(
      'hour("UTC") < 18 ? tier("day", p * 1 + c * 2) : tier("night", p * 2 + c * 4)',
    ),
  )!;
  assert.deepEqual(
    timed.tiers?.map((t) => t.context),
    [null, null],
  );
});
