// Generated from bridge-core Rust domain types. Do not edit.
export type InstallationId = string;
export type HostId = string;
export type ThreadId = string;
export type SessionId = string;
export type TurnId = string;
export type ItemId = string;
export type RequestId = string;
export type AttemptId = string;
export type UpstreamRequestId = string;
export type PolicyId = string;
export type ChargeId = string;
export type CheckoutId = string;
export type OperationId = string;
export type SummaryId = string;
export type CredentialRef = string;
export type Context = {
  installation_id: InstallationId;
  host_id: HostId;
  thread_id: ThreadId | null;
  session_id: SessionId | null;
  process_generation: number;
  target_id?: string;
  renderer_generation?: string;
};
export type ModelId = "gpt-6-astra" | "gpt-6.1-sol" | "deepseek-flash";
export type ModelRef = { provider_id: string; model_id: string };
export type ProviderProtocol =
  | "responses"
  | "chat_completions"
  | "anthropic_messages"
  | "gemini_generate_content"
  | "local_native";
export type ProviderAuthStyle = "bearer" | "x_api_key" | "google_api_key";
export type ModelLifecycle =
  | "active"
  | "preview"
  | "latest_alias"
  | "experimental"
  | "legacy"
  | "deprecated"
  | "retired"
  | "unverified";
export type ProviderCapabilities = {
  streaming: boolean;
  tools: boolean;
  function_calling: boolean;
  structured_outputs: boolean;
  vision: boolean;
  previous_response_id: boolean;
};
export type ByokRequestOptions = {
  cache_mode: string;
  cache_modes: Array<string>;
  source_url: string;
  reasoning_effort: string | null;
  thinking: boolean | null;
};
export type ByokModel = {
  parameters: { [key in string]?: string };
  request_options?: ByokRequestOptions;
  id: string;
  label: string;
  enabled: boolean;
  lifecycle: ModelLifecycle;
  source_url: string | null;
  catalog_revision: string;
  protocol: ProviderProtocol;
  capabilities: ProviderCapabilities;
  limits: ModelLimits;
  reasoning: ReasoningConfig | null;
  pricing: Rates | null;
};
export type ByokModelTest = {
  model_id: string;
  success: boolean;
  tested_at: string;
  elapsed_ms: number;
  error_code: ErrorCode | null;
};
export type ByokTestSummary = {
  tested_at: string;
  success: boolean;
  elapsed_ms: number;
  available: number;
  total: number;
};
export type ByokConnectionTest = {
  full_test?: ByokTestSummary;
  models: Array<ByokModelTest>;
  tested_at: string;
  success: boolean;
  elapsed_ms: number;
  error_code: ErrorCode | null;
};
export type ByokTransport = {
  connect_timeout_ms: number;
  response_headers_timeout_ms: number;
  stream_idle_timeout_ms: number;
  total_timeout_ms: number;
};
export type ByokProvider = {
  last_test?: ByokConnectionTest;
  /**
   * Opt-in billable connection probe once per helper launch.
   */
  test_on_startup: boolean;
  last_test_ms?: number;
  available_models?: Array<string>;
  allow_insecure_loopback: boolean;
  transport: ByokTransport;
  id: string;
  name: string;
  base_url: string;
  protocol: ProviderProtocol;
  auth_style: ProviderAuthStyle;
  credential_ref: CredentialRef;
  credential_status: CredentialStatus;
  enabled: boolean;
  models: Array<ByokModel>;
};
export type CredentialStatus =
  | "missing"
  | "present"
  | "invalid"
  | "checking"
  | "valid"
  | "revoked"
  | "unknown";
export type ByokBudget = {
  max_request_cost: Money | null;
  max_conversation_cost: Money | null;
  daily_limit: Money | null;
  monthly_limit: Money | null;
  max_input_tokens: number | null;
  max_output_tokens: number | null;
  max_images: number | null;
  max_request_bytes: bigint | null;
  concurrency: number;
  retry_budget: number;
  confirmation_threshold: Money | null;
};
export type ByokProfile = {
  profile: string;
  revision: number;
  display_currency: string;
  token_unit: number;
  providers: Array<ByokProvider>;
  default_model: ModelRef | null;
  budget: ByokBudget;
};
export type ByokProviderCreate = {
  provider_id: string;
  name: string;
  base_url: string;
  protocol: ProviderProtocol;
  model_id: string;
  input_price: string;
  output_price: string;
  secret_present: boolean;
};
export type ReasoningEffort =
  | "none"
  | "low"
  | "medium"
  | "high"
  | "xhigh"
  | "max";
