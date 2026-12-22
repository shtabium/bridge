import { currentLocale, t } from "./index.js";
import type { MessageArguments } from "./messages.js";
const codes: Record<string, keyof MessageArguments> = {
  CODEX_NOT_INSTALLED: "errors.codexNotInstalled",
  CODEX_RESTART_REQUIRED: "errors.codexRestartRequired",
  CODEX_LISTENER_UNCONFIRMED: "errors.codexListener",
  CODEX_COMPOSER_UNSUPPORTED: "errors.codexComposer",
  CODEX_ATTACH_INCOMPLETE: "errors.codexAttachIncomplete",
  BRIDGE_UPDATE_TURN_BUSY: "errors.bridgeUpdateTurnBusy",
  BRIDGE_RUNTIME_CONFLICT: "errors.bridgeRuntimeConflict",
  BRIDGE_RUNTIME_PENDING: "errors.bridgeRuntimePending",
  BRIDGE_CLEANUP_PENDING: "errors.bridgeCleanupPending",
  CODEX_FOCUS_DENIED: "errors.codexFocusDenied",
  CODEX_WINDOW_PENDING: "errors.codexWindowPending",
  CODEX_DIALOG_PENDING: "errors.codexDialogPending",
  BRIDGE_PACKAGE_INCOMPLETE: "errors.bridgePackageIncomplete",
  BRIDGE_OPERATION_BUSY: "operation.busy",
  BRIDGE_STARTUP_FAILED: "errors.bridgeStartup",
  UNSUPPORTED_BUILD: "errors.unsupportedBuild",
  CODEX_ROUTE_UNAVAILABLE: "errors.routeUnavailable",
  CONTEXT_CHANGED: "errors.contextChanged",
  TURN_BUSY: "errors.turnBusy",
  AUTH_REQUIRED: "errors.auth",
  HISTORY_INCOMPATIBLE: "errors.history",
  CONTEXT_PREPARATION_FAILED: "history.prepareFailed",
  POLICY_EXPIRED: "errors.conflict",
  INSUFFICIENT_BALANCE: "errors.balance",
  CODEX_FORK_FAILED: "errors.codexForkFailed",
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
export function errorText(
  error: { code: string; message: string },
  fallback?: () => string,
): string {
  const key = Object.hasOwn(codes, error.code) ? codes[error.code] : undefined;
  if (fallback) return key ? t(key, {} as never) : fallback();
  if (currentLocale() === "en") return error.message;
  return key ? t(key, {} as never) : t("message.the.operation.failed");
}
