import test from "node:test";
import assert from "node:assert/strict";
import { HostedSupportFiles } from "../src/support-files.js";
import { MOCK_CONTEXT } from "../src/development.js";
import type {
  BridgeClient,
  FileResult,
  SupportRequest,
  UploadView,
} from "../../bridge-contracts/src/index.js";
const customer = "11111111-1111-4111-8111-111111111111";
const id = "22222222-2222-4222-8222-222222222222";
const transfer = "33333333-3333-4333-8333-333333333333";
test("HelpDesk accepts a 150 MiB policy and rejects larger values", async () => {
  const max = 150 * 1024 * 1024;
  const files = fixture(max, max).make();
  assert.equal((await files.loadPolicy()).limits.file_bytes, max);
  await assert.rejects(
    fixture(max + 1, max + 1)
      .make()
      .loadPolicy(),
    /Invalid support policy/i,
  );
});

function fixture(fileBytes = 10485760, totalFileBytes = 26214400) {
  const calls: SupportRequest[] = [];
  const values = new Map<string, string>();
  let upload: UploadView | undefined;
  let fail: "initiate" | "chunk" | "commit" | undefined;
  let active = true;
  let offset = 0;
  let downloadHex = "6869";
  let downloadState = "ready";
  const storage = {
    getItem: (k: string) => values.get(k) ?? null,
    setItem: (k: string, v: string) => {
      values.set(k, v);
    },
    removeItem: (k: string) => {
      values.delete(k);
    },
  };
  const client = {
    support: async (request: SupportRequest) => {
      calls.push(structuredClone(request));
      if (request.action.action !== "files") throw Error("Unexpected action");
      const a = request.action.request;
      let value: FileResult;
      switch (a.action) {
        case "policy":
          value = {
            kind: "policy",
            limits: {
              text_characters: 200,
              file_bytes: fileBytes,
              total_file_bytes: totalFileBytes,
              files_per_message: 8,
            },
            allowed_extensions: ["txt", "png"],
            expected_response_hours: 24,
          };
          break;
        case "initiate":
          upload ??= {
            id,
            filename: a.filename,
            expectedBytes: a.bytes,
            contentType: a.content_type,
            sha256: a.sha256,
            state: "pending",
            rejectionCode: null,
            expiresAt: "2026-10-24T00:00:00Z",
            statusPath: "/v1/support/uploads/" + id,
            contentPath: "/v1/support/uploads/" + id + "/content",
          };
          value = { kind: "upload", upload: { ...upload } };
          break;
        case "status":
          assert.equal(a.upload_id, id);
          value = { kind: "upload", upload: { ...upload! } };
          break;
        case "chunk":
          assert.equal(a.upload_id, id);
          offset = a.offset + a.hex.length / 2;
          value = { kind: "offset", upload_id: id, offset };
          break;
        case "commit":
          upload!.state = "quarantined";
          value = { kind: "upload", upload: { ...upload! } };
          break;
        case "download":
          if (downloadState !== "ready") throw Error("not authorized");
          value = { kind: "download", transfer_id: transfer, bytes: 2 };
          break;
        case "download_chunk":
          value = {
            kind: "chunk",
            transfer_id: transfer,
            offset: a.offset,
            hex: downloadHex,
          };
          break;
        case "release":
          value = { kind: "released" };
          break;
      }
      if (a.action === fail) {
        fail = undefined;
        throw Error("lost reply");
      }
      return {
        customer_id: customer,
        request_id: request.request_id,
        result: { kind: "files", value },
      };
    },
  } as BridgeClient;
  return {
    calls,
    values,
    storage,
    make: (account = customer) =>
      new HostedSupportFiles(
        client,
        MOCK_CONTEXT,
        account,
        storage,
        () => active,
      ),
    lose: (action: typeof fail) => {
      fail = action;
    },
    deactivate: () => {
      active = false;
    },
    state: (state: string) => {
      upload!.state = state;
    },
    unsafe: () => {
      downloadState = "quarantined";
    },
    corrupt: () => {
      downloadHex = "68696a";
    },
  };
}
const file = () =>
  new File(["private file body"], "support.txt", { type: "text/plain" });
