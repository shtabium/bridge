import test from "node:test";
import assert from "node:assert/strict";
import {
  executableIcon,
  previewMedia,
  SupportPreviews,
} from "../src/support-preview.js";
import { Window } from "happy-dom";
const png = Uint8Array.from(
  Buffer.from(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAusB9Wl6Z9sAAAAASUVORK5CYII=",
    "base64",
  ),
);
function peIcon() {
  const bytes = new Uint8Array(0x600),
    view = new DataView(bytes.buffer);
  const u16 = (p: number, n: number) => view.setUint16(p, n, true),
    u32 = (p: number, n: number) => view.setUint32(p, n, true);
  u16(0, 0x5a4d);
  u32(0x3c, 0x80);
  u32(0x80, 0x4550);
  u16(0x86, 1);
  u16(0x94, 0xe0);
  u16(0x98, 0x10b);
  u32(0x108, 0x1000);
  u32(0x10c, 0x400);
  u32(0x184, 0x1000);
  u32(0x188, 0x400);
  u32(0x18c, 0x200);
  const root = 0x200;
  const directory = (offset: number, entries: [number, number][]) => {
    u16(root + offset + 14, entries.length);
    entries.forEach(([id, value], i) => {
      u32(root + offset + 16 + i * 8, id);
      u32(root + offset + 20 + i * 8, value);
    });
  };
  directory(0, [
    [3, 0x80000020],
    [14, 0x80000040],
  ]);
  directory(0x20, [[1, 0x80000060]]);
  directory(0x40, [[1, 0x80000080]]);
  directory(0x60, [[1033, 0xa0]]);
  directory(0x80, [[1033, 0xb0]]);
  u32(root + 0xa0, 0x10c0);
  u32(root + 0xa4, png.length);
  bytes.set(png, root + 0xc0);
  u32(root + 0xb0, 0x1140);
  u32(root + 0xb4, 20);
  u16(root + 0x142, 1);
  u16(root + 0x144, 1);
  bytes[root + 0x146] = 32;
  bytes[root + 0x147] = 32;
  u16(root + 0x14a, 1);
  u16(root + 0x14c, 32);
  u32(root + 0x14e, png.length);
  u16(root + 0x152, 1);
  return bytes;
}
test("media previews use actual bytes; executable icons are extracted without running code", () => {
  assert.equal(previewMedia(png)?.type, "image/png");
  const mp4 = Uint8Array.from([
    0, 0, 0, 24, 102, 116, 121, 112, 105, 115, 111, 109,
  ]);
  assert.equal(previewMedia(mp4)?.kind, "video");
  const pe = peIcon();
  const icon = executableIcon(pe);
  assert.ok(icon);
  assert.deepEqual(icon.subarray(22), png);
  assert.equal(previewMedia(pe)?.kind, "icon");
  new DataView(pe.buffer).setUint32(0x2a0, 0xffffffff, true);
  assert.equal(executableIcon(pe), null);
  assert.equal(previewMedia(new Uint8Array([1, 2, 3])), null);
  assert.equal(
    previewMedia(new TextEncoder().encode('<svg onload="alert(1)"></svg>')),
    null,
  );
});
test("attachment history loads metadata only; media is fetched lazily and its URLs are released", async () => {
  const win = new Window();
  Object.defineProperty(win, "IntersectionObserver", { value: undefined });
  let downloads = 0;
  const previews = new SupportPreviews({
    document: win.document as unknown as Document,
    active: () => true,
    download: async () => {
      downloads++;
      return new Blob([new Uint8Array(png)], {
        type: "application/octet-stream",
      });
    },
  });
  try {
    const element = previews.attachment({
      id: "22222222-2222-4222-8222-222222222222",
      filename: "photo.png",
      state: "ready",
      expectedBytes: String(png.length),
      contentType: "image/png",
      detectedType: "image/png",
      rejectionCode: null,
    });
    win.document.body.append(element as never);
    assert.equal(downloads, 0);
    assert.equal(element.querySelector(".support-preview-trigger"), null);
    const deadline = Date.now() + 1000;
    while (!element.querySelector("img")) {
      assert(Date.now() < deadline);
      await new Promise((resolve) => setTimeout(resolve, 2));
    }
    assert.equal(downloads, 1);
    assert.match(element.querySelector("img")!.src, /^blob:/);
    previews.dispose();
    assert.equal(element.querySelector("img"), null);
  } finally {
    previews.dispose();
    win.happyDOM.abort();
  }
});

test("a failed download can be retried and the prepared file is saved by clicking its link", async () => {
  const win = new Window();
  let attempts = 0;
  const previews = new SupportPreviews({
    document: win.document as unknown as Document,
    active: () => true,
    download: async () => {
      if (++attempts === 1) throw Error("Private transport error");
      return new Blob(["document"]);
    },
  });
  try {
    const element = previews.attachment({
      id: "22222222-2222-4222-8222-222222222222",
      filename: "report.txt",
      state: "ready",
      expectedBytes: "8",
      contentType: "text/plain",
      detectedType: "text/plain",
      rejectionCode: null,
    });
    win.document.body.append(element as never);
    const button = element.querySelector("button")!;
    const status = element.querySelector('[role="status"]')!;
    const settle = async () => {
      const deadline = Date.now() + 1000;
      while (button.disabled) {
        assert(Date.now() < deadline);
        await new Promise((resolve) => setTimeout(resolve, 2));
      }
    };
    button.click();
    assert.match(status.textContent!, /Preparing file/);
    await settle();
    assert.match(status.textContent!, /Could not download/);
    assert.equal(element.querySelector("a"), null);
    button.click();
    await settle();
    assert.match(status.textContent!, /File ready/);
    const link = element.querySelector("a")!;
    assert.equal(link.download, "report.txt");
    assert.match(link.href, /^blob:/);
    link.addEventListener("click", (event) => event.preventDefault());
    link.click();
    assert.match(status.textContent!, /Download requested/);
    assert.equal(attempts, 2);
    previews.dispose();
    assert.equal(element.querySelector("a"), null);
  } finally {
    previews.dispose();
    await win.happyDOM.abort();
  }
});