export type ReasoningConfig = {
  limits?: ModelLimits;
  parameters?: Array<ModelParameter>;
  levels: Array<ReasoningEffort>;
  default: ReasoningEffort;
};
export type ModelParameter = {
  key: string;
  label: string;
  description: string;
  group: string;
  kind: string;
  choices: Array<string>;
  default: string;
  min: string | null;
  max: string | null;
  step: string | null;
  max_length?: number;
  enabled_when?: { [key in string]?: Array<string> };
};
export type ModelLimits = {
  context_tokens: number;
  max_output_tokens: number;
  request_body_bytes: number;
  max_images: number;
  max_inline_image_bytes: number | null;
  max_file_bytes: number | null;
  max_total_file_bytes: number | null;
  file_inputs: boolean;
};
export type Route = "native" | "development" | "shtabium" | "byok";
export type Channel = "cheaper" | "balanced" | "reliable";
export type Fallback = "cheaper_to_reliable" | "reliable_to_cheaper" | "off";
export type Money = {
  decimal: string;
  currency: string;
  scale: number;
  rounding: Rounding;
};
export type Rounding = "half_even" | "ceiling";
export type ByokPricePolicy = {
  source_url: string;
  checked_at: string;
  note: string;
  variants: Array<ByokPriceVariant>;
  /**
   * Frozen at request admission, never at stream completion.
   */
  admitted_at: string | null;
  service_tier: string;
  cache_mode: string;
  /**
   * Unknown billable tools/modalities/storage cannot produce a complete token estimate.
   */
  complete: boolean;
  holiday_calendar_through: string | null;
  holidays: Array<string>;
};
export type ByokPriceVariant = {
  id: string;
  min_input_tokens: number | null;
  max_input_tokens: number | null;
  starts_at: string | null;
  ends_at: string | null;
  schedule: string;
  service_tier: string;
  input: Money;
  output: Money;
  cache_read: Money | null;
  cache_write: Money | null;
  cache_write_5m: Money | null;
  cache_write_1h: Money | null;
  cache_write_30m: Money | null;
  cache_write_12h: Money | null;
  /**
   * Informational: persistent cache storage is billed outside inference.
   */
  cache_storage_per_million_hour: Money | null;
};
export type ByokCostDetails = {
  pricing_variant: string | null;
  pricing_source: string;
  cache_creation_input_tokens: number | null;
  cache_creation_5m_input_tokens: number | null;
  cache_creation_1h_input_tokens: number | null;
};
export type Rates = {
  byok_policy?: ByokPricePolicy;
  input: Money;
  cached_input: Money | null;
  output: Money;
  token_unit: number;
  version: string;
  effective_at: string;
};
export type ChannelPolicy = {
  primary: Channel;
  fallback: Fallback;
  max_fallback_rates: Rates | null;
  expires_at: string | null;
};
export type Destination = {
  hosted_selection?: HostedSelection;
  model_parameters?: { [key in string]?: string };
  reasoning_effort?: ReasoningEffort;
  route: Route;
  model: ModelId | null;
  policy: ChannelPolicy | null;
  provider_id?: string;
  model_ref?: ModelRef;
};
export type ForkCleanup = "keep" | "archive" | "delete";
export type ContextPreparation = "automatic" | "manual" | "review_current";
export type CheckoutMethod = "rub_hosted" | "crypto_hosted";
export type Command =
  | { command: "context_get" }
  | { command: "capabilities_get" }
  | { command: "route_get" }
  | {
      command: "route_prepare";
      payload: {
        destination: Destination;
        context_preparation?: ContextPreparation;
      };
    }
  | {
      command: "route_commit";
      payload: { prepared_operation_id: OperationId; context_version?: number };
    }
  | {
      command: "context_review_cancel";
      payload: { prepared_operation_id: OperationId };
    }
  | { command: "return_native" }
  | {
      command: "fork_prepare";
      payload: {
        destination: Destination;
        context_preparation?: ContextPreparation;
        cleanup: ForkCleanup;
        /**
         * Explicit consent for this one native response. Missing means keep running.
         */
        stop_response?: string;
      };
    }
  | {
      command: "fork_commit";
      payload: { prepared_operation_id: OperationId; context_version?: number };
    }
  | { command: "summary_prepare" }
  | {
      command: "hosted_preferences_set";
      payload: {
        model_id: string;
        parameters: { [key in string]?: string };
        thread_id: ThreadId | null;
        composer_id: string | null;
      };
    }
  | {
      command: "reasoning_set";
      payload: {
        parameters?: { [key in string]?: string };
        model: ModelId;
        effort: ReasoningEffort;
        thread_id: ThreadId | null;
        composer_id: string | null;
      };
    }
  | {
      command: "new_chat_commit";
      payload: {
        summary_id: SummaryId;
        summary_version: number;
        destination: Destination;
      };
    }
  | {
      command: "operation_get";
      payload: {
        operation_id: OperationId;
        abandon_if_missing_before?: number;
      };
    }
  | { command: "catalog_get" }
  | { command: "bridge_hide" }
  | { command: "bridge_quit" }
  | { command: "update_install"; payload: { version: string } }
  | {
      command: "language_set";
      payload: { preference: string; expected_language_revision: number };
    }
  | {
      command: "appearance_set";
      payload: { preference: string; resolved: string };
    }
  | { command: "policy_set"; payload: { policy: ChannelPolicy } }
  | { command: "account_get" }
  | { command: "auth_begin" }
  | { command: "auth_refresh" }
  | { command: "auth_sign_out" }
  | { command: "auth_manage_sessions" }
  | {
      command: "checkout_create";
      payload: { amount: Money; method: CheckoutMethod };
    }
  | { command: "checkout_get"; payload: { checkout_id: CheckoutId } }
  | { command: "usage_get" }
  | { command: "balance_get" }
  | { command: "restore_preview" }
  | {
      command: "restore_commit";
      payload: { prepared_operation_id: OperationId };
    }
  | { command: "diagnostics_preview" }
  | {
      command: "diagnostics_export";
      payload: { prepared_operation_id: OperationId };
    }
  | { command: "profile_get" }
  | { command: "profile_set"; payload: { profile: string } }
  | { command: "byok_config_get" }
  | { command: "byok_config_validate" }
  | { command: "byok_config_reload" }
  | { command: "byok_config_reset" }
  | { command: "byok_provider_list" }
  | {
      command: "byok_provider_create";
      payload: { provider: ByokProviderCreate };
    }
  | { command: "byok_provider_update"; payload: { provider: ByokProvider } }
  | { command: "byok_provider_remove"; payload: { provider_id: string } }
  | {
      command: "byok_provider_validate";
      payload: { provider_id: string; model_id?: string };
    }
  | { command: "byok_provider_discover"; payload: { provider_id: string } }
  | {
      command: "byok_credential_put";
      payload: { provider_id: string; credential_ref: CredentialRef };
    }
  | { command: "byok_credential_status"; payload: { provider_id: string } }
  | {
      command: "byok_credential_rotate";
      payload: { provider_id: string; credential_ref: CredentialRef };
    }
  | { command: "byok_credential_remove"; payload: { provider_id: string } }
  | {
      command: "byok_model_create";
      payload: { provider_id: string; model: ByokModel };
    }
  | {
      command: "byok_model_update";
      payload: { provider_id: string; model: ByokModel };
    }
  | {
      command: "byok_model_remove";
      payload: { provider_id: string; model_id: string };
    }
  | {
      command: "byok_model_validate";
      payload: { provider_id: string; model_id: string };
    }
  | { command: "byok_policy_get" }
  | { command: "byok_policy_set"; payload: { budget: ByokBudget } }
  | { command: "byok_budget_get" }
  | { command: "byok_budget_set"; payload: { budget: ByokBudget } };
