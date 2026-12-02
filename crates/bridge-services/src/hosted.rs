//! Core management transport. Never accepts an inference URL or native OAuth.
use futures_util::StreamExt;
use reqwest::{Client, Method};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::time::Duration;
use url::Url;

/// Production Shtabium Core. Environment variables may override this for
/// development or staging, but the shipped production binary must work when
/// launched from Explorer without a shell configuration.
const DEFAULT_CORE_ORIGIN: &str = "https://core.shtabium.com";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackendMode {
    Hosted,
    Demo,
}
impl BackendMode {
    pub fn configured() -> Result<Self, String> {
        match std::env::var("SHTABIUM_BRIDGE_MODE").as_deref() {
            Ok("demo") => Ok(Self::Demo),
            Ok("hosted") => Ok(Self::Hosted),
            Err(std::env::VarError::NotPresent) => Ok(
                if std::env::args().any(|arg| arg == "--development-commerce") {
                    Self::Demo
                } else {
                    Self::Hosted
                },
            ),
            _ => Err("SHTABIUM_BRIDGE_MODE must be hosted or demo".into()),
        }
    }
}

pub struct CoreClient {
    origin: Url,
    client: Client,
    widget_guest: Option<String>,
}
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomerIdentity {
    pub issuer: String,
    pub subject: String,
}
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomerView {
    pub id: String,
    pub state: String,
    pub identity: CustomerIdentity,
}
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OperationReceipt {
    pub operation_id: String,
    pub state: String,
    pub location: String,
}
#[derive(Debug)]
pub(crate) struct CoreFailure {
    pub message: String,
    pub code: Option<String>,
    pub rejection: Option<String>,
    pub status: Option<u16>,
}
impl From<&str> for CoreFailure {
    fn from(value: &str) -> Self {
        Self {
            message: value.into(),
            code: None,
            rejection: None,
            status: None,
        }
    }
}
impl From<String> for CoreFailure {
    fn from(value: String) -> Self {
        Self {
            message: value,
            code: None,
            rejection: None,
            status: None,
        }
    }
}
impl CoreClient {
    pub fn configured() -> Result<Self, String> {
        Self::new(
            &std::env::var("SHTABIUM_CORE_ORIGIN").unwrap_or_else(|_| DEFAULT_CORE_ORIGIN.into()),
        )
    }
    pub fn new(origin: &str) -> Result<Self, String> {
        let origin = Url::parse(origin).map_err(|_| "Invalid Core origin")?;
        let loopback = matches!(origin.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if !(origin.scheme() == "https" || origin.scheme() == "http" && loopback)
            || !origin.username().is_empty()
            || origin.password().is_some()
            || origin.query().is_some()
            || origin.fragment().is_some()
            || origin.path() != "/"
        {
            return Err("Core origin requires HTTPS (HTTP is allowed only on loopback)".into());
        }
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|_| "Core transport unavailable")?;
        Ok(Self {
            origin,
            client,
            widget_guest: None,
        })
    }
    pub fn with_widget_guest(mut self, token: String) -> Self {
        self.widget_guest = Some(token);
        self
    }
    fn authorize(
        &self,
        request: reqwest::RequestBuilder,
        path: &str,
        token: Option<&str>,
    ) -> reqwest::RequestBuilder {
        if let Some(guest) = self
            .widget_guest
            .as_ref()
            .filter(|_| path.starts_with("/v1/support/widget/"))
        {
            request.header("X-Support-Guest", guest)
        } else if let Some(token) = token {
            request.bearer_auth(token)
        } else {
            request
        }
    }
    /// Authenticated content-free wakeups; credentials never enter renderer state.
    pub async fn events(
        &self,
        token: &str,
        after: Option<&str>,
        changed: impl FnMut(String),
        active: impl Fn() -> bool,
    ) -> Result<(), String> {
        if after.is_some_and(|value| !crate::events::valid_cursor(value)) {
            return Err("Invalid Core event cursor".into());
        }
        let mut request = self
            .client
            .get(
                self.origin
                    .join("/v1/events")
                    .map_err(|_| "Invalid Core event path")?,
            )
            .bearer_auth(token)
            .header(reqwest::header::ACCEPT, "text/event-stream")
            .timeout(Duration::from_secs(310));
        if let Some(cursor) = after {
            request = request.header("Last-Event-ID", cursor);
        }
        let response = tokio::time::timeout(Duration::from_secs(10), request.send())
            .await
            .map_err(|_| "Core event connection timed out")?
            .map_err(|_| "Core event connection failed")?;
        crate::events::consume(response, changed, active).await
    }
    pub(crate) async fn request<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        operation_id: Option<&str>,
        body: Option<&serde_json::Value>,
        token: Option<&str>,
    ) -> Result<T, String> {
        self.request_outcome(method, path, operation_id, body, token)
            .await
            .map_err(|failure| failure.message)
    }
    pub(crate) async fn request_outcome<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        operation_id: Option<&str>,
        body: Option<&serde_json::Value>,
        token: Option<&str>,
    ) -> Result<T, CoreFailure> {
        let url = self.origin.join(path).map_err(|_| "Invalid Core path")?;
        if url.origin() != self.origin.origin() || !path.starts_with("/v1/") {
            return Err("Core path is outside the configured service".into());
        }
        let mut request = self.authorize(self.client.request(method.clone(), url), path, token);
        if let Some(key) = operation_id {
            if !(16..=128).contains(&key.len())
                || !key
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_:".contains(&b))
            {
                return Err("Invalid stable operation ID".into());
            }
            request = request.header("Idempotency-Key", key);
        }
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request.send().await.map_err(|error| {
            let origin = self.origin.host_str().unwrap_or("configured Core origin");
            format!(
                "Core at {origin} could not be reached for {method} {path}: {error}. Check Core DNS/service availability, then retry the original operation"
            )
        })?;
        let status = response.status();
        let mut bytes = Vec::new();
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk =
                chunk.map_err(|_| "Core response was interrupted; retry the same request")?;
            if bytes.len() + chunk.len() > 1024 * 1024 {
                return Err("Core response exceeded its size limit".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        if !status.is_success() {
            let value = serde_json::from_slice::<serde_json::Value>(&bytes).ok();
            let code = value
                .as_ref()
                .and_then(|v| v.get("error"))
                .and_then(|v| v.get("code"))
                .and_then(|v| v.as_str());
            // These errors are explicit transaction/validation refusals. Transport failures,
            // auth failures and semantic/idempotency conflicts never prove non-submission.
            let rejection = match (status.as_u16(), code) {
                (
                    400,
                    Some(
                        "invalid_request"
                        | "invalid_evm_address"
                        | "invalid_evm_checksum"
                        | "amount_out_of_bounds"
                        | "withdrawal_asset_conflict",
                    ),
                )
                | (403, Some("fresh_authentication_required"))
                | (
                    409,
                    Some(
                        "revision_conflict"
                        | "insufficient_referral_funds"
                        | "transfer_cannot_cancel"
                        | "withdrawal_cannot_cancel"
                        | "reservation_conflict"
                        | "verified_email_required"
                        | "payment_method_unavailable",
                    ),
                ) => code.map(str::to_owned),
                _ => None,
            };
            let message = match code {
                Some("application_unavailable") => {
                    "Shtabium access is not enabled in Core yet. Try again after Bridge access is enabled."
                }
                Some("customer_binding_pending") => {
                    "Core is still preparing this account. Bridge will check again."
                }
                Some("customer_binding_failed") => {
                    "Shtabium account setup failed in Core. Contact support with the reference below; waiting will not resolve this error."
                }
                Some("idempotency_conflict") => {
                    "Core has a different request under the saved operation identity. Reconcile the original request before trying new details."
                }
                Some("dependency_conflict") => {
                    "Core and its inference service disagree about this access. Refresh the original access state before retrying."
                }
                Some("key_delivery_expired") => {
                    "Core's access delivery expired before Bridge received the credential. Bridge will request the same access again."
                }
                Some("revision_conflict") => {
                    "Core access changed while Bridge was delivering the credential. Refresh the original access state and retry."
                }
                Some("access_reconnect_requires_revocation") => {
                    "This Shtabium access is still active. Reconnect is allowed only after Core confirms its revocation."
                }
                Some("account_suspended") => "This Shtabium account is suspended.",
                Some("verified_email_required") => {
                    "Add and verify your email in Shtabium account settings, then resume this checkout."
                }
                Some("payment_method_unavailable") => {
                    "This payment method is currently unavailable."
                }
                _ => match status.as_u16() {
                    400 | 422 => "Check the request details.",
                    401 | 403 => "Your Shtabium session was not accepted. Sign in again.",
                    409 => {
                        "Core rejected the current access state. Keep the original request and retry."
                    }
                    429 => {
                        "Core is limiting requests for this account. Wait one minute, then use Try again."
                    }
                    _ => "Shtabium is unavailable. Keep this request and retry later.",
                },
            };
            let reference = if code == Some("customer_binding_failed") {
                value
                    .as_ref()
                    .and_then(|v| v.pointer("/error/details/reference"))
                    .and_then(|v| v.as_str())
                    .filter(|v| uuid::Uuid::parse_str(v).is_ok())
            } else {
                None
            };
            let suffix = reference
                .map(|v| format!("; reference: {v}"))
                .unwrap_or_default();
            let reason = if code == Some("customer_binding_failed") {
                value
                    .as_ref()
                    .and_then(|v| v.pointer("/error/details/reason"))
                    .and_then(|v| v.as_str())
                    .filter(|v| {
                        v.len() <= 64
                            && v.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
                            && v.chars()
                                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
                    })
            } else {
                None
            };
            let reason = reason.map(|v| format!("; reason: {v}")).unwrap_or_default();
            return Err(CoreFailure {
                message: format!(
                    "{message} (Core code: {}{reason}{suffix}).",
                    code.unwrap_or("unknown")
                ),
                code: code.map(str::to_owned),
                rejection,
                status: Some(status.as_u16()),
            });
        }
        serde_json::from_slice(&bytes).map_err(|_| "Core returned an invalid receipt".into())
    }
    pub fn transfer_scope(&self) -> &str {
        self.origin.as_str()
    }
    /// Binary stays on the configured Core origin. Redirects are disabled by the client.
    pub(crate) async fn file_content(
        &self,
        token: &str,
        id: &str,
        upload: Option<Vec<u8>>,
        maximum: usize,
        reserve_download: impl FnOnce(usize) -> Result<(), String>,
    ) -> Result<Vec<u8>, String> {
        uuid::Uuid::parse_str(id).map_err(|_| "Invalid attachment identity")?;
        let (method, path) = if upload.is_some() {
            (
                Method::POST,
                format!("/v1/support/widget/uploads/{id}/content"),
            )
        } else {
            (
                Method::GET,
                format!("/v1/support/widget/files/{id}/content"),
            )
        };
        let mut request = self
            .client
            .request(
                method,
                self.origin.join(&path).map_err(|_| "Invalid file path")?,
            )
            .timeout(Duration::from_secs(300));
        request = self.authorize(request, &path, Some(token));
        let uploading = upload.is_some();
        if uploading && maximum <= 10 * 1024 * 1024 {
            request = request.timeout(Duration::from_secs(110));
        }
        if let Some(bytes) = upload {
            if bytes.is_empty() || bytes.len() > maximum {
                return Err("Attachment exceeds server policy".into());
            }
            request = request
                .header("Content-Type", "application/octet-stream")
                .header("Content-Length", bytes.len())
                .body(bytes);
        }
        let response = request.send().await.map_err(|error| {
            if uploading {
                let code = if error.is_timeout() {
                    "upload_timeout"
                } else {
                    "upload_network"
                };
                format!("File upload failed (Core code: {code}).")
            } else {
                "File transfer was not confirmed; inspect the original upload before retrying"
                    .into()
            }
        })?;
        let status = response.status();
        if !status.is_success() {
            if !uploading {
                return Err(
                    "Core did not authorize or confirm this file transfer; refresh its status"
                        .into(),
                );
            }
            let fallback = match status.as_u16() {
                401 | 403 => "unauthorized",
                404 => "not_found",
                410 => "upload_expired",
                413 => "file_size_exceeded",
                429 => "rate_limited",
                500..=599 => "helpdesk_unavailable",
                _ => "upload_rejected",
            };
            let mut stream = response.bytes_stream();
            let mut body = Vec::new();
            while let Some(Ok(chunk)) = stream.next().await {
                if body.len() + chunk.len() > 4096 {
                    break;
                }
                body.extend_from_slice(&chunk);
            }
            let failure = serde_json::from_slice::<serde_json::Value>(&body).ok();
            let code = failure
                .as_ref()
                .and_then(|value| value["error"]["code"].as_str())
                .filter(|code| {
                    matches!(
                        *code,
                        "invalid_file_size"
                            | "file_size_exceeded"
                            | "upload_content_conflict"
                            | "upload_expired"
                            | "upload_busy"
                            | "rate_limited"
                            | "helpdesk_rate_limited"
                            | "helpdesk_unavailable"
                            | "helpdesk_channel_unavailable"
                            | "helpdesk_network"
                            | "not_found"
                            | "unauthorized"
                    )
                })
                .unwrap_or(fallback);
            return Err(format!("File upload failed (Core code: {code})."));
        }
        let limit = if uploading { 65536 } else { maximum };
        if response.content_length().is_some_and(|n| n > limit as u64) {
            return Err("Oversized Core file response".into());
        }
        if !uploading
            && response
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                != Some("application/octet-stream")
        {
            return Err("Invalid Core file content type".into());
        }
        let declared = response.content_length();
        let (limit, mut bytes) = if uploading {
            (limit, Vec::new())
        } else {
            let size = declared
                .filter(|&size| size > 0 && size <= limit as u64)
                .ok_or("Invalid Core file response size")? as usize;
            reserve_download(size)?;
            (size, Vec::with_capacity(size))
        };
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk =
                chunk.map_err(|_| "File transfer interrupted; inspect its original status")?;
            if bytes.len() + chunk.len() > limit {
                return Err("Oversized Core file response".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        if declared.is_some_and(|n| n != bytes.len() as u64) || bytes.is_empty() {
            return Err("Incomplete Core file response".into());
        }
        Ok(bytes)
    }
    pub async fn register(&self, token: &str) -> Result<(), String> {
        let _: serde_json::Value = self
            .request(
                Method::POST,
                "/v1/me/register",
                None,
                Some(&serde_json::json!({})),
                Some(token),
            )
            .await?;
        Ok(())
    }
    pub async fn me(&self, token: &str) -> Result<CustomerView, String> {
        self.request(Method::GET, "/v1/me", None, None, Some(token))
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Json, Router,
        http::{HeaderMap, StatusCode},
        routing::{get, post},
    };

    #[tokio::test]
    async fn widget_guest_proof_stays_scoped_to_widget_requests() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, Router::new()
                .route("/v1/support/widget/session", post(|| async {
                    Json(serde_json::json!({"id":"9a606ea8-a59e-4729-96a2-c999a7e72fa2","token":"a".repeat(43)}))
                }))
                .route("/v1/support/widget/tickets", get(|headers: HeaderMap| async move {
                    assert_eq!(headers["x-support-guest"], "a".repeat(43));
                    assert!(!headers.contains_key("authorization"));
                    Json(serde_json::json!({}))
                }))
                .route("/v1/unrelated", get(|headers: HeaderMap| async move {
                    assert!(!headers.contains_key("x-support-guest"));
                    Json(serde_json::json!({}))
                })))
                .await.unwrap();
        });
        let client = CoreClient::new(&format!("http://{address}")).unwrap();
        let guest = client.create_support_guest().await.unwrap();
        let client = client.with_widget_guest(guest.token);
        for path in ["/v1/support/widget/tickets", "/v1/unrelated"] {
            client
                .request::<serde_json::Value>(Method::GET, path, None, None, None)
                .await
                .unwrap();
        }
        server.abort();
    }

    #[test]
    fn core_origin_cannot_carry_credentials_or_insecure_remote_transport() {
        for origin in [
            "http://remote.invalid",
            "https://user:password@example.com",
            "https://example.com/v1/",
            "https://example.com/?key=value",
        ] {
            assert!(CoreClient::new(origin).is_err());
        }
        assert!(CoreClient::new("https://api.shtabium.com").is_ok());
    }

    #[tokio::test]
    async fn core_conflicts_keep_the_server_code_and_do_not_claim_everything_changed() {
        async fn conflict() -> (StatusCode, Json<serde_json::Value>) {
            (
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "error": {"code": "key_delivery_expired"}
                })),
            )
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, Router::new().route("/v1/conflict", get(conflict)))
                .await
                .unwrap();
        });
        let client = CoreClient::new(&format!("http://{address}")).unwrap();
        let error = client
            .request_outcome::<serde_json::Value>(Method::GET, "/v1/conflict", None, None, None)
            .await
            .unwrap_err();
        assert_eq!(error.code.as_deref(), Some("key_delivery_expired"));
        assert!(error.message.contains("key_delivery_expired"));
        assert!(!error.message.contains("changed request"));
        server.abort();
    }

    #[tokio::test]
    async fn terminal_customer_binding_shows_safe_reason_and_support_reference() {
        async fn conflict() -> (StatusCode, Json<serde_json::Value>) {
            (
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "error": {
                        "code": "customer_binding_failed",
                        "details": {
                            "reason": "customer_unavailable",
                            "reference": "4427b76a-27b2-41e8-86e7-b3e45f74dfeb"
                        }
                    }
                })),
            )
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, Router::new().route("/v1/binding", get(conflict)))
                .await
                .unwrap();
        });
        let client = CoreClient::new(&format!("http://{address}")).unwrap();
        let error = client
            .request_outcome::<serde_json::Value>(Method::GET, "/v1/binding", None, None, None)
            .await
            .unwrap_err();
        assert!(error.message.contains("customer_unavailable"));
        assert!(
            error
                .message
                .contains("4427b76a-27b2-41e8-86e7-b3e45f74dfeb")
        );
        assert!(error.message.contains("Contact support"));
        server.abort();
    }

    #[tokio::test]
    async fn transport_failure_identifies_core_origin_and_operation_without_fake_request_id() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        let client = CoreClient::new(&format!("http://{address}")).unwrap();
        let error = client
            .request_outcome::<serde_json::Value>(
                Method::POST,
                "/v1/me/register",
                None,
                Some(&serde_json::json!({})),
                None,
            )
            .await
            .unwrap_err();
        assert!(error.message.contains("127.0.0.1"));
        assert!(error.message.contains("POST /v1/me/register"));
        assert!(!error.message.contains("same request ID"));
    }
}
