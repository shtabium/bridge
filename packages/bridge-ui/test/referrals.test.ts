import test from "node:test";
import assert from "node:assert/strict";
import jsQRModule from "jsqr";
// jsQR's published CommonJS default has NodeNext-incompatible declaration packaging.
const jsQR = jsQRModule as unknown as (
  data: Uint8ClampedArray,
  width: number,
  height: number,
) => import("jsqr").QRCode | null;
import { MockReferralClient, referralQR } from "../src/referrals.js";

test("only seven confirmed paid/credited top-ups earn rewards, with atomic demo deduplication", async () => {
  const client = new MockReferralClient();
  let deliveries = 0;
  const unsubscribe = client.subscribe(() => deliveries++);
  const initial = await client.load();
  const input = {
    id: "paid-1",
    referralId: "Member 8F2A",
    paidCents: 2000,
    source: "payment" as const,
    paymentConfirmed: true,
    walletCredited: true,
  };
  assert.equal(client.creditTopUp({ ...input, source: "gift" }), false);
  assert.equal(
    client.creditTopUp({ ...input, source: "referral_transfer" }),
    false,
  );
  assert.equal(
    client.creditTopUp({ ...input, paymentConfirmed: false }),
    false,
  );
  assert.equal(client.creditTopUp({ ...input, walletCredited: false }), false);
  assert.equal(client.creditTopUp({ ...input, paidCents: Number.NaN }), false);
  assert.equal(client.creditTopUp({ ...input, paidCents: -1 }), false);
  assert.equal(client.creditTopUp(input), true);
  assert.equal(client.creditTopUp({ ...input, paidCents: 4000 }), false);
  for (let i = 2; i <= 4; i++)
    assert.equal(client.creditTopUp({ ...input, id: `paid-${i}` }), true);
  assert.equal(client.creditTopUp({ ...input, id: "eighth" }), false);
  const after = await client.load();
  assert.equal(after.balanceCents, initial.balanceCents + 2000);
  assert.equal(after.totalEarnedCents, initial.totalEarnedCents + 2000);
  assert.equal(after.referrals[0].topUps, 7);
  assert.equal(after.earnings.length, 4);
  assert.equal(deliveries, 4);
  after.referrals[0].topUps = 0;
  assert.equal(
    (await client.load()).referrals[0].topUps,
    7,
    "reads are isolated copies",
  );
  unsubscribe();
});

test("empty referral data is a genuine successful zero snapshot", async () => {
  const value = await new MockReferralClient("empty").load();
  assert.equal(value.balanceCents, 0);
  assert.deepEqual(value.referrals, []);
  assert.equal(value.totalEarnedCents, 0);
});

function raster(width: number) {
  const data = new Uint8ClampedArray(width * width * 4);
  data.fill(255);
  return {
    data,
    fill(x: number, y: number, w: number, h: number, dark: boolean) {
      for (let row = y; row < y + h; row++)
        for (let col = x; col < x + w; col++) {
          const p = (row * width + col) * 4;
          data[p] = data[p + 1] = data[p + 2] = dark ? 17 : 255;
        }
    },
  };
}

test("local display SVG and PNG canvas independently decode to the full current URL with white quiet zones", () => {
  for (const link of [
    "https://shtabium.com/invite/7K4M9Q",
    "https://shtabium.com/invite/rotated?token=" + "Ab9".repeat(55),
  ]) {
    const qr = referralQR(link);
    const svg = decodeURIComponent(qr.svgURL.split(",")[1]);
    const size = Number(/viewBox="0 0 (\d+)/.exec(svg)![1]);
    const display = raster(qr.pixels);
    const displayScale = qr.pixels / size;
    for (const match of svg.matchAll(/M(\d+) (\d+)h1v1h-1z/g))
      display.fill(
        Number(match[1]) * displayScale,
        Number(match[2]) * displayScale,
        displayScale,
        displayScale,
        true,
      );
    assert.equal(jsQR(display.data, qr.pixels, qr.pixels)?.data, link);
    assert.match(svg, /shape-rendering="crispEdges"/);
    let pngPixels: ReturnType<typeof raster>;
    const canvas = {
      width: 0,
      height: 0,
      getContext() {
        pngPixels = raster(this.width);
        return {
          fillStyle: "#fff",
          fillRect(x: number, y: number, w: number, h: number) {
            pngPixels.fill(x, y, w, h, this.fillStyle === "#111");
          },
        };
      },
      toDataURL(type: string) {
        assert.equal(type, "image/png");
        return "data:image/png;base64,test";
      },
    };
    qr.png({ createElement: () => canvas } as unknown as Document);
    assert.ok(canvas.width >= 1024);
    assert.equal(canvas.width % size, 0);
    assert.equal(
      jsQR(pngPixels!.data, canvas.width, canvas.height)?.data,
      link,
    );
    const quietPixels = (4 * canvas.width) / size;
    for (let y = 0; y < quietPixels; y++)
      assert.ok(
        pngPixels!.data
          .slice(y * canvas.width * 4, (y + 1) * canvas.width * 4)
          .every((v) => v === 255),
      );
  }
  assert.throws(() => referralQR("http://untrusted.example/invite"));
});