export type MutationEnvelope = {
  api_version: number;
  operation_id: OperationId;
  context: Context;
  expected_visible_thread?: ThreadId;
  expected_visible_composer?: string;
  expected_revision: number;
  command: Command;
};
export type ErrorCode =
  | "UNSUPPORTED_BUILD"
  | "CODEX_ROUTE_UNAVAILABLE"
  | "CONTEXT_CHANGED"
  | "TURN_BUSY"
  | "AUTH_REQUIRED"
  | "HISTORY_INCOMPATIBLE"
  | "CONTEXT_PREPARATION_FAILED"
  | "POLICY_EXPIRED"
  | "INSUFFICIENT_BALANCE"
  | "UPSTREAM_UNAVAILABLE"
  | "CODEX_FORK_FAILED"
  | "OPERATION_INDETERMINATE"
  | "OPERATION_NOT_ACCEPTED"
  | "CONFIG_CONFLICT"
  | "INVALID_REQUEST"
  | "PAYLOAD_TOO_LARGE"
  | "REVISION_CONFLICT"
  | "OPERATION_CONFLICT"
  | "DEADLINE_EXCEEDED"
  | "BYOK_CONFIG_INVALID"
  | "BYOK_PROVIDER_UNAVAILABLE"
  | "BYOK_CREDENTIAL_MISSING"
  | "BYOK_CREDENTIAL_REJECTED"
  | "BYOK_MODEL_UNPRICED"
  | "BYOK_PROTOCOL_UNSUPPORTED"
  | "BYOK_CAPABILITY_UNVERIFIED"
  | "BYOK_ENDPOINT_INVALID"
  | "BYOK_USAGE_UNAVAILABLE";
