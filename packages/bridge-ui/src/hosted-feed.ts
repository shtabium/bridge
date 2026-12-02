import {
  customerNotification,
  notificationTitle,
  notificationCopy,
} from "./notification-policy.js";
import { readText, type TextValue } from "../../bridge-i18n/src/index.js";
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
  FeedAction,
  FeedResult,
  FeedNotice,
  FeedNews,
  FeedSummary,
  FeedTarget,
  HostedFeed,
} from "../../bridge-contracts/src/index.js";
type Pending = {
  version: 1;
  scope: string;
  customerId: string;
  requestId: string;
  resource: "notifications" | "news";
  ids: string[];
};
const uuid = (value: string) =>
  /^[a-f0-9]{8}-[a-f0-9]{4}-[1-8][a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}$/i.test(
    value,
  );
export class HostedFeedClient {
  readonly storageKey: string;
  pending?: Pending;
  private busy = false;
  private constructor(
    private readonly client: BridgeClient,
    private readonly context: Context,
    readonly customerId: string,
    readonly scope: string,
    private readonly storage: Pick<
      Storage,
      "getItem" | "setItem" | "removeItem"
    >,
    private readonly active: () => boolean,
  ) {
    if (!/^core-[a-f0-9]{32}$/.test(scope))
      throw Error(t("message.invalid.notification.service.scope"));
    this.storageKey =
      "shtabium.bridge.feed-read.v1." +
      scope +
      "." +
      context.installation_id +
      "." +
      context.host_id +
      "." +
      customerId;
    const saved = storage.getItem(this.storageKey);
    if (saved) {
      const value = JSON.parse(saved) as Pending;
      if (
        value.version !== 1 ||
        value.scope !== scope ||
        value.customerId !== customerId ||
        !/^[A-Za-z0-9_-]{22,128}$/.test(value.requestId) ||
        !["notifications", "news"].includes(value.resource) ||
        !Array.isArray(value.ids) ||
        value.ids.length < 1 ||
        value.ids.length > 100 ||
        value.ids.some((id) => typeof id !== "string" || !uuid(id)) ||
        new Set(value.ids).size !== value.ids.length
      )
        throw Error(t("message.invalid.notification.read.recovery.record"));
      this.pending = value;
    }
  }
  static async create(
    client: BridgeClient,
    context: Context,
    customerId: string,
    storage: Pick<Storage, "getItem" | "setItem" | "removeItem">,
    active: () => boolean,
  ) {
    if (!active() || !client.support)
      throw Error(t("message.notification.account.or.view.changed"));
    const requestId = "feed-session-" + crypto.randomUUID();
    const reply = await client.support({
      api_version: 1,
      context,
      customer_id: customerId,
      request_id: requestId,
      action: { action: "feed", request: { action: "session" } },
    });
    if (!active())
      throw Error(t("message.notification.account.or.view.changed"));
    if (
      reply.customer_id !== customerId ||
      reply.request_id !== requestId ||
      reply.result.kind !== "feed" ||
      reply.result.value.kind !== "session"
    )
      throw Error(t("message.notification.session.identity.mismatch"));
    return new HostedFeedClient(
      client,
      context,
      customerId,
      reply.result.value.scope,
      storage,
      active,
    );
  }
  private async request(
    action: FeedAction,
    requestId = "feed-read-" + crypto.randomUUID(),
  ) {
    if (!this.active() || !this.client.support)
      throw Error(t("message.notification.account.or.view.changed"));
    const reply = await this.client.support({
      api_version: 1,
      context: this.context,
      customer_id: this.customerId,
      request_id: requestId,
      action: { action: "feed", request: action },
    });
    if (!this.active())
      throw Error(t("message.notification.account.or.view.changed"));
    if (
      reply.customer_id !== this.customerId ||
      reply.request_id !== requestId ||
      reply.result.kind !== "feed"
    )
      throw Error(t("message.notification.response.identity.mismatch"));
    return reply.result.value;
  }
  async summary() {
    const r = await this.request({ action: "summary" });
    if (r.kind !== "summary") throw Error(t("message.invalid.unread.summary"));
    return r.value;
  }
  async notice(id: string) {
    const r = await this.request({ action: "notice", id });
    if (r.kind !== "notice" || r.value.id !== id)
      throw Error(t("message.notification.identity.mismatch"));
    return r.value;
  }
  async newsItem(id: string) {
    const r = await this.request({ action: "news_item", id });
    if (r.kind !== "news_item" || r.value.id !== id)
      throw Error(t("message.news.identity.mismatch"));
    return r.value;
  }
  async notices(after: string | null = null) {
    const r = await this.request({ action: "notices", after });
    if (r.kind !== "notices")
      throw Error(t("message.invalid.notification.history"));
    return r;
  }
  async news(after: string | null = null) {
    const r = await this.request({ action: "news", after });
    if (r.kind !== "news") throw Error(t("message.invalid.news.history"));
    return r;
  }
  async states(ids: string[]) {
    const r = await this.request({ action: "notice_states", ids });
    if (r.kind !== "notice_states")
      throw Error(t("message.invalid.notification.read.states"));
    return r.items;
  }
  async read(resource: "notifications" | "news", ids: string[]) {
    if (!this.active())
      throw Error(t("message.notification.account.or.view.changed"));
    if (!ids.length || ids.length > 100 || ids.some((id) => !uuid(id)))
      throw Error(t("message.choose.valid.notification.items"));
    const normalized = [...new Set(ids.map((id) => id.toLowerCase()))].sort();
    if (this.pending) {
      if (
        this.pending.resource !== resource ||
        JSON.stringify(this.pending.ids) !== JSON.stringify(normalized)
      )
        throw Error(
          t("message.resume.the.original.read.acknowledgement.first"),
        );
      return this.resume();
    }
    if (this.busy || this.storage.getItem(this.storageKey))
      throw Error(t("message.resume.the.original.read.acknowledgement.first"));
    const pending: Pending = {
      version: 1,
      scope: this.scope,
      customerId: this.customerId,
      requestId: "feed-ack-" + crypto.randomUUID(),
      resource,
      ids: normalized,
    };
    this.storage.setItem(this.storageKey, JSON.stringify(pending));
    this.pending = pending;
    return this.resume();
  }
  async resume() {
    if (!this.pending || this.busy)
      throw Error(t("message.no.available.read.acknowledgement.to.resume"));
    const pending = structuredClone(this.pending);
    this.busy = true;
    try {
      const r = await this.request(
        { action: "read", resource: pending.resource, ids: pending.ids },
        pending.requestId,
      );
      if (
        r.kind !== "acknowledged" ||
        r.resource !== pending.resource ||
        JSON.stringify(r.ids) !== JSON.stringify(pending.ids)
      )
        throw Error(
          t("message.core.has.not.confirmed.the.original.read.acknowledgement"),
        );
      this.storage.removeItem(this.storageKey);
      this.pending = undefined;
      return r;
    } finally {
      this.busy = false;
    }
  }
}
export function observeFeed(feed: HostedFeed, result: FeedResult): void {
  if (result.kind === "summary") feed.summary = result.value;
  if (result.kind === "notice" || result.kind === "news_item") {
    const list = result.kind === "notice" ? feed.notices : feed.news;
    const item = list.find((item) => item.id === result.value.id);
    if (item && result.value.readAt !== null)
      item.readAt ??= result.value.readAt;
  }
  if (result.kind === "notice_states")
    for (const state of result.items) {
      const item = feed.notices.find((item) => item.id === state.id);
      if (item && state.readAt !== null) item.readAt ??= state.readAt;
    }
}
export function unreadSummary(summary: FeedSummary): string {
  return (
    t("message.unread.service.notifications") +
    summary.serviceUnread +
    t("message.news") +
    (summary.newsUnread ?? "unavailable") +
    (summary.newsSourceStale ? t("message.news.source.may.be.out.of.date") : "")
  );
}
export function mountHostedFeedHistory(options: {
  box: HTMLElement;
  document: Document;
  client: BridgeClient;
  context: Context;
  customerId: string;
  active: () => boolean;
  navigate: (target: FeedTarget) => void;
  observe: (result: FeedResult) => void;
  read?: (resource: "notifications" | "news", ids: string[]) => void;
  locallyRead?: (resource: "notifications" | "news", id: string) => boolean;
}) {
  const {
    box,
    document,
    client,
    context,
    customerId,
    active,
    navigate,
    observe,
  } = options;
  const node = <K extends keyof HTMLElementTagNameMap>(
    tag: K,
    text?: TextValue,
  ) => {
    const value = document.createElement(tag);
    if (readText(text) !== undefined) bindText(value, () => readText(text));
    return value;
  };
  const body = node("div"),
    status = node("p", () => t("message.loading.notification.history"));
  status.setAttribute("role", "status");
  box.append(body, status);
  let api: HostedFeedClient,
    resource: "notifications" | "news" = "notifications",
    notices: FeedNotice[] = [],
    news: FeedNews[] = [],
    next: string | null = null,
    summary: FeedSummary | undefined,
    busy = false;
  const button = (
    label: TextValue,
    work: () => Promise<void>,
    disabled = false,
  ) => {
    const b = node("button", label);
    b.type = "button";
    b.disabled = disabled;
    b.onclick = () => {
      void run(work);
    };
    return b;
  };
  async function run(work: () => Promise<void>) {
    if (busy || !active()) return;
    busy = true;
    for (const b of Array.from(body.querySelectorAll("button")))
      b.disabled = true;
    try {
      await work();
    } catch {
      if (active())
        bindText(status, () => t("message.notification.service.unavailable"));
    } finally {
      busy = false;
      if (active()) paint();
    }
  }
  async function load(more = false) {
    if (resource === "notifications") {
      const r = await api.notices(more ? next : null);
      const visible = r.items.filter((n) => customerNotification(n.type));
      notices = more ? [...notices, ...visible] : visible;
      next = r.next_cursor;
    } else {
      const r = await api.news(more ? next : null);
      news = more ? [...news, ...r.items] : r.items;
      next = r.next_cursor;
      if (r.stale)
        bindText(status, () => t("message.news.source.may.be.out.of.date.2"));
    }
    try {
      summary = await api.summary();
      observe({ kind: "summary", value: summary });
    } catch {
      summary = undefined;
    }
  }
  async function acknowledged() {
    if (resource === "notifications" && notices.length) {
      for (let start = 0; start < notices.length; start += 100) {
        const states = await api.states(
          notices.slice(start, start + 100).map((n) => n.id),
        );
        for (const item of states) {
          const row = notices.find((n) => n.id === item.id);
          if (row && item.readAt !== null) row.readAt ??= item.readAt;
        }
        observe({ kind: "notice_states", items: states });
      }
    }
    summary = await api.summary();
    observe({ kind: "summary", value: summary });
  }
  function paint() {
    body.replaceChildren();
    body.append(
      withText(
        button(
          () => t("message.service.notification.history"),
          async () => {
            resource = "notifications";
            next = null;
            await load();
          },
          !api,
        ),
        () => t("message.service.notification.history"),
      ),
      withText(
        button(
          () => t("message.published.news"),
          async () => {
            resource = "news";
            next = null;
            await load();
          },
          !api,
        ),
        () => t("message.published.news"),
      ),
    );
    if (!api) return;

    body.append(
      withText(
        button(
          () => t("message.refresh.history"),
          async () => {
            await load();
          },
        ),
        () => t("message.refresh.history"),
      ),
    );
    if (resource === "notifications") {
      for (const item of notices) {
        const row = node("article");
        row.append(
          node("h3", () => notificationTitle(item.type)),
          node(
            "p",
            () =>
              notificationCopy(item.type) +
              " · " +
              new Date(item.createdAt).toLocaleString() +
              " · " +
              (item.readAt || options.locallyRead?.(resource, item.id)
                ? t("message.read")
                : t("message.unread")),
          ),
          withText(
            button(
              () => t("message.open.related.screen"),
              async () => {
                navigate(item.target);
              },
            ),
            () => t("message.open.related.screen"),
          ),
          withText(
            button(
              () => t("message.mark.notification.read"),
              async () => {
                if (options.read) {
                  options.read("notifications", [item.id]);
                  return;
                }
                await api.read("notifications", [item.id]);
                const value = await api.notice(item.id);
                Object.assign(item, value);
                observe({ kind: "notice", value });
                await acknowledged();
                status.textContent = t("message.read");
              },
              item.type === "support.reply" ||
                !!item.readAt ||
                !!options.locallyRead?.(resource, item.id),
            ),
            () => t("message.mark.notification.read"),
          ),
        );
        body.append(row);
      }
    } else
      for (const item of news) {
        const row = node("article");
        row.append(
          node("h3", item.title),
          node("p", item.text),
          node(
            "small",
            () =>
              item.publishedAt +
              " · " +
              (item.readAt || options.locallyRead?.(resource, item.id)
                ? t("message.read")
                : t("message.unread")),
          ),
        );
        if (item.link) {
          const link = node("a", () => t("message.open.announcement.link"));
          link.href = item.link;
          link.target = "_blank";
          link.rel = "noopener noreferrer";
          row.append(link);
        }
        row.append(
          withText(
            button(
              () => t("message.mark.news.read"),
              async () => {
                if (options.read) {
                  options.read("news", [item.id]);
                  return;
                }
                await api.read("news", [item.id]);
                const value = await api.newsItem(item.id);
                Object.assign(item, value);
                observe({ kind: "news_item", value });
                await acknowledged();
                status.textContent = t("message.read");
              },
              !!item.readAt || !!options.locallyRead?.(resource, item.id),
            ),
            () => t("message.mark.news.read"),
          ),
        );
        body.append(row);
      }
    if (next)
      body.append(
        withText(
          button(
            () => t("message.more.history"),
            async () => {
              await load(true);
            },
          ),
          () => t("message.more.history"),
        ),
      );
  }
  async function initialize() {
    api = await HostedFeedClient.create(
      client,
      context,
      customerId,
      document.defaultView!.localStorage,
      active,
    );
    await load();
    bindText(status, () => "");
  }
  const retry = withText(
    button(() => t("message.retry.loading.history"), initialize),
    () => t("message.retry.loading.history"),
  );
  box.append(retry);
  void run(async () => {
    await initialize();
    retry.hidden = true;
  });
}
