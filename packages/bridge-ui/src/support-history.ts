import type {
  BridgeClient,
  Context,
  SupportMessage,
  SupportTicket,
} from "../../bridge-contracts/src/index.js";
import { HostedSupportClient } from "./support-client.js";
import { HostedFeedClient } from "./hosted-feed.js";
/** Older unresolved attachments remain mutable even after they leave the latest page. */
export function supportRefreshStart(
  rows: readonly SupportMessage[],
  hydrated: boolean,
): number {
  if (!hydrated) return 0;
  const tail = Math.max(0, rows.length - 50);
  const unsettled = rows.findIndex((row) =>
    row.attachments.some(
      (file) => !["ready", "rejected", "expired"].includes(file.state),
    ),
  );
  return unsettled < 0 ? tail : Math.min(tail, unsettled);
}
type History = {
  tickets: SupportTicket[];
  pages: Record<string, SupportMessage[]>;
  savedAt: number;
};
const memory = new WeakMap<
  BridgeClient,
  Map<string, { scope: string; history: History }>
>();
const MAX_BYTES = 5 * 1024 * 1024,
  TTL = 7 * 86400000;
function database(document: Document): Promise<IDBDatabase | undefined> {
  return new Promise((resolve) => {
    const factory = document.defaultView?.indexedDB;
    if (!factory) return resolve(undefined);
    factory.deleteDatabase("shtabium.bridge.support-history.v2");
    const open = factory.open("shtabium.bridge.support-history.v3", 1);
    open.onupgradeneeded = () => open.result.createObjectStore("history");
    open.onsuccess = () => resolve(open.result);
    open.onerror = () => resolve(undefined);
    open.onblocked = () => resolve(undefined);
  });
}
/** Explicitly requested local history. File bytes and credentials never enter it.
 * Persistent records require an authenticated Core scope; caches are disposable. */
export function supportHistory(options: {
  client: BridgeClient;
  context: Context;
  customerId: string;
  document: Document;
  active: () => boolean;
  persist?: boolean;
}) {
  const { client, context, customerId, document, active } = options;
  const key = JSON.stringify([
    context.installation_id,
    context.host_id,
    customerId,
  ]);
  let owners = memory.get(client);
  if (!owners) {
    owners = new Map();
    memory.set(client, owners);
  }
  let scope = owners.get(key)?.scope;
  const valid = (h: History | undefined) =>
    h &&
    Date.now() - h.savedAt < TTL &&
    h.savedAt <= Date.now() &&
    JSON.stringify(h).length <= MAX_BYTES
      ? h
      : undefined;
  const current = () => valid(owners!.get(key)?.history);
  return {
    current,
    async load() {
      const api = await HostedFeedClient.create(
        client,
        context,
        customerId,
        document.defaultView!.localStorage,
        active,
      );
      scope = api.scope;
      if (owners!.get(key)?.scope === scope && current()) return current();
      owners!.delete(key);
      // Automatic warming is memory-only and must never wait for IndexedDB.
      if (options.persist === false) return undefined;
      const db = await database(document);
      if (!db) return undefined;
      try {
        const value = await new Promise<History | undefined>((resolve) => {
          const get = db
            .transaction("history")
            .objectStore("history")
            .get(scope + key);
          get.onsuccess = () => resolve(get.result);
          get.onerror = () => resolve(undefined);
        });
        if (!active()) return undefined;
        const history = valid(value);
        if (history) owners!.set(key, { scope, history });
        return history;
      } finally {
        db.close();
      }
    },
    save(tickets: SupportTicket[], pages: Record<string, SupportMessage[]>) {
      if (!scope || !active()) return;
      // Keep the current conversation and a bounded recent tail of older cases.
      const history: History = {
        tickets: structuredClone(tickets.slice(0, 20)),
        pages: {},
        savedAt: Date.now(),
      };
      for (const t of history.tickets)
        history.pages[t.id] = structuredClone((pages[t.id] ?? []).slice(-500));
      while (
        JSON.stringify(history).length > MAX_BYTES &&
        history.tickets.length > 1
      ) {
        const t = history.tickets.pop()!;
        delete history.pages[t.id];
      }
      if (JSON.stringify(history).length > MAX_BYTES) return;
      owners!.set(key, { scope, history });
      if (options.persist === false) return;
      const selectedScope = scope;
      void database(document).then((db) => {
        if (!db) return;
        if (!active()) {
          db.close();
          return;
        }
        const tx = db.transaction("history", "readwrite");
        const store = tx.objectStore("history");
        store.put(history, selectedScope + key);
        const cursor = store.openCursor();
        cursor.onsuccess = () => {
          const row = cursor.result;
          if (row) {
            if (!valid(row.value)) row.delete();
            row.continue();
          }
        };
        tx.oncomplete = tx.onabort = () => db.close();
      });
    },
  };
}
export function clearSupportHistory(client: BridgeClient, document: Document) {
  memory.delete(client);
  void database(document).then((db) => {
    if (!db) return;
    const tx = db.transaction("history", "readwrite");
    tx.objectStore("history").clear();
    tx.oncomplete = tx.onabort = () => db.close();
  });
}

const warming = new WeakMap<BridgeClient, Map<string, Promise<void>>>();
/** Prepare the account's support history without opening or reading a ticket. */
export function warmSupportHistory(
  options: Parameters<typeof supportHistory>[0],
) {
  let tasks = warming.get(options.client);
  if (!tasks) {
    tasks = new Map();
    warming.set(options.client, tasks);
  }
  const key = JSON.stringify([options.context, options.customerId]);
  const pending = tasks.get(key);
  if (pending) return pending;
  const task = (async () => {
    const cache = supportHistory({ ...options, persist: false });
    const restore = cache.load();
    const api = new HostedSupportClient(
      options.client,
      options.context,
      options.customerId,
      { getItem: () => null, setItem: () => {}, removeItem: () => {} },
      options.active,
    );
    const [, page] = await Promise.all([restore, api.tickets()]);
    if (!options.active()) return;
    const tickets = page.items.filter((t) => t.channel === "chat").slice(0, 20);
    const pages: Record<string, SupportMessage[]> = {};
    await Promise.all(
      tickets.map(async (ticket) => {
        let after: string | null = null;
        const rows: SupportMessage[] = [],
          seen = new Set<string>();
        do {
          const page = await api.messages(ticket.id, after);
          rows.push(...page.items);
          if (rows.length > 500) rows.splice(0, rows.length - 500);
          after = page.next_cursor;
          if (after && seen.has(after))
            throw Error("Support cursor did not advance");
          if (after) seen.add(after);
        } while (after && options.active());
        pages[ticket.id] = rows.slice(-500);
      }),
    );
    if (options.active()) cache.save(tickets, pages);
  })().finally(() => {
    if (tasks!.get(key) === task) tasks!.delete(key);
  });
  tasks.set(key, task);
  return task;
}
