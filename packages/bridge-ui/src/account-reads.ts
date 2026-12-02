import type {
  BridgeClient,
  Context,
  SupportAction,
  SupportReply,
  SupportRequest,
} from "../../bridge-contracts/src/index.js";

const readable = (a: SupportAction) =>
  ["tickets", "ticket", "messages", "topup_policy"].includes(a.action) ||
  (a.action === "feed" &&
    ["session", "notice", "notices", "news", "news_item"].includes(
      a.request.action,
    )) ||
  (a.action === "files" && a.request.action === "policy") ||
  (a.action === "referral" &&
    ["session", "overview", "invitees"].includes(a.request.action));

/** Session-owned, memory-only read data. Independent requests share three bounded
 * lanes, leaving transport capacity for sends, acknowledgements and routing.
 * Mutations always go to the real client with their original identities. */
export class AccountReads {
  readonly client: BridgeClient;
  private owner = "";
  private epoch = 0;
  private revisions = new Map<string, number>();
  private running = 0;
  private queue: (() => void)[] = [];
  private values = new Map<
    string,
    { reply: SupportReply; at: number; domain: string }
  >();
  private pending = new Map<string, Promise<SupportReply>>();
  constructor(private source: BridgeClient) {
    const support = (request: SupportRequest) => this.request(request);
    // Delegate methods to their real receiver. A renderer adapter's private
    // snapshot/operation state must never fork onto a wrapper prototype.
    this.client = {
      get developmentMode() {
        return source.developmentMode;
      },
      get nativeRouteAvailable() {
        return source.nativeRouteAvailable;
      },
      get language() {
        return source.language;
      },
      get referrals() {
        return source.referrals;
      },
      get support() {
        return source.support ? support : undefined;
      },
      get readSummaryPreview() {
        return source.readSummaryPreview?.bind(source);
      },
      get editSummaryPreview() {
        return source.editSummaryPreview?.bind(source);
      },
      get storeByokCredential() {
        return source.storeByokCredential?.bind(source);
      },
      invoke: (request) => source.invoke(request),
      snapshot: (context) => source.snapshot(context),
      subscribe: (listener) => source.subscribe(listener),
      dispose: () => source.dispose(),
    };
  }
  scope(context: Context, customerId: string) {
    const owner = JSON.stringify([context, customerId]);
    if (owner === this.owner) return false;
    this.owner = owner;
    this.clear();
    return true;
  }
  clear() {
    this.epoch++;
    this.values.clear();
    this.pending.clear();
  }
  invalidate(...domains: string[]) {
    for (const domain of domains) {
      this.revisions.set(domain, (this.revisions.get(domain) ?? 0) + 1);
      for (const [key, value] of this.values)
        if (value.domain === domain) this.values.delete(key);
    }
    // Older reads may complete but cannot populate the newer revision. New
    // consumers must issue a read after the server's change signal.
    this.pending.clear();
  }
  private async request(request: SupportRequest): Promise<SupportReply> {
    if (!this.source.support) throw Error("Account transport unavailable");
    if (!readable(request.action)) {
      try {
        return await this.source.support(request);
      } finally {
        // An unknown mutation outcome also invalidates prior observations.
        const action = request.action;
        const domain = ["send", "recover_send", "change", "read"].includes(
          action.action,
        )
          ? "support"
          : action.action === "feed" && action.request.action === "read"
            ? "feed"
            : action.action === "referral" &&
                ["transfer", "withdraw", "cancel"].includes(
                  action.request.action,
                )
              ? "referral"
              : null;
        if (domain) this.invalidate(domain);
      }
    }
    const key = JSON.stringify([
      request.context,
      request.customer_id,
      request.action,
    ]);
    const cached = this.values.get(key);
    const epoch = this.epoch;
    const action = request.action;
    const domain =
      (action.action === "feed" || action.action === "referral") &&
      action.request.action === "session"
        ? "scope"
        : action.action === "feed"
          ? "feed"
          : action.action === "referral"
            ? "referral"
            : action.action === "topup_policy"
              ? "commerce"
              : action.action === "files"
                ? "files"
                : "support";
    const revision = this.revisions.get(domain) ?? 0;
    let work = this.pending.get(key);
    const ttl = domain === "support" ? 1000 : 15000;
    const fresh = cached && Date.now() - cached.at < ttl;
    if (!work && !fresh) {
      work = new Promise<void>((resolve) => {
        const start = () => {
          this.running++;
          resolve();
        };
        if (this.running < 3) start();
        else this.queue.push(start);
      })
        .then(async () => {
          try {
            if (epoch !== this.epoch)
              throw Error("Account changed during background read");
            const reply = await this.source.support!(request);
            if (
              reply.customer_id !== request.customer_id ||
              reply.request_id !== request.request_id
            )
              throw Error("Account read identity mismatch");
            if (
              epoch === this.epoch &&
              revision === (this.revisions.get(domain) ?? 0)
            ) {
              // Bound account content in memory; never persist message bodies here.
              if (this.values.size >= 128)
                this.values.delete(this.values.keys().next().value!);
              const size = JSON.stringify(reply).length;
              if (size <= 5 * 1024 * 1024) {
                this.values.set(key, {
                  reply: structuredClone(reply),
                  at: Date.now(),
                  domain,
                });
                let bytes = 0;
                for (const [entry, value] of [...this.values].reverse()) {
                  bytes += JSON.stringify(value.reply).length;
                  if (bytes > 5 * 1024 * 1024) this.values.delete(entry);
                }
              }
            }
            return reply;
          } finally {
            this.running--;
            this.queue.shift()?.();
          }
        })
        .finally(() => {
          if (this.pending.get(key) === work) this.pending.delete(key);
        });
      this.pending.set(key, work);
    }
    if (cached && (fresh || domain !== "support")) {
      void work?.catch(() => {});
      return {
        ...structuredClone(cached.reply),
        request_id: request.request_id,
      };
    }
    const reply = await work!;
    return { ...structuredClone(reply), request_id: request.request_id };
  }
}
