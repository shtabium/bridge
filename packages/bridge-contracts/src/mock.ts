import reasoningCatalog from "./model-catalog.json" with { type: "json" };
import {
  BYOK_PRESETS,
  validateEnvelope,
  sameContext,
  type BridgeClient,
  type BridgeEvent,
  type Context,
  type MutationEnvelope,
  type OperationResult,
  type Snapshot,
  type ErrorCode,
} from "./index.js";
import type { Rates } from "./generated.js";

// Keep the development Shtabium catalog aligned with the same model metadata
// shown in BYOK, including provider-specific reasoning controls and tariffs.
const presetDescriptors = new Map(
  BYOK_PRESETS.flatMap((provider) =>
    provider.modelDescriptors.map((descriptor) => [descriptor.id, descriptor]),
  ),
);
const modelProviders: Record<string, [string, string]> = {
  "gpt-6-astra": ["openai", "OpenAI"],
  "gpt-6.1-sol": ["openai", "OpenAI"],
  "gpt-6-luna": ["openai", "OpenAI"],
  "claude-opus-5-5": ["anthropic", "Anthropic"],
  "claude-sonnet-5-5": ["anthropic", "Anthropic"],
  "claude-fable-5-1": ["anthropic", "Anthropic"],
  "gemini-4-argon": ["google-gemini", "Google"],
  "gemini-3.8-flash": ["google-gemini", "Google"],
  "deepseek-v4-pro": ["deepseek", "DeepSeek"],
  "deepseek-flash": ["deepseek", "DeepSeek"],
  "kimi-k3.1-pro": ["kimi", "Kimi"],
  "kimi-k3.1-pro-highspeed": ["kimi", "Kimi"],
  "kimi-k3": ["kimi", "Kimi"],
  "kimi-k2.7-code": ["kimi", "Kimi"],
  "kimi-k2.7-code-highspeed": ["kimi", "Kimi"],
  "kimi-k2.6": ["kimi", "Kimi"],
  "grok-4.7": ["xai", "xAI"],
};
export const MOCK_CONTEXT: Context = {
  installation_id: "mock-install",
  host_id: "mock-host",
  thread_id: "mock-thread",
  session_id: null,
  process_generation: 1,
};
export function mockSnapshot(context: Context = MOCK_CONTEXT): Snapshot {
  const native = { route: "native" as const, model: null, policy: null };
  const ratesFor = (model: string, channel: string) => {
    const presetPricing = presetDescriptors.get(model)?.pricing;
    if (presetPricing) {
      const factor =
        channel === "cheaper" ? 0.15 : channel === "balanced" ? 0.5 : 1;
      const rates = structuredClone(presetPricing) as Rates;
      if (factor !== 1) {
        for (const key of ["input", "cached_input", "output"] as const) {
          const money = rates[key];
          if (money)
            money.decimal = (Number(money.decimal) * factor).toFixed(6);
        }
        rates.version = `${rates.version}-${channel}`;
      }
      return rates;
    }
    const official =
      model === "gpt-6.1-sol"
        ? { input: "2.00", cached_input: "0.10", output: "10.00" }
        : model === "deepseek-flash"
          ? { input: "0.30", cached_input: "0.006", output: "1.20" }
          : { input: "10.00", cached_input: "1.00", output: "50.00" };
    const values =
      channel === "cheaper"
        ? model === "gpt-6.1-sol"
          ? { input: "0.30", cached_input: "0.015", output: "1.50" }
          : model === "deepseek-flash"
            ? { input: "0.045", cached_input: "0.0009", output: "0.18" }
            : { input: "1.50", cached_input: "0.15", output: "7.50" }
        : channel === "balanced"
          ? Object.fromEntries(
              Object.entries(official).map(([key, value]) => [
                key,
                (Number(value) / 2).toFixed(key === "cached_input" ? 3 : 2),
              ]),
            )
          : official;
    return {
      input: {
        decimal: values.input,
        currency: "USD",
        scale: 6,
        rounding: "half_even" as const,
      },
      output: {
        decimal: values.output,
        currency: "USD",
        scale: 6,
        rounding: "half_even" as const,
      },
      cached_input: {
        decimal: values.cached_input,
        currency: "USD",
        scale: 6,
        rounding: "half_even" as const,
      },
      token_unit: 1000000,
      version: `frontend-testing-${channel}-2026-10-17`,
      effective_at: "2026-10-17T00:00:00Z",
    };
  };
  return {
    context: structuredClone(context),
    visible: {
      thread_id: context.thread_id,
      composer_id: null,
      context_tokens: null,
      context_limit: null,
    },
    metrics: { lifetime_tokens: 0, chat_tokens: null, inherited: false },
    revision: 0,
    development_mode: true,
    capabilities: {
      verified_build: false,
      same_thread: false,
      fork: false,
      history: false,
      new_chat: false,
      draft_insert: false,
      quota_anchor: false,
      route_marker: false,
    },
    boundary: {
      active_turn: false,
      unresolved_approval: false,
      executing_tool: false,
      inflight_request: false,
    },
    desired: native,
    selected: native,
    engine_acknowledged: false,
    observed_route: null,
    actual_channel: null,
    account: "signed_out",
    connection_profile: "shtabium",
    balance: {
      amount: {
        decimal: "5.00",
        currency: "USD",
        scale: 2,
        rounding: "half_even",
      },
      observed_at: null,
      stale: true,
      authority: "development_mock",
    },
    usage: {
      input_tokens: null,
      cached_input_tokens: null,
      output_tokens: null,
      reasoning_tokens: null,
      cost: null,
      state: "unavailable",
      authority: "development_mock",
    },
    // Synthetic hosted catalog mirrors the provider coverage exposed by the
    // BYOK preset so the launcher/model selector can exercise every brand.
    catalog: ["gpt-6-astra", "gpt-6.1-sol", "deepseek-flash"].flatMap((model) =>
      ["cheaper", "balanced", "reliable"].map((channel) => ({
        model: model as never,
        provider_id: modelProviders[model]?.[0] ?? "shtabium",
        provider_name: modelProviders[model]?.[1] ?? "Shtabium",
        reasoning: (presetDescriptors.get(model)?.reasoning ??
          reasoningCatalog[
            model as keyof typeof reasoningCatalog
          ]) as import("./generated.js").ReasoningConfig,
        channel: channel as "cheaper" | "balanced" | "reliable",
        // TEMPORARY FRONTEND TESTING: all channel requests use the same managed Responses transport.
        rates: ratesFor(model, channel),
        live_available: false,
        synthetic: true,
      })),
    ),
    byok: null,
  };
}
/** Deterministic development client, with durable-operation behavior modeled in memory only. */
export class MockBridgeClient implements BridgeClient {
  readonly developmentMode = true;
  private state: Snapshot;
  private operations = new Map<
    string,
    { fingerprint: string; result: OperationResult }
  >();
  private listeners = new Set<(event: BridgeEvent) => void>();
  constructor(
    snapshot = mockSnapshot(),
    private forcedError: ErrorCode | null = null,
  ) {
    this.state = structuredClone(snapshot);
  }
  async snapshot(context: Context): Promise<Snapshot> {
    if (!sameContext(context, this.state.context))
      throw new Error("CONTEXT_CHANGED");
    return structuredClone(this.state);
  }
  subscribe(listener: (event: BridgeEvent) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }
  dispose(): void {
    this.listeners.clear();
  }
  async invoke(request: MutationEnvelope): Promise<OperationResult> {
    const fingerprint = JSON.stringify(request);
    const prior = this.operations.get(request.operation_id);
    if (prior)
      return structuredClone(
        prior.fingerprint === fingerprint
          ? prior.result
          : this.failure(request, "OPERATION_CONFLICT"),
      );
    const validation = validateEnvelope(
      request,
      this.state.context,
      this.state.revision,
    );
    if (validation) return this.failure(request, validation);
    if (request.command.command === "operation_get")
      return structuredClone(
        this.operations.get(request.command.payload.operation_id)?.result ??
          this.failure(request, "OPERATION_INDETERMINATE"),
      );
    const error = this.forcedError;
    if (error) {
      const result = this.failure(request, error);
      this.operations.set(request.operation_id, { fingerprint, result });
      return result;
    }
    if (request.command.command === "language_set") {
      const language = this.state.language ?? {
        preference: "system",
        revision: 0,
        system_languages: ["en"],
      };
      const payload = request.command.payload;
      if (payload.expected_language_revision !== language.revision)
        return this.failure(request, "REVISION_CONFLICT");
      this.state.language = {
        ...language,
        preference: payload.preference,
        revision:
          language.revision +
          (payload.preference === language.preference ? 0 : 1),
      };
    }
    if (
      request.command.command === "appearance_set" ||
      request.command.command === "language_set"
    ) {
      // Appearance is a separate content-free file handoff in the live helper;
      // it does not mutate the conversation snapshot or its revision.
      const result: OperationResult = {
        api_version: 1,
        operation_id: request.operation_id,
        context: structuredClone(this.state.context),
        revision: this.state.revision,
        state: "committed",
        error: null,
        snapshot: structuredClone(this.state),
        preview: null,
        checkout_id: null,
        payment: null,
      };
      this.operations.set(request.operation_id, { fingerprint, result });
      return structuredClone(result);
    }
    // Only read operations pass by default. Development auth/checkout cannot confer authority.
    const read = [
      "context_get",
      "capabilities_get",
      "route_get",
      "catalog_get",
      "account_get",
      "usage_get",
      "balance_get",
      "restore_preview",
      "diagnostics_preview",
    ].includes(request.command.command);
    const result: OperationResult = read
      ? {
          api_version: 1,
          operation_id: request.operation_id,
          context: structuredClone(this.state.context),
          revision: this.state.revision,
          state: "committed",
          error: null,
          snapshot: structuredClone(this.state),
          preview: null,
          checkout_id: null,
          payment: null,
        }
      : this.failure(request, "UNSUPPORTED_BUILD");
    this.operations.set(request.operation_id, { fingerprint, result });
    return structuredClone(result);
  }
  private failure(request: MutationEnvelope, code: ErrorCode): OperationResult {
    return {
      api_version: 1,
      operation_id: request.operation_id,
      context: structuredClone(this.state.context),
      revision: this.state.revision,
      state: code === "OPERATION_INDETERMINATE" ? "indeterminate" : "failed",
      error: {
        code,
        message: "Development scenario: " + code,
        retryable: false,
        recovery:
          code === "OPERATION_INDETERMINATE"
            ? ["reconcile_operation"]
            : ["refresh_context", "offer_summary"],
      },
      snapshot: null,
      preview: null,
      checkout_id: null,
      payment: null,
    };
  }
}
