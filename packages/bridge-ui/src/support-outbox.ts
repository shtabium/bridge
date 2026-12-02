import { SUPPORT_LIMITS } from "../../bridge-contracts/src/support-formats.js";
import { t } from "../../bridge-i18n/src/index.js";
import type {
  BridgeClient,
  Context,
  SupportResult,
  SupportRequest,
} from "../../bridge-contracts/src/index.js";
import { HostedSupportClient, SubmissionRejected } from "./support-client.js";
import { AttachmentFailure, HostedSupportFiles } from "./support-files.js";

type Receipt = Extract<SupportResult, { kind: "sent" }>;
export type OutgoingSupport = {
  id: string;
  text?: string;
  selected?: File[];
  ticketId: string | null;
  phase: "queued" | "uploading" | "sending" | "sent" | "unknown" | "failed";
  discarded?: boolean;
  attempts?: number;
  automaticChecksStopped?: boolean;
  error?: string;
  failureReason?: string;
  retryRequested?: boolean;
  progress?: { loaded: number; total: number };
  receipt?: Receipt;
  api: HostedSupportClient;
  files: HostedSupportFiles;
};
export function boundedSupportClient(
  source: BridgeClient,
  active: () => boolean,
  timeoutMs?: number,
): BridgeClient {
  const client = Object.create(source) as BridgeClient;
  Object.defineProperty(client, "support", {
    value: (request: SupportRequest) =>
      new Promise((resolve, reject) => {
        const fileAction =
          request.action.action === "files"
            ? request.action.request.action
            : null;
        const timer = setTimeout(
          () =>
            reject(
              fileAction === "commit"
                ? new AttachmentFailure(t("support.fileUploadTimeout"))
                : Error(t("support.deliveryUnknown")),
            ),
          timeoutMs ??
            (fileAction === "commit" || fileAction === "download"
              ? 310000
              : 35000),
        );
        // Browser timers are numeric; Node fixtures must not be kept alive by an abandoned view.
        timer.unref?.();
        Promise.resolve()
          .then(() => {
            if (!active() || !source.support)
              throw Error(t("message.support.account.or.view.changed"));
            return source.support(request);
          })
          .then(resolve, reject)
          .finally(() => clearTimeout(timer));
      }),
  });
  return client;
}

type Options = {
  client: BridgeClient;
  context: Context;
  customerId: string;
  storage: Storage;
  active: () => boolean;
  changed: () => void;
  confirmed: (receipt: Receipt) => void;
  requestTimeoutMs?: number;
  retryDelayMs?: number;
};
/** Bodies exist only in the scoped view's memory. Durable storage contains operation
 * identities and upload metadata; a restored item reconciles without replaying text.
 */
