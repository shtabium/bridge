import {
  t,
  bindText,
  withText,
  bindAttribute,
  bindProperty,
  bindMarkup,
} from "../../bridge-i18n/src/index.js";
import QRCode from "qrcode";
import type {
  ReferralClient,
  ReferralSnapshot,
} from "../../bridge-contracts/src/referrals.js";

export type ReferralScenario = "ready" | "empty" | "error";
const mockPaidTopupCap = 7;
/** Isolated demonstration of the future Core read model, never a wallet adapter. */
export class MockReferralClient implements ReferralClient {
  private listeners = new Set<(snapshot: ReferralSnapshot) => void>();
  private payments = new Set<string>();
  private state: ReferralSnapshot;
  constructor(public scenario: ReferralScenario = "ready") {
    this.state = {
      revision: 1,
      link: "https://shtabium.com/invite/7K4M9Q",
      balanceCents: scenario === "empty" ? 0 : 4250,
      totalEarnedCents: scenario === "empty" ? 0 : 6750,
      paidTopupCap: mockPaidTopupCap,
      referrals:
        scenario === "empty"
          ? []
          : [
              { id: t("message.member.8f2a"), topUps: 3, earnedCents: 2250 },
              { id: t("message.member.4c7d"), topUps: 7, earnedCents: 4000 },
              { id: t("message.member.9b1e"), topUps: 1, earnedCents: 500 },
            ],
      earnings: [],
    };
  }
  async load(): Promise<ReferralSnapshot> {
    if (this.scenario === "error")
      throw new Error(t("message.referral.service.unavailable"));
    return structuredClone(this.state);
  }
  subscribe(listener: (snapshot: ReferralSnapshot) => void) {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }
  private publish() {
    for (const listener of this.listeners)
      listener(structuredClone(this.state));
  }
  /** Test/preview input only. Production eligibility and atomic dedup belong to Core. */
  creditTopUp(payment: {
    id: string;
    referralId: string;
    paidCents: number;
    source: "payment" | "gift" | "referral_transfer";
    paymentConfirmed: boolean;
    walletCredited: boolean;
  }): boolean {
    const referral = this.state.referrals.find(
      (item) => item.id === payment.referralId,
    );
    if (
      !referral ||
      referral.topUps >= this.state.paidTopupCap ||
      this.payments.has(payment.id) ||
      payment.source !== "payment" ||
      !payment.paymentConfirmed ||
      !payment.walletCredited ||
      !Number.isSafeInteger(payment.paidCents) ||
      payment.paidCents <= 0
    )
      return false;
    const reward = Math.floor(payment.paidCents / 4);
    if (
      ![
        this.state.balanceCents,
        this.state.totalEarnedCents,
        referral.earnedCents,
      ].every((value) => Number.isSafeInteger(value + reward))
    )
      return false;
    this.payments.add(payment.id);
    referral.topUps++;
    referral.earnedCents += reward;
    this.state.balanceCents += reward;
    this.state.totalEarnedCents += reward;
    this.state.earnings.push({
      id: `referral-${payment.id}`,
      paymentId: payment.id,
      referralId: referral.id,
      amountCents: reward,
      creditedAt: new Date().toISOString(),
    });
    this.state.revision++;
    this.publish();
    return true;
  }
  /** Simulates Core rotating a link; both QR exports must follow this snapshot. */
  setLink(link: string) {
    this.state.link = link;
    this.state.revision++;
    this.publish();
  }
}

/** Local encoding only: no fetch, external image URL, logo or decoration. */
export function referralQR(link: string) {
  const url = new URL(link);
  if (url.protocol !== "https:" || link.length > 2048)
    throw new Error(t("message.invalid.referral.link"));
  const { modules } = QRCode.create(link, { errorCorrectionLevel: "M" });
  const quiet = 4;
  const size = modules.size + quiet * 2;
  let path = "";
  for (let y = 0; y < modules.size; y++)
    for (let x = 0; x < modules.size; x++)
      if (modules.get(y, x)) path += `M${x + quiet} ${y + quiet}h1v1h-1z`;
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${size} ${size}" width="${size * 3}" height="${size * 3}" shape-rendering="crispEdges"><path fill="#fff" d="M0 0h${size}v${size}H0z"/><path fill="#111" d="${path}"/></svg>`;
  return {
    svgURL: `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`,
    pixels: size * 3,
    png(document: Document): string {
      // Integer module scale, at least 1024 px, with four white modules on all sides.
      const scale = Math.ceil(1024 / size);
      const canvas = document.createElement("canvas");
      canvas.width = canvas.height = size * scale;
      const context = canvas.getContext("2d");
      if (!context) throw new Error(t("message.png.export.unavailable"));
      context.fillStyle = "#fff";
      context.fillRect(0, 0, canvas.width, canvas.height);
      context.fillStyle = "#111";
      for (let y = 0; y < modules.size; y++)
        for (let x = 0; x < modules.size; x++)
          if (modules.get(y, x))
            context.fillRect(
              (x + quiet) * scale,
              (y + quiet) * scale,
              scale,
              scale,
            );
      return canvas.toDataURL("image/png");
    },
  };
}
