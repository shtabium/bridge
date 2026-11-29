import test from "node:test";
import assert from "node:assert/strict";
import { Window } from "happy-dom";
import { ManagerClient } from "../src/client.js";
test("secure manager entry clears before transport and stays cleared after failure", async () => {
  const d = new Window().document;
  const input = d.createElement("input");
  input.value = "synthetic-secret";
  let seen = false;
  const client = new ManagerClient({
    async invoke<T>(name: string, args?: Record<string, unknown>): Promise<T> {
      seen = true;
      assert.equal(name, "store_developer_credential");
      assert.equal(input.value, "");
      assert.equal(args?.secret, "synthetic-secret");
      assert.equal(args?.provider, "managed");
      throw Error("unsupported secure vault");
    },
  });
  await assert.rejects(
    client.saveCredential(input as unknown as HTMLInputElement),
  );
  assert.equal(input.value, "");
  assert.equal(seen, true);
});
test("commerce preview cannot store real developer credentials", async () => {
  const input = new Window().document.createElement("input");
  input.value = "synthetic-secret";
  let invoked = false;
  const client = new ManagerClient(
    {
      async invoke<T>(): Promise<T> {
        invoked = true;
        throw Error("unexpected");
      },
    },
    true,
  );
  await assert.rejects(
    client.saveCredential(input as unknown as HTMLInputElement),
  );
  assert.equal(invoked, false);
  assert.equal(input.value, "");
});
test("requests retain explicit isolated development mode and exact action", async () => {
  let captured: Record<string, unknown> | undefined;
  const client = new ManagerClient(
    {
      async invoke<T>(_: string, args?: Record<string, unknown>): Promise<T> {
        captured = args;
        return { ok: true } as T;
      },
    },
    true,
  );
  await client.request({ action: "restore_preview", journal_id: "preview-id" });
  assert.deepEqual(captured, {
    action: { action: "restore_preview", journal_id: "preview-id" },
    development: true,
  });
});

test("overlapping actions reject without queuing or replaying a launch", async () => {
  let complete!: (value: unknown) => void;
  let calls = 0;
  const client = new ManagerClient({
    invoke<T>(): Promise<T> {
      calls++;
      return new Promise<T>((resolve) => {
        complete = resolve as (value: unknown) => void;
      });
    },
  });
  const first = client.request({ action: "attach", port: 9222 });
  await assert.rejects(
    client.request({ action: "launch", port: 9222 }),
    /not queued or replayed/,
  );
  await assert.rejects(client.start(), /operation is running/);
  assert.equal(calls, 1);
  complete({ ok: true });
  await first;
  const next = client.request({ action: "status" });
  assert.equal(calls, 2);
  complete({ ok: true });
  await next;
});

test("automatic startup is exclusive and cannot run through synthetic state", async () => {
  let done!: () => void;
  const calls: string[] = [];
  const client = new ManagerClient({
    invoke<T>(name: string): Promise<T> {
      calls.push(name);
      return new Promise<T>((resolve) => {
        done = () => resolve({} as T);
      });
    },
  });
  const launch = client.launch();
  await assert.rejects(client.launch(), /not queued or replayed/);
  await assert.rejects(
    client.request({ action: "launch", port: 9222 }),
    /not queued or replayed/,
  );
  assert.deepEqual(calls, ["managed_startup"]);
  done();
  await launch;
  client.development = true;
  await assert.rejects(client.launch(), /real local control/);
  assert.equal(calls.length, 1);
});