export type SafeError = {
  code: ErrorCode;
  message: string;
  retryable: boolean;
  recovery: Array<Recovery>;
};
export type Recovery =
  | "refresh_context"
  | "wait_for_boundary"
  | "sign_in"
  | "offer_fork"
  | "offer_summary"
  | "return_native"
  | "reconcile_operation"
  | "review_conflict"
  | "retry_read";
export type OperationState =
  | "preparing"
  | "waiting_for_boundary"
  | "applying"
  | "verifying"
  | "committed"
  | "failed"
  | "indeterminate"
  | "cancelled";
export type Capabilities = {
  verified_build: boolean;
  same_thread: boolean;
  fork: boolean;
  history: boolean;
  new_chat: boolean;
  draft_insert: boolean;
  quota_anchor: boolean;
  route_marker: boolean;
};
export type Boundary = {
  active_turn: boolean;
  unresolved_approval: boolean;
  executing_tool: boolean;
  inflight_request: boolean;
};
export type Authority =
  | "development_mock"
  | "direct_estimate"
  | "server_authoritative";
export type CostState =
  | "estimated"
  | "pending"
  | "settled"
  | "reversed"
  | "unavailable";
export type Usage = {
  byok_details?: ByokCostDetails;
  input_tokens: number | null;
  cached_input_tokens: number | null;
  output_tokens: number | null;
  reasoning_tokens: number | null;
  cost: Money | null;
  state: CostState;
  authority: Authority;
};
export type AccountState =
  | "signed_out"
  | "ready"
  | "expired"
  | "revoked"
  | "provisioning"
  | "access_pending";
export type ConnectionProfile = "shtabium" | "byok";
export type PaymentState =
  | "created"
  | "pending"
  | "received_credit_pending"
  | "credited_access_pending"
  | "ready"
  | "expired"
  | "failed"
  | "reversed";