export class SupportOutbox {
  readonly items: OutgoingSupport[] = [];
  readonly recoveryErrors: string[] = [];
  private readonly manifest: string;
  private running = 0;
  private timers = new Map<OutgoingSupport, ReturnType<typeof setTimeout>>();
  private readonly client: BridgeClient;
  constructor(private options: Options) {
    this.manifest = `shtabium.bridge.support-outbox.v2.${options.context.installation_id}.${options.context.host_id}.${options.customerId}`;
    this.client = boundedSupportClient(
      options.client,
      () => this.options.active(),
      options.requestTimeoutMs,
    );
    const prefix = this.manifest + ".";
    for (let i = options.storage.length - 1; i >= 0; i--) {
      const key = options.storage.key(i);
      if (
        key &&
        /^shtabium\.bridge\.support-(?:history|outbox|send|files)\.v1\./.test(
          key,
        )
      )
        options.storage.removeItem(key);
    }
    for (let i = 0; i < options.storage.length; i++) {
      const key = options.storage.key(i);
      if (!key?.startsWith(prefix)) continue;
      const id = key.slice(prefix.length);
      if (!/^[a-f0-9-]{36}$/.test(id) || this.items.length >= 128) {
        this.recoveryErrors.push(
          t("message.support.recovery.metadata.is.invalid"),
        );
        continue;
      }
      try {
        this.items.push(this.item(id));
      } catch {
        this.recoveryErrors.push(
          t("message.support.recovery.metadata.is.invalid"),
        );
      }
    }
    // Adopt the old singleton journal without destroying its original recovery identity.
    try {
      const legacy = this.item("legacy");
      if (legacy.api.pending || legacy.files.records.length)
        this.items.unshift(legacy);
    } catch {
      this.recoveryErrors.push(
        t("message.support.recovery.metadata.is.invalid"),
      );
    }
  }
  rebind(options: Options) {
    this.options = options;
    for (const item of this.items)
      if (item.phase === "unknown") this.retry(item);
    this.pump();
  }
  async discard(item: OutgoingSupport) {
    const index = this.items.indexOf(item);
    if (item.discarded || index < 0 || item.phase === "sent") return;
    item.discarded = true;
    const timer = this.timers.get(item);
    if (timer) clearTimeout(timer);
    this.timers.delete(item);
    this.items.splice(index, 1);
    if (item.id !== "legacy")
      this.options.storage.removeItem(this.manifest + "." + item.id);
    // A discarded local draft cannot authorize another send. A delivery already
    // accepted by Core remains canonical history, independently of this row.
    item.text = undefined;
    item.selected = undefined;
    this.options.changed();
    await item.api.discard();
    for (const record of [...item.files.records])
      await item.files.remove(record.requestId);
  }
  private schedule(item: OutgoingSupport) {
    if (
      item.phase !== "unknown" ||
      item.discarded ||
      item.automaticChecksStopped ||
      this.timers.has(item) ||
      !this.options.active()
    )
      return;
    const timer = setTimeout(
      () => {
        this.timers.delete(item);
        this.retry(item);
      },
      this.options.retryDelayMs ??
        Math.min(30000, 1000 * 2 ** Math.min(item.attempts ?? 0, 5)),
    );
    timer.unref?.();
    this.timers.set(item, timer);
  }
  releaseMemory() {
    for (const timer of this.timers.values()) clearTimeout(timer);
    this.timers.clear();
    for (const item of this.items) {
      item.discarded = true;
      item.text = undefined;
      item.selected = undefined;
    }
    this.items.length = 0;
  }
  private item(id: string): OutgoingSupport {
    const { storage, context, customerId } = this.options;
    const active = () => this.options.active();
    const scoped =
      id === "legacy"
        ? storage
        : {
            getItem: (key: string) => storage.getItem(`${key}.${id}`),
            setItem: (key: string, value: string) =>
              storage.setItem(`${key}.${id}`, value),
            removeItem: (key: string) => storage.removeItem(`${key}.${id}`),
          };
    const files = new HostedSupportFiles(
      this.client,
      context,
      customerId,
      scoped,
      active,
    );
    const api = new HostedSupportClient(
      this.client,
      context,
      customerId,
      scoped,
      active,
      (ids) => files.consumed(ids),
    );
    return {
      id,
      api,
      files,
      ticketId: api.pending?.ticketId ?? null,
      phase: "unknown",
    };
  }
  private save() {
    // One durable marker per operation: simultaneous windows cannot overwrite
    // each other's queue index. Only this instance's completed markers are removed.
    for (const item of this.items) {
      if (item.id === "legacy") continue;
      const key = this.manifest + "." + item.id;
      if (item.phase === "sent") this.options.storage.removeItem(key);
      else this.options.storage.setItem(key, "1");
    }
  }
  enqueue(ticketId: string | null, text: string, selected: File[]) {
    if (!this.options.active())
      throw Error(t("message.support.account.or.view.changed"));
    text = text.replace(/\r\n?/g, "\n");
    if (
      (!text.trim() && !selected.length) ||
      text.length > 20000 ||
      text.includes("\0")
    )
      throw Error(t("support.messageLimit"));
    if (
      this.items.filter((item) => item.phase !== "sent").length >= 128 ||
      this.items.reduce(
        (sum, item) =>
          sum + (item.selected ?? []).reduce((n, file) => n + file.size, 0),
        0,
      ) +
        selected.reduce((sum, file) => sum + file.size, 0) >
        SUPPORT_LIMITS.maxTotalAttachmentBytes
    )
      throw Error(t("support.outboxFull"));
    const item = this.item(crypto.randomUUID());
    Object.assign(item, {
      text,
      selected: [...selected],
      ticketId,
      phase: "queued",
    });
    this.items.push(item);
    try {
      this.save();
    } catch (error) {
      this.items.pop();
      throw error;
    }
    this.options.changed();
    this.pump();
    return item;
  }
  async restoreAndRetry(item: OutgoingSupport, text: string, selected: File[]) {
    if (
      item.phase !== "unknown" ||
      item.text !== undefined ||
      !this.options.active()
    )
      return false;
    text = text.replace(/\r\n?/g, "\n");
    const ids = item.api.pending?.attachmentIds ?? [];
    if (
      (!text.trim() && !selected.length && !ids.length) ||
      text.length > 20000 ||
      text.includes("\0")
    )
      throw Error(t("support.messageLimit"));
    if (!(await item.api.matchesOriginal(text, ids)))
      throw Error(t("support.originalMismatch"));
    if (item.api.pending && selected.length) {
      const records = item.files.records.filter(
        (record) => record.uploadId && ids.includes(record.uploadId),
      );
      if (records.length !== selected.length)
        throw Error(t("support.originalMismatch"));
      for (const file of selected) {
        const digest = await crypto.subtle.digest(
          "SHA-256",
          await file.arrayBuffer(),
        );
        const sha = [...new Uint8Array(digest)]
          .map((b) => b.toString(16).padStart(2, "0"))
          .join("");
        if (
          !records.some(
            (record) =>
              record.filename === file.name.normalize("NFC").trim() &&
              record.bytes === String(file.size) &&
              record.sha256 === sha,
          )
        )
          throw Error(t("support.originalMismatch"));
      }
    }
    if (!this.options.active()) return false;
    item.text = text;
    item.selected = [...selected];
    this.retry(item);
    return true;
  }
  retry(item: OutgoingSupport) {
    if (item.phase !== "unknown" || item.discarded || !this.options.active())
      return;
    const timer = this.timers.get(item);
    if (timer) clearTimeout(timer);
    this.timers.delete(item);
    item.phase = "queued";
    item.retryRequested = true;
    item.error = undefined;
    this.options.changed();
    this.pump();
  }
  private pump() {
    while (this.running < 4 && this.options.active()) {
      const item = this.items.find((item) => item.phase === "queued");
      if (!item) return;
      this.running++;
      item.phase = "sending";
      void this.deliver(item)
        .catch((error) => {
          if (item.discarded) return;
          if (item.phase !== "failed")
            item.phase =
              (error as { permanent?: boolean })?.permanent ||
              /code: (?:attachment_rejected|invalid_attachment|invalid_request|file_type_mismatch)\b/.test(
                String(error),
              )
                ? "failed"
                : "unknown";
          item.attempts = (item.attempts ?? 0) + 1;
          if (error instanceof AttachmentFailure) {
            item.failureReason = error.message;
            if (item.attempts >= 3) item.phase = "failed";
          } else if (item.phase === "failed") {
            item.failureReason =
              error instanceof SubmissionRejected
                ? error.message
                : /\bcode: (?:attachment_rejected|invalid_attachment)\)/.test(
                      String(error),
                    )
                  ? t("support.fileInvalid")
                  : t("support.messageRejected");
          }
          if (item.phase === "unknown" && item.attempts >= 5)
            item.automaticChecksStopped = true;
          item.error =
            error instanceof Error
              ? error.message
              : t("support.deliveryUnknown");
        })
        .finally(() => {
          this.running--;
          if (this.options.active()) this.options.changed();
          this.schedule(item);
          this.pump();
        });
    }
  }
  private async deliver(item: OutgoingSupport) {
    let receipt: Receipt | undefined = item.receipt;
    if (!receipt && item.api.pending) {
      const recovered = await item.api.recover();
      if (item.discarded) return;
      if (
        recovered?.kind === "pending_send" &&
        recovered.state === "rejected"
      ) {
        item.phase = "failed";
        throw new SubmissionRejected(recovered.notice);
      }
      if (recovered?.kind === "sent") receipt = recovered;
      else if (
        recovered?.kind !== "pending_send" ||
        recovered.state !== "not_found"
      )
        throw Error(t("support.deliveryUnknown"));
    }
    if (!receipt) {
      if (item.text === undefined || !item.selected) {
        const ids = item.api.pending?.attachmentIds ?? [];
        if (ids.length && (await item.api.matchesOriginal("", ids))) {
          item.text = "";
          item.selected = [];
        } else {
          item.phase = "failed";
          throw Error(t("support.notSent"));
        }
      }
      if (item.discarded) return;
      let ids = item.api.pending?.attachmentIds ?? [];
      if (!item.api.pending && item.selected.length) {
        item.phase = "uploading";
        this.options.changed();
        try {
          const uploaded = new Set<string>();
          for (const file of item.selected) {
            if (item.discarded) return;
            const upload = await item.files.upload(
              file,
              (loaded, total) => {
                if (item.discarded) throw Error("Support draft removed");
                item.progress = { loaded, total };
                if (this.options.active()) this.options.changed();
              },
              item.retryRequested,
            );
            uploaded.add(upload.id);
          }
          ids = [...uploaded];
        } catch (error) {
          throw AttachmentFailure.from(error);
        }
      }
      if (item.discarded) return;
      item.phase = "sending";
      this.options.changed();
      receipt = await item.api.send(item.ticketId, item.text, ids);
    }
    if (item.discarded) return;
    item.failureReason = undefined;
    item.receipt = receipt;
    item.phase = "sent";
    item.selected = undefined;
    this.save();
    this.options.confirmed(receipt);
  }
}

const retained = new WeakMap<BridgeClient, Map<string, SupportOutbox>>();
/** Pending outgoing operations retain their scoped bodies through view remounts. */
export function acquireSupportOutbox(options: Options) {
  let scopes = retained.get(options.client);
  if (!scopes) {
    scopes = new Map();
    retained.set(options.client, scopes);
  }
  const key = JSON.stringify([options.context, options.customerId]);
  const previous = scopes.get(key);
  if (previous) {
    queueMicrotask(() => previous.rebind(options));
    return previous;
  }
  const outbox = new SupportOutbox(options);
  scopes.set(key, outbox);
  return outbox;
}

export function clearSupportOutboxes(client: BridgeClient) {
  for (const outbox of retained.get(client)?.values() ?? [])
    outbox.releaseMemory();
  retained.delete(client);
}
