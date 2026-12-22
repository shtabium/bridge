//! Authoritative v1 domain contracts; never put credentials or conversation content here.
pub mod byok_pricing;
pub use byok_pricing::*;
pub mod continuity;
pub mod feed;
pub mod hosted;
pub mod referrals;
pub mod seams;
pub mod summary;
pub mod support;
pub mod support_files;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Catalog-bearing local replies can exceed the small management request budget.
/// Shared by named-pipe/Unix IPC and the isolated Desktop binding transport.
pub const MANAGEMENT_RESPONSE_MAX_BYTES: usize = 4 * 1024 * 1024;

macro_rules! id {
    ($($name:ident),* $(,)?) => {$ (
        #[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, TS)]
        pub struct $name(pub String);
    )*};
}
id!(
    InstallationId,
    HostId,
    ThreadId,
    SessionId,
    TurnId,
    ItemId,
    RequestId,
    AttemptId,
    UpstreamRequestId,
    PolicyId,
    ChargeId,
    CheckoutId,
    OperationId,
    SummaryId,
    CredentialRef
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct Context {
    pub installation_id: InstallationId,
    pub host_id: HostId,
    pub thread_id: Option<ThreadId>,
    pub session_id: Option<SessionId>,
    pub process_generation: u32,
    #[serde(default)]
    #[ts(optional)]
    pub target_id: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub renderer_generation: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum ModelId {
    #[serde(rename = "gpt-6-astra")]
    Astra,
    #[serde(rename = "gpt-6.1-sol")]
    Sol,
    #[serde(rename = "deepseek-flash")]
    DeepseekFlash,
}

/// A provider model reference is intentionally string based so custom models and
/// newly released provider IDs do not require a Bridge binary update.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct ModelRef {
    pub provider_id: String,
    pub model_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum ProviderProtocol {
    Responses,
    ChatCompletions,
    AnthropicMessages,
    GeminiGenerateContent,
    LocalNative,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProviderAuthStyle {
    #[default]
    Bearer,
    XApiKey,
    GoogleApiKey,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum ModelLifecycle {
    Active,
    Preview,
    LatestAlias,
    Experimental,
    Legacy,
    Deprecated,
    Retired,
    Unverified,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct ProviderCapabilities {
    pub streaming: bool,
    pub tools: bool,
    pub function_calling: bool,
    pub structured_outputs: bool,
    pub vision: bool,
    pub previous_response_id: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct ByokModel {
    #[serde(default)]
    pub parameters: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    #[ts(optional)]
    pub request_options: Option<ByokRequestOptions>,
    pub id: String,
    pub label: String,
    pub enabled: bool,
    pub lifecycle: ModelLifecycle,
    pub source_url: Option<String>,
    pub catalog_revision: String,
    pub protocol: ProviderProtocol,
    pub capabilities: ProviderCapabilities,
    pub limits: ModelLimits,
    pub reasoning: Option<ReasoningConfig>,
    pub pricing: Option<Rates>,
}

/// Redacted outcome for one configured model at the current endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct ByokModelTest {
    pub model_id: String,
    pub success: bool,
    pub tested_at: String,
    pub elapsed_ms: u32,
    pub error_code: Option<ErrorCode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct ByokTestSummary {
    pub tested_at: String,
    pub success: bool,
    pub elapsed_ms: u32,
    pub available: u32,
    pub total: u32,
}

/// Redacted connection-test result. No request/response text or credentials.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct ByokConnectionTest {
    #[serde(default)]
    #[ts(optional)]
    pub full_test: Option<ByokTestSummary>,
    #[serde(default)]
    pub models: Vec<ByokModelTest>,
    pub tested_at: String,
    pub success: bool,
    pub elapsed_ms: u32,
    pub error_code: Option<ErrorCode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct ByokTransport {
    #[serde(default = "default_byok_connect_timeout_ms")]
    pub connect_timeout_ms: u32,
    #[serde(default = "default_byok_response_headers_timeout_ms")]
    pub response_headers_timeout_ms: u32,
    #[serde(default = "default_byok_stream_idle_timeout_ms")]
    pub stream_idle_timeout_ms: u32,
    #[serde(default = "default_byok_total_timeout_ms")]
    pub total_timeout_ms: u32,
}

const fn default_byok_connect_timeout_ms() -> u32 {
    15_000
}
const fn default_byok_response_headers_timeout_ms() -> u32 {
    180_000
}
const fn default_byok_stream_idle_timeout_ms() -> u32 {
    60_000
}
const fn default_byok_total_timeout_ms() -> u32 {
    1_800_000
}

impl Default for ByokTransport {
    fn default() -> Self {
        Self {
            connect_timeout_ms: default_byok_connect_timeout_ms(),
            response_headers_timeout_ms: default_byok_response_headers_timeout_ms(),
            stream_idle_timeout_ms: default_byok_stream_idle_timeout_ms(),
            total_timeout_ms: default_byok_total_timeout_ms(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct ByokProvider {
    #[serde(default)]
    #[ts(optional)]
    pub last_test: Option<ByokConnectionTest>,
    /// Opt-in billable connection probe once per helper launch.
    #[serde(default)]
    pub test_on_startup: bool,
    #[serde(default)]
    #[ts(optional)]
    pub last_test_ms: Option<u32>,
    #[serde(default)]
    #[ts(optional)]
    pub available_models: Option<Vec<String>>,
    #[serde(default)]
    pub allow_insecure_loopback: bool,
    #[serde(default)]
    pub transport: ByokTransport,
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub protocol: ProviderProtocol,
    #[serde(default)]
    pub auth_style: ProviderAuthStyle,
    pub credential_ref: CredentialRef,
    pub credential_status: CredentialStatus,
    pub enabled: bool,
    pub models: Vec<ByokModel>,
}

impl ByokProvider {
    /// Probe outcomes describe availability; they do not grant routing permission.
    /// Actual secrets are resolved again from the vault before forwarding.
    pub fn credential_available(&self) -> bool {
        !matches!(
            self.credential_status,
            CredentialStatus::Missing | CredentialStatus::Invalid | CredentialStatus::Revoked
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum CredentialStatus {
    Missing,
    Present,
    Invalid,
    Checking,
    Valid,
    Revoked,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct ByokBudget {
    pub max_request_cost: Option<Money>,
    pub max_conversation_cost: Option<Money>,
    pub daily_limit: Option<Money>,
    pub monthly_limit: Option<Money>,
    pub max_input_tokens: Option<u32>,
    pub max_output_tokens: Option<u32>,
    pub max_images: Option<u32>,
    pub max_request_bytes: Option<u64>,
    pub concurrency: u32,
    pub retry_budget: u8,
    pub confirmation_threshold: Option<Money>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct ByokProfile {
    pub profile: String,
    pub revision: u32,
    pub display_currency: String,
    pub token_unit: u32,
    pub providers: Vec<ByokProvider>,
    pub default_model: Option<ModelRef>,
    pub budget: ByokBudget,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct ByokProviderCreate {
    pub provider_id: String,
    pub name: String,
    pub base_url: String,
    pub protocol: ProviderProtocol,
    pub model_id: String,
    pub input_price: String,
    pub output_price: String,
    pub secret_present: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningEffort {
    None,
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct ModelParameter {
    pub key: String,
    pub label: String,
    pub description: String,
    pub group: String,
    pub kind: String,
    #[serde(default)]
    pub choices: Vec<String>,
    pub default: String,
    #[serde(default)]
    pub min: Option<String>,
    #[serde(default)]
    pub max: Option<String>,
    #[serde(default)]
    pub step: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub max_length: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub enabled_when: Option<std::collections::BTreeMap<String, Vec<String>>>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct ModelLimits {
    pub context_tokens: u32,
    pub max_output_tokens: u32,
    pub request_body_bytes: usize,
    pub max_images: u32,
    pub max_inline_image_bytes: Option<usize>,
    pub max_file_bytes: Option<usize>,
    pub max_total_file_bytes: Option<usize>,
    pub file_inputs: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct ReasoningConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub limits: Option<ModelLimits>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<ModelParameter>,
    pub levels: Vec<ReasoningEffort>,
    pub default: ReasoningEffort,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum Route {
    Native,
    Development,
    Shtabium,
    Byok,
}

impl<'de> Deserialize<'de> for Route {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        match value.as_str() {
            "native" => Ok(Self::Native),
            "development" => Ok(Self::Development),
            "shtabium" => Ok(Self::Shtabium),
            "byok" => Ok(Self::Byok),
            legacy if legacy.ends_with("_development") => Ok(Self::Development),
            _ => Err(serde::de::Error::unknown_variant(
                &value,
                &["native", "development", "shtabium", "byok"],
            )),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    Cheaper,
    Balanced,
    Reliable,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum Fallback {
    CheaperToReliable,
    ReliableToCheaper,
    Off,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct Money {
    pub decimal: String,
    pub currency: String,
    pub scale: u8,
    pub rounding: Rounding,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum Rounding {
    HalfEven,
    Ceiling,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct Rates {
    #[serde(default)]
    #[ts(optional)]
    pub byok_policy: Option<ByokPricePolicy>,
    pub input: Money,
    pub cached_input: Option<Money>,
    pub output: Money,
    pub token_unit: u32,
    pub version: String,
    pub effective_at: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct ChannelPolicy {
    pub primary: Channel,
    pub fallback: Fallback,
    pub max_fallback_rates: Option<Rates>,
    pub expires_at: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct Destination {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub hosted_selection: Option<hosted::HostedSelection>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub model_parameters: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reasoning_effort: Option<ReasoningEffort>,
    pub route: Route,
    pub model: Option<ModelId>,
    pub policy: Option<ChannelPolicy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub provider_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub model_ref: Option<ModelRef>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS, Default)]
#[serde(rename_all = "snake_case")]
pub enum ForkCleanup {
    Keep,
    #[default]
    Archive,
    Delete,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS, Default)]
#[serde(rename_all = "snake_case")]
pub enum ContextPreparation {
    #[default]
    Automatic,
    Manual,
    ReviewCurrent,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(
    tag = "command",
    content = "payload",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Command {
    ContextGet,
    CapabilitiesGet,
    RouteGet,
    RoutePrepare {
        destination: Destination,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        context_preparation: Option<ContextPreparation>,
    },
    RouteCommit {
        prepared_operation_id: OperationId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        context_version: Option<u32>,
    },
    ContextReviewCancel {
        prepared_operation_id: OperationId,
    },
    ReturnNative,
    ForkPrepare {
        destination: Destination,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        context_preparation: Option<ContextPreparation>,
        #[serde(default)]
        cleanup: ForkCleanup,
        /// Explicit consent for this one native response. Missing means keep running.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        stop_response: Option<String>,
    },
    ForkCommit {
        prepared_operation_id: OperationId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        context_version: Option<u32>,
    },
    SummaryPrepare,
    HostedPreferencesSet {
        model_id: String,
        parameters: std::collections::BTreeMap<String, String>,
        thread_id: Option<ThreadId>,
        composer_id: Option<String>,
    },
    ReasoningSet {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        parameters: Option<std::collections::BTreeMap<String, String>>,
        model: ModelId,
        effort: ReasoningEffort,
        thread_id: Option<ThreadId>,
        composer_id: Option<String>,
    },
    NewChatCommit {
        summary_id: SummaryId,
        summary_version: u32,
        destination: Destination,
    },
    OperationGet {
        operation_id: OperationId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        abandon_if_missing_before: Option<u32>,
    },
    CatalogGet,
    BridgeHide,
    BridgeQuit,
    UpdateInstall {
        version: String,
    },
    LanguageSet {
        preference: String,
        expected_language_revision: u32,
    },
    AppearanceSet {
        preference: String,
        resolved: String,
    },
    PolicySet {
        policy: ChannelPolicy,
    },
    AccountGet,
    AuthBegin,
    AuthRefresh,
    AuthSignOut,
    AuthManageSessions,
    CheckoutCreate {
        amount: Money,
        method: CheckoutMethod,
    },
    CheckoutGet {
        checkout_id: CheckoutId,
    },
    UsageGet,
    BalanceGet,
    RestorePreview,
    RestoreCommit {
        prepared_operation_id: OperationId,
    },
    DiagnosticsPreview,
    DiagnosticsExport {
        prepared_operation_id: OperationId,
    },
    ProfileGet,
    ProfileSet {
        profile: String,
    },
    ByokConfigGet,
    ByokConfigValidate,
    ByokConfigReload,
    ByokConfigReset,
    ByokProviderList,
    ByokProviderCreate {
        provider: ByokProviderCreate,
    },
    ByokProviderUpdate {
        provider: ByokProvider,
    },
    ByokProviderRemove {
        provider_id: String,
    },
    ByokProviderValidate {
        provider_id: String,
        #[serde(default)]
        #[ts(optional)]
        model_id: Option<String>,
    },
    ByokProviderDiscover {
        provider_id: String,
    },
    ByokCredentialPut {
        provider_id: String,
        credential_ref: CredentialRef,
    },
    ByokCredentialStatus {
        provider_id: String,
    },
    ByokCredentialRotate {
        provider_id: String,
        credential_ref: CredentialRef,
    },
    ByokCredentialRemove {
        provider_id: String,
    },
    ByokModelCreate {
        provider_id: String,
        model: ByokModel,
    },
    ByokModelUpdate {
        provider_id: String,
        model: ByokModel,
    },
    ByokModelRemove {
        provider_id: String,
        model_id: String,
    },
    ByokModelValidate {
        provider_id: String,
        model_id: String,
    },
    ByokPolicyGet,
    ByokPolicySet {
        budget: ByokBudget,
    },
    ByokBudgetGet,
    ByokBudgetSet {
        budget: ByokBudget,
    },
}
impl Command {
    pub fn is_snapshot_read(&self) -> bool {
        matches!(
            self,
            Self::ContextGet
                | Self::CapabilitiesGet
                | Self::RouteGet
                | Self::CatalogGet
                | Self::AccountGet
                | Self::UsageGet
                | Self::BalanceGet
                | Self::ProfileGet
                | Self::ByokConfigGet
                | Self::ByokProviderList
                | Self::ByokPolicyGet
                | Self::ByokBudgetGet
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum CheckoutMethod {
    RubHosted,
    CryptoHosted,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct MutationEnvelope {
    pub api_version: u8,
    pub operation_id: OperationId,
    pub context: Context,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub expected_visible_thread: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub expected_visible_composer: Option<String>,
    pub expected_revision: u32,
    pub command: Command,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    UnsupportedBuild,
    CodexRouteUnavailable,
    ContextChanged,
    TurnBusy,
    AuthRequired,
    HistoryIncompatible,
    ContextPreparationFailed,
    PolicyExpired,
    InsufficientBalance,
    UpstreamUnavailable,
    CodexForkFailed,
    OperationIndeterminate,
    OperationNotAccepted,
    ConfigConflict,
    InvalidRequest,
    PayloadTooLarge,
    RevisionConflict,
    OperationConflict,
    DeadlineExceeded,
    ByokConfigInvalid,
    ByokProviderUnavailable,
    ByokCredentialMissing,
    ByokCredentialRejected,
    ByokModelUnpriced,
    ByokProtocolUnsupported,
    ByokCapabilityUnverified,
    ByokEndpointInvalid,
    ByokUsageUnavailable,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct SafeError {
    pub code: ErrorCode,
    pub message: String,
    pub retryable: bool,
    pub recovery: Vec<Recovery>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum Recovery {
    RefreshContext,
    WaitForBoundary,
    SignIn,
    OfferFork,
    OfferSummary,
    ReturnNative,
    ReconcileOperation,
    ReviewConflict,
    RetryRead,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum OperationState {
    Preparing,
    WaitingForBoundary,
    Applying,
    Verifying,
    Committed,
    Failed,
    Indeterminate,
    Cancelled,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS, Default)]
pub struct Capabilities {
    pub verified_build: bool,
    pub same_thread: bool,
    pub fork: bool,
    pub history: bool,
    pub new_chat: bool,
    pub draft_insert: bool,
    pub quota_anchor: bool,
    pub route_marker: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS, Default)]
pub struct Boundary {
    pub active_turn: bool,
    pub unresolved_approval: bool,
    pub executing_tool: bool,
    pub inflight_request: bool,
}
impl Boundary {
    pub fn is_idle(&self) -> bool {
        !(self.active_turn
            || self.unresolved_approval
            || self.executing_tool
            || self.inflight_request)
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum Authority {
    DevelopmentMock,
    DirectEstimate,
    ServerAuthoritative,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum CostState {
    Estimated,
    Pending,
    Settled,
    Reversed,
    Unavailable,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct Usage {
    #[serde(default)]
    #[ts(optional)]
    pub byok_details: Option<ByokCostDetails>,
    pub input_tokens: Option<u32>,
    pub cached_input_tokens: Option<u32>,
    pub output_tokens: Option<u32>,
    pub reasoning_tokens: Option<u32>,
    pub cost: Option<Money>,
    pub state: CostState,
    pub authority: Authority,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum AccountState {
    SignedOut,
    Ready,
    Expired,
    Revoked,
    Provisioning,
    AccessPending,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS, Default)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionProfile {
    #[default]
    Shtabium,
    Byok,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum PaymentState {
    Created,
    Pending,
    ReceivedCreditPending,
    CreditedAccessPending,
    Ready,
    Expired,
    Failed,
    Reversed,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct Balance {
    pub amount: Option<Money>,
    pub observed_at: Option<String>,
    pub stale: bool,
    pub authority: Authority,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct CatalogEntry {
    /// Optional provider ownership for catalogs whose channel sets differ.
    #[serde(default)]
    #[ts(optional)]
    pub provider_id: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub provider_name: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub reasoning: Option<ReasoningConfig>,
    pub model: ModelId,
    pub channel: Channel,
    pub rates: Option<Rates>,
    pub live_available: bool,
    pub synthetic: bool,
}
/// Visible selection is metadata, separate from the renderer's fixed request authority.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct VisibleConversation {
    pub thread_id: Option<ThreadId>,
    /// Observed availability of a native provider switch for this saved chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub switch_ready: Option<bool>,
    /// Confirmed native work is distinct from an unknown or blocked switch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub turn_active: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub active_response: Option<String>,
    pub composer_id: Option<String>,
    pub context_tokens: Option<u32>,
    pub context_limit: Option<u32>,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct UsageMetrics {
    /// Known BYOK cost subtotal for this host, deduplicated by request ID. None if no
    /// costs are known or the sum overflows; unknown costs are counted separately.
    #[serde(default)]
    #[ts(optional)]
    pub byok_total_spent: Option<Money>,
    #[serde(default)]
    #[ts(optional)]
    pub byok_unknown_cost_requests: Option<u32>,
    #[serde(default)]
    #[ts(optional, type = "number | null")]
    pub chat_known_tokens: Option<u64>,
    #[serde(default)]
    #[ts(optional)]
    pub chat_unknown_requests: Option<u32>,
    #[serde(default)]
    #[ts(optional)]
    pub chat_known_cost: Option<Money>,
    #[serde(default)]
    #[ts(optional)]
    pub chat_unknown_cost_requests: Option<u32>,
    #[serde(default)]
    #[ts(optional, type = "number | null")]
    pub lifetime_known_tokens: Option<u64>,
    #[serde(default)]
    #[ts(optional)]
    pub lifetime_unknown_requests: Option<u32>,
    #[ts(type = "number | null")]
    pub lifetime_tokens: Option<u64>,
    #[ts(type = "number | null")]
    pub chat_tokens: Option<u64>,
    pub inherited: bool,
}
/// Local Bridge UI preference. This never changes Codex locale or inference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct UiLanguage {
    pub preference: String,
    pub revision: u32,
    pub system_languages: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AppUpdate {
    pub version: String,
    pub notes: Option<String>,
    pub pub_date: Option<String>,
    pub channel: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct Snapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub language: Option<UiLanguage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub app_update: Option<AppUpdate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub hosted_customer_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub hosted_feed: Option<hosted::HostedFeed>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub hosted_referral: Option<hosted::HostedReferral>,
    #[serde(default)]
    #[ts(optional)]
    pub demo_mode: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub hosted_catalog: Option<hosted::HostedCatalog>,
    #[serde(default)]
    pub visible: VisibleConversation,
    #[serde(default)]
    pub metrics: UsageMetrics,
    pub context: Context,
    pub revision: u32,
    pub development_mode: bool,
    pub capabilities: Capabilities,
    pub boundary: Boundary,
    pub desired: Destination,
    pub selected: Destination,
    pub engine_acknowledged: bool,
    pub observed_route: Option<Route>,
    pub actual_channel: Option<Channel>,
    pub account: AccountState,
    /// The connection profile selected for future Bridge requests. This is
    /// separate from `ByokProfile.profile`, which describes the persisted
    /// BYOK configuration and must not be used as an active-mode flag.
    #[serde(default)]
    pub connection_profile: ConnectionProfile,
    pub balance: Balance,
    pub usage: Usage,
    pub catalog: Vec<CatalogEntry>,
    #[serde(default)]
    pub byok: Option<ByokProfile>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct Preview {
    pub source: Context,
    pub destination: Destination,
    pub content_transfer: bool,
    pub restart_required: bool,
    pub summary_id: Option<SummaryId>,
    pub missing_history: Vec<String>,
    pub expires_at: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct OperationResult {
    pub api_version: u8,
    pub operation_id: OperationId,
    pub context: Context,
    pub revision: u32,
    pub state: OperationState,
    pub error: Option<SafeError>,
    pub snapshot: Option<Snapshot>,
    pub preview: Option<Preview>,
    pub checkout_id: Option<CheckoutId>,
    pub payment: Option<PaymentState>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct BridgeEvent {
    pub event_id: String,
    pub context: Context,
    pub revision: u32,
    pub timestamp: String,
    pub operation_id: Option<OperationId>,
}

/// Separate configurable deadlines; defaults are limits, not measured latency promises.
pub struct Limits {
    pub control_read_ms: u32,
    pub durable_write_ms: u32,
    pub upstream_connect_ms: u32,
    pub stream_idle_ms: u32,
    pub stream_total_ms: u32,
    pub payload_bytes: usize,
    pub buffer_bytes: usize,
    pub concurrent_requests: usize,
    pub reconnect_poll_ms: u32,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            control_read_ms: 5_000,
            durable_write_ms: 15_000,
            upstream_connect_ms: 15_000,
            stream_idle_ms: 60_000,
            stream_total_ms: 1_800_000,
            payload_bytes: 65_536,
            buffer_bytes: 1_048_576,
            concurrent_requests: 8,
            reconnect_poll_ms: 2_000,
        }
    }
}
fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
}
pub fn validate_request(
    raw: &[u8],
    current: &Context,
    revision: u32,
) -> Result<MutationEnvelope, ErrorCode> {
    if raw.len() > Limits::default().payload_bytes {
        return Err(ErrorCode::PayloadTooLarge);
    }
    let value: MutationEnvelope =
        serde_json::from_slice(raw).map_err(|_| ErrorCode::InvalidRequest)?;
    if value.api_version != 1
        || value.expected_visible_composer.as_ref().is_some_and(|id| {
            value.expected_visible_thread.is_some()
                || id.is_empty()
                || id.len() > 256
                || id.chars().any(char::is_control)
        })
        || !valid_id(&value.operation_id.0)
        || !valid_id(&value.context.installation_id.0)
        || !valid_id(&value.context.host_id.0)
        || value
            .context
            .thread_id
            .as_ref()
            .is_some_and(|id| !valid_id(&id.0))
    {
        return Err(ErrorCode::InvalidRequest);
    }
    if &value.context != current {
        return Err(ErrorCode::ContextChanged);
    }
    if value.expected_revision != revision {
        return Err(ErrorCode::RevisionConflict);
    }
    match &value.command {
        Command::ForkPrepare {
            stop_response: Some(id),
            cleanup,
            ..
        } if *cleanup != ForkCleanup::Keep
            || id.is_empty()
            || id.len() > 256
            || id.chars().any(char::is_control) =>
        {
            return Err(ErrorCode::InvalidRequest);
        }
        Command::LanguageSet { preference, .. }
            if !matches!(
                preference.as_str(),
                "system" | "en" | "zh-Hans" | "uk" | "ru" | "de" | "fr" | "it"
            ) =>
        {
            return Err(ErrorCode::InvalidRequest);
        }
        Command::AppearanceSet {
            preference,
            resolved,
        } if !matches!(preference.as_str(), "auto" | "dark" | "light")
            || !matches!(resolved.as_str(), "dark" | "light") =>
        {
            return Err(ErrorCode::InvalidRequest);
        }
        Command::OperationGet {
            operation_id,
            abandon_if_missing_before,
        } if !valid_id(&operation_id.0)
            || (abandon_if_missing_before.is_some() && operation_id == &value.operation_id) =>
        {
            return Err(ErrorCode::InvalidRequest);
        }
        Command::CheckoutCreate { amount, .. } => validate_money(amount)?,
        Command::RoutePrepare { destination, .. } | Command::ForkPrepare { destination, .. } => {
            validate_destination(destination)?
        }
        Command::NewChatCommit {
            destination,
            summary_id,
            summary_version,
        } => {
            if *summary_version == 0
                || summary_id.0.is_empty()
                || summary_id.0.len() > 128
                || !summary_id
                    .0
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            {
                return Err(ErrorCode::InvalidRequest);
            }
            validate_destination(destination)?;
        }
        Command::HostedPreferencesSet {
            model_id,
            parameters,
            thread_id,
            composer_id,
        } => {
            if model_id.is_empty()
                || model_id.len() > 256
                || model_id.chars().any(char::is_control)
                || parameters.len() > 64
                || parameters
                    .iter()
                    .any(|(key, value)| key.is_empty() || key.len() > 64 || value.len() > 128)
                || thread_id
                    .as_ref()
                    .is_none_or(|id| id.0.is_empty() || id.0.len() > 256)
                || composer_id
                    .as_ref()
                    .is_some_and(|id| id.is_empty() || id.len() > 256)
            {
                return Err(ErrorCode::InvalidRequest);
            }
        }
        Command::ReasoningSet {
            model,
            effort,
            parameters,
            ..
        } => {
            if *effort == ReasoningEffort::None && *model != ModelId::DeepseekFlash {
                return Err(ErrorCode::InvalidRequest);
            }
            if let Some(parameters) = parameters {
                validate_model_parameters(model, parameters)?;
            }
        }
        Command::PolicySet { policy } => validate_policy(policy)?,
        Command::ProfileSet { profile } if profile != "shtabium" && profile != "byok" => {
            return Err(ErrorCode::ByokConfigInvalid);
        }
        Command::ByokProviderRemove { provider_id }
        | Command::ByokProviderValidate { provider_id, .. }
        | Command::ByokProviderDiscover { provider_id }
        | Command::ByokCredentialStatus { provider_id }
        | Command::ByokCredentialRemove { provider_id }
        | Command::ByokModelValidate { provider_id, .. }
        | Command::ByokModelRemove { provider_id, .. }
            if !valid_id(provider_id) =>
        {
            return Err(ErrorCode::ByokConfigInvalid);
        }
        Command::ByokProviderCreate { provider }
            if !valid_id(&provider.provider_id)
                || provider.name.is_empty()
                || provider.base_url.is_empty()
                || provider.model_id.is_empty() =>
        {
            return Err(ErrorCode::ByokConfigInvalid);
        }
        _ => (),
    }
    Ok(value)
}
pub fn validate_money(value: &Money) -> Result<(), ErrorCode> {
    let parts: Vec<_> = value.decimal.split('.').collect();
    if value.scale > 12
        || value.currency.len() != 3
        || !value.currency.bytes().all(|c| c.is_ascii_uppercase())
        || parts.len() > 2
        || parts[0].is_empty()
        || parts
            .iter()
            .any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()))
        || parts.get(1).map_or(0, |s| s.len()) > value.scale as usize
        || value.decimal.len() > 64
    {
        return Err(ErrorCode::InvalidRequest);
    }
    Ok(())
}
fn validate_policy(value: &ChannelPolicy) -> Result<(), ErrorCode> {
    if matches!(
        (&value.primary, &value.fallback),
        (Channel::Cheaper, Fallback::ReliableToCheaper)
            | (Channel::Reliable, Fallback::CheaperToReliable)
    ) {
        return Err(ErrorCode::InvalidRequest);
    }
    if let Some(rates) = &value.max_fallback_rates {
        validate_money(&rates.input)?;
        validate_money(&rates.output)?;
        if let Some(cached) = &rates.cached_input {
            validate_money(cached)?;
        }
        if rates.token_unit != 1000 && rates.token_unit != 1_000_000 {
            return Err(ErrorCode::InvalidRequest);
        }
    }
    Ok(())
}
pub fn model_reasoning_config(model: &ModelId) -> ReasoningConfig {
    static ENTRIES: std::sync::OnceLock<std::collections::HashMap<String, ReasoningConfig>> =
        std::sync::OnceLock::new();
    let entries = ENTRIES.get_or_init(|| {
        serde_json::from_str(include_str!(
            "../../../packages/bridge-contracts/src/model-catalog.json"
        ))
        .expect("valid bundled model catalog")
    });
    entries[serde_json::to_value(model).unwrap().as_str().unwrap()].clone()
}
pub fn model_parameter_enabled(
    parameter: &ModelParameter,
    values: &std::collections::BTreeMap<String, String>,
    effort: ReasoningEffort,
) -> bool {
    parameter
        .enabled_when
        .iter()
        .flat_map(|conditions| conditions.iter())
        .all(|(key, allowed)| {
            if key == "reasoning.effort" {
                allowed
                    .iter()
                    .any(|v| serde_json::to_value(effort).unwrap() == *v)
            } else {
                values.get(key).is_some_and(|v| allowed.contains(v))
            }
        })
}
pub fn validate_model_parameters(
    model: &ModelId,
    values: &std::collections::BTreeMap<String, String>,
) -> Result<(), ErrorCode> {
    let catalog = model_reasoning_config(model);
    validate_parameter_config(&catalog, values)
}
pub fn validate_parameter_config(
    catalog: &ReasoningConfig,
    values: &std::collections::BTreeMap<String, String>,
) -> Result<(), ErrorCode> {
    for (key, value) in values {
        let parameter = catalog
            .parameters
            .iter()
            .find(|p| p.key == *key)
            .ok_or(ErrorCode::InvalidRequest)?;
        if value.len() > parameter.max_length.unwrap_or(64) {
            return Err(ErrorCode::InvalidRequest);
        }
        match parameter.kind.as_str() {
            "choice" if parameter.choices.contains(value) => (),
            "identifier"
                if !value.is_empty()
                    && value
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)) => {}
            "json"
                if serde_json::from_str::<serde_json::Value>(value)
                    .is_ok_and(|v| v.is_object()) => {}
            "number" | "integer" => {
                let number = value
                    .parse::<f64>()
                    .map_err(|_| ErrorCode::InvalidRequest)?;
                if serde_json::from_str::<serde_json::Number>(value).is_err()
                    || !number.is_finite()
                    || (parameter.kind == "integer" && number.fract() != 0.0)
                    || parameter
                        .min
                        .as_ref()
                        .and_then(|v| v.parse::<f64>().ok())
                        .is_some_and(|min| number < min)
                    || parameter
                        .max
                        .as_ref()
                        .and_then(|v| v.parse::<f64>().ok())
                        .is_some_and(|max| number > max)
                {
                    return Err(ErrorCode::InvalidRequest);
                }
            }
            _ => return Err(ErrorCode::InvalidRequest),
        }
    }
    for (key, value, required) in [
        (
            "text.format.type",
            "json_schema",
            &["text.format.name", "text.format.schema"][..],
        ),
        ("tool_choice", "function", &["tool_choice.name"][..]),
    ] {
        if values.get(key).is_some_and(|v| v == value)
            && required.iter().any(|name| !values.contains_key(*name))
        {
            return Err(ErrorCode::InvalidRequest);
        }
    }
    Ok(())
}
fn validate_destination(value: &Destination) -> Result<(), ErrorCode> {
    if let Some(model) = &value.model {
        validate_model_parameters(model, &value.model_parameters)?;
        if value.reasoning_effort == Some(ReasoningEffort::None) && *model != ModelId::DeepseekFlash
        {
            return Err(ErrorCode::InvalidRequest);
        }
    } else if !value.model_parameters.is_empty() && value.hosted_selection.is_none() {
        return Err(ErrorCode::InvalidRequest);
    }
    if value.route != Route::Native && value.model.is_none() && value.model_ref.is_none() {
        return Err(ErrorCode::InvalidRequest);
    }
    if value.route == Route::Shtabium && value.hosted_selection.is_some() {
        let selection = value.hosted_selection.as_ref().unwrap();
        if value.model.is_some()
            || value.provider_id.is_some()
            || value.policy.is_some()
            || value.reasoning_effort.is_some()
            || value.model_parameters.len() > 64
            || value
                .model_parameters
                .iter()
                .any(|(key, value)| key.len() > 64 || value.len() > 128)
            || value.model_ref.as_ref().is_none_or(|m| {
                m.provider_id != "shtabium"
                    || m.model_id.is_empty()
                    || m.model_id.len() > 256
                    || m.model_id.chars().any(char::is_control)
            })
            || selection.access_id.len() != 36
            || !selection.route_id.starts_with("group:")
            || selection.route_id.len() > 128
            || selection.catalog_revision.len() != 64
            || !selection
                .catalog_revision
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(ErrorCode::InvalidRequest);
        }
        return Ok(());
    }
    if value.hosted_selection.is_some() {
        return Err(ErrorCode::InvalidRequest);
    }
    if value.route == Route::Byok {
        let provider = value
            .provider_id
            .as_deref()
            .or_else(|| value.model_ref.as_ref().map(|m| m.provider_id.as_str()));
        let model = value.model_ref.as_ref().map(|m| m.model_id.as_str());
        if provider.is_none() || model.is_none() || value.model.is_some() {
            return Err(ErrorCode::InvalidRequest);
        }
        for id in [provider.unwrap(), model.unwrap()] {
            if id.is_empty() || id.len() > 128 || !valid_id(id) {
                return Err(ErrorCode::InvalidRequest);
            }
        }
    } else if value.model_ref.is_some() || value.provider_id.is_some() {
        return Err(ErrorCode::InvalidRequest);
    }
    if let Some(policy) = &value.policy {
        validate_policy(policy)?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn documented_model_limits_and_deepseek_parameters_are_distinct() {
        let sol = model_reasoning_config(&ModelId::Sol).limits.unwrap();
        let astra = model_reasoning_config(&ModelId::Astra).limits.unwrap();
        assert_eq!(sol, astra);
        assert_eq!(
            (
                sol.context_tokens,
                sol.max_output_tokens,
                sol.request_body_bytes
            ),
            (1_050_000, 128_000, 512_000_000)
        );
        let flash = model_reasoning_config(&ModelId::DeepseekFlash);
        assert_eq!(
            flash.levels,
            vec![
                ReasoningEffort::None,
                ReasoningEffort::Low,
                ReasoningEffort::High,
                ReasoningEffort::Max
            ]
        );
        assert_eq!(flash.default, ReasoningEffort::High);
        let limits = flash.limits.unwrap();
        assert_eq!(
            (
                limits.context_tokens,
                limits.max_output_tokens,
                limits.request_body_bytes
            ),
            (1_048_576, 393_216, 48 * 1024 * 1024)
        );
        assert!(!limits.file_inputs);
        for (key, value) in [
            ("top_p", "0.94"),
            ("temperature", "2.1"),
            ("top_logprobs", "21"),
            ("max_output_tokens", "393217"),
            ("presence_penalty", "1"),
            ("reasoning.mode", "pro"),
            ("text.verbosity", "high"),
            ("text.format.type", "json_schema"),
            ("text.format.schema", "[]"),
            ("tool_choice", "function"),
            ("user", "personal info"),
        ] {
            assert!(
                validate_model_parameters(
                    &ModelId::DeepseekFlash,
                    &std::collections::BTreeMap::from([(key.into(), value.into())])
                )
                .is_err(),
                "{key}"
            );
        }
        let values = std::collections::BTreeMap::from([
            ("text.format.type".into(), "json_schema".into()),
            ("text.format.name".into(), "result".into()),
            (
                "text.format.schema".into(),
                r#"{"type":"object","properties":{"result":{"type":"string"}}}"#.into(),
            ),
            ("user".into(), "a".repeat(512)),
        ]);
        assert!(validate_model_parameters(&ModelId::DeepseekFlash, &values).is_ok());
    }
    #[test]
    fn model_parameters_reject_unknown_unsupported_nonfinite_and_out_of_range_values() {
        for (key, value) in [
            ("temperature", "0.5"),
            ("top_p", "0.8"),
            ("reasoning.mode", "unknown"),
            ("max_output_tokens", "NaN"),
            ("max_output_tokens", "15"),
            ("max_output_tokens", "128001"),
            ("max_output_tokens", "16.5"),
            ("instructions", "override"),
        ] {
            assert!(
                validate_model_parameters(
                    &ModelId::Sol,
                    &std::collections::BTreeMap::from([(key.into(), value.into())])
                )
                .is_err()
            );
        }
        assert!(
            validate_model_parameters(
                &ModelId::Sol,
                &std::collections::BTreeMap::from([
                    ("reasoning.mode".into(), "pro".into()),
                    ("text.verbosity".into(), "low".into()),
                    ("max_output_tokens".into(), "64000".into()),
                ])
            )
            .is_ok()
        );
    }
    #[test]
    fn generated_fixture_round_trips() {
        let fixture: MutationEnvelope = serde_json::from_str(include_str!(
            "../../../packages/bridge-contracts/src/request-fixture.json"
        ))
        .unwrap();
        let raw = serde_json::to_vec(&fixture).unwrap();
        assert_eq!(
            validate_request(&raw, &fixture.context, fixture.expected_revision),
            Ok(fixture)
        );
    }
    #[test]
    fn guarded_context_and_size() {
        let context = Context {
            installation_id: InstallationId("install".into()),
            host_id: HostId("host".into()),
            thread_id: Some(ThreadId("thread".into())),
            session_id: None,
            process_generation: 1,
            target_id: None,
            renderer_generation: None,
        };
        let request = MutationEnvelope {
            api_version: 1,
            operation_id: OperationId("op".into()),
            context: context.clone(),
            expected_visible_thread: None,
            expected_visible_composer: None,
            expected_revision: 2,
            command: Command::ReturnNative,
        };
        let raw = serde_json::to_vec(&request).unwrap();
        assert_eq!(validate_request(&raw, &context, 2), Ok(request));
        assert_eq!(
            validate_request(&raw, &context, 3),
            Err(ErrorCode::RevisionConflict)
        );
        let mut changed = context.clone();
        changed.process_generation += 1;
        assert_eq!(
            validate_request(&raw, &changed, 2),
            Err(ErrorCode::ContextChanged)
        );
        assert_eq!(
            validate_request(&vec![0; 65_537], &context, 2),
            Err(ErrorCode::PayloadTooLarge)
        );
    }
    #[test]
    fn money_is_decimal_and_unknown_is_preserved() {
        let mut money = Money {
            decimal: "0.125".into(),
            currency: "RUB".into(),
            scale: 3,
            rounding: Rounding::HalfEven,
        };
        assert!(validate_money(&money).is_ok());
        money.decimal = "NaN".into();
        assert!(validate_money(&money).is_err());
        assert!(!Capabilities::default().same_thread);
        let usage = Usage {
            byok_details: None,
            input_tokens: None,
            cached_input_tokens: None,
            output_tokens: None,
            reasoning_tokens: None,
            cost: None,
            state: CostState::Unavailable,
            authority: Authority::DirectEstimate,
        };
        assert!(
            serde_json::to_string(&usage)
                .unwrap()
                .contains("\"input_tokens\":null")
        );
    }
}