export type Balance = {
  amount: Money | null;
  observed_at: string | null;
  stale: boolean;
  authority: Authority;
};
export type CatalogEntry = {
  /**
   * Optional provider ownership for catalogs whose channel sets differ.
   */
  provider_id?: string;
  provider_name?: string;
  reasoning?: ReasoningConfig;
  model: ModelId;
  channel: Channel;
  rates: Rates | null;
  live_available: boolean;
  synthetic: boolean;
};
export type HostedPrice = {
  expression?: string;
  expressionSemantics?: string;
  toolCharges?: { [key in string]?: string };
  toolChargeUnit?: string;
  requestMultipliers?: Array<HostedPriceMultiplier>;
  state: string;
  currency: string;
  unit: string;
  billingModel: string;
  baseSource?: string;
  baseComponents?: { [key in string]?: string };
  components: { [key in string]?: string };
  groupMultiplier: string;
  conditions: Array<string>;
  limitations: Array<string>;
};
export type HostedSelection = {
  accessId: string;
  routeId: string;
  catalogRevision: string;
};
export type HostedPriceMultiplier = { condition: string; multiplier: string };
export type HostedParameter = {
  id: string;
  displayName: string;
  kind: string;
  wirePaths: { [key in string]?: string };
  values: Array<string>;
  minimum: string | null;
  maximum: string | null;
  step: string | null;
  defaultValue: string | null;
};
export type HostedAdapter = { provider: string; protocol: string };
export type HostedModel = {
  adapter?: HostedAdapter;
  id: string;
  protocols: Array<string>;
  price: HostedPrice;
  parameters: Array<HostedParameter>;
  contextLimit: string | null;
  outputLimit: string | null;
  limitations: Array<string>;
};
export type HostedRoute = {
  id: string;
  displayName: string;
  description: string;
  models: Array<HostedModel>;
};
export type HostedCatalog = {
  accessId: string;
  customerId: string;
  revision: number;
  usable: boolean;
  restriction: string | null;
  accessRevision: string;
  catalogRevision: string;
  observedAt: string;
  validUntil: string;
  routes: Array<HostedRoute>;
  limitations: Array<string>;
};
export type HostedNotice = {
  id: string;
  sequence: string;
  noticeType: string;
  sourceOutcome: string;
  createdAt: string;
  readAt: string | null;
  credit?: FeedCredit;
};
export type HostedNews = {
  id: string;
  title: string;
  text: string;
  publishedAt: string;
  readAt: string | null;
};
export type HostedFeed = {
  summary?: FeedSummary;
  customerId: string;
  notices: Array<HostedNotice>;
  news: Array<HostedNews>;
  lastSequence: string;
  moreNotices: boolean;
  moreNews: boolean;
  observedAt: string;
  stale: boolean;
  newsStale: boolean;
};
export type HostedReferral = {
  customerId: string;
  linkCode: string | null;
  link: string | null;
  invitedCount: number;
  earnedUsd: string;
  availableUsd: string;
  revision: bigint;
  observedAt: string;
  stale: boolean;
};
export type ReferralCopy = {
  description: { [key in string]?: string };
  rules: { [key in string]?: string };
};
export type ReferralAction =
  | { action: "session" }
  | { action: "overview" }
  | { action: "limits" }
  | { action: "transfers"; after: string | null }
  | { action: "withdrawals"; after: string | null }
  | { action: "invitees"; after: string | null }
  | {
      action: "transfer";
      transfer_id: string;
      amount_usd: string;
      expected_revision: number;
    }
  | {
      action: "withdraw";
      withdrawal_id: string;
      amount_usd: string;
      expected_revision: number;
      address: string;
      chain_id: string;
      asset_id: string;
      network_asset_confirmed: boolean;
    }
  | { action: "recover"; resource: string; id: string }
  | {
      action: "cancel";
      resource: string;
      id: string;
      expected_revision: number;
    }
  | { action: "reauthenticate" };
export type ReferralResult =
  | { kind: "rejected"; code: string }
  | { kind: "session"; scope: string }
  | { kind: "overview"; value: ReferralOverview }
  | { kind: "limits"; value: ReferralLimits }
  | {
      kind: "transfers";
      items: Array<ReferralTransfer>;
      next_cursor: string | null;
    }
  | {
      kind: "withdrawals";
      items: Array<ReferralWithdrawal>;
      next_cursor: string | null;
    }
  | {
      kind: "invitees";
      items: Array<ReferralInvitee>;
      next_cursor: string | null;
    }
  | { kind: "accepted"; operation_id: string; state: string }
  | {
      kind: "recovered";
      resource: string;
      id: string;
      transfer: ReferralTransfer | null;
      withdrawal: ReferralWithdrawal | null;
    }
  | { kind: "reauthenticated" };
