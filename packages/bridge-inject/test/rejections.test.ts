import test from "node:test";
import assert from "node:assert/strict";
import { HostBridgeClient } from "../src/index.js";
import { MOCK_CONTEXT } from "../../bridge-ui/src/development.js";

test("only a proven pre-acceptance rejection terminates without operation reconciliation", async () => {
  const request = {
    api_version: 1 as const,
    operation_id: "op-rejection",
    context: MOCK_CONTEXT,
    expected_revision: 0,
    command: { command: "return_native" as const },
  };
  let failure = Object.assign(Error("rejected"), {
    code: "REQUEST_NOT_ACCEPTED",
  });
  const client = new HostBridgeClient({
    generation: MOCK_CONTEXT.process_generation,
    invoke: async () => {
      throw failure;
    },
    snapshot: async () => {
      throw Error("unused");
    },
  });
  const result = await client.invoke(request);
  assert.equal(result.state, "failed");
  assert.equal(result.operation_id, request.operation_id);
  assert.equal(result.error?.code, "INVALID_REQUEST");
  failure = Object.assign(Error("reply lost"), { code: "TIMEOUT" });
  await assert.rejects(client.invoke(request), /reply lost/);
});
