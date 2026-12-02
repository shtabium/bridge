import type {
  BridgeClient,
  Context,
  FeedResult,
} from "../../bridge-contracts/src/index.js";
import { HostedFeedClient } from "./hosted-feed.js";
import { boundedSupportClient } from "./support-outbox.js";

type Resource = "notifications" | "news";
type Record = { version: 1; openedAt: number; pending: boolean };
const uuid =
  /^[a-f0-9]{8}-[a-f0-9]{4}-[1-8][a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}$/i;

/** Local read intent is immediate. Only Core supplies canonical read timestamps. */
export class NotificationReads {
  private api?: HostedFeedClient;
  private initializing?: Promise<void>;
  private running = false;
  private timer?: ReturnType<typeof setTimeout>;
  private prefix = "";
  private opened = new Map<string, Record>();
  private unsaved = new Set<string>();
  constructor(
    private options: {
      client: BridgeClient;
      context: Context;
      customerId: string;
      storage: Storage;
      active: () => boolean;
      changed: () => void;
      observe: (result: FeedResult) => void;
      retryDelayMs?: number;
    },
  ) {
    void this.flush();
  }
  has(resource: Resource, id: string) {
    return this.opened.has(resource + ":" + id.toLowerCase());
  }
  open(resource: Resource, ids: string[]) {
    if (!this.options.active()) return;
    for (const id of ids) {
      if (!uuid.test(id)) continue;
      const key = resource + ":" + id.toLowerCase();
      if (this.opened.has(key)) continue;
      this.opened.set(key, { version: 1, openedAt: Date.now(), pending: true });
      this.unsaved.add(key);
    }
    try {
      this.persist();
    } catch {
      /* Retain the in-memory flag and retry persistence in the background. */
    }
    this.options.changed();
    void this.flush();
  }
  dispose() {
    if (this.timer) clearTimeout(this.timer);
  }
  private persist() {
    if (!this.prefix) return;
    for (const key of this.unsaved) {
      this.options.storage.setItem(
        this.prefix + key,
        JSON.stringify(this.opened.get(key)),
      );
      this.unsaved.delete(key);
    }
  }
  private async initialize() {
    if (this.api) return;
    if (this.initializing) return this.initializing;
    this.initializing = (async () => {
      const api = await HostedFeedClient.create(
        boundedSupportClient(this.options.client, this.options.active),
        this.options.context,
        this.options.customerId,
        this.options.storage,
        this.options.active,
      );
      const prefix = api.storageKey + ".opened.";
      for (let i = 0; i < this.options.storage.length; i++) {
        const storedKey = this.options.storage.key(i);
        if (!storedKey?.startsWith(prefix)) continue;
        const key = storedKey.slice(prefix.length),
          [resource, id] = key.split(":");
        if (
          !["notifications", "news"].includes(resource) ||
          !uuid.test(id ?? "")
        )
          continue;
        try {
          const record = JSON.parse(
            this.options.storage.getItem(storedKey)!,
          ) as Record;
          if (
            record.version === 1 &&
            Number.isFinite(record.openedAt) &&
            typeof record.pending === "boolean" &&
            !this.opened.has(key)
          )
            this.opened.set(key, record);
        } catch {
          /* Invalid disposable local read metadata is never sent. */
        }
      }
      this.api = api;
      this.prefix = prefix;
      if (api.pending) {
        for (const id of api.pending.ids) {
          const key = api.pending.resource + ":" + id;
          if (!this.opened.has(key)) {
            this.opened.set(key, {
              version: 1,
              openedAt: Date.now(),
              pending: true,
            });
            this.unsaved.add(key);
          }
        }
      }
      this.persist();
      this.trim();
      this.options.changed();
    })().finally(() => {
      this.initializing = undefined;
    });
    return this.initializing;
  }
  private trim() {
    const confirmed = [...this.opened]
      .filter(([, record]) => !record.pending)
      .sort((a, b) => a[1].openedAt - b[1].openedAt);
    for (const [key] of confirmed.slice(
      0,
      Math.max(0, confirmed.length - 4096),
    )) {
      this.options.storage.removeItem(this.prefix + key);
      this.opened.delete(key);
    }
  }
  private confirm(resource: Resource, ids: string[]) {
    for (const id of ids) {
      const key = resource + ":" + id.toLowerCase();
      const record = this.opened.get(key);
      if (record) {
        record.pending = false;
        this.unsaved.add(key);
      }
    }
    this.persist();
    this.trim();
  }
  private async flush() {
    if (this.running || !this.options.active()) return;
    this.running = true;
    if (this.timer) clearTimeout(this.timer);
    try {
      await this.initialize();
      this.persist();
      const api = this.api!;
      while (this.options.active()) {
        if (api.pending) {
          const pending = structuredClone(api.pending);
          const result = await api.resume();
          this.confirm(pending.resource, pending.ids);
          this.options.observe(result);
          this.options.changed();
          continue;
        }
        const first = [...this.opened].find(([, record]) => record.pending);
        if (!first) break;
        const resource = first[0].split(":")[0] as Resource;
        const ids = [...this.opened]
          .filter(
            ([key, record]) => record.pending && key.startsWith(resource + ":"),
          )
          .slice(0, 100)
          .map(([key]) => key.slice(resource.length + 1))
          .sort();
        const result = await api.read(resource, ids);
        this.confirm(resource, ids);
        this.options.observe(result);
        this.options.changed();
      }
    } catch {
      // The original operation and local flags remain durable; the view never waits.
      if (this.options.active()) {
        this.timer = setTimeout(() => {
          void this.flush();
        }, this.options.retryDelayMs ?? 1000);
        this.timer.unref?.();
      }
    } finally {
      this.running = false;
    }
  }
}
