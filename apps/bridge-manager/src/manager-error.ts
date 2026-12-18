import { currentLocale, t } from "../../../packages/bridge-i18n/src/index.js";
import { errorText } from "../../../packages/bridge-i18n/src/errors.js";

export type ManagerFailure = { code: string; message: string };

export class ManagerMessageError extends Error {
  constructor(readonly render: () => string) {
    super(render());
  }
}

/** Resolve at render time so an already visible error follows the language. */
export function managerErrorText(
  cause: unknown,
  fallback = () => t("message.the.operation.failed"),
): string {
  if (!cause) return "";
  if (cause instanceof ManagerMessageError) return cause.render();
  if (
    typeof cause === "object" &&
    "code" in cause &&
    typeof cause.code === "string"
  ) {
    return errorText({ code: cause.code, message: "" }, fallback);
  }
  const message = cause instanceof Error ? cause.message : String(cause);
  // Older manager commands still use strings. Preserve their established
  // English guidance, but never render untranslated diagnostics in other locales.
  if (currentLocale() === "en") return message;
  if (message === "Expected one official Codex installation")
    return t("errors.codexNotInstalled");
  if (
    message.startsWith("Codex debug listener was not confirmed") ||
    message.startsWith("No trusted debug session found")
  )
    return t("errors.codexListener");
  if (
    message === "Sign in before launching Shtabium" ||
    message === "Choose BYOK or sign in to Shtabium first"
  )
    return t("errors.auth");
  return fallback();
}