export type ReferralOverview = {
  linkCode: string | null;
  link: string | null;
  invitedCount: number;
  earnedUsd: string;
  availableUsd: string;
  reservedUsd: string;
  revision: number;
  paidTopupCap: number;
  rateSchedule: ReferralSchedule;
  withdrawal: ReferralWithdrawalPolicy;
  policyRevision: string;
};
export type ReferralSchedule = {
  timezone: string;
  cutoff_local: string;
  before_fraction: string;
  at_or_after_fraction: string;
};
export type ReferralWithdrawalPolicy = {
  minimumUsd: string;
  maximumUsd: string | null;
  mode: string;
  chainId: string;
  assetId: string;
};
export type ReferralLimits = {
  minimumUsd: string;
  maximumUsd: string;
  incrementUsd: string;
  canTransfer: boolean;
  revision: number;
  conversionRevision: string;
};
export type ReferralTransfer = {
  id: string;
  state: string;
  amountUsd: string;
  reservationRevision: number;
  reservationState: string;
  operationId: string;
  createdAt: string;
};
export type ReferralWithdrawal = {
  id: string;
  ticketId: string;
  state: string;
  revision: number;
  address: string;
  chainId: string;
  assetId: string;
  createdAt: string;
  reservation: ReferralReservation;
  payouts: Array<ReferralPayout>;
};
export type ReferralReservation = { amountUsd: string; state: string };
export type ReferralPayout = {
  transactionHash: string | null;
  logIndex: string | null;
  finalizedAt: string | null;
};
export type ReferralInvitee = {
  id: string;
  createdAt: string;
  topUps: number | null;
  earnedUsd: string | null;
};
export type FeedAction =
  | { action: "session" }
  | { action: "summary" }
  | { action: "notice"; id: string }
  | { action: "news_item"; id: string }
  | { action: "notices"; after: string | null }
  | { action: "news"; after: string | null }
  | { action: "notice_states"; ids: Array<string> }
  | { action: "read"; resource: string; ids: Array<string> };
export type FeedResult =
  | { kind: "session"; scope: string }
  | { kind: "summary"; value: FeedSummary }
  | { kind: "notice"; value: FeedNotice }
  | { kind: "news_item"; value: FeedNews }
  | {
      kind: "notices";
      items: Array<FeedNotice>;
      next_cursor: string | null;
      last_sequence: string;
    }
  | {
      kind: "news";
      items: Array<FeedNews>;
      next_cursor: string | null;
      stale: boolean;
    }
  | { kind: "notice_states"; items: Array<FeedReadState> }
  | {
      kind: "acknowledged";
      operation_id: string;
      resource: string;
      ids: Array<string>;
    };
export type FeedSummary = {
  serviceUnread: string;
  newsUnread: string | null;
  newsSourceStale: boolean;
};
export type FeedReadState = { id: string; readAt: string | null };
export type FeedNotice = {
  id: string;
  sequence: string;
  type: string;
  sourceOutcome: string;
  createdAt: string;
  readAt: string | null;
  target: FeedTarget;
  credit?: FeedCredit;
};
export type FeedCredit = { amountUsd: string; topup: boolean };
export type FeedTarget =
  | { screen: "support"; ticketId: string }
  | { screen: "access"; accessId: string }
  | { screen: "credits"; creditId: string | null }
  | { screen: "referrals" }
  | { screen: "notifications" };
export type FeedNews = {
  id: string;
  current: boolean;
  currentItemId: string | null;
  title: string;
  text: string;
  format: string;
  category: string;
  link: string | null;
  publishedAt: string;
  readAt: string | null;
};
export type SupportRequest = {
  api_version: number;
  context: Context;
  customer_id: string;
  request_id: string;
  action: SupportAction;
};
export type FileAction =
  | { action: "policy" }
  | {
      action: "initiate";
      filename: string;
      bytes: string;
      sha256: string;
      content_type: string;
    }
  | { action: "status"; upload_id: string }
  | { action: "chunk"; upload_id: string; offset: number; hex: string }
  | { action: "commit"; upload_id: string }
  | { action: "download"; file_id: string }
  | { action: "download_chunk"; transfer_id: string; offset: number }
  | { action: "release"; transfer_id: string };
export type FileResult =
  | {
      kind: "policy";
      limits: FileLimits;
      allowed_extensions: Array<string>;
      expected_response_hours: number;
    }
  | { kind: "upload"; upload: UploadView }
  | { kind: "offset"; upload_id: string; offset: number }
  | { kind: "download"; transfer_id: string; bytes: number }
  | { kind: "chunk"; transfer_id: string; offset: number; hex: string }
  | { kind: "released" };
