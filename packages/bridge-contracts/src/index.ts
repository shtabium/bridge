import { SUPPORT_LIMITS, supportWidgetExtensions } from "./support-formats.js";
import officialByokPrices from "./byok-official-prices.json" with { type: "json" };
import { parseJsonc } from "./jsonc.js";
import { Ajv2020 } from "ajv/dist/2020.js";
import schema from "./schema.json" with { type: "json" };
import byokSchema from "./byok-config.schema.json" with { type: "json" };
import byokPresets from "./byok-presets.json" with { type: "json" };
import type {
  MutationEnvelope,
  Context,
  ByokPricePolicy,
  ByokRequestOptions,
  ReasoningConfig,
  OperationResult,
  Snapshot,
  BridgeEvent,
  ErrorCode,
} from "./generated.js";
export * from "./generated.js";
export const API_VERSION = 1;
export type ByokPreset = (typeof byokPresets)[number];
export const BYOK_PRESETS: readonly ByokPreset[] = byokPresets;
export const BYOK_OFFICIAL_PRICES = officialByokPrices;

/** User-authored JSONC shape. Secrets are deliberately absent from this type. */
export type ByokConfig = {
  $schema?: string;
  version: 1;
  profile: "shtabium" | "byok";
  display: {
    currency: string;
    tokenUnit: 1000 | 1000000;
    manualFx?: Record<string, string>;
  };
  providers: ByokConfigProvider[];
};
export type ByokConfigProvider = {
  id: string;
  name: string;
  baseUrl: string;
  protocol:
    | "responses"
    | "chat_completions"
    | "anthropic_messages"
    | "gemini_generate_content"
    | "local_native";
  authStyle?: "bearer" | "x_api_key" | "google_api_key";
  credentialRef: string;
  enabled: boolean;
  models: ByokConfigModel[];
  transport?: {
    connectTimeoutMs?: number;
    responseHeadersTimeoutMs?: number;
    streamIdleTimeoutMs?: number;
    totalTimeoutMs?: number;
    verifyTls?: boolean;
    allowInsecureLoopback?: boolean;
  };
  dataPolicy?: {
    region?: string;
    retention?: string;
    training?: string;
    termsUrl?: string;
    privacyUrl?: string;
  };
};
export type ByokConfigModel = {
  id: string;
  label: string;
  kind?: "text_generation" | "reasoning" | "multimodal_text_generation";
  enabled: boolean;
  lifecycle?: string;
  sourceUrl?: string;
  catalogRevision?: string;
  capabilities?: Record<string, boolean>;
  limits?: {
    contextTokens: number;
    maxOutputTokens: number;
    requestBodyBytes?: number;
  };
  reasoning?: ReasoningConfig | null;
  requestOptions?: ByokRequestOptions | null;
  modelParameters?: Record<string, string>;
  pricing: {
    currency: string;
    inputPer1M: string;
    outputPer1M: string;
    cachedInputPer1M?: string;
    cacheWritePer1M?: string;
    effectiveAt: string;
    source: string;
    policy?: ByokPricePolicy | null;
  } | null;
};
const byokValidate = new Ajv2020({
  strict: false,
  allErrors: true,
  formats: {
    uint8: {
      type: "number",
      validate: (n: number) => Number.isInteger(n) && n >= 0 && n <= 255,
    },
    uint32: {
      type: "number",
      validate: (n: number) => Number.isInteger(n) && n >= 0 && n <= 4294967295,
    },
    uint: {
      type: "number",
      validate: (n: number) => Number.isSafeInteger(n) && n >= 0,
    },
    uri: {
      type: "string",
      validate: (value: string) => /^https?:\/\/[^\s]+$/.test(value),
    },
    "date-time": {
      type: "string",
      validate: (value: string) => !Number.isNaN(Date.parse(value)),
    },
  },
}).compile(byokSchema);
export { parseJsonc } from "./jsonc.js";
export function validateByokConfig(value: unknown): string[] {
  return byokValidate(value)
    ? []
    : (byokValidate.errors ?? []).map(
        (e) => `${e.instancePath || "$"} ${e.message ?? "invalid"}`,
      );
}
export function parseAndValidateByokConfig(value: string): ByokConfig {
  const parsed = parseJsonc(value);
  const errors = validateByokConfig(parsed);
  if (errors.length) throw new Error(`BYOK_CONFIG_INVALID: ${errors[0]}`);
  return parsed as ByokConfig;
}
export const LIMITS = Object.freeze({
  controlReadMs: 5000,
  durableWriteMs: 15000,
  upstreamConnectMs: 15000,
  streamIdleMs: 60000,
  streamTotalMs: 1800000,
  payloadBytes: 65536,
  bufferBytes: 1048576,
  concurrentRequests: 8,
  reconnectPollMs: 2000,
});
export { SUPPORT_LIMITS, supportWidgetExtensions } from "./support-formats.js";
export function validateSupportAttachment(file: {
  name: string;
  type: string;
  size: number;
}): string | null {
  if (
    !file.size ||
    !supportWidgetExtensions.includes(
      file.name.split(".").at(-1)?.toLowerCase() ?? "",
    )
  )
    return "Unsupported or empty attachment.";
  if (file.size > SUPPORT_LIMITS.maxAttachmentBytes)
    return `Each file must be ${Math.round(SUPPORT_LIMITS.maxAttachmentBytes / 1024 / 1024)} MiB or smaller.`;
  return null;
}
export function validateSupportMessage(value: string): string | null {
  return value.length > SUPPORT_LIMITS.maxMessageCharacters
    ? `Messages must be ${SUPPORT_LIMITS.maxMessageCharacters.toLocaleString("en")} characters or shorter.`
    : null;
}
export function validateSupportAttachments(
  files: Array<{ name: string; type: string; size: number }>,
): string | null {
  if (files.length > SUPPORT_LIMITS.maxAttachmentsPerMessage)
    return `Attach up to ${SUPPORT_LIMITS.maxAttachmentsPerMessage} files per message.`;
  const total = files.reduce((sum, file) => sum + file.size, 0);
  if (total > SUPPORT_LIMITS.maxTotalAttachmentBytes)
    return `Attachments must be ${Math.round(SUPPORT_LIMITS.maxTotalAttachmentBytes / 1024 / 1024)} MiB or smaller in total.`;
  return files.map(validateSupportAttachment).find(Boolean) ?? null;
}
const validate = new Ajv2020({
  strict: false,
  allErrors: false,
  formats: {
    uint8: {
      type: "number",
      validate: (n: number) => Number.isInteger(n) && n >= 0 && n <= 255,
    },
    uint32: {
      type: "number",
      validate: (n: number) => Number.isInteger(n) && n >= 0 && n <= 4294967295,
    },
    uint: {
      type: "number",
      validate: (n: number) => Number.isInteger(n) && n >= 0,
    },
    uint64: {
      type: "number",
      validate: (n: number) => Number.isInteger(n) && n >= 0,
    },
  },
}).compile(schema.envelope);
export function isEnvelope(value: unknown): value is MutationEnvelope {
  return validate(value) as boolean;
}
const identifier = /^[A-Za-z0-9_.-]{1,128}$/;
export function validateEnvelope(
  value: unknown,
  context: Context,
  revision: number,
): ErrorCode | null {
  if (
    new TextEncoder().encode(JSON.stringify(value)).byteLength >
    LIMITS.payloadBytes
  )
    return "PAYLOAD_TOO_LARGE";
  if (
    !isEnvelope(value) ||
    value.api_version !== API_VERSION ||
    !identifier.test(value.operation_id) ||
    !identifier.test(value.context.installation_id) ||
    !identifier.test(value.context.host_id) ||
    (value.context.thread_id !== null &&
      !identifier.test(value.context.thread_id))
  )
    return "INVALID_REQUEST";
  if (!sameContext(value.context, context)) return "CONTEXT_CHANGED";
  if (value.expected_revision !== revision) return "REVISION_CONFLICT";
  const command = value.command;
  if (
    command.command === "checkout_create" &&
    !validMoney(command.payload.amount)
  )
    return "INVALID_REQUEST";
  if (
    command.command === "fork_prepare" &&
    command.payload.stop_response !== undefined &&
    (command.payload.cleanup !== "keep" ||
      !command.payload.stop_response ||
      command.payload.stop_response.length > 256 ||
      /\p{Cc}/u.test(command.payload.stop_response))
  )
    return "INVALID_REQUEST";
  if (command.command === "policy_set" && !validPolicy(command.payload.policy))
    return "INVALID_REQUEST";
  if (
    command.command === "route_prepare" ||
    command.command === "fork_prepare" ||
    command.command === "new_chat_commit"
  ) {
    const destination = command.payload.destination;
    if (destination.route !== "native" && destination.model === null)
      return "INVALID_REQUEST";
    if (destination.policy && !validPolicy(destination.policy))
      return "INVALID_REQUEST";
  }
  if (
    command.command === "new_chat_commit" &&
    (command.payload.summary_version < 1 ||
      !/^[A-Za-z0-9_-]{1,128}$/.test(command.payload.summary_id))
  )
    return "INVALID_REQUEST";
  return null;
}
function validMoney(value: import("./generated.js").Money): boolean {
  return (
    value.scale <= 12 &&
    /^[A-Z]{3}$/.test(value.currency) &&
    /^\d+(\.\d+)?$/.test(value.decimal) &&
    value.decimal.length <= 64 &&
    (value.decimal.split(".")[1]?.length ?? 0) <= value.scale
  );
}
function validPolicy(value: import("./generated.js").ChannelPolicy): boolean {
  if (
    (value.primary === "cheaper" && value.fallback === "reliable_to_cheaper") ||
    (value.primary === "reliable" && value.fallback === "cheaper_to_reliable")
  )
    return false;
  const rates = value.max_fallback_rates;
  return (
    !rates ||
    ([1000, 1000000].includes(rates.token_unit) &&
      validMoney(rates.input) &&
      validMoney(rates.output) &&
      (!rates.cached_input || validMoney(rates.cached_input)))
  );
}
/** Management only. Never expose these operations through the inference HTTP listener. */
export interface BridgeClient {
  /** Optional Core referral read/subscription adapter; never inference routing. */
  readonly referrals?: import("./referrals.js").ReferralClient;
  readonly language?: {
    read(): Promise<import("./generated.js").UiLanguage>;
    write(
      preference: string,
      revision: number,
    ): Promise<import("./generated.js").UiLanguage>;
    subscribe?(
      listener: (value: import("./generated.js").UiLanguage) => void,
    ): () => void;
  };
  readonly developmentMode: boolean;
  readonly nativeRouteAvailable?: boolean;
  invoke(request: MutationEnvelope): Promise<OperationResult>;
  snapshot(context: Context): Promise<Snapshot>;
  subscribe(listener: (event: BridgeEvent) => void): () => void;
  readSummaryPreview?(
    id: string,
    source: Context,
  ): Promise<import("./generated.js").SummaryContentReply>;
  editSummaryPreview?(
    id: string,
    source: Context,
    version: number,
    text: string,
    operationId: string,
  ): Promise<import("./generated.js").SummaryContentReply>;
  support?(
    request: import("./generated.js").SupportRequest,
  ): Promise<import("./generated.js").SupportReply>;
  dispose(): void;
  /** Write-only credential handoff; the secret never enters a mutation envelope. */
  storeByokCredential?(providerId: string, secret: string): Promise<void>;
}
/** Reconnect refreshes snapshots and operation_get; accepted writes are never blindly replayed. */
export function acceptEvent(
  event: BridgeEvent,
  context: Context,
  lastRevision: number,
): boolean {
  return sameContext(event.context, context) && event.revision > lastRevision;
}

const ajv = new Ajv2020({
  strict: false,
  formats: { uint8: true, uint32: true, uint: true, uint64: true },
});
export const isOperationResult = ajv.compile<OperationResult>(schema.result);
export const isSnapshot = ajv.compile<Snapshot>(schema.snapshot);
export const isSupportReply = ajv.compile<
  import("./generated.js").SupportReply
>(schema.support_reply);
export const isSummaryContentReply = ajv.compile<
  import("./generated.js").SummaryContentReply
>(schema.summary_reply);
export const isBridgeEvent = ajv.compile<BridgeEvent>(schema.event);

export function sameContext(a: Context, b: Context): boolean {
  return (
    a.installation_id === b.installation_id &&
    a.host_id === b.host_id &&
    a.thread_id === b.thread_id &&
    a.session_id === b.session_id &&
    a.process_generation === b.process_generation &&
    a.target_id === b.target_id &&
    a.renderer_generation === b.renderer_generation
  );
}
