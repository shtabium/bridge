//! External-only loopback Responses ingress. Privileged management and route selection are absent.
pub mod scoped;
use axum::{
    Router,
    body::{Body, Bytes},
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use bridge_core::*;
use bridge_platform::vault::Secret;
use bridge_services::{responses::ResponsesTransport, usage::Counters};
use futures_util::StreamExt;
use std::{
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};
#[derive(Clone)]
pub struct FrozenRequest {
    pub byok_model: Option<ByokModel>,
    pub managed: Option<bridge_services::managed::ManagedAdmission>,
    pub context: Context,
    pub request_id: RequestId,
    pub attempt_id: AttemptId,
    pub turn_id: Option<TurnId>,
    pub destination: Destination,
    pub policy_id: Option<PolicyId>,
    pub revision: u32,
    pub credential_ref: CredentialRef,
    pub price_snapshot: Option<Rates>,
    pub provider_id: Option<String>,
    pub model_ref: Option<ModelRef>,
    pub protocol: Option<ProviderProtocol>,
    pub endpoint_identity: Option<String>,
    pub auth_style: Option<ProviderAuthStyle>,
    /// Per-provider deadline before response headers. Streaming idle/overall
    /// limits remain gateway-wide until a provider opts into those controls.
    pub response_headers_timeout_secs: u32,
}
/// Implemented only by a privileged, exact-build verified engine binding issuer. Unknown handles reject.
pub trait FrozenResolver: Send + Sync {
    /// Optional identity is accepted only by an issuer that authenticates a scoped bearer.
    /// Existing request-identity resolvers continue to require their own authenticated ID.
    fn resolve_ingress(
        &self,
        handle: &str,
        identity: Option<&str>,
    ) -> Result<FrozenRequest, ErrorCode> {
        self.resolve(handle, identity.ok_or(ErrorCode::AuthRequired)?)
    }
    fn resolve(
        &self,
        authenticated_handle: &str,
        authenticated_request_identity: &str,
    ) -> Result<FrozenRequest, ErrorCode>;
}
pub trait CredentialSource: Send + Sync {
    fn get(&self, reference: &CredentialRef) -> Result<Secret, ErrorCode>;
    fn get_for(&self, request: &FrozenRequest) -> Result<Secret, ErrorCode> {
        self.get(&request.credential_ref)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestOutcome {
    Running,
    CompletionObserved,
    Failed,
    Unknown,
}
pub trait MetadataSink: Send + Sync {
    fn history_recovery_message(&self) -> String {
        "This chat needs context preparation. Open Bridge and choose Review context, then send your message again.".into()
    }
    fn reviewed_context(&self, _request: &FrozenRequest) -> Option<String> {
        None
    }
    fn provider_continuation(
        &self,
        _request: &FrozenRequest,
        _origin: &str,
        _item: &str,
    ) -> Result<Option<serde_json::Value>, ErrorCode> {
        Ok(None)
    }
    fn save_provider_continuation(
        &self,
        _request: &FrozenRequest,
        _origin: &str,
        _item: &str,
        _value: &serde_json::Value,
    ) -> Result<(), ErrorCode> {
        Err(ErrorCode::OperationIndeterminate)
    }
    /// Mutate only this authenticated request, never the conversation binding.
    fn prepare_compaction(
        &self,
        _request: &mut FrozenRequest,
        _body: &serde_json::Value,
    ) -> Result<(), ErrorCode> {
        Err(ErrorCode::ByokProviderUnavailable)
    }
    fn admit(&self, request: &FrozenRequest) -> Result<(), ErrorCode>;
    fn record(
        &self,
        request: &FrozenRequest,
        outcome: RequestOutcome,
        counters: Option<Counters>,
        upstream_id: Option<&str>,
    ) -> Result<(), ErrorCode>;
}
#[derive(Clone)]
pub struct GatewayState {
    resolver: Arc<dyn FrozenResolver>,
    credentials: Arc<dyn CredentialSource>,
    transport: Arc<dyn ResponsesTransport>,
    sink: Arc<dyn MetadataSink>,
    host: String,
    semaphore: Arc<Semaphore>,
    admitting: Arc<AtomicBool>,
    scopes: Arc<Mutex<RequestScopes>>,
    next_scope: Arc<AtomicU64>,
    limits: GatewayLimits,
}
#[derive(Default)]
struct RequestScopes {
    paused: Vec<Context>,
    active: std::collections::HashMap<u64, (Context, watch::Sender<bool>)>,
}
fn same_thread(a: &Context, b: &Context) -> bool {
    a.installation_id == b.installation_id && a.host_id == b.host_id && a.thread_id == b.thread_id
}
/// Holds admission closed only for the chosen source while its native turn is
/// stopped and the fork is prepared. Other chats keep their frozen requests.
pub struct ThreadPause {
    scopes: Arc<Mutex<RequestScopes>>,
    context: Context,
}
impl ThreadPause {
    pub fn in_flight(&self) -> usize {
        self.scopes
            .lock()
            .unwrap()
            .active
            .values()
            .filter(|(context, _)| same_thread(context, &self.context))
            .count()
    }
}
impl Drop for ThreadPause {
    fn drop(&mut self) {
        let mut scopes = self.scopes.lock().unwrap();
        if let Some(index) = scopes
            .paused
            .iter()
            .position(|context| same_thread(context, &self.context))
        {
            scopes.paused.remove(index);
        }
    }
}
struct RequestScope {
    scopes: Arc<Mutex<RequestScopes>>,
    id: u64,
}
impl Drop for RequestScope {
    fn drop(&mut self) {
        self.scopes.lock().unwrap().active.remove(&self.id);
    }
}
#[derive(Clone)]
pub struct GatewayLimits {
    pub body_bytes: usize,
    pub event_buffer_bytes: usize,
    /// Includes upstream computation before the first response headers; TCP/TLS
    /// connection timeout is enforced separately by the transport.
    pub response_headers: Duration,
    pub idle: Duration,
    pub total: Duration,
    pub concurrency: usize,
}
fn catalog_request_ceiling() -> usize {
    [ModelId::Sol, ModelId::Astra, ModelId::DeepseekFlash]
        .iter()
        .filter_map(|model| model_reasoning_config(model).limits)
        .map(|limits| limits.request_body_bytes)
        .max()
        .expect("catalog request limits")
}
impl Default for GatewayLimits {
    fn default() -> Self {
        Self {
            body_bytes: catalog_request_ceiling(),
            event_buffer_bytes: 1_048_576,
            response_headers: Duration::from_secs(180),
            idle: Duration::from_secs(60),
            total: Duration::from_secs(1800),
            concurrency: 8,
        }
    }
}
impl GatewayState {
    pub fn new(
        address: SocketAddr,
        resolver: Arc<dyn FrozenResolver>,
        credentials: Arc<dyn CredentialSource>,
        transport: Arc<dyn ResponsesTransport>,
        sink: Arc<dyn MetadataSink>,
        limits: GatewayLimits,
    ) -> Result<Self, ErrorCode> {
        if !address.ip().is_loopback()
            || address.port() == 0
            || limits.concurrency == 0
            || limits.body_bytes == 0
            || limits.event_buffer_bytes == 0
            || limits.response_headers.is_zero()
            || limits.idle.is_zero()
            || limits.total.is_zero()
            || limits.body_bytes > catalog_request_ceiling()
            || limits.event_buffer_bytes > 1_048_576
        {
            return Err(ErrorCode::InvalidRequest);
        }
        Ok(Self {
            resolver,
            credentials,
            transport,
            sink,
            host: address.to_string(),
            semaphore: Arc::new(Semaphore::new(limits.concurrency)),
            admitting: Arc::new(AtomicBool::new(true)),
            scopes: Arc::new(Mutex::new(RequestScopes::default())),
            next_scope: Arc::new(AtomicU64::new(1)),
            limits,
        })
    }
    pub fn stop_admission(&self) {
        self.admitting.store(false, Ordering::Release);
    }
    pub fn resume_admission(&self) {
        self.admitting.store(true, Ordering::Release);
    }
    pub fn is_admitting(&self) -> bool {
        self.admitting.load(Ordering::Acquire)
    }
    pub fn in_flight(&self) -> usize {
        self.limits.concurrency - self.semaphore.available_permits()
    }
    pub fn thread_has_requests(&self, context: &Context) -> bool {
        let scopes = self.scopes.lock().unwrap();
        scopes
            .paused
            .iter()
            .any(|paused| same_thread(paused, context))
            || scopes
                .active
                .values()
                .any(|(active, _)| same_thread(active, context))
    }
    pub fn interrupt_thread(&self, context: &Context) -> Result<ThreadPause, ErrorCode> {
        self.hold_thread(context, true)
    }
    /// Close admission while recovering an existing switch. A receipt lookup
    /// must not cancel a request admitted while the original gate was absent.
    pub fn pause_thread(&self, context: &Context) -> Result<ThreadPause, ErrorCode> {
        self.hold_thread(context, false)
    }
    fn hold_thread(&self, context: &Context, interrupt: bool) -> Result<ThreadPause, ErrorCode> {
        if context.thread_id.is_none() {
            return Err(ErrorCode::InvalidRequest);
        }
        let mut scopes = self.scopes.lock().unwrap();
        scopes.paused.push(context.clone());
        if interrupt {
            for (active, cancellation) in scopes.active.values() {
                if same_thread(active, context) {
                    let _ = cancellation.send(true);
                }
            }
        }
        Ok(ThreadPause {
            scopes: self.scopes.clone(),
            context: context.clone(),
        })
    }
    fn register_request(
        &self,
        context: &Context,
    ) -> Result<(RequestScope, watch::Receiver<bool>), ErrorCode> {
        let mut scopes = self.scopes.lock().unwrap();
        if scopes
            .paused
            .iter()
            .any(|paused| same_thread(paused, context))
        {
            return Err(ErrorCode::TurnBusy);
        }
        let id = self.next_scope.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = watch::channel(false);
        scopes.active.insert(id, (context.clone(), tx));
        Ok((
            RequestScope {
                scopes: self.scopes.clone(),
                id,
            },
            rx,
        ))
    }
}
pub fn router(state: GatewayState) -> Router {
    Router::new()
        .route("/v1/responses", post(responses))
        .route("/v1/chat/completions", post(responses))
        .route("/health", get(|| async { "bridge external gateway" }))
        .with_state(state)
}
fn reject(status: StatusCode, code: &str) -> Response {
    (
        status,
        axum::Json(
            serde_json::json!({"error":{"code":code,"message":match code {
                "SHUTTING_DOWN" => "Bridge's local gateway is paused. Reconnect Bridge before sending another request.",
                "METADATA_UNAVAILABLE" => "Bridge could not save local request metadata. Check the local runtime and storage before sending another request.",
                "UPSTREAM_RESPONSE_TIMEOUT" => "The selected provider did not return response headers before the deadline. The request was not replayed.",
                "UPSTREAM_TLS_FAILED" => "Could not verify the secure connection to the selected provider.",
                "UPSTREAM_CREDENTIAL_FORMAT" => "The provider credential has an invalid format. Update it in Bridge diagnostics.",
                "UPSTREAM_REQUEST_FAILED" => "Could not construct the provider request.",
                "UPSTREAM_UNAVAILABLE" => "Could not connect to the selected provider. The request was not replayed.",
                "PAYLOAD_DEADLINE" => "Bridge did not receive the request body within 60 seconds. The provider was not contacted.",
                "BYOK_PROTOCOL_UNSUPPORTED" => "The selected BYOK provider does not support this request shape (often tools, images or compaction history).",
                "BYOK_MODEL_UNAVAILABLE" => "The selected BYOK model is not among the provider models that passed the latest test.",
                "HOSTED_ROUTE_UNAVAILABLE" => "The service no longer permits this chat's selected route or settings. Choose an available route.",
                "INVALID_REQUEST" => "The provider request could not be represented by the selected BYOK protocol.",
                _ => return reject_detail(status, code, &format!("Bridge rejected the request ({code}). The request was not replayed.")),
            }}}),
        ),
    )
        .into_response()
}
fn reject_error(status: StatusCode, code: &ErrorCode) -> Response {
    let encoded = serde_json::to_value(code).unwrap_or_default();
    let code = encoded.as_str().unwrap_or("INVALID_REQUEST");
    let message = match code {
        "BYOK_PROVIDER_UNAVAILABLE" => {
            "This chat's provider or model is no longer enabled, available and successfully tested. Retest it in Models."
        }
        "BYOK_CREDENTIAL_MISSING" | "AUTH_REQUIRED" => {
            "The selected provider credential is missing, invalid or unavailable in secure storage. Update it and test the connection in Models."
        }
        "BYOK_MODEL_UNPRICED" => {
            "No eligible tested model has a usable price for compaction. Check prices and tariff rules in Models."
        }
        _ => return reject(status, code),
    };
    reject_detail(status, code, message)
}
fn reject_detail(status: StatusCode, code: &str, detail: &str) -> Response {
    let detail = detail.chars().take(512).collect::<String>();
    (
        status,
        axum::Json(serde_json::json!({
            "error": {"code": code, "message": detail}
        })),
    )
        .into_response()
}

/// The engine marks compaction requests with structured metadata. Do not infer
/// compaction from the summary prompt: that would let a normal turn change the
/// frozen model and would make cross-thread requests ambiguous.
fn is_compaction(value: &serde_json::Value, context: &Context) -> Result<bool, &'static str> {
    let Some(metadata) = value.pointer("/client_metadata/x-codex-turn-metadata") else {
        return Ok(false);
    };
    let Some(raw) = metadata.as_str() else {
        return Err("The compaction marker must be a JSON string.");
    };
    if raw.len() > 65_536 {
        return Err("The compaction marker exceeds the supported size.");
    }
    let parsed: serde_json::Value =
        serde_json::from_str(raw).map_err(|_| "The compaction marker is not valid JSON.")?;
    if parsed
        .get("request_kind")
        .and_then(serde_json::Value::as_str)
        != Some("compaction")
    {
        return Ok(false);
    }
    let Some(thread_id) = parsed.get("thread_id").and_then(serde_json::Value::as_str) else {
        return Err("The compaction marker does not identify a thread.");
    };
    let expected = context
        .thread_id
        .as_ref()
        .map(|id| id.0.as_str())
        .ok_or("Compaction requires an authenticated thread.")?;
    if thread_id != expected {
        return Err("The compaction marker belongs to a different thread.");
    }
    Ok(true)
}

fn provider_rejection(status: u16, body: &[u8], secret: &[u8]) -> Response {
    let parsed = serde_json::from_slice::<serde_json::Value>(body).ok();
    let provider_code = parsed
        .as_ref()
        .and_then(|value| {
            value
                .pointer("/error/code")
                .or_else(|| value.pointer("/error/type"))
        })
        .and_then(serde_json::Value::as_str)
        .filter(|value| {
            value.as_bytes() != secret
                && value.len() <= 128
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-.:".contains(&b))
        });
    let provider_message = parsed
        .as_ref()
        .and_then(|value| {
            value
                .pointer("/error/message")
                .or_else(|| value.pointer("/message"))
        })
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty() && value.len() <= 512)
        .map(|value| {
            value
                .chars()
                .filter(|c| !c.is_control())
                .collect::<String>()
        })
        .map(|value| match std::str::from_utf8(secret) {
            Ok(key) if !key.is_empty() => value.replace(key, "[redacted]"),
            _ => value,
        });
    let identity = provider_code
        .map(|code| format!("HTTP {status}, {code}"))
        .unwrap_or_else(|| format!("HTTP {status}"));
    let message = provider_message
        .as_deref()
        .map(|value| format!("Provider rejected the request ({identity}): {value}"))
        .unwrap_or_else(|| {
            format!("Provider rejected the request ({identity}) without a diagnostic message.")
        });
    let mut error = serde_json::json!({
        "code": "UPSTREAM_PROVIDER_REJECTED",
        "message": message,
        "provider_status": status,
    });
    if let Some(code) = provider_code {
        error["provider_code"] = serde_json::json!(code);
    }
    (
        StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY),
        axum::Json(serde_json::json!({"error":error})),
    )
        .into_response()
}
fn reject_payload(limit: usize) -> Response {
    (
        StatusCode::PAYLOAD_TOO_LARGE,
        axum::Json(serde_json::json!({"error":{
            "code":"PAYLOAD_TOO_LARGE",
            "message":format!("Bridge rejected the request because its body exceeds the configured {limit}-byte request limit for this model. The provider was not contacted. No history was truncated."),
            "limit_bytes":limit
        }})),
    )
        .into_response()
}
struct Guard {
    request: FrozenRequest,
    sink: Arc<dyn MetadataSink>,
    upstream_id: Option<String>,
    finalized: bool,
    _permit: OwnedSemaphorePermit,
    _scope: RequestScope,
}
fn override_image_detail(value: &mut serde_json::Value, detail: &str, skip_file_id: bool) {
    let Some(items) = value.get_mut("input").and_then(|v| v.as_array_mut()) else {
        return;
    };
    for item in items {
        for key in ["content", "output"] {
            if let Some(parts) = item.get_mut(key).and_then(|v| v.as_array_mut()) {
                for part in parts {
                    if part["type"] == "input_image"
                        && (!skip_file_id || part.get("file_id").is_none_or(|id| id.is_null()))
                    {
                        part["detail"] = serde_json::json!(detail);
                    }
                }
            }
        }
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        if !self.finalized {
            let _ = self.sink.record(
                &self.request,
                RequestOutcome::Unknown,
                None,
                self.upstream_id.as_deref(),
            );
        }
    }
}
async fn responses(State(state): State<GatewayState>, request: axum::extract::Request) -> Response {
    let headers = request.headers();
    if ["host", "authorization", "content-type"]
        .iter()
        .any(|name| headers.get_all(*name).iter().count() != 1)
    {
        return reject(StatusCode::BAD_REQUEST, "AMBIGUOUS_HEADERS");
    }
    if headers.get_all("x-bridge-request-id").iter().count() > 1 {
        return reject(StatusCode::BAD_REQUEST, "AMBIGUOUS_HEADERS");
    }
    if !state.admitting.load(Ordering::Acquire) {
        return reject(StatusCode::SERVICE_UNAVAILABLE, "SHUTTING_DOWN");
    }
    if headers.get("host").and_then(|v| v.to_str().ok()) != Some(state.host.as_str())
        || headers.contains_key("origin")
    {
        return reject(StatusCode::FORBIDDEN, "UNTRUSTED_HOST");
    }
    if headers
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_none_or(|v| v.split(';').next() != Some("application/json"))
    {
        return reject(StatusCode::UNSUPPORTED_MEDIA_TYPE, "INVALID_CONTENT_TYPE");
    }
    let Some(handle) = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .filter(|v| !v.is_empty() && v.len() <= 512)
    else {
        return reject(StatusCode::UNAUTHORIZED, "AUTH_REQUIRED");
    };
    let request_identity = headers
        .get("x-bridge-request-id")
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty() && value.len() <= 512);
    if headers.contains_key("x-bridge-request-id") && request_identity.is_none() {
        return reject(StatusCode::UNAUTHORIZED, "UNIDENTIFIED_REQUEST");
    }
    let mut frozen = match state.resolver.resolve_ingress(handle, request_identity) {
        Ok(value) => value,
        Err(_) => return reject(StatusCode::UNAUTHORIZED, "UNIDENTIFIED_REQUEST"),
    };
    let byok = frozen.destination.route == Route::Byok;
    let managed = frozen.destination.route == Route::Shtabium && frozen.managed.is_some();
    if (!byok && !managed && frozen.destination.route != Route::Development)
        || frozen.context.thread_id.is_none()
    {
        return reject(StatusCode::FORBIDDEN, "EXTERNAL_ONLY");
    }
    // Catalog-qualified dialect, frozen with this admission. BYOK and hosted
    // enter the same compiler/decoder below; credentials/pricing stay separate.
    let hosted_adapter = frozen.managed.as_ref().and_then(|m| m.adapter.clone());
    if let Some(adapter) = &hosted_adapter {
        let protocol = match adapter.wire_protocol() {
            Ok(p) => p,
            Err(reason) => {
                return reject_detail(
                    StatusCode::BAD_REQUEST,
                    "PROVIDER_ADAPTER_UNAVAILABLE",
                    reason,
                );
            }
        };
        let Some(model) = frozen.model_ref.as_ref() else {
            return reject(StatusCode::BAD_REQUEST, "MODEL_REQUIRED");
        };
        let endpoint = match bridge_services::managed::inference_endpoint(
            frozen.endpoint_identity.as_deref().unwrap_or(""),
            protocol,
            &model.model_id,
        ) {
            Ok(endpoint) => endpoint,
            Err(reason) => {
                return reject_detail(
                    StatusCode::BAD_REQUEST,
                    "PROVIDER_ADAPTER_UNAVAILABLE",
                    &reason,
                );
            }
        };
        frozen.endpoint_identity = Some(endpoint);
        frozen.protocol = Some(protocol);
    }
    let portable = byok || managed;
    let body_limit = if let Some(model) = frozen.destination.model.as_ref() {
        let catalog = model_reasoning_config(model);
        if frozen.destination.reasoning_effort == Some(ReasoningEffort::None)
            && model != &ModelId::DeepseekFlash
        {
            return reject(StatusCode::BAD_REQUEST, "INVALID_REASONING");
        }
        state.limits.body_bytes.min(
            catalog
                .limits
                .as_ref()
                .expect("catalog model limits")
                .request_body_bytes,
        )
    } else if byok || managed {
        state.limits.body_bytes
    } else {
        return reject(StatusCode::BAD_REQUEST, "MODEL_REQUIRED");
    };
    let model = frozen.destination.model.clone().unwrap_or(ModelId::Sol);
    let catalog = model_reasoning_config(&model);
    let (scope, mut cancellation) = match state.register_request(&frozen.context) {
        Ok(value) => value,
        Err(_) => return reject(StatusCode::CONFLICT, "THREAD_SWITCHING"),
    };
    let permit = match state.semaphore.clone().try_acquire_owned() {
        Ok(value) => value,
        Err(_) => return reject(StatusCode::TOO_MANY_REQUESTS, "CONCURRENCY_LIMIT"),
    };
    let body_read = tokio::time::timeout(
        Duration::from_secs(60),
        axum::body::to_bytes(request.into_body(), body_limit),
    );
    let body_result = tokio::select! {
        biased;
        _ = cancellation.changed() => return reject(StatusCode::CONFLICT, "TURN_INTERRUPTED"),
        result = body_read => result,
    };
    let body = match body_result {
        Ok(Ok(value)) => value,
        Ok(Err(_)) => return reject_payload(body_limit),
        Err(_) => return reject(StatusCode::REQUEST_TIMEOUT, "PAYLOAD_DEADLINE"),
    };
    let mut value: serde_json::Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(_) => return reject(StatusCode::BAD_REQUEST, "INVALID_JSON"),
    };
    let expected = if byok || managed {
        match frozen.model_ref.as_ref() {
            Some(model) => model.model_id.as_str(),
            None => return reject(StatusCode::BAD_REQUEST, "MODEL_REQUIRED"),
        }
    } else {
        match frozen.destination.model {
            Some(ModelId::Astra) => "gpt-6-astra",
            Some(ModelId::Sol) => "gpt-6.1-sol",
            Some(ModelId::DeepseekFlash) => "deepseek-flash",
            None => return reject(StatusCode::BAD_REQUEST, "MODEL_REQUIRED"),
        }
    };
    // The scoped bearer, not an engine-supplied model hint, owns routing.
    // This applies to ordinary turns and all service/MCP approval requests;
    // no list of internal aliases is needed. Never change the thread binding.
    if !value.is_object() {
        return reject(StatusCode::BAD_REQUEST, "INVALID_JSON");
    }
    let model_rewritten = value["model"].as_str() != Some(expected);
    if model_rewritten {
        value["model"] = serde_json::json!(expected);
    }
    let compaction = if byok {
        match is_compaction(&value, &frozen.context) {
            Ok(value) => value,
            Err(reason) => {
                return reject_detail(
                    StatusCode::BAD_REQUEST,
                    "INVALID_COMPACTION_METADATA",
                    reason,
                );
            }
        }
    } else {
        false
    };
    if compaction {
        if let Err(code) = state.sink.prepare_compaction(&mut frozen, &value) {
            return reject_detail(
                StatusCode::BAD_REQUEST,
                "BYOK_COMPACTION_UNAVAILABLE",
                &format!(
                    "BYOK context compaction could not select a compatible, priced model from this chat's provider ({code:?}). Check configuration, prices and context limits in Models. The provider was not contacted."
                ),
            );
        }
        let Some(reference) = &frozen.model_ref else {
            return reject(StatusCode::BAD_REQUEST, "MODEL_REQUIRED");
        };
        value["model"] = serde_json::json!(reference.model_id);
    }
    let endpoint = frozen.endpoint_identity.clone();
    if let Some(admission) = &frozen.managed
        && bridge_services::managed::apply_parameters(&mut value, admission).is_err()
    {
        return reject(StatusCode::BAD_REQUEST, "INVALID_MODEL_PARAMETERS");
    }
    let body: Bytes = if compaction || model_rewritten || managed {
        let request_limit = if byok {
            let Some(model) = frozen.byok_model.as_ref() else {
                return reject(StatusCode::BAD_REQUEST, "MODEL_REQUIRED");
            };
            body_limit.min(model.limits.request_body_bytes)
        } else {
            body_limit
        };
        match serde_json::to_vec(&value) {
            Ok(bytes) if bytes.len() <= request_limit => bytes.into(),
            _ => return reject_payload(request_limit),
        }
    } else {
        body
    };
    if !byok
        && !managed
        && bridge_core::validate_model_parameters(
            frozen.destination.model.as_ref().unwrap(),
            &frozen.destination.model_parameters,
        )
        .is_err()
    {
        return reject(StatusCode::BAD_REQUEST, "INVALID_MODEL_PARAMETERS");
    }
    let body = if !byok
        && !managed
        && (frozen.destination.reasoning_effort.is_some()
            || !frozen.destination.model_parameters.is_empty())
    {
        if value
            .get("reasoning")
            .is_some_and(|r| !r.is_object() && !r.is_null())
        {
            return reject(StatusCode::BAD_REQUEST, "INVALID_REASONING");
        }
        if !value.get("reasoning").is_some_and(|r| r.is_object()) {
            value["reasoning"] = serde_json::json!({});
        }
        // OpenAI defaults must never become fictitious DeepSeek controls.
        // Other unspecified engine fields (tools, format and token ceilings)
        // remain intact. Overrides affect only this serialized request body.
        let openai = model != ModelId::DeepseekFlash;
        if openai {
            value["reasoning"]["mode"] = serde_json::json!("standard");
        }
        if !value.get("text").is_some_and(|v| v.is_object()) {
            value["text"] = serde_json::json!({});
        }
        if openai {
            value["text"]["verbosity"] = serde_json::json!("medium");
        }
        value["reasoning"]["effort"] = serde_json::to_value(
            frozen
                .destination
                .reasoning_effort
                .unwrap_or(catalog.default),
        )
        .unwrap();
        for (key, setting) in &frozen.destination.model_parameters {
            let parameter = catalog.parameters.iter().find(|p| p.key == *key).unwrap();
            if !bridge_core::model_parameter_enabled(
                parameter,
                &frozen.destination.model_parameters,
                frozen
                    .destination
                    .reasoning_effort
                    .unwrap_or(catalog.default),
            ) {
                continue;
            }
            let setting = if matches!(parameter.kind.as_str(), "number" | "integer") {
                match serde_json::from_str::<serde_json::Value>(setting) {
                    Ok(number) if number.is_number() => number,
                    _ => return reject(StatusCode::BAD_REQUEST, "INVALID_MODEL_PARAMETERS"),
                }
            } else if parameter.kind == "json" {
                serde_json::from_str(setting).expect("validated JSON parameter")
            } else {
                serde_json::Value::String(setting.clone())
            };
            match key.as_str() {
                "reasoning.mode" => value["reasoning"]["mode"] = setting,
                "reasoning.summary" => value["reasoning"]["summary"] = setting,
                "reasoning.context" => value["reasoning"]["context"] = setting,
                "text.verbosity" => {
                    if !value.get("text").is_some_and(|v| v.is_object()) {
                        value["text"] = serde_json::json!({});
                    }
                    value["text"]["verbosity"] = setting;
                }
                "max_output_tokens" | "temperature" | "top_p" | "top_k" | "min_p"
                | "frequency_penalty" | "presence_penalty" | "top_logprobs" | "user" => {
                    value[key] = setting;
                }
                "text.format.type" => {
                    value["text"]["format"] = serde_json::json!({"type":setting});
                }
                "text.format.name" | "text.format.schema" | "tool_choice.name" => (),
                "tool_choice" => {
                    value["tool_choice"] = if setting == "function" {
                        let name = &frozen.destination.model_parameters["tool_choice.name"];
                        if !value
                            .get("tools")
                            .and_then(|v| v.as_array())
                            .is_some_and(|tools| {
                                tools.iter().any(|tool| {
                                    tool["type"] == "function" && tool["name"] == name.as_str()
                                })
                            })
                        {
                            return reject(StatusCode::BAD_REQUEST, "TOOL_NOT_AVAILABLE");
                        }
                        serde_json::json!({"type":"function","name":name})
                    } else {
                        setting
                    };
                }
                "input_image.detail" => {
                    override_image_detail(&mut value, setting.as_str().unwrap(), !openai)
                }
                _ => return reject(StatusCode::BAD_REQUEST, "INVALID_MODEL_PARAMETERS"),
            }
        }
        // BTreeMap key order must not overwrite schema fields with its type.
        if frozen
            .destination
            .model_parameters
            .get("text.format.type")
            .is_some_and(|v| v == "json_schema")
        {
            value["text"]["format"]["name"] =
                serde_json::json!(frozen.destination.model_parameters["text.format.name"]);
            value["text"]["format"]["schema"] =
                serde_json::from_str(&frozen.destination.model_parameters["text.format.schema"])
                    .expect("validated schema");
        }
        if openai {
            // These OpenAI models always reason; sampling/logprob knobs are invalid.
            for key in ["temperature", "top_p", "top_logprobs", "logprobs"] {
                value.as_object_mut().unwrap().remove(key);
            }
            if let Some(include) = value.get_mut("include").and_then(|v| v.as_array_mut()) {
                include.retain(|v| v != "message.output_text.logprobs");
            }
        } else if frozen
            .destination
            .reasoning_effort
            .unwrap_or(catalog.default)
            == ReasoningEffort::None
        {
            value.as_object_mut().unwrap().remove("top_p");
        } else {
            value.as_object_mut().unwrap().remove("temperature");
        }
        match serde_json::to_vec(&value) {
            Ok(bytes) if bytes.len() <= body_limit => bytes.into(),
            _ => return reject_payload(body_limit),
        }
    } else {
        body
    };
    let credential = match state.credentials.get_for(&frozen) {
        Ok(value) => value,
        Err(code) => return reject_error(StatusCode::UNAUTHORIZED, &code),
    };
    let history_endpoint = frozen
        .endpoint_identity
        .as_deref()
        .or(endpoint.as_deref())
        .unwrap_or("");
    let history_endpoint = match &frozen.managed {
        Some(admission) => serde_json::json!([
            history_endpoint,
            admission.selection.access_id,
            admission.selection.route_id
        ])
        .to_string(),
        None => history_endpoint.to_owned(),
    };
    let reviewed = if portable {
        state.sink.reviewed_context(&frozen)
    } else {
        None
    };
    // A provider can lose its own origin record while Desktop retains a valid
    // local sidecar. A confirmed review starts a fresh continuation scope.
    let history_endpoint = bridge_services::portable_history::review_scope(
        &history_endpoint,
        reviewed
            .as_ref()
            .and(frozen.context.session_id.as_ref())
            .map(|id| id.0.as_str()),
    );
    let history_origin = bridge_services::portable_history::origin(
        hosted_adapter
            .as_ref()
            .map(|a| a.provider.as_str())
            .or(frozen.provider_id.as_deref())
            .unwrap_or("external"),
        &history_endpoint,
        frozen
            .model_ref
            .as_ref()
            .map(|m| m.model_id.as_str())
            .unwrap_or(""),
        credential.expose(),
    );
    let body = if portable {
        let mut value: serde_json::Value = match serde_json::from_slice(&body) {
            Ok(value) => value,
            Err(_) => return reject(StatusCode::BAD_REQUEST, "INVALID_REQUEST"),
        };
        if bridge_services::portable_history::prepare_input(&mut value, |id| {
            state
                .sink
                .provider_continuation(&frozen, &history_origin, id)
                .map_err(|_| ())
        })
        .is_err()
        {
            return reject_detail(
                StatusCode::SERVICE_UNAVAILABLE,
                "HISTORY_SIDECAR_UNAVAILABLE",
                &state.sink.history_recovery_message(),
            );
        }
        let foreign = !matches!(
            frozen.protocol,
            Some(ProviderProtocol::Responses | ProviderProtocol::LocalNative)
        );
        if bridge_services::portable_history::restore_window(&mut value, foreign, || reviewed)
            .is_err()
        {
            return reject_detail(
                StatusCode::CONFLICT,
                "HISTORY_REVIEW_REQUIRED",
                &state.sink.history_recovery_message(),
            );
        }
        match serde_json::to_vec(&value) {
            Ok(bytes) if bytes.len() <= body_limit => bytes.into(),
            _ => return reject_payload(body_limit),
        }
    } else {
        body
    };
    let tool_kinds = bridge_services::provider_request::tool_kinds(
        &serde_json::from_slice::<serde_json::Value>(&body).unwrap_or_default(),
    );
    let body = if byok && frozen.byok_model.is_some() {
        let mut value: serde_json::Value = match serde_json::from_slice(&body) {
            Ok(value) => value,
            Err(_) => return reject(StatusCode::BAD_REQUEST, "INVALID_REQUEST"),
        };
        let descriptor = frozen.byok_model.as_ref().unwrap();
        // The engine can retain its former model/settings after a gateway-only
        // selection. Use this request's frozen BYOK controls, not stale native
        // sampling/reasoning hints. Preserve required formats and tool policy.
        let object = value.as_object_mut().unwrap();
        for key in ["reasoning", "temperature", "top_p", "top_k", "service_tier"] {
            object.remove(key);
        }
        if let Some(text) = object
            .get_mut("text")
            .and_then(serde_json::Value::as_object_mut)
        {
            text.remove("verbosity");
        }
        let effort = descriptor
            .request_options
            .as_ref()
            .and_then(|o| o.reasoning_effort.clone())
            .or_else(|| {
                descriptor.reasoning.as_ref().and_then(|r| {
                    serde_json::to_value(r.default)
                        .ok()?
                        .as_str()
                        .map(str::to_owned)
                })
            });
        if let Some(effort) = effort {
            value["reasoning"] = serde_json::json!({"effort":effort});
        }
        let output_limit = value["max_output_tokens"]
            .as_u64()
            .unwrap_or(descriptor.limits.max_output_tokens as u64)
            .min(descriptor.limits.max_output_tokens as u64);
        value["max_output_tokens"] = serde_json::json!(output_limit);
        let cache_key = format!(
            "bridge:{}:{}:{}",
            frozen.context.installation_id.0,
            frozen.provider_id.as_deref().unwrap_or("byok"),
            frozen
                .context
                .thread_id
                .as_ref()
                .map(|t| t.0.as_str())
                .unwrap_or("fresh")
        );
        let shaped_result = if compaction {
            bridge_services::compaction::build(
                frozen.provider_id.as_deref().unwrap_or(""),
                descriptor,
                &value,
                &cache_key,
            )
            .map_err(|error| format!("{error:?}"))
        } else {
            bridge_services::provider_request::build(
                frozen.provider_id.as_deref().unwrap_or(""),
                descriptor,
                &value,
                &cache_key,
            )
            .map_err(|error| format!("{error:?}"))
        };
        let shaped = match shaped_result {
            Ok(value) => value,
            Err(reason) => {
                return reject_detail(
                    StatusCode::BAD_REQUEST,
                    "BYOK_PROTOCOL_UNSUPPORTED",
                    &format!(
                        "Bridge could not convert this request to the selected provider's protocol: {reason}. The provider was not contacted."
                    ),
                );
            }
        };
        if let Some(policy) = frozen
            .price_snapshot
            .as_mut()
            .and_then(|rates| rates.byok_policy.as_mut())
        {
            policy.cache_mode = descriptor
                .parameters
                .get("cache.mode")
                .cloned()
                .or_else(|| {
                    descriptor
                        .request_options
                        .as_ref()
                        .map(|o| o.cache_mode.clone())
                })
                .unwrap_or_else(|| "implicit".into());
            policy.service_tier = shaped["service_tier"].as_str().unwrap_or("standard").into();
            if frozen.provider_id.as_deref() == Some("qwen") && policy.cache_mode == "explicit_5m" {
                policy.service_tier = "explicit-cache".into();
            }
            let server_tools = value["tools"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|t| !matches!(t["type"].as_str(), Some("function" | "custom")));
            policy.complete &= !server_tools && shaped.get("cachedContent").is_none();
            if bridge_services::provider_request::mixed_cache_ttls(&shaped) {
                policy.cache_mode = "mixed".into();
            }
        }
        let output_limit = body_limit.min(descriptor.limits.request_body_bytes);
        match serde_json::to_vec(&shaped) {
            Ok(bytes) if bytes.len() <= output_limit => bytes.into(),
            _ => return reject_payload(output_limit),
        }
    } else if let Some(adapter) = &hosted_adapter {
        let value: serde_json::Value = match serde_json::from_slice(&body) {
            Ok(value) => value,
            Err(_) => return reject(StatusCode::BAD_REQUEST, "INVALID_REQUEST"),
        };
        let model = frozen.model_ref.as_ref().unwrap();
        let target = bridge_services::provider_request::ProviderModel::hosted(
            &model.model_id,
            frozen.protocol.unwrap(),
        );
        let cache_key = format!(
            "bridge:{}:{}:{}",
            frozen.context.installation_id.0,
            adapter.provider,
            frozen
                .context
                .thread_id
                .as_ref()
                .map(|t| t.0.as_str())
                .unwrap_or("fresh")
        );
        match bridge_services::provider_request::compile(
            &adapter.provider,
            &target,
            &value,
            &cache_key,
        ) {
            Ok(value) => match serde_json::to_vec(&value) {
                Ok(bytes) if bytes.len() <= body_limit => bytes.into(),
                _ => return reject_payload(body_limit),
            },
            Err(reason) => {
                return reject_detail(
                    StatusCode::BAD_REQUEST,
                    "PROVIDER_PROTOCOL_UNSUPPORTED",
                    &format!(
                        "Cannot preserve this request on the selected provider: {reason:?}. The provider was not contacted."
                    ),
                );
            }
        }
    } else if matches!(
        frozen.protocol,
        Some(
            ProviderProtocol::ChatCompletions
                | ProviderProtocol::AnthropicMessages
                | ProviderProtocol::GeminiGenerateContent
        )
    ) {
        let Some(model_ref) = frozen.model_ref.as_ref() else {
            return reject(StatusCode::BAD_REQUEST, "MODEL_REQUIRED");
        };
        let value: serde_json::Value = match serde_json::from_slice(&body) {
            Ok(value) => value,
            Err(_) => return reject(StatusCode::BAD_REQUEST, "INVALID_REQUEST"),
        };
        let shaped = match frozen.protocol {
            Some(ProviderProtocol::ChatCompletions) => {
                bridge_services::byok::build_chat_request(&model_ref.model_id, &value, true)
            }
            Some(ProviderProtocol::AnthropicMessages) => {
                bridge_services::byok::build_anthropic_request(&model_ref.model_id, &value, true)
            }
            Some(ProviderProtocol::GeminiGenerateContent) => {
                bridge_services::byok::build_gemini_request(&model_ref.model_id, &value, true)
            }
            _ => Err(bridge_services::byok::ByokError::UnsupportedProtocol),
        };
        match shaped {
            Ok(value) => match serde_json::to_vec(&value) {
                Ok(bytes) if bytes.len() <= body_limit => bytes.into(),
                _ => return reject_payload(body_limit),
            },
            Err(bridge_services::byok::ByokError::UnsupportedProtocol) => {
                return reject(StatusCode::BAD_REQUEST, "BYOK_PROTOCOL_UNSUPPORTED");
            }
            Err(_) => return reject(StatusCode::BAD_REQUEST, "INVALID_REQUEST"),
        }
    } else {
        body
    };
    if managed
        && frozen
            .managed
            .as_ref()
            .is_none_or(|policy| policy.valid_until.is_empty())
    {
        return reject(StatusCode::FORBIDDEN, "HOSTED_ROUTE_UNAVAILABLE");
    }
    if let Err(code) = state.sink.admit(&frozen) {
        return reject_error(StatusCode::CONFLICT, &code);
    }
    if state
        .sink
        .record(&frozen, RequestOutcome::Running, None, None)
        .is_err()
    {
        return reject(StatusCode::SERVICE_UNAVAILABLE, "METADATA_UNAVAILABLE");
    }
    let auth_style = frozen.auth_style.unwrap_or(ProviderAuthStyle::Bearer);
    let mut guard = Guard {
        request: frozen,
        sink: state.sink.clone(),
        upstream_id: None,
        finalized: false,
        _permit: permit,
        _scope: scope,
    };
    // send() completes at response headers, after upstream queueing/reasoning.
    // Do not apply a TCP connect deadline to this whole future.
    let pending_anthropic_searches =
        if guard.request.protocol == Some(ProviderProtocol::AnthropicMessages) {
            bridge_services::provider_stream::pending_anthropic_searches(&body)
        } else {
            Default::default()
        };
    let diagnostic_secret = Secret::new(credential.expose().to_vec()).expect("validated secret");
    let selected_send = if let Some(managed) = guard.request.managed.as_ref() {
        state.transport.send_managed(
            endpoint.as_deref().unwrap_or(""),
            &managed.selection,
            guard
                .request
                .protocol
                .unwrap_or(ProviderProtocol::Responses),
            body,
            credential,
        )
    } else if byok {
        state.transport.send_byok(
            endpoint.as_deref(),
            guard
                .request
                .protocol
                .unwrap_or(ProviderProtocol::Responses),
            auth_style,
            body,
            credential,
        )
    } else {
        state
            .transport
            .send_at_with_auth(endpoint.as_deref(), auth_style, body, credential)
    };
    let response_headers = if byok {
        Duration::from_secs(guard.request.response_headers_timeout_secs.max(1) as u64)
    } else {
        state.limits.response_headers
    };
    let upstream_send =
        tokio::time::timeout(response_headers.min(state.limits.total), selected_send);
    let upstream_result = tokio::select! {
        biased;
        _ = cancellation.changed() => return reject(StatusCode::CONFLICT, "TURN_INTERRUPTED"),
        result = upstream_send => result,
    };
    let upstream = match upstream_result {
        Ok(Ok(value)) => value,
        Ok(Err(error)) => {
            return reject(
                StatusCode::BAD_GATEWAY,
                match error {
                    bridge_services::responses::UpstreamError::Credentials => {
                        "UPSTREAM_CREDENTIAL_FORMAT"
                    }
                    bridge_services::responses::UpstreamError::Timeout => {
                        "UPSTREAM_RESPONSE_TIMEOUT"
                    }
                    bridge_services::responses::UpstreamError::Tls => "UPSTREAM_TLS_FAILED",
                    bridge_services::responses::UpstreamError::Request => "UPSTREAM_REQUEST_FAILED",
                    _ => "UPSTREAM_UNAVAILABLE",
                },
            );
        }
        Err(_) => return reject(StatusCode::GATEWAY_TIMEOUT, "UPSTREAM_RESPONSE_TIMEOUT"),
    };
    guard.upstream_id = upstream.request_id.clone();
    if guard.request.managed.is_some()
        && guard
            .sink
            .record(
                &guard.request,
                RequestOutcome::Running,
                None,
                guard.upstream_id.as_deref(),
            )
            .is_err()
    {
        return reject(StatusCode::SERVICE_UNAVAILABLE, "METADATA_UNAVAILABLE");
    }
    let status = StatusCode::from_u16(upstream.status).unwrap_or(StatusCode::BAD_GATEWAY);
    let event_stream = upstream
        .content_type
        .as_ref()
        .is_some_and(|v| v.starts_with("text/event-stream"));
    // Native Desktop often collapses a provider's JSON error into the generic
    // "External request rejected" label. Preserve a bounded diagnostic for
    // non-streaming failures so the user can fix the actual model/protocol/key
    // problem without exposing unbounded provider data.
    if !status.is_success() && !event_stream {
        let mut bytes = Vec::new();
        let mut body = upstream.body;
        let deadline = tokio::time::Instant::now() + state.limits.total;
        loop {
            let next = tokio::select! {
                biased;
                _ = cancellation.changed() => break,
                result = tokio::time::timeout_at(deadline, tokio::time::timeout(state.limits.idle, body.next())) => result,
            };
            let Ok(Ok(Some(Ok(chunk)))) = next else { break };
            let remaining = 65_536usize.saturating_sub(bytes.len());
            if remaining == 0 {
                break;
            }
            bytes.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
            if chunk.len() > remaining {
                break;
            }
        }
        guard.finalized = guard
            .sink
            .record(
                &guard.request,
                RequestOutcome::Failed,
                None,
                guard.upstream_id.as_deref(),
            )
            .is_ok();
        return provider_rejection(status.as_u16(), &bytes, diagnostic_secret.expose());
    }
    let content_type = if portable
        && guard
            .request
            .protocol
            .is_some_and(|p| p != ProviderProtocol::Responses && p != ProviderProtocol::LocalNative)
    {
        "text/event-stream".to_owned()
    } else {
        upstream
            .content_type
            .clone()
            .unwrap_or_else(|| "application/octet-stream".into())
    };
    let deadline = tokio::time::Instant::now() + state.limits.total;
    let idle = state.limits.idle;
    let limit = state.limits.event_buffer_bytes;
    let stream = async_stream::stream! {
        let mut body = upstream.body;
        let mut observer = UsageObserver::new(event_stream, limit);
        let provider = hosted_adapter.as_ref().map(|a| a.provider.as_str()).or(guard.request.provider_id.as_deref()).unwrap_or("");
        let translated_protocol = guard.request.protocol.filter(|protocol| portable && (*protocol != ProviderProtocol::Responses || matches!(provider, "deepseek" | "xai" | "kimi")) && *protocol != ProviderProtocol::LocalNative);
        let mut translator = translated_protocol.map(|protocol| {
            bridge_services::provider_stream::ResponseStream::new(protocol, guard.request.model_ref.as_ref().map(|m|m.model_id.clone()).unwrap_or_default(), tool_kinds, limit)
                .with_pending_anthropic_searches(pending_anthropic_searches)
        });
        let mut canonical = portable.then(|| bridge_services::portable_history::CanonicalStream::new(limit, event_stream || translated_protocol.is_some()));
        loop {
            let next = tokio::select! {
                biased;
                _ = cancellation.changed() => { yield Err(std::io::Error::other("external turn interrupted for route switch")); break; },
                result = tokio::time::timeout_at(deadline, tokio::time::timeout(idle, body.next())) => result,
            };
            let (frames, ended) = match next {
                Ok(Ok(Some(Ok(bytes)))) if bytes.len() <= limit => {
                    match translator.as_mut().map(|t|t.feed(&bytes)) {
                        Some(Ok(frames)) => (frames, false),
                        Some(Err(error)) => (translator.as_mut().unwrap().failed(&error), true),
                        None => (vec![bytes.to_vec()], false),
                    }
                },
                Ok(Ok(None)) => {
                    match translator.as_mut().map(|t|t.finish()) {
                        Some(Ok(frames)) => (frames, true),
                        Some(Err(error)) => (translator.as_mut().unwrap().failed(&error), true),
                        None => (Vec::new(), true),
                    }
                },
                _ => { yield Err(std::io::Error::other("external stream interrupted")); break; },
            };
            let frames = canonical_frames(&mut canonical, frames, ended, &guard, &history_origin);
            match frames {
                Ok(frames) => for frame in frames {
                    observer.feed(&frame);
                    // Desktop can close its HTTP body as soon as it sees the
                    // terminal event. Persist telemetry before handing it off;
                    // upstream EOF is not required to observe a completion.
                    if !guard.finalized && (observer.completed || observer.failed) {
                        let outcome = if observer.failed || !status.is_success() { RequestOutcome::Failed } else { RequestOutcome::CompletionObserved };
                        guard.finalized = guard.sink.record(&guard.request, outcome, observer.counters.clone(), guard.upstream_id.as_deref()).is_ok();
                    }
                    yield Ok::<Bytes,std::io::Error>(frame.into());
                },
                Err(()) => { yield Err(std::io::Error::other("portable history could not be persisted")); break; },
            }
            if ended {
                observer.finish();
                let outcome = if observer.failed || !status.is_success() { RequestOutcome::Failed } else if observer.completed { RequestOutcome::CompletionObserved } else { RequestOutcome::Unknown };
                if !guard.finalized {
                    guard.finalized = guard.sink.record(&guard.request, outcome, observer.counters, guard.upstream_id.as_deref()).is_ok();
                }
                break;
            }
        }
    };
    let mut response = Response::new(Body::from_stream(stream));
    *response.status_mut() = status;
    if let Ok(value) = content_type.parse() {
        response.headers_mut().insert("content-type", value);
    }
    response
        .headers_mut()
        .insert("cache-control", "no-store".parse().unwrap());
    response
}
fn canonical_frames(
    canonical: &mut Option<bridge_services::portable_history::CanonicalStream>,
    frames: Vec<Vec<u8>>,
    ended: bool,
    guard: &Guard,
    origin: &str,
) -> Result<Vec<Vec<u8>>, ()> {
    let Some(canonical) = canonical.as_mut() else {
        return Ok(frames);
    };
    let save = |id: &str, value: &serde_json::Value| {
        guard
            .sink
            .save_provider_continuation(&guard.request, origin, id, value)
            .map_err(|_| ())
    };
    let mut output = Vec::new();
    for frame in frames {
        output.extend(canonical.feed(&frame, save)?);
    }
    if ended {
        output.extend(canonical.finish(save)?);
    }
    Ok(output)
}
/// Bounded temporary parser only extracts counters/status; original stream bytes remain untouched.
struct UsageObserver {
    sse: bool,
    buffer: Vec<u8>,
    max: usize,
    disabled: bool,
    completed: bool,
    failed: bool,
    counters: Option<Counters>,
}
impl UsageObserver {
    fn new(sse: bool, max: usize) -> Self {
        Self {
            sse,
            buffer: Vec::new(),
            max,
            disabled: false,
            completed: false,
            failed: false,
            counters: None,
        }
    }
    fn feed(&mut self, bytes: &[u8]) {
        if self.disabled {
            return;
        }
        if self.buffer.len() + bytes.len() > self.max {
            self.buffer.clear();
            self.disabled = true;
            return;
        }
        self.buffer.extend_from_slice(bytes);
        if self.sse {
            loop {
                let delimiter = self
                    .buffer
                    .windows(2)
                    .position(|pair| pair == b"\n\n")
                    .map(|index| (index, 2))
                    .or_else(|| {
                        self.buffer
                            .windows(4)
                            .position(|pair| pair == b"\r\n\r\n")
                            .map(|index| (index, 4))
                    });
                let Some((end, width)) = delimiter else { break };
                let event = self.buffer[..end].to_vec();
                self.buffer.drain(..end + width);
                if let Ok(event) = std::str::from_utf8(&event) {
                    let data = event
                        .lines()
                        .filter_map(|line| line.strip_prefix("data:").map(str::trim_start))
                        .collect::<Vec<_>>()
                        .join("\n");
                    self.observe(&data);
                }
            }
        }
    }
    fn finish(&mut self) {
        if !self.sse && !self.disabled {
            let data = String::from_utf8_lossy(&self.buffer).into_owned();
            self.observe(&data);
        }
        self.buffer.clear();
    }
    fn observe(&mut self, data: &str) {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(data) else {
            return;
        };
        let response = value.get("response").unwrap_or(&value);
        self.completed |=
            value["type"] == "response.completed" || response["status"] == "completed";
        self.failed |= value["type"] == "response.failed" || response["status"] == "failed";
        if let Some(usage) = response.get("usage") {
            let mut counters =
                bridge_services::byok_pricing::counters(usage, ProviderProtocol::Responses);
            counters.service_tier = response["service_tier"]
                .as_str()
                .or_else(|| usage["service_tier"].as_str())
                .map(str::to_owned);
            if let Some(previous) = self.counters.as_mut() {
                // Usage frames are cumulative snapshots, sometimes partial.
                // Missing cache telemetry in a later frame must not discard a
                // reported cache hit and bill those tokens as ordinary input.
                macro_rules! merge { ($($field:ident),+) => { $(if counters.$field.is_some() { previous.$field = counters.$field; })+ }; }
                merge!(
                    input,
                    output,
                    cached_input,
                    reasoning,
                    cache_creation,
                    cache_creation_5m,
                    cache_creation_1h,
                    service_tier
                );
            } else {
                self.counters = Some(counters);
            }
        }
    }
}

