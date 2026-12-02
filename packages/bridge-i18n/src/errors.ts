import { currentLocale, t } from "./index.js";
import type { MessageArguments } from "./messages.js";
const codes: Record<string, keyof MessageArguments> = {
  UNSUPPORTED_BUILD: "errors.unsupportedBuild",
  CONTEXT_CHANGED: "errors.contextChanged",
  TURN_BUSY: "errors.turnBusy",
  AUTH_REQUIRED: "errors.auth",
  HISTORY_INCOMPATIBLE: "errors.history",
  POLICY_EXPIRED: "errors.conflict",
  INSUFFICIENT_BALANCE: "errors.balance",
  UPSTREAM_UNAVAILABLE: "errors.upstream",
  OPERATION_INDETERMINATE: "errors.pending",
  CONFIG_CONFLICT: "errors.conflict",
  INVALID_REQUEST: "errors.invalid",
  PAYLOAD_TOO_LARGE: "errors.payload",
  REVISION_CONFLICT: "errors.conflict",
  OPERATION_CONFLICT: "errors.conflict",
  DEADLINE_EXCEEDED: "errors.deadline",
  BYOK_CONFIG_INVALID: "errors.invalid",
  BYOK_PROVIDER_UNAVAILABLE: "errors.provider",
  BYOK_CREDENTIAL_MISSING: "errors.keyMissing",
  BYOK_CREDENTIAL_REJECTED: "errors.keyRejected",
  BYOK_MODEL_UNPRICED: "errors.unpriced",
  BYOK_PROTOCOL_UNSUPPORTED: "errors.capability",
  BYOK_CAPABILITY_UNVERIFIED: "errors.capability",
  BYOK_ENDPOINT_INVALID: "errors.invalid",
  BYOK_USAGE_UNAVAILABLE: "usage.tokensUnknown",
};
/** Translate typed client guidance; preserve the original payload for diagnostics/recovery. */
export function errorText(error: { code: string; message: string }): string {
  const key = codes[error.code];
  return currentLocale() === "en" || !key ? error.message : t(key, {} as never);
}