for (const phase of ["initiate", "chunk"] as const) {
  test(
    "lost " + phase + " reply resumes the original upload after restart",
    async () => {
      const x = fixture();
      x.lose(phase);
      await assert.rejects(x.make().upload(file()), /lost reply/);
      const first = x.calls.find(
        (c) =>
          c.action.action === "files" && c.action.request.action === "initiate",
      )!;
      assert.doesNotMatch([...x.values.values()].join(""), /private file body/);
      const api = x.make();
      const observed = await api.upload(file());
      assert.equal(observed.id, id);
      const initiations = x.calls.filter(
        (c) =>
          c.action.action === "files" && c.action.request.action === "initiate",
      );
      assert.equal(initiations.length, 2);
      assert.equal(initiations[1]!.request_id, first.request_id);
      assert.deepEqual(initiations[1]!.action, first.action);
      assert.deepEqual(await api.attachmentIds(), [id]);
      const commits = x.calls.filter(
        (c) =>
          c.action.action === "files" && c.action.request.action === "commit",
      );
      assert.equal(commits.length, 1);
    },
  );
}
test("a lost commit response reads the accepted upload without resending bytes", async () => {
  const x = fixture();
  x.lose("commit");
  const api = x.make();
  assert.equal((await api.upload(file())).id, id);
  assert.deepEqual(await api.attachmentIds(), [id]);
  assert.equal(
    x.calls.filter(
      (call) =>
        call.action.action === "files" &&
        call.action.request.action === "commit",
    ).length,
    1,
  );
});
test("unsupported formats, oversized files and storage failures block upload", async () => {
  const x = fixture();
  await assert.rejects(
    x.make().upload(new File(["x"], "active.html")),
    /current support policy/,
  );
  assert.equal(
    x.calls.filter(
      (c) =>
        c.action.action === "files" && c.action.request.action === "initiate",
    ).length,
    0,
  );
  await assert.rejects(
    x.make().upload(new File([new Uint8Array(10485761)], "too-large.bin")),
    /policy/,
  );
  const api = x.make();
  x.storage.setItem = () => {
    throw Error("storage denied");
  };
  await assert.rejects(api.upload(file()), /storage denied/);
  assert.equal(
    x.calls.filter(
      (c) =>
        c.action.action === "files" && c.action.request.action === "initiate",
    ).length,
    0,
  );
});
test("file metadata is account-scoped and rejected uploads cannot be attached", async () => {
  const x = fixture(),
    api = x.make();
  await api.upload(file());
  assert.equal(x.make(id).records.length, 0);
  x.state("rejected");
  await assert.rejects(api.attachmentIds(), /attachment was rejected/);
  x.deactivate();
  await assert.rejects(api.download(id, "2"), /account or view/);
});
test("full configured file size is split below the existing 64 KiB binding cap", async () => {
  const x = fixture();
  await x.make().upload(new File([new Uint8Array(10485760)], "large.txt"));
  const chunks = x.calls.filter(
    (c) => c.action.action === "files" && c.action.request.action === "chunk",
  );
  assert.equal(chunks.length, Math.ceil(10485760 / 24576));
  assert.ok(
    chunks.every(
      (c) =>
        JSON.stringify({ support: c, generation: 1, request_id: "1-1" })
          .length < 65536,
    ),
  );
});
test("download bytes are transient and transfer sessions are released on errors", async () => {
  const x = fixture(),
    api = x.make();
  const blob = await api.download(id, "2");
  assert.equal(await blob.text(), "hi");
  assert.equal(x.values.size, 0);
  x.corrupt();
  await assert.rejects(api.download(id, "2"), /chunk/);
  assert.equal(
    x.calls.filter(
      (c) =>
        c.action.action === "files" && c.action.request.action === "release",
    ).length,
    2,
  );
  x.unsafe();
  await assert.rejects(api.download(id, "2"), /not authorized/);
});
