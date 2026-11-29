import {
  t,
  bindText,
  withText,
  bindAttribute,
  bindProperty,
  bindMarkup,
} from "../../bridge-i18n/src/index.js";
import type {
  BridgeClient,
  Context,
  FileAction,
  FileResult,
  UploadView,
} from "../../bridge-contracts/src/index.js";
import { SUPPORT_LIMITS } from "../../bridge-contracts/src/support-formats.js";
const uuid = (value: unknown): value is string =>
  typeof value === "string" &&
  /^[a-f0-9]{8}-[a-f0-9]{4}-[1-5][a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}$/i.test(
    value,
  );
const hex = (bytes: Uint8Array) =>
  Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
const accepted = (state: string) =>
  ["ready", "quarantined", "scanning"].includes(state);
export class AttachmentFailure extends Error {
  constructor(
    message: string,
    readonly permanent = false,
  ) {
    super(message);
  }

  static from(error: unknown): AttachmentFailure {
    if (error instanceof AttachmentFailure) return error;
    const code = /\bcode: ([a-z_]+)\)/.exec(String(error))?.[1];
    switch (code) {
      case "file_size_exceeded":
      case "invalid_file_size":
        return new AttachmentFailure(
          t("message.file.size.is.outside.current.support.policy"),
          true,
        );
      case "invalid_request":
      case "upload_rejected":
      case "upload_content_conflict":
      case "upload_conflict":
        return new AttachmentFailure(t("support.fileInvalid"), true);
      case "upload_expired":
      case "not_found":
        return new AttachmentFailure(t("support.fileExpired"), true);
      case "unauthorized":
        return new AttachmentFailure(
          t("message.support.account.or.view.changed"),
          true,
        );
      case "upload_timeout":
        return new AttachmentFailure(t("support.fileUploadTimeout"));
      default:
        return new AttachmentFailure(t("support.fileUploadUnavailable"));
    }
  }
}

function rejectedUpload(upload: UploadView): AttachmentFailure {
  if (upload.state === "expired")
    return new AttachmentFailure(t("support.fileExpired"), true);
  if (upload.rejectionCode === "file_type_mismatch")
    return new AttachmentFailure(t("support.fileFormatMismatch"), true);
  if (upload.rejectionCode === "file_size_exceeded")
    return new AttachmentFailure(
      t("message.file.size.is.outside.current.support.policy"),
      true,
    );
  return new AttachmentFailure(t("support.fileInvalid"), true);
}