/// One logical SQLite writer owns persistent request admission and usage, independent of renderer lifetime.
pub struct SqliteMetadataSink {
    store: std::sync::Mutex<bridge_storage::Store>,
}
impl SqliteMetadataSink {
    pub fn new(store: bridge_storage::Store) -> Self {
        Self {
            store: std::sync::Mutex::new(store),
        }
    }
}
impl MetadataSink for SqliteMetadataSink {
    fn admit(&self, request: &FrozenRequest) -> Result<(), ErrorCode> {
        let mut store = self
            .store
            .lock()
            .map_err(|_| ErrorCode::OperationIndeterminate)?;
        if store
            .metadata("attempt", &request.request_id.0)
            .map_err(|e| e.code)?
            .is_some()
        {
            return Err(ErrorCode::OperationIndeterminate);
        }
        store
            .put_record(
                &request.request_id.0,
                &attempt_record(request, RequestOutcome::Running, None, None),
            )
            .map_err(|e| e.code)
    }
    fn record(
        &self,
        request: &FrozenRequest,
        outcome: RequestOutcome,
        counters: Option<Counters>,
        upstream_id: Option<&str>,
    ) -> Result<(), ErrorCode> {
        use bridge_core::seams::RequestMetadataRepository;
        let mut store = self
            .store
            .lock()
            .map_err(|_| ErrorCode::OperationIndeterminate)?;
        let usage = counter_usage(request, &counters, outcome);
        store
            .put_record(
                &request.request_id.0,
                &attempt_record(request, outcome, Some(usage.clone()), upstream_id),
            )
            .map_err(|error| error.code)?;
        store
            .record(&request.request_id, &request.context, &usage)
            .map_err(|error| error.code)
    }
}
fn counter_usage(
    request: &FrozenRequest,
    counters: &Option<Counters>,
    outcome: RequestOutcome,
) -> Usage {
    let counters = counters.clone().unwrap_or_default();
    let cost = if outcome == RequestOutcome::CompletionObserved {
        request
            .price_snapshot
            .as_ref()
            .and_then(|rates| bridge_services::usage::estimate(&counters, rates))
    } else {
        None
    };
    Usage {
        byok_details: None,
        input_tokens: counters.input,
        cached_input_tokens: counters.cached_input,
        output_tokens: counters.output,
        reasoning_tokens: counters.reasoning,
        state: if cost.is_some() {
            CostState::Estimated
        } else {
            CostState::Unavailable
        },
        cost,
        authority: Authority::DirectEstimate,
    }
}
fn attempt_record(
    request: &FrozenRequest,
    outcome: RequestOutcome,
    counters: Option<Usage>,
    upstream_id: Option<&str>,
) -> bridge_storage::MetadataRecord {
    bridge_storage::MetadataRecord::Attempt {
        request: request.request_id.clone(),
        attempt: request.attempt_id.clone(),
        context: request.context.clone(),
        turn: request.turn_id.clone(),
        model: request.destination.model.clone(),
        route: request.destination.route.clone(),
        route_revision: request.revision,
        policy: request.policy_id.clone(),
        rates: request.price_snapshot.clone(),
        lifecycle: match outcome {
            RequestOutcome::Running => "running",
            RequestOutcome::CompletionObserved => "completion_observed_delivery_unknown",
            RequestOutcome::Failed => "failed_supplier_outcome_unsettled",
            RequestOutcome::Unknown => "unknown_reconcile",
        }
        .into(),
        upstream: upstream_id.map(|id| UpstreamRequestId(id.into())),
        counters,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bridge_services::responses::{UpstreamError, UpstreamResponse};
    use std::{collections::HashSet, future::Future, pin::Pin, sync::Mutex};
    #[derive(Default)]
    struct AdapterSink {
        receipts: Sink,
        private: Mutex<std::collections::BTreeMap<(String, String), serde_json::Value>>,
    }
    impl MetadataSink for AdapterSink {
        fn admit(&self, r: &FrozenRequest) -> Result<(), ErrorCode> {
            self.receipts.admit(r)
        }
        fn record(
            &self,
            r: &FrozenRequest,
            o: RequestOutcome,
            c: Option<Counters>,
            id: Option<&str>,
        ) -> Result<(), ErrorCode> {
            self.receipts.record(r, o, c, id)
        }
        fn save_provider_continuation(
            &self,
            _: &FrozenRequest,
            origin: &str,
            item: &str,
            value: &serde_json::Value,
        ) -> Result<(), ErrorCode> {
            self.private
                .lock()
                .unwrap()
                .insert((origin.into(), item.into()), value.clone());
            Ok(())
        }
        fn provider_continuation(
            &self,
            _: &FrozenRequest,
            origin: &str,
            item: &str,
        ) -> Result<Option<serde_json::Value>, ErrorCode> {
            Ok(self
                .private
                .lock()
                .unwrap()
                .get(&(origin.into(), item.into()))
                .cloned())
        }
    }
    #[tokio::test]
    async fn desktop_anthropic_ingress_reaches_http_and_restores_native_tool_identity() {
        use scoped::ThreadScopedResolver;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let calls = Arc::new(AtomicUsize::new(0));
        let observed = calls.clone();
        let upstream = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/v1/messages", upstream.local_addr().unwrap());
        let upstream_server = tokio::spawn(async move {
            axum::serve(upstream,Router::new().route("/v1/messages",post(move |headers:axum::http::HeaderMap, body:Bytes|{
                let observed=observed.clone();async move {
                    let attempt = observed.fetch_add(1,Ordering::SeqCst);
                    assert_eq!(headers["x-api-key"],"synthetic-anthropic-key");
                    assert_eq!(headers["anthropic-version"],"2023-06-01");
                    assert!(!headers.contains_key("authorization"));
                    let body:serde_json::Value=serde_json::from_slice(&body).unwrap();
                    assert_eq!(body["model"],"claude-opus-5-5");
                    assert_eq!(body["output_config"]["effort"],"medium");
                    assert!(body.get("reasoning").is_none());assert!(body.get("text").is_none());
                    assert_eq!(body["tools"][2]["type"],"web_search_20250305");
                    if attempt == 1 {
                        let messages = body["messages"].as_array().unwrap();
                        let assistant = messages[messages.len() - 2]["content"].as_array().unwrap();
                        assert!(assistant.iter().any(|block| block["id"] == "srvtoolu_deferred"));
                        assert!(assistant.iter().any(|block| block["tool_use_id"] == "srvtoolu_http" && block["content"][0]["encrypted_content"] == "provider-private"));
                        assert_eq!(messages.last().unwrap()["content"][0]["tool_use_id"], "call-http");
                        let frames = [
                            serde_json::json!({"type":"message_start","message":{"usage":{"input_tokens":23,"output_tokens":0}}}),
                            serde_json::json!({"type":"content_block_start","index":0,"content_block":{"type":"web_search_tool_result","tool_use_id":null,"content":[]}}),
                            serde_json::json!({"type":"content_block_stop","index":0}),
                            serde_json::json!({"type":"content_block_start","index":1,"content_block":{"type":"text","text":"continued"}}),
                            serde_json::json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":2}}),
                            serde_json::json!({"type":"message_stop"})
                        ].iter().map(|v|format!("event: {}\ndata: {v}\n\n",v["type"].as_str().unwrap())).collect::<String>();
                        return ([("content-type","text/event-stream")],frames);
                    }
                    let alias=body["tools"][1]["name"].as_str().unwrap();
                    let frames=[
                        serde_json::json!({"type":"message_start","message":{"usage":{"input_tokens":20,"output_tokens":0}}}),
                        serde_json::json!({"type":"content_block_start","index":0,"content_block":{"type":"server_tool_use","id":"srvtoolu_http","name":"web_search","input":{"query":"synthetic query"}}}),
                        serde_json::json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":""}}),
                        serde_json::json!({"type":"content_block_stop","index":0}),
                        serde_json::json!({"type":"content_block_start","index":1,"content_block":{"type":"web_search_tool_result","content":[{"type":"web_search_result","url":"https://example.test","title":"Synthetic result","encrypted_content":"provider-private"}]}}),
                        serde_json::json!({"type":"content_block_stop","index":1}),
                        serde_json::json!({"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"call-http","name":alias,"input":{"code":"1+1"}}}),
                        serde_json::json!({"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"code\":\"1+1\"}"}}),
                        serde_json::json!({"type":"content_block_stop","index":2}),
                        serde_json::json!({"type":"content_block_start","index":3,"content_block":{"type":"server_tool_use","id":"srvtoolu_deferred","name":"web_search","input":{"query":"deferred query"}}}),
                        serde_json::json!({"type":"content_block_stop","index":3}),
                        serde_json::json!({"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":10}}),
                        serde_json::json!({"type":"message_stop"})
                    ].iter().map(|v|format!("event: {}\ndata: {v}\n\n",v["type"].as_str().unwrap())).collect::<String>();
                    ([("content-type","text/event-stream")],frames)
                }
            }))).await.unwrap();
        });
        struct ByokCredentials;
        impl CredentialSource for ByokCredentials {
            fn get(&self, reference: &CredentialRef) -> Result<Secret, ErrorCode> {
                assert_eq!(reference.0, "byok.anthropic");
                Ok(Secret::new(b"synthetic-anthropic-key".to_vec()).unwrap())
            }
        }
        let presets: serde_json::Value = serde_json::from_str(include_str!(
            "../../../packages/bridge-contracts/src/byok-presets.json"
        ))
        .unwrap();
        let descriptor = presets
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == "anthropic")
            .unwrap()["modelDescriptors"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == "claude-opus-5-5")
            .unwrap()
            .clone();
        let descriptor: ByokModel = serde_json::from_value(descriptor).unwrap();
        let context = serde_json::from_str::<MutationEnvelope>(include_str!(
            "../../../packages/bridge-contracts/src/request-fixture.json"
        ))
        .unwrap()
        .context;
        let resolver = Arc::new(ThreadScopedResolver::default());
        let issued = resolver
            .issue_byok(
                context,
                1,
                "anthropic".into(),
                ModelRef {
                    provider_id: "anthropic".into(),
                    model_id: descriptor.id.clone(),
                },
                ProviderProtocol::AnthropicMessages,
                endpoint,
                ProviderAuthStyle::XApiKey,
                CredentialRef("byok.anthropic".into()),
                descriptor,
                180,
            )
            .unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let sink = Arc::new(AdapterSink::default());
        let state = GatewayState::new(
            address,
            resolver,
            Arc::new(ByokCredentials),
            Arc::new(bridge_services::responses::ResponsesAdapter::new().unwrap()),
            sink.clone(),
            GatewayLimits::default(),
        )
        .unwrap();
        let server =
            tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });
        let mut input: serde_json::Value = serde_json::from_str(include_str!(
            "../../bridge-services/testdata/desktop-anthropic-request.json"
        ))
        .unwrap();
        input["model"] = serde_json::json!("engine-service-model-hint");
        input["reasoning"] = serde_json::json!({"effort":"high"});
        let response = client()
            .post(format!("http://{address}/v1/responses"))
            .bearer_auth(std::str::from_utf8(issued.bearer.expose()).unwrap())
            .json(&input)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = response.text().await.unwrap();
        assert!(!body.contains("response.failed"), "{body}");
        let complete: serde_json::Value = body
            .lines()
            .filter_map(|line| line.strip_prefix("data: "))
            .map(|v| serde_json::from_str::<serde_json::Value>(v).unwrap())
            .find(|v| v["type"] == "response.completed")
            .unwrap();
        let search = &complete["response"]["output"][0];
        assert_eq!(search["type"], "web_search_call");
        assert_eq!(search["status"], "completed");
        assert_eq!(search["action"]["query"], "synthetic query");
        assert!(!body.contains("provider-private"));
        let call = &complete["response"]["output"][1];
        assert_eq!(call["namespace"], "mcp__node_repl");
        assert_eq!(call["name"], "js");
        assert_eq!(call["call_id"], "call-http");
        assert_eq!(call["arguments"], r#"{"code":"1+1"}"#);
        assert_eq!(complete["response"]["usage"]["input_tokens"], 20);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(complete["response"]["output"][2]["status"], "in_progress");
        let history = input["input"].as_array_mut().unwrap();
        history.extend_from_slice(complete["response"]["output"].as_array().unwrap());
        history.push(
            serde_json::json!({"type":"function_call_output","call_id":"call-http","output":"2"}),
        );
        let response = client()
            .post(format!("http://{address}/v1/responses"))
            .bearer_auth(std::str::from_utf8(issued.bearer.expose()).unwrap())
            .json(&input)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = response.text().await.unwrap();
        assert!(body.contains("response.completed"));
        assert!(body.contains("continued"));
        assert!(body.contains("deferred query"));
        assert!(!body.contains("function_call_arguments"));
        assert!(!body.contains("provider-private"));
        input["tools"] = serde_json::json!([{"type":"unknown_server_type","name":"future"}]);
        let response = client()
            .post(format!("http://{address}/v1/responses"))
            .bearer_auth(std::str::from_utf8(issued.bearer.expose()).unwrap())
            .json(&input)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let error = response.text().await.unwrap();
        assert!(error.contains("server-executed tool has no portable function schema"));
        assert!(error.contains("provider was not contacted"));
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert!(
            sink.receipts
                .events
                .lock()
                .unwrap()
                .iter()
                .any(|(outcome, _)| *outcome == RequestOutcome::CompletionObserved)
        );
        server.abort();
        upstream_server.abort();
    }
    #[tokio::test]
    async fn desktop_gemini_deepseek_and_chat_ingress_restore_native_custom_tools() {
        use scoped::ThreadScopedResolver;
        use std::sync::atomic::{AtomicUsize, Ordering};
        struct AdapterCredentials;
        impl CredentialSource for AdapterCredentials {
            fn get(&self, reference: &CredentialRef) -> Result<Secret, ErrorCode> {
                assert!(reference.0.starts_with("byok."));
                Ok(Secret::new(b"synthetic-upstream-key".to_vec()).unwrap())
            }
        }
        for (provider, model_id, protocol, auth_style, path) in [
            (
                "google-gemini",
                "gemini-4-argon",
                ProviderProtocol::GeminiGenerateContent,
                ProviderAuthStyle::GoogleApiKey,
                "/v1/models/gemini-4-argon:streamGenerateContent",
            ),
            (
                "deepseek",
                "deepseek-v4-pro",
                ProviderProtocol::Responses,
                ProviderAuthStyle::Bearer,
                "/v1/responses",
            ),
            (
                "deepseek",
                "deepseek-flash",
                ProviderProtocol::Responses,
                ProviderAuthStyle::Bearer,
                "/v1/responses",
            ),
            (
                "custom-chat",
                "generic-chat",
                ProviderProtocol::ChatCompletions,
                ProviderAuthStyle::Bearer,
                "/v1/chat/completions",
            ),
        ] {
            let calls = Arc::new(AtomicUsize::new(0));
            let observed = calls.clone();
            let upstream = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let endpoint = format!("http://{}{path}", upstream.local_addr().unwrap());
            let upstream_server = tokio::spawn(async move {
                axum::serve(upstream,Router::new().route(path,post(move |uri:axum::http::Uri,headers:axum::http::HeaderMap,body:Bytes| {
                    let observed=observed.clone(); async move {
                        observed.fetch_add(1,Ordering::SeqCst);
                        let body:serde_json::Value=serde_json::from_slice(&body).unwrap();
                        let bad=body.to_string().contains("BRIDGE_MALFORMED_CUSTOM");
                        let args=if bad {serde_json::json!({"wrong_field":"synthetic"})} else {serde_json::json!({"input":"read only"})};
                        let frames=match protocol {
                            ProviderProtocol::GeminiGenerateContent=>{
                                assert_eq!(uri.query(),Some("alt=sse"));
                                assert_eq!(headers["x-goog-api-key"],"synthetic-upstream-key");
                                assert!(body.get("model").is_none());
                                assert_eq!(body["tools"][0]["googleSearch"],serde_json::json!({}));
                                let alias=body["tools"][1]["functionDeclarations"][0]["name"].as_str().unwrap();
                                vec![serde_json::json!({"candidates":[{"content":{"parts":[{"functionCall":{"id":"call-http","name":alias,"args":args},"thoughtSignature":"synthetic-signature"}]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":20,"candidatesTokenCount":10}})]
                            }
                            ProviderProtocol::Responses=>{
                                assert_eq!(body["tools"][0]["type"],"function");
                                assert_eq!(body["model"],model_id);
                                let expected_search = if model_id == "deepseek-flash" { "deepseek_web_search" } else { "web_search" };
                                assert!(body["tools"].as_array().unwrap().iter().any(|t| t["type"] == expected_search));
                                vec![
                                    serde_json::json!({"type":"response.output_item.added","output_index":0,"item":{"type":"function_call","call_id":"call-http","name":body["tools"][0]["name"],"arguments":""}}),
                                    serde_json::json!({"type":"response.function_call_arguments.delta","output_index":0,"delta":args.to_string()}),
                                    serde_json::json!({"type":"response.output_item.done","output_index":0,"item":{"type":"function_call","id":"fc-http","call_id":"call-http","name":body["tools"][0]["name"],"arguments":args.to_string()}}),
                                    serde_json::json!({"type":"response.completed","response":{"id":"response-http","status":"completed","output":[{"type":"function_call","id":"fc-http","call_id":"call-http","name":body["tools"][0]["name"],"arguments":args.to_string()}],"usage":{"input_tokens":20,"output_tokens":10,"total_tokens":30}}})
                                ]
                            }
                            _=>{
                                assert_eq!(body["tools"][0]["type"],"function");
                                assert_eq!(body["model"],model_id);
                                vec![serde_json::json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call-http","function":{"name":body["tools"][0]["function"]["name"],"arguments":args.to_string()}}]},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":20,"completion_tokens":10}})]
                            }
                        };
                        let data=frames.iter().map(|v|format!("data: {v}\n\n")).collect::<String>();
                        ([("content-type","text/event-stream")],data)
                    }
                }))).await.unwrap();
            });
            let presets: serde_json::Value = serde_json::from_str(include_str!(
                "../../../packages/bridge-contracts/src/byok-presets.json"
            ))
            .unwrap();
            let catalog_provider = if provider == "custom-chat" {
                "deepseek"
            } else {
                provider
            };
            let mut descriptor: ByokModel = serde_json::from_value(
                presets
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|p| p["id"] == catalog_provider)
                    .unwrap()["modelDescriptors"][0]
                    .clone(),
            )
            .unwrap();
            descriptor.id = model_id.into();
            descriptor.protocol = protocol;
            let context = serde_json::from_str::<MutationEnvelope>(include_str!(
                "../../../packages/bridge-contracts/src/request-fixture.json"
            ))
            .unwrap()
            .context;
            let resolver = Arc::new(ThreadScopedResolver::default());
            let issued = resolver
                .issue_byok(
                    context,
                    1,
                    provider.into(),
                    ModelRef {
                        provider_id: provider.into(),
                        model_id: model_id.into(),
                    },
                    protocol,
                    endpoint,
                    auth_style,
                    CredentialRef(format!("byok.{provider}")),
                    descriptor,
                    180,
                )
                .unwrap();
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let state = GatewayState::new(
                address,
                resolver,
                Arc::new(AdapterCredentials),
                Arc::new(bridge_services::responses::ResponsesAdapter::new().unwrap()),
                Arc::new(AdapterSink::default()),
                GatewayLimits::default(),
            )
            .unwrap();
            let server =
                tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });
            let mut input: serde_json::Value = serde_json::from_str(include_str!(
                "../../bridge-services/testdata/desktop-gemini-request.json"
            ))
            .unwrap();
            if protocol == ProviderProtocol::ChatCompletions {
                input["tools"]
                    .as_array_mut()
                    .unwrap()
                    .retain(|t| t["type"] != "web_search");
            }
            let response = client()
                .post(format!("http://{address}/v1/responses"))
                .bearer_auth(std::str::from_utf8(issued.bearer.expose()).unwrap())
                .json(&input)
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{provider}");
            let body = response.text().await.unwrap();
            let complete = body
                .lines()
                .filter_map(|l| l.strip_prefix("data: "))
                .map(|v| serde_json::from_str::<serde_json::Value>(v).unwrap())
                .find(|v| v["type"] == "response.completed")
                .unwrap();
            let call = complete["response"]["output"]
                .as_array()
                .unwrap()
                .iter()
                .find(|v| v["type"] == "custom_tool_call")
                .unwrap();
            assert_eq!(call["name"], "exec");
            assert_eq!(call["input"], "read only");
            assert_eq!(call["call_id"], "call-http");
            assert!(!body.contains("synthetic-signature"));
            assert_eq!(complete["response"]["usage"]["input_tokens"], 20);
            assert_eq!(calls.load(Ordering::SeqCst), 1);
            input["input"] = serde_json::json!("BRIDGE_MALFORMED_CUSTOM");
            let response = client()
                .post(format!("http://{address}/v1/responses"))
                .bearer_auth(std::str::from_utf8(issued.bearer.expose()).unwrap())
                .json(&input)
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let body = response
                .text()
                .await
                .expect("provider protocol failure must remain a valid HTTP/SSE body");
            assert!(body.contains("response.failed"), "{provider}: {body}");
            assert!(
                body.contains("string input is required")
                    || body.contains("require a string input"),
                "{provider}: {body}"
            );
            assert!(!body.contains("response.completed"));
            assert!(!body.contains("response.custom_tool_call_input.done"));
            assert_eq!(calls.load(Ordering::SeqCst), 2);
            server.abort();
            upstream_server.abort();
        }
    }
    #[tokio::test]
    async fn managed_thread_routes_all_model_hints_through_its_frozen_model() {
        use scoped::{DeveloperProbeTransport, ThreadBinding, ThreadScopedResolver};
        struct ManagedTransport;
        impl ResponsesTransport for ManagedTransport {
            fn send(
                &self,
                _: Bytes,
                _: Secret,
                _: CredentialRef,
            ) -> Pin<Box<dyn Future<Output = Result<UpstreamResponse, UpstreamError>> + Send + '_>>
            {
                panic!("Hosted request entered developer transport");
            }
            fn send_managed(
                &self,
                endpoint: &str,
                selection: &bridge_core::hosted::HostedSelection,
                protocol: bridge_core::ProviderProtocol,
                body: Bytes,
                credential: Secret,
            ) -> Pin<Box<dyn Future<Output = Result<UpstreamResponse, UpstreamError>> + Send + '_>>
            {
                assert_eq!(protocol, ProviderProtocol::Responses);
                assert_eq!(endpoint, "https://owned.example/v1/responses");
                assert_eq!(selection.route_id, "group:owned");
                assert_eq!(selection.catalog_revision, "a".repeat(64));
                assert_eq!(credential.expose(), b"synthetic-upstream-key");
                let value = serde_json::from_slice::<serde_json::Value>(&body).unwrap();
                assert_eq!(value["model"], "arbitrary-new-model");
                assert!(value.get("reasoning").is_none());
                assert!(value.get("temperature").is_none());
                assert!(value.get("service_tier").is_none());
                assert_eq!(value["text"]["format"]["type"], "text");
                assert_eq!(value["tools"][0]["type"], "namespace");
                assert_eq!(
                    value["client_metadata"]["x-codex-turn-metadata"],
                    "hosted-context-marker"
                );
                Box::pin(async {
                    Ok(UpstreamResponse {
                        status: 200,
                        content_type: Some("application/json".into()),
                        request_id: Some("owner-receipt".into()),
                        body: Box::pin(futures_util::stream::iter([Ok(Bytes::from_static(
                            b"{\"status\":\"completed\"}",
                        ))])),
                    })
                })
            }
        }
        let context = serde_json::from_str::<MutationEnvelope>(include_str!(
            "../../../packages/bridge-contracts/src/request-fixture.json"
        ))
        .unwrap()
        .context;
        let resolver = Arc::new(ThreadScopedResolver::default());
        let issued = resolver
            .issue(
                ThreadBinding {
                    byok_model: None,
                    managed: Some(bridge_services::managed::ManagedAdmission {
                        price: None,
                        adapter: None,
                        customer_id: "customer".into(),
                        selection: bridge_core::hosted::HostedSelection {
                            access_id: "access".into(),
                            route_id: "group:owned".into(),
                            catalog_revision: "a".repeat(64),
                        },
                        valid_until: "2099-01-01T00:00:00Z".into(),
                        parameters: Default::default(),
                        overrides: vec![],
                    }),
                    context,
                    revision: 1,
                    model: ModelId::Sol,
                    reasoning_effort: None,
                    model_parameters: Default::default(),
                    credential_ref: CredentialRef("fixture-key-ref".into()),
                    price_snapshot: None,
                    provider_id: Some("shtabium".into()),
                    model_ref: Some(ModelRef {
                        provider_id: "shtabium".into(),
                        model_id: "arbitrary-new-model".into(),
                    }),
                    protocol: Some(ProviderProtocol::Responses),
                    endpoint_identity: Some("https://owned.example/v1/responses".into()),
                    auth_style: Some(ProviderAuthStyle::Bearer),
                    response_headers_timeout_secs: 180,
                },
                &DeveloperProbeTransport {
                    exact_build: "attested".into(),
                    explicitly_authorized: true,
                    request_max_retries: 0,
                    stream_max_retries: 0,
                    supports_websockets: false,
                },
            )
            .unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let state = GatewayState::new(
            address,
            resolver,
            Arc::new(Credentials),
            Arc::new(ManagedTransport),
            Arc::new(Sink::default()),
            GatewayLimits::default(),
        )
        .unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router(state)).await.unwrap();
        });
        for (model, status) in [
            ("arbitrary-new-model", 200),
            ("codex-auto-review", 200),
            ("gpt-6.1-sol", 200),
            ("future-service-model", 200),
        ] {
            let response = client()
                .post(format!("http://{address}/v1/responses"))
                .bearer_auth(std::str::from_utf8(issued.bearer.expose()).unwrap())
                .header("x-shtabium-route", "group:attacker")
                .json(&serde_json::json!({
                    "model": model,
                    "input": [],
                    "reasoning": {"effort":"xhigh", "summary":"auto"},
                    "temperature":0.5,
                    "service_tier":"priority",
                    "text":{"verbosity":"high","format":{"type":"text"}},
                    "tools": [{"type":"namespace","name":"native.tools","tools":[{"type":"function","name":"run","parameters":{"type":"object"}}]}],
                    "client_metadata": {"x-codex-turn-metadata":"hosted-context-marker"},
                    "stream": false
                }))
                .send()
                .await
                .unwrap();
            assert_eq!(response.status().as_u16(), status);
            let _ = response.bytes().await.unwrap();
        }
        server.abort();
    }
    #[tokio::test]
    async fn byok_and_hosted_compile_identical_final_provider_requests() {
        use bridge_core::hosted::{HostedAdapter, HostedSelection};
        struct SharedResolver {
            provider: &'static str,
            wire: &'static str,
            hosted: bool,
        }
        impl FrozenResolver for SharedResolver {
            fn resolve(&self, handle: &str, identity: &str) -> Result<FrozenRequest, ErrorCode> {
                let mut request = Resolver.resolve(handle, identity)?;
                let adapter = HostedAdapter {
                    provider: self.provider.into(),
                    protocol: self.wire.into(),
                };
                let protocol = adapter.wire_protocol().unwrap();
                request.destination.route = if self.hosted {
                    Route::Shtabium
                } else {
                    Route::Byok
                };
                request.destination.model = None;
                request.provider_id = Some(
                    if self.hosted {
                        "shtabium"
                    } else {
                        self.provider
                    }
                    .into(),
                );
                request.model_ref = Some(ModelRef {
                    provider_id: request.provider_id.clone().unwrap(),
                    model_id: "qualified-model".into(),
                });
                request.protocol = Some(if self.hosted {
                    ProviderProtocol::Responses
                } else {
                    protocol
                });
                request.endpoint_identity = Some(if self.hosted {
                    "https://owned.example/v1/responses".into()
                } else {
                    bridge_services::managed::inference_endpoint(
                        "https://owned.example/v1/responses",
                        protocol,
                        "qualified-model",
                    )
                    .unwrap()
                });
                if self.hosted {
                    request.managed = Some(bridge_services::managed::ManagedAdmission {
                        price: None,
                        adapter: Some(adapter),
                        customer_id: "customer".into(),
                        selection: HostedSelection {
                            access_id: "access".into(),
                            route_id: "group:owned".into(),
                            catalog_revision: "a".repeat(64),
                        },
                        valid_until: "2099-01-01T00:00:00Z".into(),
                        parameters: Default::default(),
                        overrides: {
                            let mut values =
                                vec![("max_output_tokens".into(), serde_json::json!(256))];
                            if self.provider != "kimi" {
                                values.push(("reasoning.effort".into(), serde_json::json!("high")));
                            }
                            values
                        },
                    });
                } else {
                    let presets: serde_json::Value = serde_json::from_str(include_str!(
                        "../../../packages/bridge-contracts/src/byok-presets.json"
                    ))
                    .unwrap();
                    let mut model: ByokModel =
                        serde_json::from_value(presets[0]["modelDescriptors"][0].clone()).unwrap();
                    model.id = "qualified-model".into();
                    model.protocol = protocol;
                    model.reasoning = None;
                    model.request_options = None;
                    if self.provider != "kimi" {
                        model.request_options = Some(ByokRequestOptions {
                            cache_mode: "implicit".into(),
                            cache_modes: vec!["implicit".into()],
                            source_url: "https://example.test/qualified-controls".into(),
                            reasoning_effort: Some("high".into()),
                            thinking: None,
                        });
                    }
                    model.parameters.clear();
                    request.byok_model = Some(model);
                }
                Ok(request)
            }
        }
        #[derive(Default)]
        struct Capture(Mutex<Vec<(String, ProviderProtocol, serde_json::Value)>>);
        impl Capture {
            fn capture(
                &self,
                endpoint: &str,
                protocol: ProviderProtocol,
                body: Bytes,
                credential: Secret,
            ) -> Pin<Box<dyn Future<Output = Result<UpstreamResponse, UpstreamError>> + Send + '_>>
            {
                assert_eq!(credential.expose(), b"synthetic-upstream-key");
                self.0.lock().unwrap().push((
                    endpoint.into(),
                    protocol,
                    serde_json::from_slice(&body).unwrap(),
                ));
                Box::pin(async {
                    Ok(UpstreamResponse {
                        status: 400,
                        content_type: Some("application/json".into()),
                        request_id: None,
                        body: Box::pin(futures_util::stream::iter([Ok(Bytes::from_static(
                            b"{\"error\":{\"message\":\"synthetic boundary capture\"}}",
                        ))])),
                    })
                })
            }
        }
        impl ResponsesTransport for Capture {
            fn send(
                &self,
                _: Bytes,
                _: Secret,
                _: CredentialRef,
            ) -> Pin<Box<dyn Future<Output = Result<UpstreamResponse, UpstreamError>> + Send + '_>>
            {
                panic!("wrong transport")
            }
            fn send_byok(
                &self,
                endpoint: Option<&str>,
                protocol: ProviderProtocol,
                _: ProviderAuthStyle,
                body: Bytes,
                credential: Secret,
            ) -> Pin<Box<dyn Future<Output = Result<UpstreamResponse, UpstreamError>> + Send + '_>>
            {
                self.capture(endpoint.unwrap(), protocol, body, credential)
            }
            fn send_managed(
                &self,
                endpoint: &str,
                selection: &HostedSelection,
                protocol: ProviderProtocol,
                body: Bytes,
                credential: Secret,
            ) -> Pin<Box<dyn Future<Output = Result<UpstreamResponse, UpstreamError>> + Send + '_>>
            {
                assert_eq!(selection.route_id, "group:owned");
                self.capture(endpoint, protocol, body, credential)
            }
        }
        for (provider, wire) in [
            ("gemini", "gemini"),
            ("anthropic", "anthropic"),
            ("xai", "openai-response"),
            ("deepseek", "openai-response"),
            ("deepseek", "openai"),
            ("kimi", "openai"),
            ("kimi", "openai-response"),
        ] {
            let capture = Arc::new(Capture::default());
            for hosted in [false, true] {
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let address = listener.local_addr().unwrap();
                let state = GatewayState::new(
                    address,
                    Arc::new(SharedResolver {
                        provider,
                        wire,
                        hosted,
                    }),
                    Arc::new(Credentials),
                    capture.clone(),
                    Arc::new(Sink::default()),
                    GatewayLimits::default(),
                )
                .unwrap();
                let server =
                    tokio::spawn(
                        async move { axum::serve(listener, router(state)).await.unwrap() },
                    );
                let mut input = serde_json::json!({"model":"engine-hint","input":[{"role":"user","content":[{"type":"input_text","text":"inspect"},{"type":"input_image","image_url":"data:image/png;base64,AA=="}]}],"tools":[{"type":"namespace","name":"plugin","tools":[{"type":"custom","name":"exec","format":{"type":"grammar","syntax":"lark","definition":"start: /.+/"}}]}],"tool_choice":{"type":"auto"},"max_output_tokens":256,"stream":true});
                input["input"].as_array_mut().unwrap().insert(0,serde_json::json!({"type":"function_call_output","id":"native-app-result","name":"open_page","namespace":"connector","output":"synthetic app context"}));
                if provider == "gemini" {
                    input["tools"]
                        .as_array_mut()
                        .unwrap()
                        .push(serde_json::json!({"type":"web_search"}));
                }
                if provider != "kimi" {
                    input["reasoning"] = serde_json::json!({"effort":"high"});
                }
                let response = client()
                    .post(format!("http://{address}/v1/responses"))
                    .bearer_auth("synthetic-scoped-handle")
                    .header("x-bridge-request-id", "synthetic-authenticated-request-one")
                    .json(&input)
                    .send()
                    .await
                    .unwrap();
                assert_eq!(
                    response.status(),
                    StatusCode::BAD_REQUEST,
                    "{provider}/{wire}/{hosted}: {}",
                    response.text().await.unwrap()
                );
                server.abort();
            }
            let captured = capture.0.lock().unwrap();
            assert_eq!(captured.len(), 2, "{provider}/{wire}");
            assert!(captured[0].2.to_string().contains("synthetic app context"));
            assert_eq!(
                captured[0], captured[1],
                "BYOK/hosted drift: {provider}/{wire}"
            );
            if provider == "gemini" {
                assert_eq!(
                    captured[0].2["generationConfig"]["thinkingConfig"]["thinkingLevel"],
                    "high"
                );
                assert_eq!(
                    captured[1].2["toolConfig"]["includeServerSideToolInvocations"],
                    true
                );
            }
        }
    }

    struct Resolver;
    impl FrozenResolver for Resolver {
        fn resolve(
            &self,
            handle: &str,
            request_identity: &str,
        ) -> Result<FrozenRequest, ErrorCode> {
            if handle != "synthetic-scoped-handle"
                || ![
                    "synthetic-authenticated-request-one",
                    "synthetic-authenticated-request-two",
                    "synthetic-authenticated-review-request",
                    "synthetic-authenticated-invalid-request",
                ]
                .contains(&request_identity)
            {
                return Err(ErrorCode::AuthRequired);
            }
            let context = serde_json::from_str::<MutationEnvelope>(include_str!(
                "../../../packages/bridge-contracts/src/request-fixture.json"
            ))
            .unwrap()
            .context;
            Ok(FrozenRequest {
                byok_model: None,
                managed: None,
                context,
                request_id: RequestId(request_identity.into()),
                attempt_id: AttemptId("attempt-one".into()),
                turn_id: Some(TurnId("turn".into())),
                destination: Destination {
                    hosted_selection: None,
                    model_parameters: Default::default(),
                    reasoning_effort: None,
                    route: Route::Development,
                    model: Some(ModelId::Sol),
                    policy: None,
                    provider_id: None,
                    model_ref: None,
                },
                policy_id: None,
                revision: 3,
                credential_ref: CredentialRef("fixture-key-ref".into()),
                price_snapshot: None,
                provider_id: None,
                model_ref: None,
                protocol: None,
                endpoint_identity: None,
                auth_style: None,
                response_headers_timeout_secs: 180,
            })
        }
    }
    struct Credentials;
    impl CredentialSource for Credentials {
        fn get(&self, reference: &CredentialRef) -> Result<Secret, ErrorCode> {
            assert_eq!(reference.0, "fixture-key-ref");
            Ok(Secret::new(b"synthetic-upstream-key".to_vec()).unwrap())
        }
    }
    #[derive(Default)]
    struct Sink {
        admitted: Mutex<HashSet<RequestId>>,
        events: Mutex<Vec<(RequestOutcome, Option<Counters>)>>,
    }
    impl MetadataSink for Sink {
        fn admit(&self, request: &FrozenRequest) -> Result<(), ErrorCode> {
            if !self
                .admitted
                .lock()
                .unwrap()
                .insert(request.request_id.clone())
            {
                return Err(ErrorCode::OperationIndeterminate);
            }
            Ok(())
        }
        fn record(
            &self,
            _: &FrozenRequest,
            outcome: RequestOutcome,
            counters: Option<Counters>,
            _: Option<&str>,
        ) -> Result<(), ErrorCode> {
            self.events.lock().unwrap().push((outcome, counters));
            Ok(())
        }
    }
    struct Transport {
        calls: Mutex<Vec<Bytes>>,
        chunks: Vec<Result<Bytes, UpstreamError>>,
        pending: bool,
        content_type: &'static str,
    }
    impl ResponsesTransport for Transport {
        fn send(
            &self,
            body: Bytes,
            credential: Secret,
            _reference: CredentialRef,
        ) -> Pin<Box<dyn Future<Output = Result<UpstreamResponse, UpstreamError>> + Send + '_>>
        {
            Box::pin(async move {
                assert_eq!(credential.expose(), b"synthetic-upstream-key");
                self.calls.lock().unwrap().push(body);
                let chunks = futures_util::stream::iter(self.chunks.clone());
                let body: bridge_services::responses::ByteStream = if self.pending {
                    Box::pin(chunks.chain(futures_util::stream::pending()))
                } else {
                    Box::pin(chunks)
                };
                Ok(UpstreamResponse {
                    status: 200,
                    content_type: Some(self.content_type.into()),
                    request_id: Some("upstream-fixture".into()),
                    body,
                })
            })
        }
    }
    async fn start(
        chunks: Vec<Result<Bytes, UpstreamError>>,
        pending: bool,
        content_type: &'static str,
    ) -> (
        SocketAddr,
        Arc<Transport>,
        Arc<Sink>,
        tokio::task::JoinHandle<()>,
    ) {
        start_with_limits(chunks, pending, content_type, GatewayLimits::default()).await
    }
    async fn start_with_limits(
        chunks: Vec<Result<Bytes, UpstreamError>>,
        pending: bool,
        content_type: &'static str,
        limits: GatewayLimits,
    ) -> (
        SocketAddr,
        Arc<Transport>,
        Arc<Sink>,
        tokio::task::JoinHandle<()>,
    ) {
        start_with_resolver(chunks, pending, content_type, limits, Arc::new(Resolver)).await
    }
    async fn start_with_resolver(
        chunks: Vec<Result<Bytes, UpstreamError>>,
        pending: bool,
        content_type: &'static str,
        limits: GatewayLimits,
        resolver: Arc<dyn FrozenResolver>,
    ) -> (
        SocketAddr,
        Arc<Transport>,
        Arc<Sink>,
        tokio::task::JoinHandle<()>,
    ) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let transport = Arc::new(Transport {
            calls: Mutex::new(vec![]),
            chunks,
            pending,
            content_type,
        });
        let sink = Arc::new(Sink::default());
        let state = GatewayState::new(
            addr,
            resolver,
            Arc::new(Credentials),
            transport.clone(),
            sink.clone(),
            GatewayLimits {
                idle: Duration::from_secs(5),
                total: Duration::from_secs(10),
                ..limits
            },
        )
        .unwrap();
        let task = tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });
        (addr, transport, sink, task)
    }
    #[tokio::test]
    async fn compaction_ingress_rewrites_only_the_marked_request_and_preserves_history() {
        struct ByokResolver;
        fn descriptor(id: &str) -> ByokModel {
            let presets: serde_json::Value = serde_json::from_str(include_str!(
                "../../../packages/bridge-contracts/src/byok-presets.json"
            ))
            .unwrap();
            let mut model: ByokModel =
                serde_json::from_value(presets[0]["modelDescriptors"][0].clone()).unwrap();
            model.id = id.into();
            model.parameters.clear();
            model.reasoning = None;
            model.request_options = None;
            model
        }
        impl FrozenResolver for ByokResolver {
            fn resolve(&self, handle: &str, identity: &str) -> Result<FrozenRequest, ErrorCode> {
                let mut request = Resolver.resolve(handle, identity)?;
                request.destination.route = Route::Byok;
                request.destination.model = None;
                request.provider_id = Some("custom".into());
                request.model_ref = Some(ModelRef {
                    provider_id: "custom".into(),
                    model_id: "gpt-6.1-sol".into(),
                });
                request.protocol = Some(ProviderProtocol::Responses);
                request.byok_model = Some(descriptor("gpt-6.1-sol"));
                Ok(request)
            }
        }
        struct CompactSink(Sink);
        impl MetadataSink for CompactSink {
            fn prepare_compaction(
                &self,
                request: &mut FrozenRequest,
                _: &serde_json::Value,
            ) -> Result<(), ErrorCode> {
                request.model_ref.as_mut().unwrap().model_id = "cheap-tested".into();
                request.byok_model = Some(descriptor("cheap-tested"));
                Ok(())
            }
            fn admit(&self, request: &FrozenRequest) -> Result<(), ErrorCode> {
                self.0.admit(request)
            }
            fn record(
                &self,
                request: &FrozenRequest,
                outcome: RequestOutcome,
                counters: Option<Counters>,
                id: Option<&str>,
            ) -> Result<(), ErrorCode> {
                self.0.record(request, outcome, counters, id)
            }
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let transport = Arc::new(Transport {
            calls: Mutex::new(vec![]),
            chunks: vec![],
            pending: false,
            content_type: "application/json",
        });
        let sink = Arc::new(CompactSink(Sink::default()));
        let state = GatewayState::new(
            address,
            Arc::new(ByokResolver),
            Arc::new(Credentials),
            transport.clone(),
            sink,
            GatewayLimits::default(),
        )
        .unwrap();
        let task = tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });
        let frozen = Resolver
            .resolve(
                "synthetic-scoped-handle",
                "synthetic-authenticated-request-one",
            )
            .unwrap();
        let mut compact: serde_json::Value = serde_json::from_str(coding_body()).unwrap();
        compact["client_metadata"] = serde_json::json!({"x-codex-turn-metadata":serde_json::json!({"request_kind":"compaction","thread_id":frozen.context.thread_id.unwrap().0}).to_string()});
        compact["reasoning"] = serde_json::json!({"effort":"xhigh"});
        let mut auto_review: serde_json::Value = serde_json::from_str(coding_body()).unwrap();
        auto_review["model"] = serde_json::json!("codex-auto-review");
        for (identity, body) in [
            ("synthetic-authenticated-request-one", compact.clone()),
            (
                "synthetic-authenticated-request-two",
                serde_json::from_str(coding_body()).unwrap(),
            ),
            ("synthetic-authenticated-review-request", auto_review),
        ] {
            let reply = client()
                .post(format!("http://{address}/v1/responses"))
                .bearer_auth("synthetic-scoped-handle")
                .header("x-bridge-request-id", identity)
                .json(&body)
                .send()
                .await
                .unwrap();
            assert_eq!(reply.status(), 200, "{}", reply.text().await.unwrap());
        }
        let calls = transport.calls.lock().unwrap().clone();
        let summary: serde_json::Value = serde_json::from_slice(&calls[0]).unwrap();
        let next: serde_json::Value = serde_json::from_slice(&calls[1]).unwrap();
        let review: serde_json::Value = serde_json::from_slice(&calls[2]).unwrap();
        assert_eq!(summary["model"], "cheap-tested");
        assert_eq!(summary["input"], compact["input"]);
        assert!(summary.get("reasoning").is_none());
        assert_eq!(next["model"], "gpt-6.1-sol");
        assert_eq!(review["model"], "gpt-6.1-sol");
        assert_eq!(calls.len(), 3, "No hidden turn or replay");
        drop(calls);
        let mut unrelated: serde_json::Value = serde_json::from_str(coding_body()).unwrap();
        unrelated["model"] = serde_json::json!("unrelated-model");
        let normalized = client()
            .post(format!("http://{address}/v1/responses"))
            .bearer_auth("synthetic-scoped-handle")
            .header(
                "x-bridge-request-id",
                "synthetic-authenticated-invalid-request",
            )
            .json(&unrelated)
            .send()
            .await
            .unwrap();
        assert_eq!(normalized.status(), StatusCode::OK);
        let _ = normalized.bytes().await.unwrap();
        let calls = transport.calls.lock().unwrap().clone();
        assert_eq!(calls.len(), 4);
        let service: serde_json::Value = serde_json::from_slice(&calls[3]).unwrap();
        assert_eq!(service["model"], "gpt-6.1-sol");
        assert_eq!(service["input"], unrelated["input"]);
        drop(calls);
        task.abort();
    }

    #[test]
    fn compaction_marker_requires_the_authenticated_thread_and_canonical_metadata() {
        let request = Resolver
            .resolve(
                "synthetic-scoped-handle",
                "synthetic-authenticated-request-one",
            )
            .unwrap();
        let thread = request.context.thread_id.as_ref().unwrap().0.clone();
        let body = |kind: &str, id: &str| serde_json::json!({"client_metadata":{"thread_id": id, "x-codex-turn-metadata":serde_json::json!({"request_kind":kind,"thread_id":id,"compaction":{"implementation":"local"}}).to_string()}});
        assert_eq!(
            is_compaction(&body("compaction", &thread), &request.context),
            Ok(true)
        );
        assert_eq!(
            is_compaction(&body("turn", &thread), &request.context),
            Ok(false)
        );
        assert!(is_compaction(&body("compaction", "other-chat"), &request.context).is_err());
        assert_eq!(
            is_compaction(
                &serde_json::json!({"input":"Please compact this conversation"}),
                &request.context
            ),
            Ok(false)
        );
        assert_eq!(
            is_compaction(
                &serde_json::json!({"client_metadata":{"thread_id":thread}}),
                &request.context
            ),
            Ok(false)
        );
    }

    #[tokio::test]
    async fn provider_error_keeps_bounded_reason_and_redacts_credentials() {
        let response = provider_rejection(400, br#"{"error":{"code":"context_length_exceeded","message":"Too much context; synthetic-secret"}}"#, b"synthetic-secret");
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let body = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["error"]["provider_code"], "context_length_exceeded");
        assert_eq!(value["error"]["provider_status"], 400);
        assert!(
            value["error"]["message"]
                .as_str()
                .unwrap()
                .contains("Too much context")
        );
        assert!(!String::from_utf8_lossy(&body).contains("synthetic-secret"));
    }

    fn client() -> reqwest::Client {
        reqwest::Client::builder().no_proxy().build().unwrap()
    }
    #[tokio::test]
    async fn reconnect_resumes_local_http_requests_without_replaying_a_paused_request() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let transport = Arc::new(Transport {
            calls: Mutex::new(vec![]),
            chunks: vec![Ok(Bytes::from_static(b"{\"status\":\"completed\"}"))],
            pending: false,
            content_type: "application/json",
        });
        let sink = Arc::new(Sink::default());
        let state = GatewayState::new(
            address,
            Arc::new(Resolver),
            Arc::new(Credentials),
            transport.clone(),
            sink.clone(),
            GatewayLimits::default(),
        )
        .unwrap();
        state.stop_admission();
        let server_state = state.clone();
        let server = tokio::spawn(async move {
            axum::serve(listener, router(server_state)).await.unwrap();
        });
        for (identity, expected_status) in [
            ("synthetic-authenticated-request-one", 503),
            ("synthetic-authenticated-request-two", 200),
        ] {
            let response = client()
                .post(format!("http://{address}/v1/responses"))
                .bearer_auth("synthetic-scoped-handle")
                .header("x-bridge-request-id", identity)
                .header("content-type", "application/json")
                .body(coding_body())
                .send()
                .await
                .unwrap();
            assert_eq!(response.status().as_u16(), expected_status);
            let body = response.text().await.unwrap();
            if expected_status == 503 {
                assert!(body.contains("SHUTTING_DOWN"));
                assert!(transport.calls.lock().unwrap().is_empty());
                assert!(sink.admitted.lock().unwrap().is_empty());
                state.resume_admission();
            } else {
                assert!(body.contains("completed"));
            }
        }
        assert_eq!(transport.calls.lock().unwrap().len(), 1);
        assert_eq!(sink.admitted.lock().unwrap().len(), 1);
        server.abort();
    }
    fn coding_body() -> &'static str {
        r#"{"model":"gpt-6.1-sol","stream":true,"input":[{"type":"function_call_output","call_id":"tool-pair","output":"synthetic"}],"phase":"commentary","instructions":"Synthetic system rules and AGENTS instructions","tools":[{"type":"function","name":"shell","parameters":{"type":"object"}}]}"#
    }
    fn large_coding_body() -> String {
        let mut value: serde_json::Value = serde_json::from_str(coding_body()).unwrap();
        value["input"][0]["output"] = serde_json::json!("synthetic-history-".repeat(200_000));
        serde_json::to_string(&value).unwrap()
    }
    struct ModelResolver {
        model: ModelId,
        effort: ReasoningEffort,
        parameters: std::collections::BTreeMap<String, String>,
    }
    impl FrozenResolver for ModelResolver {
        fn resolve(&self, handle: &str, identity: &str) -> Result<FrozenRequest, ErrorCode> {
            let mut frozen = Resolver.resolve(handle, identity)?;
            frozen.destination.model = Some(self.model.clone());
            frozen.destination.reasoning_effort = Some(self.effort);
            frozen.destination.model_parameters = self.parameters.clone();
            Ok(frozen)
        }
    }
    #[tokio::test]
    async fn large_deepseek_history_uses_only_supported_active_settings() {
        for effort in [
            ReasoningEffort::None,
            ReasoningEffort::High,
            ReasoningEffort::Max,
        ] {
            let parameters = std::collections::BTreeMap::from([
                ("temperature".into(), "0.7".into()),
                ("top_p".into(), "0.98".into()),
                ("top_logprobs".into(), "5".into()),
                ("max_output_tokens".into(), "393216".into()),
                ("text.format.type".into(), "json_schema".into()),
                ("text.format.name".into(), "result".into()),
                (
                    "text.format.schema".into(),
                    r#"{"type":"object","properties":{"ok":{"type":"boolean"}}}"#.into(),
                ),
                ("tool_choice".into(), "function".into()),
                ("tool_choice.name".into(), "shell".into()),
                ("input_image.detail".into(), "low".into()),
                ("user".into(), "synthetic_test".into()),
            ]);
            let (addr, transport, _, task) = start_with_resolver(
                vec![Ok(Bytes::from_static(b"{\"status\":\"completed\"}"))],
                false,
                "application/json",
                GatewayLimits::default(),
                Arc::new(ModelResolver {
                    model: ModelId::DeepseekFlash,
                    effort,
                    parameters,
                }),
            )
            .await;
            let mut original: serde_json::Value =
                serde_json::from_str(&large_coding_body()).unwrap();
            original["model"] = serde_json::json!("deepseek-flash");
            original["input"].as_array_mut().unwrap().push(serde_json::json!({"role":"user","content":[{"type":"input_image","image_url":"data:image/png;base64,c3ludGhldGlj"},{"type":"input_image","file_id":"file-api-synthetic"}]}));
            let response = client()
                .post(format!("http://{addr}/v1/responses"))
                .bearer_auth("synthetic-scoped-handle")
                .header("x-bridge-request-id", "synthetic-authenticated-request-one")
                .json(&original)
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), 200);
            response.bytes().await.unwrap();
            let calls = transport.calls.lock().unwrap();
            assert_eq!(calls.len(), 1);
            let forwarded: serde_json::Value = serde_json::from_slice(&calls[0]).unwrap();
            assert_eq!(
                forwarded["reasoning"]["effort"],
                serde_json::to_value(effort).unwrap()
            );
            assert!(forwarded["reasoning"].get("mode").is_none());
            assert!(forwarded["text"].get("verbosity").is_none());
            assert_eq!(
                forwarded.get("temperature").is_some(),
                effort == ReasoningEffort::None
            );
            assert_eq!(
                forwarded.get("top_p").is_some(),
                effort != ReasoningEffort::None
            );
            assert_eq!(forwarded["top_logprobs"], 5);
            assert_eq!(forwarded["max_output_tokens"], 393216);
            assert_eq!(forwarded["user"], "synthetic_test");
            assert_eq!(
                forwarded["tool_choice"],
                serde_json::json!({"type":"function","name":"shell"})
            );
            assert_eq!(forwarded["text"]["format"]["type"], "json_schema");
            assert_eq!(forwarded["text"]["format"]["name"], "result");
            assert_eq!(
                forwarded["text"]["format"]["schema"]["properties"]["ok"]["type"],
                "boolean"
            );
            original["input"][1]["content"][0]["detail"] = serde_json::json!("low");
            for key in ["input", "instructions", "tools", "phase"] {
                assert_eq!(
                    forwarded[key], original[key],
                    "preserve context and tool identity"
                );
            }
            task.abort();
        }
    }
    #[tokio::test]
    async fn large_openai_history_keeps_files_tools_and_image_data_with_overrides() {
        for model in [ModelId::Sol, ModelId::Astra] {
            let (addr, transport, _, task) = start_with_resolver(
                vec![Ok(Bytes::from_static(b"{\"status\":\"completed\"}"))],
                false,
                "application/json",
                GatewayLimits::default(),
                Arc::new(ModelResolver {
                    model: model.clone(),
                    effort: ReasoningEffort::High,
                    parameters: std::collections::BTreeMap::from([(
                        "input_image.detail".into(),
                        "original".into(),
                    )]),
                }),
            )
            .await;
            let mut original: serde_json::Value =
                serde_json::from_str(&large_coding_body()).unwrap();
            original["model"] = serde_json::to_value(model).unwrap();
            original["input"].as_array_mut().unwrap().push(serde_json::json!({"role":"user","content":[{"type":"input_image","image_url":"data:image/png;base64,c3ludGhldGlj"},{"type":"input_image","file_id":"file-synthetic"},{"type":"input_file","filename":"synthetic.txt","file_data":"data:text/plain;base64,c3ludGhldGlj"}]}));
            let response = client()
                .post(format!("http://{addr}/v1/responses"))
                .bearer_auth("synthetic-scoped-handle")
                .header("x-bridge-request-id", "synthetic-authenticated-request-one")
                .json(&original)
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), 200);
            response.bytes().await.unwrap();
            let calls = transport.calls.lock().unwrap();
            assert_eq!(calls.len(), 1);
            let forwarded: serde_json::Value = serde_json::from_slice(&calls[0]).unwrap();
            assert_eq!(forwarded["reasoning"]["mode"], "standard");
            original["input"][1]["content"][0]["detail"] = serde_json::json!("original");
            original["input"][1]["content"][1]["detail"] = serde_json::json!("original");
            for key in ["input", "instructions", "tools", "phase"] {
                assert_eq!(forwarded[key], original[key]);
            }
            task.abort();
        }
    }
    #[tokio::test]
    async fn saved_history_above_old_and_framework_limits_reaches_transport_intact() {
        let body = large_coding_body();
        assert!(body.len() > 2 * 1024 * 1024);
        for chunked in [false, true] {
            let (addr, transport, sink, task) = start(
                vec![Ok(Bytes::from_static(b"{\"status\":\"completed\"}"))],
                false,
                "application/json",
            )
            .await;
            let outgoing = if chunked {
                let chunks: Vec<Result<Bytes, std::io::Error>> = body
                    .as_bytes()
                    .chunks(64 * 1024)
                    .map(|chunk| Ok(Bytes::copy_from_slice(chunk)))
                    .collect();
                reqwest::Body::wrap_stream(futures_util::stream::iter(chunks))
            } else {
                reqwest::Body::from(body.clone())
            };
            let response = client()
                .post(format!("http://{addr}/v1/responses"))
                .bearer_auth("synthetic-scoped-handle")
                .header("x-bridge-request-id", "synthetic-authenticated-request-one")
                .header("content-type", "application/json")
                .body(outgoing)
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), 200);
            response.bytes().await.unwrap();
            let calls = transport.calls.lock().unwrap();
            assert_eq!(calls.len(), 1);
            assert_eq!(calls[0].as_ref(), body.as_bytes());
            assert_eq!(sink.admitted.lock().unwrap().len(), 1);
            task.abort();
        }
    }
    #[tokio::test]
    async fn request_byte_boundary_rejects_before_provider_without_admission() {
        let limit = 1024;
        for size in [limit - 1, limit, limit + 1] {
            for chunked in [false, true] {
                let (addr, transport, sink, task) = start_with_limits(
                    vec![Ok(Bytes::from_static(b"{\"status\":\"completed\"}"))],
                    false,
                    "application/json",
                    GatewayLimits {
                        body_bytes: limit,
                        ..Default::default()
                    },
                )
                .await;
                let body = format!(
                    "{}{}",
                    coding_body(),
                    " ".repeat(size - coding_body().len())
                );
                let outgoing = if chunked {
                    reqwest::Body::wrap_stream(futures_util::stream::iter([
                        Ok::<_, std::io::Error>(body),
                    ]))
                } else {
                    reqwest::Body::from(body)
                };
                let response = client()
                    .post(format!("http://{addr}/v1/responses"))
                    .bearer_auth("synthetic-scoped-handle")
                    .header("x-bridge-request-id", "synthetic-authenticated-request-one")
                    .header("content-type", "application/json")
                    .body(outgoing)
                    .send()
                    .await
                    .unwrap();
                let oversized = size > limit;
                assert_eq!(
                    response.status().as_u16(),
                    if oversized { 413 } else { 200 }
                );
                let value: serde_json::Value = response.json().await.unwrap();
                if oversized {
                    assert_eq!(value["error"]["code"], "PAYLOAD_TOO_LARGE");
                    assert_eq!(value["error"]["limit_bytes"], limit);
                    assert!(
                        value["error"]["message"]
                            .as_str()
                            .unwrap()
                            .contains("provider was not contacted")
                    );
                }
                let expected_calls = usize::from(!oversized);
                assert_eq!(transport.calls.lock().unwrap().len(), expected_calls);
                assert_eq!(sink.admitted.lock().unwrap().len(), expected_calls);
                assert_eq!(sink.events.lock().unwrap().is_empty(), oversized);
                task.abort();
            }
        }
    }
    struct DelayedHeaders {
        calls: std::sync::atomic::AtomicUsize,
    }
    struct HeldHeaders;
    impl ResponsesTransport for HeldHeaders {
        fn send(
            &self,
            _: Bytes,
            _: Secret,
            _: CredentialRef,
        ) -> Pin<Box<dyn Future<Output = Result<UpstreamResponse, UpstreamError>> + Send + '_>>
        {
            Box::pin(futures_util::future::pending())
        }
    }
    #[tokio::test]
    async fn route_stop_cancels_headers_and_stream_without_touching_another_chat() {
        for before_headers in [true, false] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let sink = Arc::new(Sink::default());
            let transport: Arc<dyn ResponsesTransport> = if before_headers {
                Arc::new(HeldHeaders)
            } else {
                Arc::new(Transport {
                    calls: Mutex::new(vec![]),
                    chunks: vec![Ok(Bytes::from_static(
                        b"data: {\"type\":\"response.created\"}\n\n",
                    ))],
                    pending: true,
                    content_type: "text/event-stream",
                })
            };
            let state = GatewayState::new(
                addr,
                Arc::new(Resolver),
                Arc::new(Credentials),
                transport,
                sink.clone(),
                GatewayLimits::default(),
            )
            .unwrap();
            let serving = state.clone();
            let server = tokio::spawn(async move {
                axum::serve(listener, router(serving)).await.unwrap();
            });
            let mut request = Some(tokio::spawn(async move {
                client()
                    .post(format!("http://{addr}/v1/responses"))
                    .bearer_auth("synthetic-scoped-handle")
                    .header("x-bridge-request-id", "synthetic-authenticated-request-one")
                    .header("content-type", "application/json")
                    .body(coding_body())
                    .send()
                    .await
                    .unwrap()
            }));
            tokio::time::timeout(Duration::from_secs(2), async {
                while sink.events.lock().unwrap().is_empty() {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .unwrap();
            let context = Resolver
                .resolve(
                    "synthetic-scoped-handle",
                    "synthetic-authenticated-request-one",
                )
                .unwrap()
                .context;
            let mut other = context.clone();
            other.thread_id = Some(ThreadId("another-chat".into()));
            let (_other_request, other_cancellation) = state.register_request(&other).unwrap();
            let mut stream = if before_headers {
                None
            } else {
                Some(request.take().unwrap().await.unwrap().bytes_stream())
            };
            if let Some(stream) = &mut stream {
                assert!(stream.next().await.unwrap().is_ok());
            }
            let recovery_pause = state.pause_thread(&context).unwrap();
            assert!(state.register_request(&context).is_err());
            {
                let scopes = state.scopes.lock().unwrap();
                assert!(
                    scopes
                        .active
                        .values()
                        .filter(|(scope, _)| same_thread(scope, &context))
                        .all(|(_, tx)| !*tx.borrow())
                );
            }
            let pause = state.interrupt_thread(&context).unwrap();
            drop(recovery_pause);
            assert!(!*other_cancellation.borrow());
            assert!(state.register_request(&context).is_err());
            if before_headers {
                let response =
                    tokio::time::timeout(Duration::from_secs(2), request.take().unwrap())
                        .await
                        .unwrap()
                        .unwrap();
                assert_eq!(response.status().as_u16(), 409);
                assert!(response.text().await.unwrap().contains("TURN_INTERRUPTED"));
            } else {
                let stream = stream.as_mut().unwrap();
                let next = tokio::time::timeout(Duration::from_secs(2), stream.next())
                    .await
                    .unwrap();
                assert!(next.is_none_or(|chunk| chunk.is_err()));
            }
            tokio::time::timeout(Duration::from_secs(2), async {
                while pause.in_flight() != 0 {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .unwrap();
            assert!(
                sink.events
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|(outcome, _)| *outcome == RequestOutcome::Unknown)
            );
            assert_eq!(sink.admitted.lock().unwrap().len(), 1);
            drop(pause);
            assert!(state.register_request(&context).is_ok());
            server.abort();
        }
    }
    impl ResponsesTransport for DelayedHeaders {
        fn send(
            &self,
            _: Bytes,
            _: Secret,
            _: CredentialRef,
        ) -> Pin<Box<dyn Future<Output = Result<UpstreamResponse, UpstreamError>> + Send + '_>>
        {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(80)).await;
                Ok(UpstreamResponse {
                    status: 200,
                    content_type: Some("application/json".into()),
                    request_id: None,
                    body: Box::pin(futures_util::stream::iter([Ok(Bytes::from_static(
                        b"{\"status\":\"completed\"}",
                    ))])),
                })
            })
        }
    }
    #[tokio::test]
    async fn response_headers_have_their_own_deadline_and_timeout_never_replays() {
        assert!(GatewayLimits::default().response_headers > Duration::from_secs(15));
        for (headers_ms, expected) in [(300, 200), (10, 504)] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let transport = Arc::new(DelayedHeaders {
                calls: std::sync::atomic::AtomicUsize::new(0),
            });
            let sink = Arc::new(Sink::default());
            let state = GatewayState::new(
                addr,
                Arc::new(Resolver),
                Arc::new(Credentials),
                transport.clone(),
                sink.clone(),
                GatewayLimits {
                    response_headers: Duration::from_millis(headers_ms),
                    ..Default::default()
                },
            )
            .unwrap();
            let task =
                tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });
            let response = client()
                .post(format!("http://{addr}/v1/responses"))
                .bearer_auth("synthetic-scoped-handle")
                .header("x-bridge-request-id", "synthetic-authenticated-request-one")
                .header("content-type", "application/json")
                .body(coding_body())
                .send()
                .await
                .unwrap();
            assert_eq!(response.status().as_u16(), expected);
            let body = response.text().await.unwrap();
            if expected == 504 {
                assert!(body.contains("UPSTREAM_RESPONSE_TIMEOUT"));
                assert!(body.contains("not replayed"));
            }
            assert_eq!(transport.calls.load(Ordering::SeqCst), 1);
            assert!(
                sink.events
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|(outcome, _)| *outcome
                        == if expected == 200 {
                            RequestOutcome::CompletionObserved
                        } else {
                            RequestOutcome::Unknown
                        })
            );
            task.abort();
        }
    }
    #[tokio::test]
    async fn terminal_event_persists_usage_before_client_disconnect_without_upstream_eof() {
        let sse = b"data: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\",\"usage\":{\"input_tokens\":12,\"output_tokens\":3}}}\n\n";
        let (addr, _, sink, task) = start(
            vec![Ok(Bytes::copy_from_slice(sse))],
            true,
            "text/event-stream",
        )
        .await;
        let mut response = client()
            .post(format!("http://{addr}/v1/responses"))
            .bearer_auth("synthetic-scoped-handle")
            .header("x-bridge-request-id", "synthetic-authenticated-request-one")
            .header("content-type", "application/json")
            .body(coding_body())
            .send()
            .await
            .unwrap();
        assert_eq!(response.chunk().await.unwrap().unwrap(), sse.as_slice());
        drop(response); // Desktop stops reading on response.completed.
        tokio::time::sleep(Duration::from_millis(20)).await;
        let events = sink.events.lock().unwrap();
        let terminal = events
            .iter()
            .filter(|(outcome, _)| *outcome != RequestOutcome::Running)
            .collect::<Vec<_>>();
        assert_eq!(terminal.len(), 1);
        assert_eq!(terminal[0].0, RequestOutcome::CompletionObserved);
        assert_eq!(terminal[0].1.as_ref().unwrap().input, Some(12));
        assert_eq!(terminal[0].1.as_ref().unwrap().output, Some(3));
        task.abort();
    }
    #[tokio::test]
    async fn real_ingress_preserves_fragmented_sse_tool_body_and_scoped_auth() {
        let sse=b"event: response.completed\ndata: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\",\"usage\":{\"input_tokens\":12,\"output_tokens\":3,\"input_tokens_details\":{\"cached_tokens\":2},\"output_tokens_details\":{\"reasoning_tokens\":1}}}}\n\n";
        let (addr, transport, sink, task) = start(
            vec![
                Ok(Bytes::copy_from_slice(&sse[..17])),
                Ok(Bytes::copy_from_slice(&sse[17..])),
            ],
            false,
            "text/event-stream",
        )
        .await;
        let response = client()
            .post(format!("http://{addr}/v1/responses"))
            .bearer_auth("synthetic-scoped-handle")
            .header("x-bridge-request-id", "synthetic-authenticated-request-one")
            .header("content-type", "application/json")
            .body(coding_body())
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(response.bytes().await.unwrap(), sse.as_slice());
        assert_eq!(transport.calls.lock().unwrap()[0], coding_body());
        {
            let events = sink.events.lock().unwrap();
            assert_eq!(events.last().unwrap().0, RequestOutcome::CompletionObserved);
            assert_eq!(events.last().unwrap().1.as_ref().unwrap().input, Some(12));
        }
        let duplicate = client()
            .post(format!("http://{addr}/v1/responses"))
            .bearer_auth("synthetic-scoped-handle")
            .header("x-bridge-request-id", "synthetic-authenticated-request-one")
            .header("content-type", "application/json")
            .body(coding_body())
            .send()
            .await
            .unwrap();
        assert_eq!(duplicate.status(), 409);
        assert_eq!(transport.calls.lock().unwrap().len(), 1);
        task.abort();
    }
    #[tokio::test]
    async fn malicious_host_origin_native_auth_and_model_never_forward() {
        let (addr, transport, _, task) = start(vec![], false, "application/json").await;
        let url = format!("http://{addr}/v1/responses");
        for (header, value) in [
            ("host", "attacker.invalid"),
            ("origin", "https://attacker.invalid"),
            ("authorization", "Bearer native-oauth-fixture"),
        ] {
            let response = client()
                .post(&url)
                .bearer_auth("synthetic-scoped-handle")
                .header("x-bridge-request-id", "synthetic-authenticated-request-one")
                .header("content-type", "application/json")
                .header(header, value)
                .body(coding_body())
                .send()
                .await
                .unwrap();
            assert!(!response.status().is_success());
        }
        let response = client()
            .post(&url)
            .bearer_auth("synthetic-scoped-handle")
            .header("x-bridge-request-id", "synthetic-authenticated-request-one")
            .header("content-type", "application/json")
            .body(r#"{"model":"native-codex-model"}"#)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let forwarded: serde_json::Value =
            serde_json::from_slice(&transport.calls.lock().unwrap()[0]).unwrap();
        assert_eq!(forwarded["model"], "gpt-6.1-sol");
        let response = client()
            .post(format!("http://{addr}/restore"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 404);
        task.abort();
    }
    #[tokio::test]
    async fn downstream_disconnect_records_unknown_without_retry() {
        let (addr, transport, sink, task) = start(
            vec![Ok(Bytes::from_static(
                b"data: {\"type\":\"response.output_text.delta\",\"delta\":\"partial\"}\n\n",
            ))],
            true,
            "text/event-stream",
        )
        .await;
        let mut response = client()
            .post(format!("http://{addr}/v1/responses"))
            .bearer_auth("synthetic-scoped-handle")
            .header("x-bridge-request-id", "synthetic-authenticated-request-one")
            .header("content-type", "application/json")
            .body(coding_body())
            .send()
            .await
            .unwrap();
        assert!(response.chunk().await.unwrap().is_some());
        drop(response);
        tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                if sink
                    .events
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|e| e.0 == RequestOutcome::Unknown)
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(transport.calls.lock().unwrap().len(), 1);
        task.abort();
    }
    #[test]
    fn partial_usage_preserves_cache_and_replaces_cumulative_totals_without_summing() {
        let mut observer = UsageObserver::new(true, 4096);
        observer.observe(r#"{"type":"response.in_progress","response":{"usage":{"input_tokens":1000,"output_tokens":1,"input_tokens_details":{"cached_tokens":900},"cache_creation_input_tokens":50}}}"#);
        observer.observe(r#"{"type":"response.completed","response":{"status":"completed","usage":{"input_tokens":1000,"output_tokens":20}}}"#);
        assert!(observer.completed);
        let c = observer.counters.as_ref().unwrap();
        assert_eq!(c.input, Some(1000));
        assert_eq!(c.output, Some(20));
        assert_eq!(c.cached_input, Some(900));
        assert_eq!(c.cache_creation, Some(50));
        observer.observe(r#"{"usage":{"input_tokens_details":{"cached_tokens":0},"cache_creation_input_tokens":0}}"#);
        let c = observer.counters.as_ref().unwrap();
        assert_eq!(c.cached_input, Some(0));
        assert_eq!(c.cache_creation, Some(0));
        assert_eq!(c.output, Some(20));
    }
    #[test]
    fn parser_handles_crlf_fragmentation_missing_usage_and_malformed_events() {
        let mut observer = UsageObserver::new(true, 1024);
        for byte in b"data: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\"}}\r\n\r\n" {observer.feed(&[*byte]);}
        assert!(observer.completed);
        assert!(observer.counters.is_none());
        let mut malformed = UsageObserver::new(true, 16);
        malformed.feed(b"data: not valid json oversized");
        assert!(malformed.disabled);
        assert!(!malformed.completed);
    }
    #[tokio::test]
    async fn distinct_authenticated_request_ids_allow_multiple_turn_requests() {
        let data = Bytes::from_static(
            b"{\"status\":\"completed\",\"usage\":{\"input_tokens\":1,\"output_tokens\":1}}",
        );
        let (addr, transport, _, task) = start(vec![Ok(data)], false, "application/json").await;
        for identity in [
            "synthetic-authenticated-request-one",
            "synthetic-authenticated-request-two",
        ] {
            let response = client()
                .post(format!("http://{addr}/v1/responses"))
                .bearer_auth("synthetic-scoped-handle")
                .header("x-bridge-request-id", identity)
                .header("content-type", "application/json")
                .body(coding_body())
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), 200);
            response.bytes().await.unwrap();
        }
        assert_eq!(transport.calls.lock().unwrap().len(), 2);
        task.abort();
    }
    #[tokio::test]
    async fn scoped_desktop_ingress_needs_no_invented_request_header() {
        use crate::scoped::*;
        let resolver = Arc::new(ThreadScopedResolver::default());
        let frozen = Resolver
            .resolve(
                "synthetic-scoped-handle",
                "synthetic-authenticated-request-one",
            )
            .unwrap();
        let issued = resolver
            .issue(
                ThreadBinding {
                    byok_model: None,
                    managed: None,
                    context: frozen.context,
                    revision: frozen.revision,
                    model: ModelId::Sol,
                    model_parameters: std::collections::BTreeMap::from([
                        ("reasoning.mode".into(), "pro".into()),
                        ("text.verbosity".into(), "low".into()),
                        ("max_output_tokens".into(), "64000".into()),
                    ]),
                    reasoning_effort: Some(ReasoningEffort::Max),
                    credential_ref: CredentialRef("managed-development".into()),
                    price_snapshot: None,
                    provider_id: None,
                    model_ref: None,
                    protocol: None,
                    endpoint_identity: None,
                    auth_style: None,
                    response_headers_timeout_secs: 180,
                },
                &DeveloperProbeTransport {
                    exact_build: "source-pinned-fixture".into(),
                    explicitly_authorized: true,
                    request_max_retries: 0,
                    stream_max_retries: 0,
                    supports_websockets: false,
                },
            )
            .unwrap();
        struct ScopedCredentials;
        impl CredentialSource for ScopedCredentials {
            fn get(&self, reference: &CredentialRef) -> Result<Secret, ErrorCode> {
                assert_eq!(reference.0, "managed-development");
                Ok(Secret::new(b"synthetic-upstream-key".to_vec()).unwrap())
            }
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let transport = Arc::new(Transport {
            calls: Mutex::new(vec![]),
            chunks: vec![Ok(Bytes::from_static(b"{\"status\":\"completed\"}"))],
            pending: false,
            content_type: "application/json",
        });
        let sink = Arc::new(Sink::default());
        let state = GatewayState::new(
            addr,
            resolver,
            Arc::new(ScopedCredentials),
            transport.clone(),
            sink.clone(),
            GatewayLimits::default(),
        )
        .unwrap();
        let task = tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });
        for _ in 0..2 {
            let response = client()
                .post(format!("http://{addr}/v1/responses"))
                .bearer_auth(std::str::from_utf8(issued.bearer.expose()).unwrap())
                .header("content-type", "application/json")
                .header("x-client-request-id", "untrusted-thread-hint")
                .body(coding_body())
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), 200);
            response.bytes().await.unwrap();
        }
        for body in transport.calls.lock().unwrap().iter() {
            let forwarded: serde_json::Value = serde_json::from_slice(body).unwrap();
            assert_eq!(forwarded["reasoning"]["effort"], "max");
            assert_eq!(forwarded["reasoning"]["mode"], "pro");
            assert_eq!(forwarded["text"]["verbosity"], "low");
            assert_eq!(forwarded["max_output_tokens"], 64000);
            assert!(forwarded.get("temperature").is_none());
            assert_eq!(forwarded["input"][0]["call_id"], "tool-pair");
            assert_eq!(forwarded["phase"], "commentary");
            assert_eq!(forwarded["model"], "gpt-6.1-sol");
            let original: serde_json::Value = serde_json::from_str(coding_body()).unwrap();
            for key in ["input", "instructions", "tools"] {
                assert_eq!(
                    forwarded[key], original[key],
                    "Bridge must not duplicate or append prompt context"
                );
            }
        }
        assert_eq!(transport.calls.lock().unwrap().len(), 2);
        assert_eq!(sink.admitted.lock().unwrap().len(), 2);
        task.abort();
    }
    #[test]
    fn durable_admission_survives_restart_and_never_claims_settled_delivery() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("bridge.db");
        let request = Resolver
            .resolve(
                "synthetic-scoped-handle",
                "synthetic-authenticated-request-one",
            )
            .unwrap();
        {
            let sink = SqliteMetadataSink::new(bridge_storage::Store::open(&path).unwrap());
            sink.admit(&request).unwrap();
            sink.record(
                &request,
                RequestOutcome::CompletionObserved,
                Some(Counters {
                    cache_creation: None,
                    cache_creation_5m: None,
                    cache_creation_1h: None,
                    service_tier: None,
                    input: Some(10),
                    output: Some(2),
                    ..Default::default()
                }),
                Some("upstream-one"),
            )
            .unwrap();
        }
        let store = bridge_storage::Store::open(&path).unwrap();
        let record = store
            .metadata("attempt", &request.request_id.0)
            .unwrap()
            .unwrap();
        assert_eq!(record["lifecycle"], "completion_observed_delivery_unknown");
        assert_eq!(record["route_revision"], 3);
        assert_eq!(record["counters"]["authority"], "direct_estimate");
        assert_eq!(record["counters"]["cost"], serde_json::Value::Null);
        let sink = SqliteMetadataSink::new(store);
        assert_eq!(sink.admit(&request), Err(ErrorCode::OperationIndeterminate));
    }
}
