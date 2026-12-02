import { t, bindText, bindAttribute } from "../../bridge-i18n/src/index.js";
import type { SupportMessage } from "../../bridge-contracts/src/index.js";
type Attachment = SupportMessage["attachments"][number];
const MAX_BYTES = 15 * 1024 * 1024;

/** Parse PE resource tables only. No code, imports, scripts or external references execute. */
export function executableIcon(bytes: Uint8Array): Uint8Array | null {
  try {
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    const u16 = (n: number) => view.getUint16(n, true),
      u32 = (n: number) => view.getUint32(n, true);
    if (bytes.length > MAX_BYTES || u16(0) !== 0x5a4d) return null;
    const pe = u32(0x3c);
    if (u32(pe) !== 0x4550) return null;
    const count = u16(pe + 6),
      opt = pe + 24,
      size = u16(pe + 20),
      magic = u16(opt);
    if (!count || count > 96 || ![0x10b, 0x20b].includes(magic)) return null;
    const directory = opt + (magic === 0x20b ? 112 : 96);
    if (directory + 24 > opt + size) return null;
    const rva = (address: number, length: number) => {
      for (let n = 0; n < count; n++) {
        const section = opt + size + n * 40;
        const start = u32(section + 12),
          raw = u32(section + 16),
          offset = u32(section + 20);
        if (
          address >= start &&
          address - start + length <= raw &&
          offset + address - start + length <= bytes.length
        )
          return offset + address - start;
      }
      throw Error("Invalid resource address");
    };
    const resourceSize = u32(directory + 20),
      root = rva(u32(directory + 16), resourceSize);
    if (resourceSize < 16) return null;
    const resourceOffset = (n: number, length: number) => {
      if (n < 0 || n + length > resourceSize)
        throw Error("Invalid resource size");
      return root + n;
    };
    const entries = (offset: number) => {
      const p = resourceOffset(offset, 16),
        total = u16(p + 12) + u16(p + 14);
      if (total > 4096) throw Error("Too many resources");
      resourceOffset(offset + 16, total * 8);
      return Array.from({ length: total }, (_, i) => ({
        id: u32(p + 16 + i * 8),
        value: u32(p + 20 + i * 8),
      }));
    };
    const data = (type: number, id?: number) => {
      const typeEntry = entries(0).find((e) => e.id === type);
      if (!typeEntry || !(typeEntry.value >>> 31)) return null;
      const names = entries(typeEntry.value & 0x7fffffff);
      const name = id === undefined ? names[0] : names.find((e) => e.id === id);
      if (!name || !(name.value >>> 31)) return null;
      const language = entries(name.value & 0x7fffffff)[0];
      if (!language || language.value >>> 31) return null;
      const d = resourceOffset(language.value, 16),
        length = u32(d + 4);
      if (!length || length > 1024 * 1024) return null;
      const p = rva(u32(d), length);
      return bytes.subarray(p, p + length);
    };
    const group = data(14);
    if (!group || group.length < 6) return null;
    const g = new DataView(group.buffer, group.byteOffset, group.byteLength);
    const icons = g.getUint16(4, true);
    if (!icons || icons > 64 || group.length < 6 + icons * 14) return null;
    const candidates = Array.from({ length: icons }, (_, i) => 6 + i * 14).sort(
      (a, b) => (group[b]! || 256) - (group[a]! || 256),
    );
    for (const p of candidates) {
      const icon = data(3, g.getUint16(p + 12, true));
      if (!icon || icon.length !== g.getUint32(p + 8, true)) continue;
      const result = new Uint8Array(22 + icon.length),
        out = new DataView(result.buffer);
      out.setUint16(2, 1, true);
      out.setUint16(4, 1, true);
      result.set(group.subarray(p, p + 12), 6);
      out.setUint32(18, 22, true);
      result.set(icon, 22);
      return result;
    }
  } catch {
    /* A malformed resource falls back to the ordinary file card. */
  }
  return null;
}
export function previewMedia(bytes: Uint8Array): {
  kind: "image" | "video" | "icon";
  type: string;
  bytes: Uint8Array;
} | null {
  if (!bytes.length || bytes.length > MAX_BYTES) return null;
  const text = (a: number, b: number) =>
    new TextDecoder("ascii").decode(bytes.subarray(a, b));
  if (bytes[0] === 0x4d && bytes[1] === 0x5a) {
    const icon = executableIcon(bytes);
    return icon ? { kind: "icon", type: "image/x-icon", bytes: icon } : null;
  }
  let type = "",
    kind: "image" | "video" = "image";
  if (bytes[0] === 0x89 && text(1, 4) === "PNG") type = "image/png";
  else if (bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff)
    type = "image/jpeg";
  else if (/^GIF8[79]a$/.test(text(0, 6))) type = "image/gif";
  else if (text(0, 4) === "RIFF" && text(8, 12) === "WEBP") type = "image/webp";
  else if (text(0, 2) === "BM") type = "image/bmp";
  else if (bytes[0] === 0 && bytes[1] === 0 && bytes[2] === 1 && bytes[3] === 0)
    type = "image/x-icon";
  else if (text(4, 8) === "ftyp") {
    type = "video/mp4";
    kind = "video";
  } else if (
    bytes[0] === 0x1a &&
    bytes[1] === 0x45 &&
    bytes[2] === 0xdf &&
    bytes[3] === 0xa3 &&
    text(0, Math.min(bytes.length, 4096)).includes("webm")
  ) {
    type = "video/webm";
    kind = "video";
  }
  return type ? { kind, type, bytes } : null;
}
/** Scoped, lazy media. Only ready/authorized bytes are loaded; URLs die with the view. */
export class SupportPreviews {
  private readonly entries = new Map<
    string,
    {
      element: HTMLElement;
      file: Attachment;
      url?: string;
      size: number;
      loaded: boolean;
      visible: boolean;
      used: number;
      blob?: Blob;
    }
  >();
  private readonly observer?: IntersectionObserver;
  private queue: (() => Promise<void>)[] = [];
  private running = 0;
  private reserved = 0;
  private disposed = false;
  private readonly transfers = new Map<string, Promise<Blob>>();
  private preparing = false;
  private prepared?: { fileId: string; release: () => void };
  constructor(
    private readonly options: {
      document: Document;
      active: () => boolean;
      download: (file: Attachment) => Promise<Blob>;
      downloaded?: () => void;
    },
  ) {
    const Observer = options.document.defaultView?.IntersectionObserver;
    if (Observer)
      this.observer = new Observer(
        (entries) => {
          for (const entry of entries) {
            const item = this.entries.get(
              (entry.target as HTMLElement).dataset.fileId!,
            );
            if (item) {
              item.visible = entry.isIntersecting;
              if (entry.isIntersecting) this.schedule(item);
            }
          }
        },
        { rootMargin: "160px" },
      );
  }
  private alive() {
    return !this.disposed && this.options.active();
  }
  private fetch(file: Attachment) {
    const existing = this.transfers.get(file.id);
    if (existing) return existing;
    const transfer = this.options
      .download(file)
      .finally(() => this.transfers.delete(file.id));
    this.transfers.set(file.id, transfer);
    return transfer;
  }
  attachment(file: Attachment) {
    let item = this.entries.get(file.id);
    if (item && item.file.state !== file.state) {
      this.release(item);
      if (this.prepared?.fileId === file.id) this.prepared.release();
      this.observer?.unobserve(item.element);
      this.entries.delete(file.id);
      item = undefined;
    }
    if (item) return item.element;
    const { document } = this.options;
    const element = document.createElement("div");
    element.className = "support-attachment";
    element.dataset.fileId = file.id;
    const download = document.createElement("button");
    download.type = "button";
    download.className = "support-attachment-link";
    const icon = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    icon.setAttribute("viewBox", "0 0 24 24");
    icon.setAttribute("aria-hidden", "true");
    const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
    path.setAttribute(
      "d",
      "M13 3H6a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-9z M13 3v7h7 M12 12v5m-3-2 3 3 3-3",
    );
    icon.append(path);
    const description = document.createElement("span");
    const label = document.createElement("strong");
    label.textContent = file.filename;
    label.title = file.filename;
    const meta = document.createElement("small");
    const bytes =
      file.expectedBytes === null ? null : Number(file.expectedBytes);
    const size =
      bytes === null
        ? ""
        : bytes < 1024
          ? `${bytes} B · `
          : bytes < 1048576
            ? `${(bytes / 1024).toFixed(1)} KiB · `
            : `${(bytes / 1048576).toFixed(1)} MiB · `;
    bindText(
      meta,
      () =>
        size +
        (file.state === "ready"
          ? t("support.download")
          : ["fetch_failed", "rejected", "expired"].includes(file.state)
            ? t("support.fileUnavailable")
            : t("support.fileProcessing")),
    );
    bindAttribute(download, "aria-label", () =>
      t("message.download.p0", { p0: file.filename }),
    );
    description.append(label, meta);
    download.append(icon, description);
    download.disabled = file.state !== "ready";
    const status = document.createElement("small");
    status.className = "support-download-status";
    status.setAttribute("role", "status");
    const updateStatus = (
      key?:
        | "support.downloadPreparing"
        | "support.downloadFailed"
        | "support.downloadStarted"
        | "support.downloadBusy"
        | "support.downloadReady",
    ) => {
      status.dataset.failed = String(key === "support.downloadFailed");
      bindText(status, () => (key ? t(key) : ""));
    };
    element.append(download, status);
    item = {
      element,
      file,
      size: 0,
      loaded: false,
      visible: false,
      used: Date.now(),
    };
    this.entries.set(file.id, item);
    const current = item;
    const currentEntry = () =>
      this.alive() &&
      element.isConnected &&
      this.entries.get(file.id) === current;
    download.onclick = async () => {
      if (!currentEntry() || download.disabled) return;
      if (this.preparing) {
        updateStatus("support.downloadBusy");
        return;
      }
      this.preparing = true;
      this.prepared?.release();
      download.disabled = true;
      download.setAttribute("aria-busy", "true");
      updateStatus("support.downloadPreparing");
      try {
        const blob = current.blob ?? (await this.fetch(file));
        if (!currentEntry()) return;
        const url = URL.createObjectURL(blob);
        const link = document.createElement("a");
        link.className = download.className;
        link.href = url;
        link.download = file.filename;
        link.append(icon, description);
        bindAttribute(link, "aria-label", () =>
          t("message.download.p0", { p0: file.filename }),
        );
        const release = () => {
          URL.revokeObjectURL(url);
          download.append(icon, description);
          link.replaceWith(download);
          updateStatus();
          if (this.prepared?.release === release) this.prepared = undefined;
        };
        this.prepared = { fileId: file.id, release };
        link.onclick = (event) => {
          if (!currentEntry()) {
            event.preventDefault();
            return;
          }
          updateStatus("support.downloadStarted");
          this.options.downloaded?.();
        };
        download.replaceWith(link);
        updateStatus("support.downloadReady");
      } catch {
        if (currentEntry()) updateStatus("support.downloadFailed");
      } finally {
        this.preparing = false;
        download.disabled = false;
        download.removeAttribute("aria-busy");
      }
    };
    if (
      file.state === "ready" &&
      Number(file.expectedBytes ?? MAX_BYTES) <= MAX_BYTES &&
      (/^(image|video)\//.test(file.detectedType ?? file.contentType ?? "") ||
        /\.(png|jpe?g|gif|webp|bmp|ico|avif|mp4|webm|exe)$/i.test(
          file.filename,
        ))
    ) {
      if (this.observer) this.observer.observe(element);
      else queueMicrotask(() => this.schedule(current));
    }
    return element;
  }
  private schedule(
    item: NonNullable<ReturnType<SupportPreviews["entries"]["get"]>>,
  ) {
    if (!this.alive() || item.loaded) return;
    item.loaded = true;
    this.queue.push(async () => {
      let reservation = 0;
      try {
        if (!this.alive() || (this.observer && !item.visible)) {
          item.loaded = false;
          return;
        }
        const total = () =>
          this.reserved +
          [...this.entries.values()].reduce((sum, e) => sum + e.size, 0);
        for (const other of [...this.entries.values()]
          .filter((e) => e !== item && e.url && !e.visible)
          .sort((a, b) => a.used - b.used)) {
          if (
            total() + Number(item.file.expectedBytes ?? MAX_BYTES) <=
            40 * 1024 * 1024
          )
            break;
          this.release(other);
        }
        if (
          total() + Number(item.file.expectedBytes ?? MAX_BYTES) >
          40 * 1024 * 1024
        ) {
          item.loaded = false;
          return;
        }
        reservation = Math.min(
          MAX_BYTES,
          Number(item.file.expectedBytes ?? MAX_BYTES),
        );
        this.reserved += reservation;
        const blob = await this.fetch(item.file);
        if (this.entries.get(item.file.id) !== item || !this.alive()) return;
        const media = previewMedia(new Uint8Array(await blob.arrayBuffer()));
        if (!media || !this.alive() || this.entries.get(item.file.id) !== item)
          return;
        const previewBlob = new Blob([new Uint8Array(media.bytes)], {
          type: media.type,
        });
        item.url = URL.createObjectURL(previewBlob);
        item.size = media.kind === "icon" ? previewBlob.size : blob.size;
        item.blob = media.kind === "icon" ? undefined : blob;
        item.used = Date.now();
        const node = this.options.document.createElement(
          media.kind === "video" ? "video" : "img",
        );
        node.className = `support-media-preview support-media-${media.kind}`;
        node.src = item.url;
        if (node.tagName === "VIDEO") {
          const video = node as HTMLVideoElement;
          video.controls = true;
          video.preload = "metadata";
          video.setAttribute("playsinline", "");
        } else {
          const image = node as HTMLImageElement;
          image.alt = item.file.filename;
          image.loading = "lazy";
        }
        node.addEventListener("error", () => {
          this.release(item);
          item.loaded = true;
        });
        item.element.prepend(node);
      } catch {
        item.loaded = false;
      } finally {
        this.reserved -= reservation;
      }
    });
    this.pump();
  }
  private pump() {
    while (this.running < 2 && this.queue.length && this.alive()) {
      this.running++;
      const task = this.queue.shift()!;
      void task().finally(() => {
        this.running--;
        this.pump();
      });
    }
  }
  private release(
    item: NonNullable<ReturnType<SupportPreviews["entries"]["get"]>>,
  ) {
    const video = item.element.querySelector("video");
    if (video) {
      video.pause();
      video.removeAttribute("src");
      video.load();
    }
    item.element.querySelector(".support-media-preview")?.remove();
    if (item.url) URL.revokeObjectURL(item.url);
    item.url = undefined;
    item.blob = undefined;
    item.size = 0;
    item.loaded = false;
  }
  dispose() {
    this.disposed = true;
    this.queue = [];
    this.prepared?.release();
    this.observer?.disconnect();
    for (const item of this.entries.values()) this.release(item);
    this.entries.clear();
  }
}