type Record = {
  requestId: string;
  filename: string;
  bytes: string;
  sha256: string;
  contentType: string;
  uploadId: string | null;
};
type Policy = Extract<FileResult, { kind: "policy" }>;
export class HostedSupportFiles {
  readonly storageKey: string;
  records: Record[] = [];
  policy?: Policy;
  private views = new Map<string, UploadView>();
  constructor(
    private readonly client: BridgeClient,
    private readonly context: Context,
    private readonly customerId: string,
    private readonly storage: Pick<
      Storage,
      "getItem" | "setItem" | "removeItem"
    >,
    private readonly active: () => boolean,
  ) {
    this.storageKey =
      "shtabium.bridge.support-files.v2." +
      context.installation_id +
      "." +
      context.host_id +
      "." +
      customerId;
    const saved = storage.getItem(this.storageKey);
    if (saved) {
      const records: unknown = JSON.parse(saved);
      if (
        !Array.isArray(records) ||
        records.length > 10 ||
        records.some(
          (r: Record) =>
            !r ||
            !/^[A-Za-z0-9_-]{22,128}$/.test(r.requestId) ||
            typeof r.filename !== "string" ||
            !r.filename ||
            r.filename.length > 1024 ||
            typeof r.contentType !== "string" ||
            r.contentType.length > 128 ||
            !/^[1-9][0-9]{0,8}$/.test(r.bytes) ||
            Number(r.bytes) > SUPPORT_LIMITS.maxAttachmentBytes ||
            !/^[a-f0-9]{64}$/.test(r.sha256) ||
            (r.uploadId !== null && !uuid(r.uploadId)),
        ) ||
        new Set(records.map((r: Record) => r.requestId)).size !== records.length
      )
        throw Error(t("message.file.recovery.metadata.is.invalid"));
      this.records = records.map((r: Record) => ({
        requestId: r.requestId,
        filename: r.filename,
        bytes: r.bytes,
        sha256: r.sha256,
        contentType: r.contentType,
        uploadId: r.uploadId,
      }));
    }
  }
  private save(records: Record[]) {
    // Refuse mutation when durable identity cannot be recorded. File bodies never enter storage.
    if (records.length)
      this.storage.setItem(this.storageKey, JSON.stringify(records));
    else this.storage.removeItem(this.storageKey);
    this.records = records;
  }
  private async request(
    action: FileAction,
    requestId = "support-file-" + crypto.randomUUID(),
  ): Promise<FileResult> {
    if (!this.active() || !this.client.support)
      throw Error(t("message.support.account.or.view.changed"));
    const reply = await this.client.support({
      api_version: 1,
      context: this.context,
      customer_id: this.customerId,
      request_id: requestId,
      action: { action: "files", request: action },
    });
    if (
      !this.active() ||
      reply.customer_id !== this.customerId ||
      reply.request_id !== requestId
    )
      throw Error(t("message.file.reply.identity.mismatch"));
    if (reply.result.kind !== "files")
      throw Error(t("message.invalid.file.response"));
    return reply.result.value;
  }
  async loadPolicy() {
    const p = await this.request({ action: "policy" });
    if (
      p.kind !== "policy" ||
      p.limits.file_bytes < 1 ||
      p.limits.file_bytes > SUPPORT_LIMITS.maxAttachmentBytes ||
      p.limits.total_file_bytes > SUPPORT_LIMITS.maxTotalAttachmentBytes ||
      p.limits.total_file_bytes < p.limits.file_bytes ||
      p.limits.files_per_message < 1 ||
      p.limits.files_per_message > 10 ||
      p.limits.text_characters < 1 ||
      p.limits.text_characters > 20000
    )
      throw Error(t("message.invalid.support.policy"));
    this.policy = p;
    return p;
  }
  private observe(value: FileResult, record: Record) {
    if (
      value.kind !== "upload" ||
      !uuid(value.upload.id) ||
      (record.uploadId && value.upload.id !== record.uploadId) ||
      value.upload.sha256 !== record.sha256 ||
      value.upload.expectedBytes !== record.bytes ||
      value.upload.filename !== record.filename
    )
      throw Error(t("message.upload.receipt.does.not.match.the.original.file"));
    if (!record.uploadId)
      this.save(
        this.records.map((r) =>
          r.requestId === record.requestId
            ? { ...r, uploadId: value.upload.id }
            : r,
        ),
      );
    this.views.set(value.upload.id, value.upload);
    return value.upload;
  }
  state(record: Record) {
    return record.uploadId
      ? (this.views.get(record.uploadId)?.state ?? t("message.status.unknown"))
      : t("message.reselect.original.file.to.resume");
  }
  async refresh() {
    for (const record of this.records)
      if (record.uploadId)
        this.observe(
          await this.request({ action: "status", upload_id: record.uploadId }),
          record,
        );
  }
  async upload(
    file: File,
    progress?: (loaded: number, total: number) => void,
    retryRejected = false,
  ): Promise<UploadView> {
    const p = await this.loadPolicy();
    if (!file.size || file.size > p.limits.file_bytes)
      throw new AttachmentFailure(
        t("message.file.size.is.outside.current.support.policy"),
        true,
      );
    const bytes = await file.arrayBuffer();
    if (bytes.byteLength !== file.size)
      throw new AttachmentFailure(
        t("message.selected.file.size.changed"),
        true,
      );
    const sha256 = hex(
      new Uint8Array(await crypto.subtle.digest("SHA-256", bytes)),
    );
    const filename = file.name.normalize("NFC").trim();
    if (
      !filename ||
      [...filename].length > 200 ||
      /[\u0000-\u001f\u007f/\\\u202a-\u202e\u2066-\u2069]/.test(filename)
    )
      throw new AttachmentFailure(t("message.invalid.support.filename"), true);
    if (
      p.allowed_extensions.length &&
      !p.allowed_extensions.includes(
        filename.split(".").at(-1)?.toLowerCase() ?? "",
      )
    )
      throw new AttachmentFailure(
        t("message.selected.files.exceed.current.support.policy"),
        true,
      );
    const contentType = file.type || "application/octet-stream";
    let record = this.records.find(
      (r) =>
        r.filename === filename &&
        r.bytes === String(file.size) &&
        r.sha256 === sha256,
    );
    if (!record) {
      if (
        this.records.length >= p.limits.files_per_message ||
        this.records.reduce((n, r) => n + Number(r.bytes), file.size) >
          p.limits.total_file_bytes
      )
        throw new AttachmentFailure(
          t("message.selected.files.exceed.current.support.policy"),
          true,
        );
      record = {
        requestId: "support-upload-" + crypto.randomUUID(),
        filename,
        bytes: String(file.size),
        sha256,
        contentType,
        uploadId: null,
      };
      this.save([...this.records, record]);
    }
    // Reuse the original initiation key after a lost reply or renderer/helper restart.
    let upload = this.observe(
      await this.request(
        {
          action: "initiate",
          filename: record.filename,
          bytes: record.bytes,
          sha256: record.sha256,
          content_type: record.contentType,
        },
        record.requestId,
      ),
      record,
    );
    if (accepted(upload.state)) return upload;
    // A user retry may create a new upload only after a definite terminal rejection.
    // Unknown/pending uploads always keep their original initiation identity.
    if (retryRejected && ["rejected", "expired"].includes(upload.state)) {
      await this.remove(record.requestId);
      return this.upload(file, progress, false);
    }
    if (!["pending", "uploading"].includes(upload.state))
      throw rejectedUpload(upload);
    progress?.(0, bytes.byteLength);
    for (let offset = 0; offset < bytes.byteLength; ) {
      const part = new Uint8Array(bytes.slice(offset, offset + 24 * 1024));
      const next = await this.request({
        action: "chunk",
        upload_id: upload.id,
        offset,
        hex: hex(part),
      });
      if (
        next.kind !== "offset" ||
        next.upload_id !== upload.id ||
        next.offset !== offset + part.length
      )
        throw Error(
          t(
            "message.file.chunk.was.not.confirmed.reselect.the.original.file.to.resume",
          ),
        );
      offset = next.offset;
      progress?.(offset, bytes.byteLength);
    }
    const current = { ...record, uploadId: upload.id };
    try {
      upload = this.observe(
        await this.request({ action: "commit", upload_id: upload.id }),
        current,
      );
    } catch (error) {
      // Commit can finish after the connection closes. Keep the original upload
      // and ask Core for its result before transferring the bytes again.
      const status = await this.request({
        action: "status",
        upload_id: upload.id,
      })
        .then((value) => this.observe(value, current))
        .catch(() => undefined);
      if (!status || !accepted(status.state)) throw error;
      upload = status;
    }
    if (!accepted(upload.state)) throw rejectedUpload(upload);
    return upload;
  }
  async attachmentIds() {
    await this.refresh();
    const p = await this.loadPolicy();
    if (
      this.records.length > p.limits.files_per_message ||
      this.records.reduce((n, r) => n + Number(r.bytes), 0) >
        p.limits.total_file_bytes
    )
      throw new AttachmentFailure(
        t("message.files.exceed.current.support.policy"),
        true,
      );
    return this.records.map((r) => {
      const view = r.uploadId ? this.views.get(r.uploadId) : undefined;
      if (view && ["rejected", "expired"].includes(view.state))
        throw rejectedUpload(view);
      if (!r.uploadId || !accepted(this.views.get(r.uploadId)?.state ?? ""))
        throw Error(
          t("message.finish.or.remove.pending.uploads.before.sending"),
        );
      return r.uploadId;
    });
  }
  async remove(requestId: string) {
    const record = this.records.find((r) => r.requestId === requestId);
    this.save(this.records.filter((r) => r.requestId !== requestId));
    if (record?.uploadId)
      await this.request({
        action: "release",
        transfer_id: record.uploadId,
      }).catch(() => {});
  }
  consumed(ids: string[]) {
    this.save(
      this.records.filter((r) => !r.uploadId || !ids.includes(r.uploadId)),
    );
  }
  async download(fileId: string, expectedBytes: string | null) {
    if (!uuid(fileId)) throw Error(t("message.invalid.attachment.identity"));
    const result = await this.request({ action: "download", file_id: fileId });
    if (
      result.kind !== "download" ||
      !uuid(result.transfer_id) ||
      !Number.isInteger(result.bytes) ||
      result.bytes < 1 ||
      result.bytes > SUPPORT_LIMITS.maxAttachmentBytes
    )
      throw Error(t("message.invalid.file.transfer"));
    try {
      if (
        expectedBytes !== null &&
        BigInt(expectedBytes) !== BigInt(result.bytes)
      )
        throw Error(t("message.attachment.size.does.not.match.its.metadata"));
      const bytes = new Uint8Array(result.bytes);
      for (let offset = 0; offset < bytes.length; ) {
        const chunk = await this.request({
          action: "download_chunk",
          transfer_id: result.transfer_id,
          offset,
        });
        if (
          chunk.kind !== "chunk" ||
          chunk.transfer_id !== result.transfer_id ||
          chunk.offset !== offset ||
          !/^(?:[a-f0-9]{2})+$/.test(chunk.hex) ||
          chunk.hex.length > 24 * 1024 * 2 ||
          offset + chunk.hex.length / 2 > bytes.length
        )
          throw Error(t("message.invalid.attachment.chunk"));
        for (let i = 0; i < chunk.hex.length; i += 2)
          bytes[offset++] = parseInt(chunk.hex.slice(i, i + 2), 16);
      }
      return new Blob([bytes], { type: "application/octet-stream" });
    } finally {
      await this.request({
        action: "release",
        transfer_id: result.transfer_id,
      }).catch(() => {});
    }
  }
}
