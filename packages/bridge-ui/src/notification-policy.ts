/** Only outcomes useful to the customer belong in the inbox. Native/service
 * diagnostics and routine provisioning revisions are not user notifications. */
export function customerNotification(type: string) {
  return [
    "credit.applied",
    "credit.completed",
    "credit.pending_reconciliation",
    "referral.reward",
    "referral.transfer.completed",
    "withdrawal.updated",
    "support.reply",
    "access.revoked",
  ].includes(type);
}

import { t } from "../../bridge-i18n/src/index.js";
import type { FeedCredit } from "../../bridge-contracts/src/index.js";
import { formatCheckoutAmount } from "./checkout.js";

export function notificationTitle(type: string, credit?: FeedCredit) {
  if (credit?.topup) return t("checkout.success");
  if (type.startsWith("credit.")) return t("message.balance");
  if (type === "referral.transfer.completed")
    return t("message.referral.balance");
  if (type.startsWith("referral.")) return t("message.referral.reward");
  if (type === "access.revoked")
    return t("message.shtabium.access.was.revoked");
  if (type === "support.reply") return t("message.support.replied");
  return t("message.your.withdrawal.request.has.a.new.status");
}
export function notificationCopy(type: string, credit?: FeedCredit) {
  if (credit)
    return t("notifications.creditedAmount", {
      amount: formatCheckoutAmount(credit.amountUsd, true) + " USD",
    });
  if (type === "credit.pending_reconciliation")
    return t("notifications.creditPending");
  if (type.startsWith("credit."))
    return t("message.your.shtabium.balance.was.updated");
  if (type.startsWith("referral."))
    return t("message.your.referral.rewards.were.updated");
  if (type === "access.revoked")
    return t("message.shtabium.access.was.revoked");
  if (type === "support.reply") return t("message.support.replied");
  return t("message.your.withdrawal.request.has.a.new.status");
}
