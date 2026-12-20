import { test } from "node:test";
import assert from "node:assert/strict";
import {
  validateEnvelope,
  isOperationResult,
  isSnapshot,
  acceptEvent,
  type MutationEnvelope,
  parseAndValidateByokConfig,
  validateByokConfig,
} from "../src/index.ts";
import { MockBridgeClient, MOCK_CONTEXT, mockSnapshot } from "../src/mock.ts";
const request = (operation_id = "op"): MutationEnvelope => ({
  api_version: 1,
  operation_id,
  context: structuredClone(MOCK_CONTEXT),
  expected_revision: 0,
  command: { command: "return_native" },
});
test("validates identities, payload size and revision before writes", () => {
  const value = request();
  assert.equal(validateEnvelope(value, MOCK_CONTEXT, 0), null);
  assert.equal(
    validateEnvelope({ ...value, expected_revision: 5 }, MOCK_CONTEXT, 0),
    "REVISION_CONFLICT",
  );
  assert.equal(
    validateEnvelope(
      { ...value, context: { ...MOCK_CONTEXT, thread_id: "other" } },
      MOCK_CONTEXT,
      0,
    ),
    "CONTEXT_CHANGED",
  );
  assert.equal(
    validateEnvelope({ ...value, extra: "forbidden" }, MOCK_CONTEXT, 0),
    "INVALID_REQUEST",
  );
  assert.equal(
    validateEnvelope({ ...value, extra: "a".repeat(65536) }, MOCK_CONTEXT, 0),
    "PAYLOAD_TOO_LARGE",
  );
});
test("mock snapshots/results conform to Rust schemas and cannot produce authority", async () => {
  assert.ok(isSnapshot(mockSnapshot()));
  const client = new MockBridgeClient();
  const first = await client.invoke(request());
  assert.ok(isOperationResult(first));
  assert.equal(first.error?.code, "UNSUPPORTED_BUILD");
  assert.deepEqual(await client.invoke(request()), first);
  assert.equal(
    (await client.invoke({ ...request(), command: { command: "auth_begin" } }))
      .error?.code,
    "OPERATION_CONFLICT",
  );
  const result = await client.invoke({
    ...request("read"),
    command: { command: "context_get" },
  });
  assert.equal(result.snapshot?.usage.input_tokens, null);
  assert.equal(result.snapshot?.balance.authority, "development_mock");
});
test("stale context and duplicate events never retarget current thread", () => {
  const event = {
    event_id: "event",
    context: MOCK_CONTEXT,
    revision: 1,
    timestamp: "2026-10-10T00:00:00Z",
    operation_id: null,
  };
  assert.ok(acceptEvent(event, MOCK_CONTEXT, 0));
  assert.equal(acceptEvent(event, MOCK_CONTEXT, 1), false);
  assert.equal(
    acceptEvent(event, { ...MOCK_CONTEXT, process_generation: 2 }, 0),
    false,
  );
});
test("indeterminate operation is reconciled under stable identity", async () => {
  const client = new MockBridgeClient(
    mockSnapshot(),
    "OPERATION_INDETERMINATE",
  );
  const result = await client.invoke(request());
  assert.equal(result.state, "indeterminate");
  const reconciled = await client.invoke({
    ...request("reconcile"),
    command: { command: "operation_get", payload: { operation_id: "op" } },
  });
  assert.deepEqual(reconciled, result);
});

test("all deterministic UI fixture shapes validate without production money", async () => {
  const { scenarios } = await import("../src/scenarios.ts");
  for (const scenario of scenarios) {
    assert.ok(isSnapshot(scenario.snapshot), scenario.id);
    if (scenario.result)
      assert.ok(isOperationResult(scenario.result), scenario.id);
    assert.equal(scenario.snapshot.balance.authority, "development_mock");
    assert.equal(scenario.snapshot.usage.authority, "development_mock");
  }
});

test("stop consent is valid only for a named response with source retention", () => {
  const snapshot = mockSnapshot();
  const validate = (cleanup: string, stop_response?: string) =>
    validateEnvelope(
      {
        ...request("fork"),
        expected_visible_thread: "source",
        command: {
          command: "fork_prepare",
          payload: { destination: snapshot.selected, cleanup, stop_response },
        },
      },
      MOCK_CONTEXT,
      0,
    );
  assert.equal(validate("keep", "response-1"), null);
  assert.equal(validate("keep", ""), "INVALID_REQUEST");
  assert.equal(validate("delete", "response-1"), "INVALID_REQUEST");
  assert.equal(validate("archive", "response-1"), "INVALID_REQUEST");
});

test("Rust-serialized fixture validates in TypeScript", async () => {
  const { default: fixture } = await import("../src/request-fixture.json", {
    with: { type: "json" },
  });
  assert.equal(
    validateEnvelope(fixture, fixture.context, fixture.expected_revision),
    null,
  );
});

test("BYOK JSONC requires priced models and preserves protocol metadata", () => {
  const config = parseAndValidateByokConfig(
    `// local example\n{"version":1,"profile":"byok","display":{"currency":"USD","tokenUnit":1000000},"providers":[{"id":"openai","name":"OpenAI","baseUrl":"https://api.openai.com/v1","protocol":"responses","credentialRef":"byok.openai","enabled":true,"models":[{"id":"gpt-6.1-sol","label":"Sol","enabled":true,"pricing":{"currency":"USD","inputPer1M":"2.00","outputPer1M":"10.00","effectiveAt":"2026-10-20T00:00:00Z","source":"official"}}]}]}`,
  );
  assert.equal(config.providers[0].protocol, "responses");
  assert.deepEqual(
    validateByokConfig({
      version: 1,
      profile: "byok",
      display: { currency: "USD", tokenUnit: 1000000 },
      providers: [],
    }),
    [],
  );
  assert.ok(
    validateByokConfig({
      version: 1,
      profile: "byok",
      display: { currency: "USD", tokenUnit: 1000000 },
      providers: [
        {
          id: "x",
          name: "x",
          baseUrl: "https://x",
          protocol: "responses",
          credentialRef: "byok.x",
          enabled: true,
          models: [
            {
              id: "x",
              label: "x",
              enabled: true,
              pricing: {
                currency: "USD",
                inputPer1M: "",
                outputPer1M: "1",
                effectiveAt: "2026-10-20T00:00:00Z",
                source: "x",
              },
            },
          ],
        },
      ],
    }).length > 0,
  );
});

test("BYOK example JSONC accepts comments, trailing commas and auth metadata", async () => {
  const { readFile } = await import("node:fs/promises");
  const example = await readFile(
    new URL(
      "../../../docs/implementation/config.example.jsonc",
      import.meta.url,
    ),
    "utf8",
  );
  const config = parseAndValidateByokConfig(example);
  assert.equal(config.providers[0].authStyle, undefined);
  assert.equal(config.providers[0].models[0].lifecycle, "active");
});

test("appearance handoff preserves conversation revision and replays by operation ID", async () => {
  const client = new MockBridgeClient();
  const command: MutationEnvelope = {
    ...request("appearance-metadata"),
    command: {
      command: "appearance_set",
      payload: { preference: "auto", resolved: "light" },
    },
  };
  const before = await client.snapshot(MOCK_CONTEXT);
  const result = await client.invoke(command);
  assert.equal(result.state, "committed");
  assert.equal(result.revision, before.revision);
  assert.deepEqual(result.snapshot, before);
  assert.deepEqual(await client.invoke(command), result);
  assert.deepEqual(await client.snapshot(MOCK_CONTEXT), before);
});
