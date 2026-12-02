import { t } from "../../bridge-i18n/src/index.js";
import type {
  BridgeClient,
  Context,
  SupportAction,
  SupportResult,
  SupportTicket,
} from "../../bridge-contracts/src/index.js";
export class SubmissionRejected extends Error {
  readonly permanent = true;

  constructor(notice?: string) {
    super(notice || t("support.messageRejected"));
  }
}

type PendingSend = {
  requestId: string;
  ticketId: string | null;
  inputHash: string;
  attachmentIds?: string[];
};
const normalize = (text: string) => text.replace(/\r\n?/g, "\n");
async function hash(value: string) {
  const digest = await crypto.subtle.digest(
    "SHA-256",
    new TextEncoder().encode(value),
  );
  return Array.from(new Uint8Array(digest), (b) =>
    b.toString(16).padStart(2, "0"),
  ).join("");
}
export class HostedSupportClient {
  readonly storageKey: string;
  pending?: PendingSend;
  constructor(
    private readonly client: BridgeClient,
    private readonly context: Context,
    readonly customerId: string,
    private readonly storage: Pick<
      Storage,
      "getItem" | "setItem" | "removeItem"
    >,
    private readonly active: () => boolean,
    private readonly onConfirmed?: (attachmentIds: string[]) => void,
  ) {
    this.storageKey = `shtabium.bridge.support-send.v2.${context.installation_id}.${context.host_id}.${customerId}`;
    const saved = storage.getItem(this.storageKey);
    if (saved) {
      const value = JSON.parse(saved) as PendingSend;
      if (
        !/^[A-Za-z0-9_-]{22,128}$/.test(value.requestId) ||
        !/^[a-f0-9]{64}$/.test(value.inputHash) ||
        (value.attachmentIds !== undefined &&
          (!Array.isArray(value.attachmentIds) ||
            value.attachmentIds.length > 10 ||
            value.attachmentIds.some((id) => !/^[a-f0-9-]{36}$/i.test(id)))) ||
        (value.ticketId !== null && !/^[a-f0-9-]{36}$/i.test(value.ticketId))
      )
        throw Error(t("message.support.recovery.metadata.is.invalid"));
      this.pending = {
        requestId: value.requestId,
        ticketId: value.ticketId,
        inputHash: value.inputHash,
        attachmentIds: value.attachmentIds,
      };
    }
  }
  private async request(
    action: SupportAction,
    requestId = `support-read-${crypto.randomUUID()}`,
  ) {
    if (!this.active() || !this.client.support)
      throw Error(t("message.support.account.or.view.changed"));
    const reply = await this.client.support({
      api_version: 1,
      context: this.context,
      customer_id: this.customerId,
      request_id: requestId,
      action,
    });
    if (!this.active())
      throw Error(t("message.support.account.or.view.changed"));
    if (reply.customer_id !== this.customerId || reply.request_id !== requestId)
      throw Error(t("message.support.reply.identity.mismatch"));
    return reply.result;
  }
  async tickets(after: string | null = null) {
    const result = await this.request({ action: "tickets", after });
    if (result.kind !== "tickets")
      throw Error(t("message.invalid.ticket.page"));
    return result;
  }
  async ticket(ticketId: string) {
    const result = await this.request({
      action: "ticket",
      ticket_id: ticketId,
    });
    if (
      result.kind !== "tickets" ||
      result.items.length !== 1 ||
      result.items[0]?.id !== ticketId
    )
      throw Error(t("message.invalid.support.conversation"));
    return result.items[0];
  }
  async messages(ticketId: string, after: string | null = null) {
    const result = await this.request({
      action: "messages",
      ticket_id: ticketId,
      after,
    });
    if (result.kind !== "messages" || result.ticket_id !== ticketId)
      throw Error(t("message.invalid.support.history"));
    return result;
  }
  private confirm(result: SupportResult) {
    if (result.kind !== "sent")
      throw Error(t("message.support.has.not.confirmed.this.message"));
    if (this.pending?.ticketId && result.ticket_id !== this.pending.ticketId)
      throw Error(t("message.support.ticket.identity.mismatch"));
    // Keep the receipt recoverable if attachment cleanup or storage removal fails.
    if (this.pending?.attachmentIds?.length)
      this.onConfirmed?.(this.pending.attachmentIds);
    // If storage removal fails, retain recovery identity and query the same receipt again.
    this.storage.removeItem(this.storageKey);
    this.pending = undefined;
    return result;
  }
  async matchesOriginal(
    text: string,
    attachmentIds: string[],
  ): Promise<boolean> {
    if (!this.pending) return true;
    const ticketId = this.pending.ticketId;
    const inputHash = await hash(
      JSON.stringify(
        attachmentIds.length
          ? { ticketId, text: normalize(text), attachmentIds }
          : { ticketId, text: normalize(text) },
      ),
    );
    return inputHash === this.pending.inputHash;
  }
  async send(
    ticketId: string | null,
    text: string,
    attachmentIds: string[] = [],
  ) {
    text = normalize(text);
    if (
      (!text.trim() && attachmentIds.length === 0) ||
      attachmentIds.length > 10 ||
      attachmentIds.some((id) => !/^[a-f0-9-]{36}$/i.test(id)) ||
      text.length > 20000 ||
      text.includes("\0")
    )
      throw Error(t("support.messageLimit"));
    const inputHash = await hash(
      JSON.stringify(
        attachmentIds.length
          ? { ticketId, text, attachmentIds }
          : { ticketId, text },
      ),
    );
    if (
      this.pending &&
      (this.pending.inputHash !== inputHash ||
        this.pending.ticketId !== ticketId)
    )
      throw Error(
        t(
          "message.recover.the.pending.send.first.or.restore.its.original.message.and.ticket.befo",
        ),
      );
    this.pending ??= {
      requestId: `support-send-${crypto.randomUUID()}`,
      ticketId,
      inputHash,
      attachmentIds: [...attachmentIds],
    };
    this.storage.setItem(this.storageKey, JSON.stringify(this.pending));
    const result = await this.request(
      {
        action: "send",
        ticket_id: ticketId,
        text,
        attachment_ids: attachmentIds,
      },
      this.pending.requestId,
    );
    if (result.kind === "pending_send" && result.state === "rejected")
      throw new SubmissionRejected(result.notice);
    return this.confirm(result);
  }
  async recover() {
    if (!this.pending) return null;
    const result = await this.request({
      action: "recover_send",
      submission_key: this.pending.requestId,
    });
    if (result.kind === "sent") return this.confirm(result);
    if (result.kind !== "pending_send")
      throw Error(t("message.invalid.support.recovery.response"));
    return result;
  }
  async discard() {
    const pending = this.pending;
    if (pending) {
      const result = await this.request({
        action: "discard_send",
        submission_key: pending.requestId,
      });
      if (result.kind !== "accepted")
        throw Error("Support draft removal is not confirmed");
    }
    this.storage.removeItem(this.storageKey);
    this.pending = undefined;
  }
  async read(ticketId: string, sequence: string) {
    const result = await this.request(
      { action: "read", ticket_id: ticketId, sequence },
      "support-read-" +
        (await hash(`${this.customerId}:${ticketId}:${sequence}`)),
    );
    if (result.kind !== "accepted")
      throw Error(t("message.read.acknowledgement.is.not.confirmed"));
  }
  async change(ticket: SupportTicket, state: "resolved" | "reopened") {
    const key =
      "support-state-" +
      (
        await hash(
          `${this.customerId}:${ticket.id}:${ticket.revision}:${state}`,
        )
      ).slice(0, 48);
    const result = await this.request(
      {
        action: "change",
        ticket_id: ticket.id,
        expected_revision: ticket.revision,
        state,
      },
      key,
    );
    if (result.kind !== "accepted")
      throw Error(t("message.ticket.state.is.not.confirmed"));
  }
}
