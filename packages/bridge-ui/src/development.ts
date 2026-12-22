import {
  applyPreviewCatalog,
  byokBlockReason,
  type PreviewCatalog,
  previewByokProfile,
} from "./byok.js";
import { MockReferralClient } from "./referrals.js";
import {
  MockBridgeClient,
  mockSnapshot,
  MOCK_CONTEXT,
} from "../../bridge-contracts/src/mock.js";
import { scenarios } from "../../bridge-contracts/src/scenarios.js";
import {
  sameContext,
  type BridgeClient,
  type BridgeEvent,
  type Command,
  type Context,
  type MutationEnvelope,
  type OperationResult,
  type Snapshot,
  type Preview,
} from "../../bridge-contracts/src/index.js";
export const localSummary =
  "Source: synthetic-preview-thread\nTask: implement the selected change\nProject: synthetic-project\nDecisions: preserve native tools and permissions\nCompleted work: not available in this synthetic sample\nTests: no real tests recorded\nActions not to repeat: no recorded tool effects\nNext step: review context and choose the next user request\nMissing history: synthetic sample, no real transcript";
export const previewScenarios = [
  "ready",
  "byok",
  "byok-invalid-key",
  "byok-connected",
  "byok-shtabium-signed-in",
  "referrals-empty",
  "referrals-error",
  "connecting",
  "authenticating",
  "queued-switch",
  "cancelled-switch",
  "applying",
  "reconciling",
  "selected-not-observed",
  "fork-unavailable",
  "fork-failed",
  "summary-preparing",
  "summary-preview",
  "context-review",
  "summary-missing-history",
  "new-chat-failure",
  "stale-balance",
  "usage-pending",
  "usage-unavailable",
  "external-failure",
  "helper-failure",
  "restore-conflict",
  ...scenarios.map((s) => s.id),
];
/** Explicit synthetic UI simulation. Never selected by the injection live transport. */
export class DevelopmentClient implements BridgeClient {
  nativeRouteAvailable = true;
  readonly developmentMode = true;
  readonly referrals: MockReferralClient;
  private listeners = new Set<(event: BridgeEvent) => void>();
  private operations = new Map<string, OperationResult>();
  private fingerprints = new Map<string, string>();
  state: Snapshot;
  get previewMessage() {
    return (
      {
        connecting: "Connecting to Bridge…",
        authenticating: "Complete sign-in in your browser.",
        "queued-switch":
          "Switch queued. Your draft and current chat are preserved.",
        "cancelled-switch": "Switch cancelled. Current route unchanged.",
        applying: "Applying your route choice…",
        reconciling: "Checking whether your change completed…",
        "fork-unavailable":
          "This chat cannot continue in place. Start a new chat with a summary.",
        "fork-failed": "Couldn't create the fork. The original is preserved.",
        "summary-preparing": "Preparing context from this conversation…",
        "summary-preview":
          "Review the context for your new chat. Choose Start with a summary.",
        "summary-missing-history":
          "Some history is missing. Review the gaps before continuing.",
        "new-chat-failure":
          "Could not create the new chat. Your prepared context remains available.",
        "external-failure":
          "Shtabium is unavailable. Your native access remains available.",
        "helper-failure":
          "Bridge disconnected. Local manager recovery remains available.",
        "restore-conflict":
          "Some settings changed outside Bridge. They were preserved.",
      } as Record<string, string>
    )[this.scenario];
  }
  constructor(readonly scenario = "ready") {
    this.referrals = new MockReferralClient(
      scenario === "referrals-empty"
        ? "empty"
        : scenario === "referrals-error"
          ? "error"
          : "ready",
    );
    this.state = structuredClone(
      scenarios.find((s) => s.id === scenario)?.snapshot ?? mockSnapshot(),
    );
    if (!scenario.includes("unknown") && !scenario.includes("unsupported"))
      this.state.capabilities = {
        verified_build: true,
        same_thread: true,
        fork: !scenario.includes("fork-unavailable"),
        history: true,
        new_chat: true,
        draft_insert: true,
        quota_anchor: true,
        route_marker: true,
      };
    if (scenario === "ready" || !scenario.startsWith("account-"))
      this.state.account = "ready";
    if (scenario.startsWith("byok")) {
      this.state.byok = previewByokProfile(
        scenario === "byok-connected"
          ? "valid"
          : scenario === "byok-invalid-key"
            ? "invalid"
            : "missing",
      );
      this.state.account =
        scenario === "byok-shtabium-signed-in" ? "ready" : "signed_out";
      this.state.balance.amount = null;
      this.state.usage.cost = null;
      delete this.state.metrics.chat_known_cost;
      this.state.connection_profile = "byok";
    }
    this.state.balance.stale = scenario === "stale-balance";
    if (scenario === "usage-pending") this.state.usage.state = "pending";
    if (scenario === "selected-not-observed")
      this.state.selected = {
        route: "shtabium",
        model: "gpt-6-astra",
        policy: null,
      };
  }
  private fixtureRejectedKeys = new Set<string>();
  readonly fixtureUnavailableModels = new Set<string>();
  configureByokCatalog(catalog: PreviewCatalog) {
    if (!this.state.byok) return;
    applyPreviewCatalog(this.state.byok, catalog);
    const provider = this.state.byok.providers[0];
    if (provider && this.scenario === "byok-connected")
      provider.credential_status = "valid";
    if (provider && this.scenario === "byok-invalid-key")
      provider.credential_status = "invalid";
  }
  async storeByokCredential(providerId: string, secret: string) {
    const provider = this.state.byok?.providers.find(
      (p) => p.id === providerId,
    );
    if (!provider) throw Error("Provider is unavailable");
    if (secret.toLowerCase() === "invalid")
      this.fixtureRejectedKeys.add(providerId);
    else this.fixtureRejectedKeys.delete(providerId);
    provider.credential_status = "present";
    provider.last_test = undefined;
    provider.last_test_ms = undefined;
  }
  private summaryText = localSummary;
  private summaryVersion = 1;
  async editSummaryPreview(
    id: string,
    _source: Context,
    version: number,
    text: string,
    _operationId: string,
  ) {
    if (id !== "synthetic-summary" || version !== this.summaryVersion)
      throw Error("REVISION_CONFLICT");
    this.summaryText = text;
    this.summaryVersion++;
    return {
      summary_id: id,
      version: this.summaryVersion,
      text: this.summaryText,
    };
  }
  async readSummaryPreview(id: string) {
    if (id !== "synthetic-summary") throw Error("INVALID_SUMMARY");
    return {
      summary_id: id,
      version: this.summaryVersion,
      text: this.summaryText,
    };
  }
  async snapshot(context: Context) {
    if (!sameContext(context, this.state.context))
      throw Error("CONTEXT_CHANGED");
    return structuredClone(this.state);
  }
  subscribe(l: (e: BridgeEvent) => void) {
    this.listeners.add(l);
    return () => this.listeners.delete(l);
  }
  dispose() {
    this.listeners.clear();
  }
  async invoke(request: MutationEnvelope): Promise<OperationResult> {
    const previous = this.operations.get(request.operation_id);
    if (previous) {
      if (
        this.fingerprints.get(request.operation_id) !== JSON.stringify(request)
      )
        throw Error("OPERATION_CONFLICT");
      return structuredClone(previous);
    }
    const c = request.command;
    if (
      !sameContext(request.context, this.state.context) ||
      (c.command !== "operation_get" &&
        request.expected_revision !== this.state.revision)
    )
      throw Error("CONTEXT_CHANGED");
    const result: OperationResult = {
      api_version: 1,
      operation_id: request.operation_id,
      context: structuredClone(this.state.context),
      revision: this.state.revision,
      state: "committed",
      error: null,
      snapshot: null,
      preview: null,
      checkout_id: null,
      payment: null,
    };
    const fail = (code: NonNullable<OperationResult["error"]>["code"]) => {
      result.state =
        code === "OPERATION_INDETERMINATE" ? "indeterminate" : "failed";
      result.error = {
        code,
        message: `Synthetic preview: ${code}`,
        retryable: false,
        recovery:
          code === "HISTORY_INCOMPATIBLE"
            ? ["offer_fork", "offer_summary"]
            : code === "OPERATION_INDETERMINATE"
              ? ["reconcile_operation"]
              : [],
      };
    };
    const preview = (destination: Preview["destination"]) => ({
      source: this.state.context,
      destination,
      content_transfer: destination.route !== "native",
      restart_required: false,
      summary_id: null,
      missing_history: [],
      expires_at: null,
    });
    if (c.command === "operation_get")
      return structuredClone(
        this.operations.get(c.payload.operation_id) ?? result,
      );
    if (c.command === "profile_set") {
      if (c.payload.profile === "shtabium" && this.state.account !== "ready") {
        fail("AUTH_REQUIRED");
        if (typeof window !== "undefined")
          window.parent.postMessage(
            { type: "bridge-preview-launcher-signin" },
            window.location.origin,
          );
      } else {
        this.state.byok ??= previewByokProfile();
        this.state.byok.profile = c.payload.profile;
        this.state.connection_profile = c.payload.profile as
          | "shtabium"
          | "byok";
      }
    } else if (c.command === "byok_provider_update") {
      const profile = this.state.byok!;
      const index = profile.providers.findIndex(
        (p) => p.id === c.payload.provider.id,
      );
      if (index < 0)
        profile.providers.push(structuredClone(c.payload.provider));
      else profile.providers[index] = structuredClone(c.payload.provider);
    } else if (
      c.command === "byok_model_update" ||
      c.command === "byok_model_create"
    ) {
      const provider = this.state.byok?.providers.find(
        (p) => p.id === c.payload.provider_id,
      );
      const index =
        provider?.models.findIndex((m) => m.id === c.payload.model.id) ?? -1;
      if (!provider) fail("BYOK_PROVIDER_UNAVAILABLE");
      else if (index < 0 && c.command === "byok_model_create")
        provider.models.push(structuredClone(c.payload.model));
      else if (index < 0) fail("BYOK_PROVIDER_UNAVAILABLE");
      else {
        provider.models[index] = structuredClone(c.payload.model);
        if (provider.last_test) {
          provider.last_test.models = provider.last_test.models.filter(
            (m) => m.model_id !== c.payload.model.id,
          );
          provider.last_test.full_test = undefined;
          provider.last_test.success = provider.last_test.models.some(
            (m) => m.success,
          );
        }
      }
    } else if (c.command === "byok_credential_status") {
      // storeByokCredential already updates only the fixture state; no secret is retained.
    } else if (
      c.command === "byok_provider_validate" ||
      c.command === "byok_provider_discover"
    ) {
      const provider = this.state.byok?.providers.find(
        (p) => p.id === c.payload.provider_id,
      );
      const missing =
        !provider ||
        (provider.credential_status === "missing" &&
          !provider.allow_insecure_loopback);
      if (!missing && provider && c.command === "byok_provider_validate") {
        if (provider.credential_status === "invalid")
          this.fixtureRejectedKeys.add(provider.id);
        provider.credential_status = "checking";
        await new Promise((resolve) => setTimeout(resolve, 650));
        provider.last_test_ms = 650;
      }
      if (missing) fail("BYOK_CREDENTIAL_MISSING");
      else if (
        this.fixtureRejectedKeys.has(provider.id) ||
        provider.credential_status === "invalid"
      ) {
        provider.credential_status = "invalid";
        fail("BYOK_CREDENTIAL_REJECTED");
      } else if (c.command === "byok_provider_validate")
        provider.credential_status = "valid";
      if (!missing && provider && c.command === "byok_provider_validate") {
        const testedAt = new Date().toISOString();
        const selected = provider.models.filter(
          (model) => !c.payload.model_id || model.id === c.payload.model_id,
        );
        const models = (provider.last_test?.models ?? []).filter(
          (result) => !selected.some((m) => m.id === result.model_id),
        );
        for (const model of selected) {
          const success =
            !this.fixtureRejectedKeys.has(provider.id) &&
            !this.fixtureUnavailableModels.has(model.id);
          models.push({
            model_id: model.id,
            success,
            tested_at: testedAt,
            elapsed_ms: 650,
            error_code: success
              ? null
              : this.fixtureRejectedKeys.has(provider.id)
                ? "BYOK_CREDENTIAL_REJECTED"
                : "UPSTREAM_UNAVAILABLE",
          });
        }
        const success = models.some((model) => model.success);
        provider.credential_status = success
          ? "valid"
          : this.fixtureRejectedKeys.has(provider.id)
            ? "invalid"
            : "unknown";
        provider.last_test = {
          models,
          tested_at: testedAt,
          success,
          elapsed_ms: 650,
          error_code: success ? null : "UPSTREAM_UNAVAILABLE",
          full_test: c.payload.model_id
            ? provider.last_test?.full_test
            : {
                tested_at: testedAt,
                success,
                elapsed_ms: 650,
                available: models.filter((model) => model.success).length,
                total: provider.models.length,
              },
        };
        if (!success && !models.some((model) => model.success))
          fail(
            this.fixtureRejectedKeys.has(provider.id)
              ? "BYOK_CREDENTIAL_REJECTED"
              : "UPSTREAM_UNAVAILABLE",
          );
      }
    } else if (c.command === "byok_credential_remove") {
      const provider = this.state.byok?.providers.find(
        (p) => p.id === c.payload.provider_id,
      );
      if (provider) {
        provider.credential_status = "missing";
        provider.last_test = undefined;
        provider.last_test_ms = undefined;
      }
    } else if (c.command === "byok_provider_create") {
      const p = c.payload.provider;
      const profile = this.state.byok!;
      if (profile.providers.some((entry) => entry.id === p.provider_id))
        fail("CONFIG_CONFLICT");
      else
        profile.providers.push({
          id: p.provider_id,
          name: p.name,
          base_url: p.base_url,
          protocol: p.protocol,
          auth_style: "bearer",
          test_on_startup: false,
          allow_insecure_loopback: false,
          transport: {
            connect_timeout_ms: 15000,
            response_headers_timeout_ms: 180000,
            stream_idle_timeout_ms: 60000,
            total_timeout_ms: 1800000,
          },
          credential_ref: `byok.${p.provider_id}`,
          credential_status: "missing",
          enabled: true,
          models: [
            {
              ...structuredClone(profile.providers[0].models[0]),
              id: p.model_id,
              label: p.model_id,
              protocol: p.protocol,
              pricing:
                p.input_price && p.output_price
                  ? {
                      input: {
                        decimal: p.input_price,
                        currency: "USD",
                        scale: 6,
                        rounding: "half_even",
                      },
                      output: {
                        decimal: p.output_price,
                        currency: "USD",
                        scale: 6,
                        rounding: "half_even",
                      },
                      cached_input: null,
                      token_unit: 1000000,
                      version: "synthetic-preview",
                      effective_at: "2026-10-25",
                    }
                  : null,
            },
          ],
        });
    } else if (c.command === "byok_config_reset") {
      const saved = this.state.byok;
      this.state.byok = previewByokProfile();
      for (const provider of this.state.byok.providers) {
        const previous = saved?.providers.find((p) => p.id === provider.id);
        if (previous && previous.credential_status !== "missing")
          provider.credential_status = "present";
      }
    } else if (c.command === "byok_config_reload") {
      const response = await globalThis.fetch("/__byok-catalog");
      const catalog = (await response.json()) as PreviewCatalog;
      if (catalog.source === "invalid") fail("BYOK_CONFIG_INVALID");
      else this.configureByokCatalog(catalog);
    } else if (c.command === "route_prepare" || c.command === "fork_prepare") {
      const ref = c.payload.destination.model_ref;
      const provider = this.state.byok?.providers.find(
        (p) => p.id === ref?.provider_id,
      );
      if (
        c.payload.destination.route === "byok" &&
        (!provider?.enabled ||
          !provider.models.some(
            (m) => m.id === ref?.model_id && !byokBlockReason(provider, m),
          ))
      )
        fail("BYOK_CREDENTIAL_MISSING");
      else if (
        this.scenario === "history_incompatible" &&
        c.command === "route_prepare"
      )
        fail("HISTORY_INCOMPATIBLE");
      else if (c.command === "fork_prepare" && this.scenario.includes("fork-"))
        fail("HISTORY_INCOMPATIBLE");
      else {
        result.preview = preview(c.payload.destination);
        if (
          this.scenario === "context-review" &&
          c.payload.destination.route !== "native" &&
          c.payload.context_preparation !== "automatic"
        )
          result.preview.summary_id = "synthetic-summary";
      }
    } else if (c.command === "context_review_cancel") {
      this.operations.delete(c.payload.prepared_operation_id);
    } else if (c.command === "route_commit" || c.command === "fork_commit") {
      const prepared = this.operations.get(c.payload.prepared_operation_id);
      if (
        !prepared?.preview ||
        (prepared.preview.summary_id &&
          c.payload.context_version !== this.summaryVersion)
      )
        fail("INVALID_REQUEST");
      else if (
        Object.values(this.state.boundary).some(Boolean) ||
        this.scenario === "queued-switch"
      )
        result.state = "waiting_for_boundary";
      else if (this.scenario === "reconciling") fail("OPERATION_INDETERMINATE");
      else {
        this.state.selected = prepared.preview.destination;
        this.state.desired = prepared.preview.destination;
        this.state.engine_acknowledged = true;
      }
    } else if (c.command === "hosted_preferences_set") {
      this.state.selected.model_parameters = structuredClone(
        c.payload.parameters,
      );
      this.state.desired.model_parameters = structuredClone(
        c.payload.parameters,
      );
    } else if (c.command === "reasoning_set") {
      if (c.payload.parameters) {
        this.state.selected.model_parameters = structuredClone(
          c.payload.parameters,
        );
        this.state.desired.model_parameters = structuredClone(
          c.payload.parameters,
        );
      }
      this.state.selected.reasoning_effort = c.payload.effort;
      this.state.desired.reasoning_effort = c.payload.effort;
    } else if (c.command === "return_native") {
      this.state.selected = { route: "native", model: null, policy: null };
      this.state.observed_route = null;
    } else if (c.command === "policy_set") {
      this.state.desired.policy = c.payload.policy;
    } else if (c.command === "summary_prepare") {
      result.preview = {
        ...preview(this.state.desired),
        summary_id: "synthetic-summary",
        missing_history: ["This synthetic sample has no real transcript."],
      };
    } else if (c.command === "new_chat_commit") {
      fail("UNSUPPORTED_BUILD");
      result.error!.message =
        "Synthetic new-chat failure. Prepared editable context is retained; no coding turn was sent.";
    } else if (c.command === "auth_sign_out") {
      this.state.account = "signed_out";
    } else if (c.command === "auth_begin") {
      this.state.account = "provisioning";
    } else if (
      c.command === "checkout_create" ||
      c.command === "checkout_get"
    ) {
      result.checkout_id = "synthetic-order";
      result.payment = "received_credit_pending";
    } else if (c.command === "restore_preview") {
      result.preview = preview({ route: "native", model: null, policy: null });
    } else if (c.command === "restore_commit") {
      if (this.scenario === "restore-conflict") fail("CONFIG_CONFLICT");
      else this.state.selected = { route: "native", model: null, policy: null };
    }
    if (c.command === "language_set") {
      const state = this.state.language ?? {
        preference: "system",
        revision: 0,
        system_languages: ["en"],
      };
      if (c.payload.expected_language_revision !== state.revision)
        fail("REVISION_CONFLICT");
      else
        this.state.language = {
          ...state,
          preference: c.payload.preference,
          revision:
            state.revision +
            (state.preference === c.payload.preference ? 0 : 1),
        };
    }
    const appearanceOnly =
      c.command === "appearance_set" || c.command === "language_set";
    if (!appearanceOnly) this.state.revision++;
    result.revision = this.state.revision;
    result.snapshot = structuredClone(this.state);
    this.operations.set(request.operation_id, structuredClone(result));
    this.fingerprints.set(request.operation_id, JSON.stringify(request));
    for (const l of appearanceOnly ? [] : this.listeners)
      l({
        event_id: `synthetic-${result.revision}`,
        context: this.state.context,
        revision: result.revision,
        timestamp: "2026-10-10T09:00:00Z",
        operation_id: request.operation_id,
      });
    return result;
  }
}
export { MockBridgeClient, MOCK_CONTEXT };
