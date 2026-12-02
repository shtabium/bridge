/** Read-only presentation contract for the isolated USD referral fixture.
 * A future Core adapter must map canonical decimal Money without rewriting accruals.
 * No hosted endpoint or production financial operation is introduced here.
 */
export type Referral = {
  id: string;
  topUps: number;
  earnedCents: number;
};
export type ReferralEarning = {
  id: string;
  paymentId: string;
  referralId: string;
  amountCents: number;
  creditedAt: string;
};
export type ReferralSnapshot = {
  revision: number;
  link: string;
  balanceCents: number;
  totalEarnedCents: number;
  paidTopupCap: number;
  referrals: Referral[];
  earnings: ReferralEarning[];
};
export interface ReferralClient {
  load(): Promise<ReferralSnapshot>;
  subscribe(listener: (snapshot: ReferralSnapshot) => void): () => void;
}