export type FileLimits = {
  text_characters: number;
  files_per_message: number;
  file_bytes: number;
  total_file_bytes: number;
};
export type UploadView = {
  id: string;
  state: string;
  filename: string;
  expectedBytes: string;
  contentType: string;
  sha256: string;
  rejectionCode: string | null;
  expiresAt: string;
  contentPath: string;
  statusPath: string;
};
export type SupportAction =
  | { action: "widget_session" }
  | { action: "referral_copy" }
  | { action: "files"; request: FileAction }
  | { action: "feed"; request: FeedAction }
  | { action: "referral"; request: ReferralAction }
  | { action: "ticket"; ticket_id: string }
  | { action: "tickets"; after: string | null }
  | { action: "messages"; ticket_id: string; after: string | null }
  | {
      action: "send";
      ticket_id: string | null;
      text: string;
      attachment_ids: Array<string>;
    }
  | { action: "recover_send"; submission_key: string }
  | { action: "discard_send"; submission_key: string }
  | {
      action: "change";
      ticket_id: string;
      expected_revision: number;
      state: string;
    }
  | { action: "read"; ticket_id: string; sequence: string }
  | {
      action: "topup_quote";
      currency: string;
      amount: string;
      beta_payment?: boolean;
    }
  | { action: "topup_policy" }
  | { action: "topup_order"; quote_id: string; tos_revision: string }
  | { action: "topup_attempt"; order_id: string; expected_revision: number }
  | { action: "topup_read"; order_id: string }
  | { action: "topup_open"; order_id: string }
  | { action: "topup_recovery"; currency: string; legacy: string | null }
  | { action: "topup_select"; order_id: string }
  | { action: "topup_leave"; order_id: string }
  | { action: "topup_forget" }
  | { action: "topup_list"; cursor: string | null }
  | { action: "topup_history"; after: string | null };
export type SupportReply = {
  customer_id: string;
  request_id: string;
  result: SupportResult;
};
export type SupportResult =
  | { kind: "widget_session"; owner_id: string }
  | { kind: "referral_copy"; value: ReferralCopy }
  | { kind: "files"; value: FileResult }
  | { kind: "feed"; value: FeedResult }
  | { kind: "referral"; value: ReferralResult }
  | { kind: "tickets"; items: Array<SupportTicket>; next_cursor: string | null }
  | {
      kind: "messages";
      ticket_id: string;
      items: Array<SupportMessage>;
      next_cursor: string | null;
    }
  | { kind: "accepted"; operation_id: string }
  | { kind: "pending_send"; state: string; notice?: string }
  | {
      kind: "sent";
      operation_id: string;
      ticket_id: string;
      message_id: string;
      sequence: string;
    }
  | {
      kind: "topup_quote";
      operation_id: string;
      quote_id: string;
      paid_usd: string;
      credit_usd: string;
      bonus_usd?: string;
      payment_currency: string;
      payment_amount: string;
      expires_at: string;
      policy_revision: string;
      tos_revision: string;
      beta_payment?: boolean;
    }
  | {
      kind: "topup_policy";
      rub_enabled: boolean;
      prefer_rub?: boolean;
      usd_enabled: boolean;
      beta_payment_enabled?: boolean;
      amount_options?: Array<TopupAmountOption>;
      rub_amount_options?: Array<RubTopupAmountOption>;
      tos_revision: string;
      tos_url: string;
      checkout_origin: string;
      min_paid_usd: string | null;
      max_paid_usd: string | null;
    }
  | { kind: "topup_order"; operation_id: string; order_id: string }
  | {
      kind: "topup_recovery";
      journal: CheckoutJournalView | null;
      candidates: Array<RecoverableTopup>;
    }
  | {
      kind: "topup_list";
      items: Array<RecoverableTopup>;
      next_cursor: string | null;
    }
  | {
      kind: "topup_history";
      items: Array<TopupCreditHistoryItem>;
      next_cursor: string | null;
    }
  | {
      kind: "topup_attempt";
      operation_id: string | null;
      attempt_state: string | null;
      order_id: string;
      attempt_id: string | null;
      state: string;
      checkout_url: string | null;
      revision: number;
      paid_usd: string;
      credit_usd: string;
      payment_currency: string;
      payment_amount: string;
      expires_at: string;
      invoice_expires_at?: string;
    };
