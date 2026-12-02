import {
  t,
  bindText,
  withText,
  bindAttribute,
  bindProperty,
  bindMarkup,
} from "../../bridge-i18n/src/index.js";
import {
  BYOK_PRESETS,
  type ByokProfile,
  type ByokProvider,
  type ByokModel,
  type CredentialStatus,
} from "../../bridge-contracts/src/index.js";

/** Catalog entries are visible before setup, but never imply an admitted route. */
export function byokCatalog(
  configured: readonly ByokProvider[] = [],
): ByokProvider[] {
  const presets: ByokProvider[] = BYOK_PRESETS.filter((p) => p.baseUrl).map(
    (p) => {
      const protocol = p.protocols[0] as ByokProvider["protocol"];
      return {
        id: p.id,
        name: p.name,
        base_url: p.baseUrl!,
        protocol,
        auth_style:
          protocol === "anthropic_messages"
            ? "x_api_key"
            : protocol === "gemini_generate_content"
              ? "google_api_key"
              : "bearer",
        credential_ref: `byok.${p.id}`,
        credential_status: "missing",
        enabled: true,
        test_on_startup: false,
        allow_insecure_loopback: false,
        transport: {
          connect_timeout_ms: 15000,
          response_headers_timeout_ms: 180000,
          stream_idle_timeout_ms: 60000,
          total_timeout_ms: 1800000,
        },
        models: structuredClone(p.modelDescriptors) as ByokModel[],
      };
    },
  );
  return [
    ...presets.map((p) => configured.find((c) => c.id === p.id) ?? p),
    ...configured.filter((c) => !presets.some((p) => p.id === c.id)),
  ];
}

export function byokBlockReason(
  provider: ByokProvider,
  model?: ByokModel,
): string | null {
  const status: Record<CredentialStatus, string | null> = {
    missing: t("message.add.an.api.key.in.models"),
    invalid: t(
      "message.api.key.rejected.replace.it.and.test.the.connection.in.models",
    ),
    revoked: t("message.api.key.revoked.replace.it.in.models"),
    checking: null,
    present: null,
    unknown: null,
    valid: null,
  };
  if (status[provider.credential_status])
    return status[provider.credential_status];
  if (!provider.enabled) return t("message.provider.not.enabled");
  if (model && !model.enabled)
    return model.catalog_revision === "autofetch"
      ? t("message.configuration.required")
      : t("message.model.not.enabled");
  if (
    model &&
    (!model.limits.context_tokens || !model.limits.max_output_tokens)
  )
    return t("message.configuration.required");

  if (model && ["retired", "deprecated"].includes(model.lifecycle))
    return t("message.model.unavailable");
  return null;
}

export function previewByokProfile(
  status: CredentialStatus = "missing",
): ByokProfile {
  const providers = byokCatalog();
  // Only the connected fixture gets synthetic capabilities and rates. Bundled presets stay unverified.
  if (status !== "missing") {
    const provider = providers[0];
    provider.credential_status = status;
    provider.enabled = true;
    for (const model of provider.models) {
      model.enabled = true;
      model.capabilities.streaming = true;
    }
  }
  if (status === "valid") {
    const provider = providers[0];
    const tested_at = new Date().toISOString();
    provider.last_test = {
      tested_at,
      success: true,
      elapsed_ms: 650,
      error_code: null,
      models: provider.models.map((model) => ({
        model_id: model.id,
        tested_at,
        success: true,
        elapsed_ms: 650,
        error_code: null,
      })),
      full_test: {
        tested_at,
        success: true,
        elapsed_ms: 650,
        available: provider.models.length,
        total: provider.models.length,
      },
    };
  }
  return {
    profile: "byok",
    revision: 1,
    display_currency: "USD",
    token_unit: 1000000,
    providers,
    default_model: null,
    budget: {
      max_request_cost: null,
      max_conversation_cost: null,
      daily_limit: null,
      monthly_limit: null,
      max_input_tokens: null,
      max_output_tokens: null,
      max_images: 16,
      max_request_bytes: null,
      concurrency: 4,
      retry_budget: 0,
      confirmation_threshold: null,
    },
  };
}

