import { customerNotification } from "./notification-policy.js";
import type {
  FeedNotice,
  HostedFeed,
} from "../../bridge-contracts/src/index.js";
import { HostedFeedClient, observeFeed } from "./hosted-feed.js";

/** The snapshot is a bounded preview, not the inbox. Keep acknowledged reads
 * monotonic while an older helper observation is in flight. No content on disk. */
export class NotificationInbox {
  readonly notices = new Map<string, FeedNotice>();
  private reads = new Map<string, string>();
  private loading?: Promise<void>;
  private reload = false;
  complete = false;
  observe(feed: HostedFeed) {
    for (const item of feed.notices) {
      const readAt = item.readAt ?? this.reads.get(item.id);
      if (readAt) item.readAt = readAt;
      const full = this.notices.get(item.id);
      if (full && readAt) full.readAt ??= readAt;
    }
  }
  acknowledge(result: Parameters<typeof observeFeed>[1]) {
    if (result.kind === "notice" && result.value.readAt)
      this.reads.set(result.value.id, result.value.readAt);
    if (result.kind === "notice_states")
      for (const item of result.items)
        if (item.readAt) this.reads.set(item.id, item.readAt);
    for (const [id, at] of this.reads) {
      const item = this.notices.get(id);
      if (item) item.readAt ??= at;
    }
  }
  load(api: HostedFeedClient, changed: () => void, invalidate = false) {
    if (this.loading) {
      this.reload ||= invalidate;
      return this.loading;
    }
    this.loading = (async () => {
      do {
        this.reload = false;
        // Restart at the beginning to observe changes made by other clients too.
        let after: string | null = null;
        const cursors = new Set<string>();
        do {
          const page = await api.notices(after);
          for (const item of page.items) {
            item.readAt ??= this.reads.get(item.id) ?? null;
            this.notices.set(item.id, item);
          }
          after = page.next_cursor;
          if (after && cursors.has(after))
            throw Error("Notification cursor did not advance");
          if (after) cursors.add(after);
          changed();
        } while (after);
        this.complete = true;
        changed();
      } while (this.reload);
    })().finally(() => {
      this.loading = undefined;
    });
    return this.loading;
  }
  groups(feed: HostedFeed) {
    this.observe(feed);
    const rows = new Map([...this.notices.values()].map((n) => [n.id, n]));
    for (const item of feed.notices)
      if (!rows.has(item.id))
        rows.set(item.id, {
          id: item.id,
          sequence: item.sequence,
          type: item.noticeType,
          sourceOutcome: item.sourceOutcome,
          createdAt: item.createdAt,
          readAt: item.readAt,
          target: { screen: "notifications" },
          credit: item.credit,
        });
    const sorted = [...rows.values()]
      .filter((n) => customerNotification(n.type))
      .sort((a, b) => (BigInt(a.sequence) > BigInt(b.sequence) ? -1 : 1));
    const replies = sorted.filter((n) => n.type === "support.reply");
    return sorted
      .filter((n) => n.type !== "support.reply" || n === replies[0])
      .map((item) => ({
        item,
        members: item === replies[0] ? replies : [item],
      }));
  }
}