export type CheckoutJournalView = {
  currency: string;
  amount: string;
  betaPayment?: boolean;
  quoteId: string | null;
  tosRevision: string | null;
  orderId: string | null;
  expectedRevision: number | null;
};
export type RecoverableTopup = {
  id: string;
  state: string;
  revision: number;
  createdAt: string;
  paymentCurrency: string;
  paymentAmount: string;
};
export type TopupHistoryPayment = {
  currency: string;
  amount: string;
  orderState: string;
  orderCreatedAt: string;
};
export type TopupAmountOption = {
  amountUsd: string;
  creditUsd: string;
  bonusUsd: string;
};
export type RubTopupAmountOption = { amountRub: string; basedOnUsd: string };
export type TopupCreditHistoryItem = {
  id: string;
  source: string;
  amountUsd: string;
  state: string;
  createdAt: string;
  receiptId: string | null;
  appliedAt: string | null;
  payment: TopupHistoryPayment | null;
};
export type SupportTicket = {
  id: string;
  state: string;
  revision: number;
  channel: string;
  createdAt: string;
  resolvedAt: string | null;
  readSequence: string;
  unreadCount: string;
};
export type SupportMessage = {
  id: string;
  sequence: string;
  authorType: string;
  text: string;
  createdAt: string;
  deliveryState: string;
  attachments: Array<SupportAttachment>;
};
export type SupportAttachment = {
  id: string;
  contentType: string;
  expectedBytes: string | null;
  detectedType: string | null;
  rejectionCode: string | null;
  filename: string;
  state: string;
};
export type VisibleConversation = {
  thread_id: ThreadId | null;
  /**
   * Observed availability of a native provider switch for this saved chat.
   */
  switch_ready?: boolean;
  /**
   * Confirmed native work is distinct from an unknown or blocked switch.
   */
  turn_active?: boolean;
  active_response?: string;
  composer_id: string | null;
  context_tokens: number | null;
  context_limit: number | null;
};
export type UsageMetrics = {
  /**
   * Known BYOK cost subtotal for this host, deduplicated by request ID. None if no
   * costs are known or the sum overflows; unknown costs are counted separately.
   */
  byok_total_spent?: Money;
  byok_unknown_cost_requests?: number;
  chat_known_tokens?: number | null;
  chat_unknown_requests?: number;
  chat_known_cost?: Money;
  chat_unknown_cost_requests?: number;
  lifetime_known_tokens?: number | null;
  lifetime_unknown_requests?: number;
  lifetime_tokens: number | null;
  chat_tokens: number | null;
  inherited: boolean;
};
export type UiLanguage = {
  preference: string;
  revision: number;
  system_languages: Array<string>;
};
export type AppUpdate = {
  version: string;
  notes: string | null;
  pubDate: string | null;
  channel: string;
};
export type Snapshot = {
  language?: UiLanguage;
  app_update?: AppUpdate;
  hosted_customer_id?: string;
  hosted_feed?: HostedFeed;
  hosted_referral?: HostedReferral;
  demo_mode?: boolean;
  hosted_catalog?: HostedCatalog;
  visible: VisibleConversation;
  metrics: UsageMetrics;
  context: Context;
  revision: number;
  development_mode: boolean;
  capabilities: Capabilities;
  boundary: Boundary;
  desired: Destination;
  selected: Destination;
  engine_acknowledged: boolean;
  observed_route: Route | null;
  actual_channel: Channel | null;
  account: AccountState;
  /**
   * The connection profile selected for future Bridge requests. This is
   * separate from `ByokProfile.profile`, which describes the persisted
   * BYOK configuration and must not be used as an active-mode flag.
   */
  connection_profile: ConnectionProfile;
  balance: Balance;
  usage: Usage;
  catalog: Array<CatalogEntry>;
  byok: ByokProfile | null;
};
export type Preview = {
  source: Context;
  destination: Destination;
  content_transfer: boolean;
  restart_required: boolean;
  summary_id: SummaryId | null;
  missing_history: Array<string>;
  expires_at: string | null;
};
export type OperationResult = {
  api_version: number;
  operation_id: OperationId;
  context: Context;
  revision: number;
  state: OperationState;
  error: SafeError | null;
  snapshot: Snapshot | null;
  preview: Preview | null;
  checkout_id: CheckoutId | null;
  payment: PaymentState | null;
};
export type BridgeEvent = {
  event_id: string;
  context: Context;
  revision: number;
  timestamp: string;
  operation_id: OperationId | null;
};
export type SummaryContentAction =
  | { action: "read" }
  | {
      action: "edit";
      operation_id: OperationId;
      expected_version: number;
      text: string;
    };
export type SummaryContentRequest = {
  api_version: number;
  context: Context;
  expected_revision: number;
  summary_id: SummaryId;
  source_thread_id: ThreadId;
  operation: SummaryContentAction;
};
export type SummaryContentReply = {
  summary_id: SummaryId;
  version: number;
  text: string;
};