export type PreviewCatalog = {
  source: "local" | "bundled" | "invalid";
  error?: string;
  display?: { currency: string; tokenUnit: number };
  providers?: Array<{
    id: string;
    name: string;
    baseUrl: string;
    protocol: string;
    enabled: boolean;
    allowInsecureLoopback?: boolean;
    testOnStartup?: boolean;
    transport?: Partial<ByokProvider["transport"]>;
    models: Array<{
      id: string;
      label: string;
      enabled: boolean;
      lifecycle: string;
      catalogRevision: string;
      reasoning?: ByokModel["reasoning"];
      requestOptions?: ByokModel["request_options"];
      modelParameters?: ByokModel["parameters"];
      capabilities: Record<string, boolean>;
      limits: {
        contextTokens: number;
        maxOutputTokens: number;
        requestBodyBytes: number;
        maxImages?: number;
        maxInlineImageBytes?: number | null;
        maxFileBytes?: number | null;
        maxTotalFileBytes?: number | null;
        fileInputs?: boolean;
      };
      pricing: {
        currency: string;
        inputPer1M: string;
        outputPer1M: string;
        cachedInputPer1M?: string | null;
        effectiveAt: string;
        policy?: NonNullable<ByokModel["pricing"]>["byok_policy"];
      } | null;
    }>;
  }>;
};

export function applyPreviewCatalog(
  profile: ByokProfile,
  catalog: PreviewCatalog,
): void {
  if (!catalog.providers) return;
  profile.display_currency = catalog.display?.currency ?? "USD";
  profile.token_unit = catalog.display?.tokenUnit ?? 1000000;
  const configured = catalog.providers.map((p) => {
    const preset = byokCatalog().find((provider) => provider.id === p.id);
    const protocol = p.protocol as ByokProvider["protocol"];
    return {
      id: p.id,
      name: p.name,
      base_url: p.baseUrl,
      protocol,
      test_on_startup: p.testOnStartup === true,
      allow_insecure_loopback: p.allowInsecureLoopback === true,
      auth_style: preset?.auth_style ?? "bearer",
      credential_ref: `byok.${p.id}`,
      credential_status: "missing",
      enabled: p.enabled,
      transport: {
        connect_timeout_ms: 15000,
        response_headers_timeout_ms: 180000,
        stream_idle_timeout_ms: 60000,
        total_timeout_ms: 1800000,
        ...(p.transport ?? {}),
      },
      models: p.models.map((m) => {
        const known = preset?.models.find((model) => model.id === m.id);
        const money = (decimal: string) => ({
          decimal,
          currency: m.pricing!.currency,
          scale: 6,
          rounding: "half_even" as const,
        });
        return {
          id: m.id,
          label: m.label,
          enabled: m.enabled,
          lifecycle: known?.lifecycle ?? "unverified",
          source_url: known?.source_url ?? null,
          catalog_revision: m.catalogRevision || "local-configuration",
          protocol,
          capabilities: {
            streaming: m.capabilities.streaming,
            tools: m.capabilities.tools,
            function_calling: m.capabilities.functionCalling,
            structured_outputs: m.capabilities.structuredOutputs,
            vision: m.capabilities.vision,
            previous_response_id: m.capabilities.previousResponseId,
          },
          limits: {
            ...known?.limits,
            context_tokens:
              m.limits.contextTokens || known?.limits.context_tokens || 0,
            max_output_tokens:
              m.limits.maxOutputTokens || known?.limits.max_output_tokens || 0,
            request_body_bytes: m.limits.requestBodyBytes || 0,
            max_images: m.limits.maxImages ?? known?.limits.max_images ?? 0,
            max_inline_image_bytes:
              m.limits.maxInlineImageBytes ??
              known?.limits.max_inline_image_bytes ??
              null,
            max_file_bytes:
              m.limits.maxFileBytes ?? known?.limits.max_file_bytes ?? null,
            max_total_file_bytes:
              m.limits.maxTotalFileBytes ??
              known?.limits.max_total_file_bytes ??
              null,
            file_inputs:
              m.limits.fileInputs ?? known?.limits.file_inputs ?? false,
          },
          reasoning: m.reasoning ?? known?.reasoning ?? null,
          request_options: m.requestOptions ?? known?.request_options ?? null,
          parameters: m.modelParameters ?? {},
          pricing: m.pricing
            ? {
                input: money(m.pricing.inputPer1M),
                output: money(m.pricing.outputPer1M),
                cached_input: m.pricing.cachedInputPer1M
                  ? money(m.pricing.cachedInputPer1M)
                  : null,
                token_unit: 1000000,
                version: "local-configuration",
                effective_at: m.pricing.effectiveAt,
                byok_policy: m.pricing.policy ?? null,
              }
            : null,
        };
      }),
    } as ByokProvider;
  });
  profile.providers = byokCatalog(configured);
}

export function byokStatusDescription(provider: ByokProvider): string {
  switch (provider.credential_status) {
    case "valid":
      return provider.enabled
        ? t("message.connection.verified.2")
        : t("message.provider.disabled");
    case "missing":
      return t("message.not.connected.add.api.key");
    case "present":
      return t("message.key.saved.not.tested");
    case "checking":
      return t("message.testing.connection.2");
    case "invalid":
    case "revoked":
      return t("message.key.rejected.reconnect");
    default:
      return t("message.test.failed.check.connection");
  }
}
