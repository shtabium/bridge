//! Managed Responses transport. The destination is fixed for the development
//! route, and incoming Authorization is never an argument.
use bridge_core::{CredentialRef, ProviderAuthStyle};
use bridge_platform::vault::Secret;
use bytes::Bytes;
use futures_util::{Stream, StreamExt};
use std::{future::Future, pin::Pin, time::Duration};
pub const MANAGED_RESPONSES: &str = "https://api.shtabium.com/v1/responses";
pub const MANAGED_CREDENTIAL: &str = "managed-development";
pub fn is_managed_credential(reference: &CredentialRef) -> bool {
    reference.0 == MANAGED_CREDENTIAL || reference.0.ends_with("-developer")
}
pub fn endpoint_for(reference: &CredentialRef) -> Option<&'static str> {
    is_managed_credential(reference).then_some(MANAGED_RESPONSES)
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpstreamError {
    Credentials,
    Connect,
    Timeout,
    Tls,
    Request,
    Read,
    OversizedChunk,
}
// Stable error classes only: reqwest source strings may contain endpoint data.
fn classify_request_error(error: reqwest::Error) -> UpstreamError {
    if error.is_builder() {
        return UpstreamError::Credentials;
    }
    if error.is_timeout() {
        return UpstreamError::Timeout;
    }
    let mut cause = std::error::Error::source(&error);
    while let Some(current) = cause {
        let text = current.to_string().to_ascii_lowercase();
        if ["certificate", "tls handshake", "invalid peer"]
            .iter()
            .any(|term| text.contains(term))
        {
            return UpstreamError::Tls;
        }
        cause = current.source();
    }
    if error.is_connect() {
        UpstreamError::Connect
    } else {
        UpstreamError::Request
    }
}
pub type ByteStream = Pin<Box<dyn Stream<Item = Result<Bytes, UpstreamError>> + Send>>;
pub struct UpstreamResponse {
    pub status: u16,
    pub content_type: Option<String>,
    pub request_id: Option<String>,
    pub body: ByteStream,
}
pub trait ResponsesTransport: Send + Sync {
    fn send_byok(
        &self,
        endpoint: Option<&str>,
        _protocol: bridge_core::ProviderProtocol,
        auth_style: ProviderAuthStyle,
        body: Bytes,
        credential: Secret,
    ) -> Pin<Box<dyn Future<Output = Result<UpstreamResponse, UpstreamError>> + Send + '_>> {
        self.send_at_with_auth(endpoint, auth_style, body, credential)
    }
    fn send_managed(
        &self,
        _endpoint: &str,
        _selection: &bridge_core::hosted::HostedSelection,
        _protocol: bridge_core::ProviderProtocol,
        _body: Bytes,
        _credential: Secret,
    ) -> Pin<Box<dyn Future<Output = Result<UpstreamResponse, UpstreamError>> + Send + '_>> {
        Box::pin(async { Err(UpstreamError::Request) })
    }
    fn send(
        &self,
        body: Bytes,
        credential: Secret,
        reference: CredentialRef,
    ) -> Pin<Box<dyn Future<Output = Result<UpstreamResponse, UpstreamError>> + Send + '_>>;
    fn send_at(
        &self,
        endpoint: Option<&str>,
        body: Bytes,
        credential: Secret,
    ) -> Pin<Box<dyn Future<Output = Result<UpstreamResponse, UpstreamError>> + Send + '_>> {
        let _ = endpoint;
        self.send(body, credential, CredentialRef(MANAGED_CREDENTIAL.into()))
    }
    fn send_at_with_auth(
        &self,
        endpoint: Option<&str>,
        auth_style: ProviderAuthStyle,
        body: Bytes,
        credential: Secret,
    ) -> Pin<Box<dyn Future<Output = Result<UpstreamResponse, UpstreamError>> + Send + '_>> {
        let _ = auth_style;
        self.send_at(endpoint, body, credential)
    }
}
pub struct ResponsesAdapter {
    client: reqwest::Client,
    fixture_endpoint: Option<&'static str>,
}
impl ResponsesAdapter {
    pub fn new() -> Result<Self, UpstreamError> {
        let client = reqwest::Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(15))
            // The gateway owns the per-provider first-header deadline. Keep
            // transport read timeout above its supported 15-minute maximum so
            // a provider setting is not cut short by the client.
            .read_timeout(Duration::from_secs(900))
            .timeout(Duration::from_secs(1800))
            .build()
            .map_err(|_| UpstreamError::Connect)?;
        Ok(Self {
            client,
            fixture_endpoint: None,
        })
    }
    #[cfg(test)]
    fn fixture(endpoint: &'static str) -> Self {
        Self {
            client: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never())
                .build()
                .unwrap(),
            fixture_endpoint: Some(endpoint),
        }
    }
}
impl ResponsesTransport for ResponsesAdapter {
    fn send_byok(
        &self,
        endpoint: Option<&str>,
        protocol: bridge_core::ProviderProtocol,
        auth_style: ProviderAuthStyle,
        body: Bytes,
        credential: Secret,
    ) -> Pin<Box<dyn Future<Output = Result<UpstreamResponse, UpstreamError>> + Send + '_>> {
        self.send_headers(
            endpoint.unwrap_or(MANAGED_RESPONSES).to_owned(),
            auth_style,
            body,
            credential,
            None,
            Some(protocol),
        )
    }
    fn send_managed(
        &self,
        endpoint: &str,
        selection: &bridge_core::hosted::HostedSelection,
        protocol: bridge_core::ProviderProtocol,
        body: Bytes,
        credential: Secret,
    ) -> Pin<Box<dyn Future<Output = Result<UpstreamResponse, UpstreamError>> + Send + '_>> {
        self.send_headers(
            endpoint.to_owned(),
            ProviderAuthStyle::Bearer,
            body,
            credential,
            Some(selection.clone()),
            Some(protocol),
        )
    }
    fn send(
        &self,
        body: Bytes,
        credential: Secret,
        reference: CredentialRef,
    ) -> Pin<Box<dyn Future<Output = Result<UpstreamResponse, UpstreamError>> + Send + '_>> {
        let Some(endpoint) = self.fixture_endpoint.or_else(|| endpoint_for(&reference)) else {
            return Box::pin(async { Err(UpstreamError::Credentials) });
        };
        self.send_headers(
            endpoint.to_owned(),
            ProviderAuthStyle::Bearer,
            body,
            credential,
            None,
            None,
        )
    }
    fn send_at(
        &self,
        endpoint: Option<&str>,
        body: Bytes,
        credential: Secret,
    ) -> Pin<Box<dyn Future<Output = Result<UpstreamResponse, UpstreamError>> + Send + '_>> {
        self.send_at_with_auth(endpoint, ProviderAuthStyle::Bearer, body, credential)
    }
    fn send_at_with_auth(
        &self,
        endpoint: Option<&str>,
        auth_style: ProviderAuthStyle,
        body: Bytes,
        credential: Secret,
    ) -> Pin<Box<dyn Future<Output = Result<UpstreamResponse, UpstreamError>> + Send + '_>> {
        let endpoint = endpoint
            .or(self.fixture_endpoint)
            .unwrap_or(MANAGED_RESPONSES)
            .to_owned();
        self.send_headers(endpoint, auth_style, body, credential, None, None)
    }
}
impl ResponsesAdapter {
    fn send_headers(
        &self,
        endpoint: String,
        auth_style: ProviderAuthStyle,
        body: Bytes,
        credential: Secret,
        managed: Option<bridge_core::hosted::HostedSelection>,
        protocol: Option<bridge_core::ProviderProtocol>,
    ) -> Pin<Box<dyn Future<Output = Result<UpstreamResponse, UpstreamError>> + Send + '_>> {
        Box::pin(async move {
            let key =
                std::str::from_utf8(credential.expose()).map_err(|_| UpstreamError::Credentials)?;
            let local_client;
            let client = if managed.is_none()
                && endpoint.starts_with("http://")
                && crate::byok::is_loopback(&endpoint)
            {
                // Only a frozen, explicitly consented local binding reaches this path.
                local_client = reqwest::Client::builder()
                    .redirect(reqwest::redirect::Policy::none())
                    .retry(reqwest::retry::never())
                    .connect_timeout(Duration::from_secs(15))
                    .read_timeout(Duration::from_secs(900))
                    .timeout(Duration::from_secs(1800))
                    .build()
                    .map_err(|_| UpstreamError::Connect)?;
                &local_client
            } else {
                &self.client
            };
            let mut request = client.post(&endpoint);
            if (protocol == Some(bridge_core::ProviderProtocol::GeminiGenerateContent)
                || auth_style == ProviderAuthStyle::GoogleApiKey)
                && endpoint.contains(":streamGenerateContent")
            {
                request = request.query(&[("alt", "sse")]);
            }
            if let Some(selection) = managed {
                request = request
                    .header("X-Shtabium-Route", selection.route_id)
                    .header("X-Shtabium-Catalog-Revision", selection.catalog_revision);
            }
            request = match auth_style {
                ProviderAuthStyle::Bearer => request.bearer_auth(key),
                ProviderAuthStyle::XApiKey => request.header("x-api-key", key),
                ProviderAuthStyle::GoogleApiKey => request.header("x-goog-api-key", key),
            };
            if protocol == Some(bridge_core::ProviderProtocol::AnthropicMessages) {
                // Required Messages API wire contract, independent of bearer
                // versus x-api-key authentication and of the Desktop build.
                request = request.header("anthropic-version", "2023-06-01");
            }
            let response = request
                .header("content-type", "application/json")
                .header("accept", "text/event-stream, application/json")
                .body(body)
                .send()
                .await
                .map_err(classify_request_error)?;
            let status = response.status().as_u16();
            let content_type = response
                .headers()
                .get("content-type")
                .and_then(|h| h.to_str().ok())
                .map(str::to_owned);
            let request_id = response
                .headers()
                .get("x-oneapi-request-id")
                .or_else(|| response.headers().get("x-request-id"))
                .and_then(|h| h.to_str().ok())
                .filter(|id| {
                    id.len() <= 128
                        && id
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
                })
                .map(str::to_owned);
            let body = response.bytes_stream().map(|chunk| {
                chunk.map_err(|_| UpstreamError::Read).and_then(|chunk| {
                    if chunk.len() > 1_048_576 {
                        Err(UpstreamError::OversizedChunk)
                    } else {
                        Ok(chunk)
                    }
                })
            });
            Ok(UpstreamResponse {
                status,
                content_type,
                request_id,
                body: Box::pin(body),
            })
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, body::Bytes as AxumBytes, http::HeaderMap, routing::post};
    #[tokio::test]
    async fn anthropic_wire_version_is_present_with_both_auth_styles() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/v1/messages", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            axum::serve(
                listener,
                Router::new().route(
                    "/v1/messages",
                    post(|headers: HeaderMap| async move {
                        assert_eq!(headers["anthropic-version"], "2023-06-01");
                        assert!(
                            headers.contains_key("authorization")
                                ^ headers.contains_key("x-api-key")
                        );
                        "{}"
                    }),
                ),
            )
            .await
            .unwrap();
        });
        for auth in [ProviderAuthStyle::Bearer, ProviderAuthStyle::XApiKey] {
            let response = ResponsesAdapter::new()
                .unwrap()
                .send_byok(
                    Some(&endpoint),
                    bridge_core::ProviderProtocol::AnthropicMessages,
                    auth,
                    Bytes::from_static(b"{}"),
                    Secret::new(b"synthetic".to_vec()).unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status, 200);
        }
        server.abort();
    }
    #[tokio::test]
    async fn managed_forwarding_keeps_dynamic_model_body_and_reads_owner_receipt_header() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint: &'static str = Box::leak(
            format!("http://{}/v1/responses", listener.local_addr().unwrap()).into_boxed_str(),
        );
        let app=Router::new().route("/v1/responses",post(|headers:HeaderMap,body:AxumBytes|async move{
            assert_eq!(headers["authorization"],"Bearer synthetic-managed-key");
            assert_eq!(headers["x-shtabium-route"],"group:dynamic");
            assert_eq!(headers["x-shtabium-catalog-revision"],"a".repeat(64));
            assert!(!headers.contains_key("x-shtabium-fallback-route"));
            assert!(!headers.contains_key("x-shtabium-fallback-price"));
            assert!(!headers.contains_key("x-native-oauth"));
            assert_eq!(serde_json::from_slice::<serde_json::Value>(&body).unwrap(),serde_json::json!({"model":"model-added-after-client-release","input":[],"tools":[{"type":"function","name":"read_file"}],"stream":true}));
            ([("x-oneapi-request-id","owned-receipt"),("x-request-id","supplier-id")],"{}")
        }));
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let adapter = ResponsesAdapter::fixture(endpoint);
        let selection = bridge_core::hosted::HostedSelection {
            access_id: "access".into(),
            route_id: "group:dynamic".into(),
            catalog_revision: "a".repeat(64),
        };
        let mut legacy = serde_json::to_value(&selection).unwrap();
        legacy["fallback"] = serde_json::json!({"routeId":"group:old-backup","maximumPrice":{}});
        let selection: bridge_core::hosted::HostedSelection =
            serde_json::from_value(legacy).unwrap();
        assert!(
            serde_json::to_value(&selection)
                .unwrap()
                .get("fallback")
                .is_none()
        );
        let response=adapter.send_managed(endpoint,&selection,bridge_core::ProviderProtocol::Responses,serde_json::to_vec(&serde_json::json!({"model":"model-added-after-client-release","input":[],"tools":[{"type":"function","name":"read_file"}],"stream":true})).unwrap().into(),Secret::new(b"synthetic-managed-key".to_vec()).unwrap()).await.unwrap();
        assert_eq!(response.request_id.as_deref(), Some("owned-receipt"));
        server.abort();
    }
    #[tokio::test]
    async fn real_http_forwarding_preserves_body_and_uses_only_vault_key() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = Router::new().route(
            "/v1/responses",
            post(|headers: HeaderMap, body: AxumBytes| async move {
                assert_eq!(headers["authorization"], "Bearer synthetic-vault-key");
                assert!(!headers.contains_key("x-native-oauth"));
                body
            }),
        );
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let adapter = ResponsesAdapter::fixture(Box::leak(
            format!("http://{addr}/v1/responses").into_boxed_str(),
        ));
        let sent=Bytes::from_static(br#"{"model":"gpt-6.1-sol","input":[{"type":"function_call_output","call_id":"pair","output":"fixture"}],"phase":"commentary"}"#);
        let mut response = adapter
            .send(
                sent.clone(),
                Secret::new(b"synthetic-vault-key".to_vec()).unwrap(),
                CredentialRef(MANAGED_CREDENTIAL.into()),
            )
            .await
            .unwrap();
        assert_eq!(response.status, 200);
        let mut received = Vec::new();
        while let Some(chunk) = response.body.next().await {
            received.extend_from_slice(&chunk.unwrap());
        }
        assert_eq!(received, sent);
        task.abort();
    }
    #[tokio::test]
    async fn redirect_is_returned_without_authenticated_second_request() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            axum::serve(
                listener,
                Router::new().route(
                    "/v1/responses",
                    post(|| async {
                        (
                            axum::http::StatusCode::TEMPORARY_REDIRECT,
                            [("location", "http://127.0.0.1:1/private")],
                        )
                    }),
                ),
            )
            .await
            .unwrap()
        });
        let adapter = ResponsesAdapter::fixture(Box::leak(
            format!("http://{addr}/v1/responses").into_boxed_str(),
        ));
        let response = adapter
            .send(
                Bytes::from_static(b"{}"),
                Secret::new(b"synthetic-vault-key".to_vec()).unwrap(),
                CredentialRef("legacy-developer".into()),
            )
            .await
            .unwrap();
        assert_eq!(response.status, 307);
        task.abort();
    }
    #[test]
    fn managed_developer_references_select_the_managed_endpoint() {
        assert_eq!(
            endpoint_for(&CredentialRef(MANAGED_CREDENTIAL.into())),
            Some(MANAGED_RESPONSES)
        );
        assert_eq!(
            endpoint_for(&CredentialRef("legacy-developer".into())),
            Some(MANAGED_RESPONSES)
        );
        assert_eq!(endpoint_for(&CredentialRef("other".into())), None);
    }
}
