//! Provider-neutral BYOK validation and request shaping. Network transport is
//! intentionally kept behind the gateway so credentials never cross contracts.
use bridge_core::{ByokModel, ProviderCapabilities, ProviderProtocol, Rates};
use serde_json::Value;
#[cfg(test)]
use serde_json::json;
use url::Url;

/// Treat only authentication challenges as a rejected API key. A 403 can mean
/// that a valid key lacks access to the selected model or endpoint.
fn is_credential_rejection_status(status: u16) -> bool {
    status == 401
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ByokError {
    InvalidEndpoint,
    InsecureEndpoint,
    UnpricedModel,
    UnsupportedProtocol,
    UnsupportedShape(&'static str),
    InvalidModel,
}

pub fn validate_endpoint(base: &str, allow_insecure_loopback: bool) -> Result<String, ByokError> {
    let mut url = Url::parse(base).map_err(|_| ByokError::InvalidEndpoint)?;
    if url.query().is_some()
        || url.fragment().is_some()
        || url.username() != ""
        || url.password().is_some()
    {
        return Err(ByokError::InvalidEndpoint);
    }
    let host = url.host_str().ok_or(ByokError::InvalidEndpoint)?;
    let loopback = matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]");
    if url.scheme() != "https" && !(allow_insecure_loopback && loopback && url.scheme() == "http") {
        return Err(ByokError::InsecureEndpoint);
    }
    let path = url.path().trim_end_matches('/').to_owned();
    url.set_path(&path);
    Ok(url.to_string().trim_end_matches('/').to_owned())
}

pub fn validate_model(model: &ByokModel) -> Result<(), ByokError> {
    if !model.enabled {
        return if model.id.is_empty() {
            Err(ByokError::InvalidModel)
        } else {
            Ok(())
        };
    }
    if model.id.is_empty()
        || model.catalog_revision.is_empty()
        || model.limits.context_tokens == 0
        || model.limits.max_output_tokens == 0
    {
        return Err(ByokError::InvalidModel);
    }
    if let Some(rates) = &model.pricing {
        if rates.token_unit != 1_000_000
            || [&rates.input, &rates.output]
                .into_iter()
                .chain(rates.cached_input.iter())
                .any(|m| m.currency != "USD" || bridge_core::validate_money(m).is_err())
        {
            return Err(ByokError::UnpricedModel);
        }
        if let Some(policy) = &rates.byok_policy
            && (policy.variants.is_empty()
                || policy.variants.iter().any(|v| {
                    [&v.input, &v.output]
                        .into_iter()
                        .chain(v.cache_read.iter())
                        .chain(v.cache_write.iter())
                        .chain(v.cache_write_5m.iter())
                        .chain(v.cache_write_1h.iter())
                        .chain(v.cache_write_30m.iter())
                        .chain(v.cache_write_12h.iter())
                        .any(|m| m.currency != "USD" || bridge_core::validate_money(m).is_err())
                }))
        {
            return Err(ByokError::UnpricedModel);
        }
    }
    if let Some(config) = &model.reasoning {
        bridge_core::validate_parameter_config(config, &model.parameters)
            .map_err(|_| ByokError::UnsupportedProtocol)?;
    } else if !model.parameters.is_empty() {
        return Err(ByokError::UnsupportedProtocol);
    }
    if let Some(options) = &model.request_options
        && !options.cache_modes.contains(&options.cache_mode)
    {
        return Err(ByokError::UnsupportedProtocol);
    }
    Ok(())
}

pub fn endpoint_path(protocol: ProviderProtocol) -> Result<&'static str, ByokError> {
    Ok(match protocol {
        ProviderProtocol::Responses => "/responses",
        ProviderProtocol::ChatCompletions => "/chat/completions",
        ProviderProtocol::AnthropicMessages => "/messages",
        ProviderProtocol::GeminiGenerateContent => "/streamGenerateContent",
        ProviderProtocol::LocalNative => "/responses",
    })
}

/// Return the request path for a concrete model. Gemini's native API places
/// the model in the resource path; the other adapters use a fixed endpoint.
pub fn endpoint_for_model(protocol: ProviderProtocol, model: &str) -> Result<String, ByokError> {
    if model.is_empty()
        || model.len() > 256
        || !model
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-/".contains(&byte))
        || (protocol == ProviderProtocol::GeminiGenerateContent && model.contains('/'))
    {
        return Err(ByokError::InvalidModel);
    }
    if matches!(protocol, ProviderProtocol::GeminiGenerateContent) {
        Ok(format!("/models/{}:streamGenerateContent", model))
    } else {
        Ok(endpoint_path(protocol)?.to_owned())
    }
}

/// Conservative capability defaults for native protocols. A catalog entry can
/// narrow these values after a provider-specific contract probe; it must never
/// widen them merely because an endpoint has a familiar name.
pub fn capability_matrix(protocol: ProviderProtocol) -> ProviderCapabilities {
    match protocol {
        ProviderProtocol::Responses => ProviderCapabilities {
            streaming: true,
            tools: true,
            function_calling: true,
            structured_outputs: true,
            vision: true,
            previous_response_id: true,
        },
        ProviderProtocol::ChatCompletions => ProviderCapabilities {
            streaming: true,
            tools: true,
            function_calling: true,
            structured_outputs: true,
            vision: true,
            previous_response_id: false,
        },
        ProviderProtocol::AnthropicMessages => ProviderCapabilities {
            streaming: true,
            tools: true,
            function_calling: true,
            structured_outputs: false,
            vision: true,
            previous_response_id: false,
        },
        ProviderProtocol::GeminiGenerateContent => ProviderCapabilities {
            streaming: true,
            tools: true,
            function_calling: true,
            structured_outputs: true,
            vision: true,
            previous_response_id: false,
        },
        ProviderProtocol::LocalNative => ProviderCapabilities {
            streaming: true,
            tools: false,
            function_calling: false,
            structured_outputs: false,
            vision: false,
            previous_response_id: false,
        },
    }
}

/// Shape an OpenAI-like envelope into Anthropic's native Messages contract.
/// Provider headers and API-version negotiation remain transport-owned.
pub fn build_anthropic_request(
    model: &str,
    input: &Value,
    stream: bool,
) -> Result<Value, ByokError> {
    crate::byok_request::anthropic(model, input, stream)
}
pub fn build_gemini_request(model: &str, input: &Value, stream: bool) -> Result<Value, ByokError> {
    crate::byok_request::gemini(model, input, stream)
}
pub fn build_chat_request(model: &str, input: &Value, stream: bool) -> Result<Value, ByokError> {
    crate::byok_request::chat(model, input, stream)
}

pub fn usage_or_unknown(value: &Value) -> (Option<u64>, Option<u64>, Option<u64>) {
    let usage = value.get("usage");
    (
        usage
            .and_then(|v| v.get("prompt_tokens").or_else(|| v.get("input_tokens")))
            .and_then(Value::as_u64),
        usage
            .and_then(|v| {
                v.get("completion_tokens")
                    .or_else(|| v.get("output_tokens"))
            })
            .and_then(Value::as_u64),
        usage
            .and_then(|v| v.get("reasoning_tokens"))
            .and_then(Value::as_u64),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn arbitrary_endpoint_tests_every_model_once_and_classifies_auth_separately() {
        use axum::{Json, Router, extract::State, http::StatusCode, routing::post};
        use std::sync::{Arc, Mutex};
        type Seen = Arc<Mutex<Vec<String>>>;
        async fn reply(
            State(seen): State<Seen>,
            Json(body): Json<Value>,
        ) -> (StatusCode, Json<Value>) {
            let model = body["model"].as_str().unwrap().to_owned();
            seen.lock().unwrap().push(model.clone());
            let status = match model.as_str() {
                "unauthorized" => StatusCode::UNAUTHORIZED,
                "forbidden" => StatusCode::FORBIDDEN,
                "missing" => StatusCode::NOT_FOUND,
                _ => StatusCode::OK,
            };
            (
                status,
                Json(if status == StatusCode::OK {
                    json!({"status":"completed","output":[{"type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":"Test successful"}]}]})
                } else {
                    json!({"error":{"message":"synthetic refusal"}})
                }),
            )
        }
        let seen: Seen = Default::default();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/custom/v1/", listener.local_addr().unwrap());
        let router = Router::new()
            .route("/custom/v1/responses", post(reply))
            .with_state(seen.clone());
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let presets: Value = serde_json::from_str(include_str!(
            "../../../packages/bridge-contracts/src/byok-presets.json"
        ))
        .unwrap();
        let mut model: bridge_core::ByokModel =
            serde_json::from_value(presets[0]["modelDescriptors"][0].clone()).unwrap();
        // Disabled descriptors still belong to the explicit full test.
        model.enabled = false;
        let models = ["available", "unauthorized", "forbidden", "missing"]
            .map(|id| {
                let mut m = model.clone();
                m.id = id.into();
                m
            })
            .to_vec();
        let provider: bridge_core::ByokProvider = serde_json::from_value(json!({
            "id":"arbitrary", "name":"Custom", "base_url":base, "protocol":"responses", "auth_style":"bearer", "credential_ref":"byok.arbitrary", "credential_status":"present", "enabled":true, "allow_insecure_loopback":true, "models":models
        })).unwrap();
        let secret = bridge_platform::vault::Secret::new(b"synthetic-only".to_vec()).unwrap();
        let results = test_connection(&provider, Some(&secret), None).await;
        assert_eq!(results.len(), 4);
        assert!(results[0].result.is_ok());
        assert_eq!(
            results[1].result.as_ref().err(),
            Some(&bridge_core::ErrorCode::ByokCredentialRejected)
        );
        assert_eq!(
            results[2].result.as_ref().err(),
            Some(&bridge_core::ErrorCode::UpstreamUnavailable)
        );
        assert_eq!(
            results[3].result.as_ref().err(),
            Some(&bridge_core::ErrorCode::UpstreamUnavailable)
        );
        let mut sent = seen.lock().unwrap().clone();
        sent.sort();
        assert_eq!(
            sent,
            vec!["available", "forbidden", "missing", "unauthorized"]
        );
        seen.lock().unwrap().clear();
        let single = test_connection(&provider, Some(&secret), Some("available")).await;
        assert_eq!(single.len(), 1);
        assert!(single[0].result.is_ok());
        assert_eq!(*seen.lock().unwrap(), vec!["available"]);
        server.abort();
    }
    #[tokio::test]
    async fn model_probe_honors_provider_header_timeout_without_replay() {
        use axum::{Json, Router, extract::State, routing::post};
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        async fn reply(State(calls): State<Arc<AtomicUsize>>) -> Json<Value> {
            calls.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            Json(
                json!({"status":"completed","output":[{"type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":"Test successful"}]}],"usage":{"input_tokens":10,"output_tokens":2}}),
            )
        }
        let calls = Arc::new(AtomicUsize::new(0));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let router = Router::new()
            .route("/v1/responses", post(reply))
            .with_state(calls.clone());
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let presets: Value = serde_json::from_str(include_str!(
            "../../../packages/bridge-contracts/src/byok-presets.json"
        ))
        .unwrap();
        let model: bridge_core::ByokModel =
            serde_json::from_value(presets[0]["modelDescriptors"][0].clone()).unwrap();
        let mut provider: bridge_core::ByokProvider = serde_json::from_value(json!({"id":"arbitrary","name":"Custom","base_url":base,"protocol":"responses","credential_ref":"byok.arbitrary","credential_status":"present","enabled":true,"allow_insecure_loopback":true,"models":[model]})).unwrap();
        provider.transport.response_headers_timeout_ms = 10;
        assert_eq!(
            test_model(&provider, None, &provider.models[0]).await.err(),
            Some(bridge_core::ErrorCode::UpstreamUnavailable)
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        provider.transport.response_headers_timeout_ms = 1000;
        let probe = test_model(&provider, None, &provider.models[0])
            .await
            .unwrap();
        assert!(crate::usage::estimate(&probe.counters, probe.rates.as_ref().unwrap()).is_some());
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        server.abort();
    }
    #[test]
    fn endpoint_rejects_credentials_and_public_http() {
        assert!(validate_endpoint("http://example.test/v1", true).is_err());
        assert!(validate_endpoint("https://example.test/v1?key=x", false).is_err());
    }
    #[test]
    fn forbidden_is_not_misreported_as_a_rejected_api_key() {
        assert!(is_credential_rejection_status(401));
        assert!(!is_credential_rejection_status(403));
        assert!(!is_credential_rejection_status(404));
    }
    #[test]
    fn chat_translation_does_not_hardcode_model_ids() {
        assert!(build_chat_request("gpt-6.1-sol", &json!({"input":[],"tools":[]}), false).is_ok());
    }
    #[test]
    fn missing_usage_stays_unknown() {
        assert_eq!(usage_or_unknown(&json!({})), (None, None, None));
    }
    #[test]
    fn native_adapters_keep_provider_specific_shapes_explicit() {
        let anthropic = build_anthropic_request(
            "claude-sonnet-5",
            &json!({"input":"hello","max_tokens":100}),
            true,
        )
        .unwrap();
        assert_eq!(anthropic["messages"][0]["content"][0]["text"], "hello");
        assert_eq!(anthropic["stream"], true);
        let gemini = build_gemini_request(
            "gemini-3.8-flash",
            &json!({"input":"hello","temperature":0.2}),
            false,
        )
        .unwrap();
        assert_eq!(gemini["contents"][0]["role"], "user");
        assert_eq!(
            endpoint_for_model(ProviderProtocol::GeminiGenerateContent, "gemini-3.8-flash")
                .unwrap(),
            "/models/gemini-3.8-flash:streamGenerateContent"
        );
        assert!(endpoint_for_model(ProviderProtocol::GeminiGenerateContent, "../secret").is_err());
        assert_eq!(gemini["generationConfig"]["temperature"], 0.2);
        assert!(!capability_matrix(ProviderProtocol::AnthropicMessages).structured_outputs);
    }

    #[test]
    fn opus_and_sonnet_adapters_accept_responses_tool_choice_and_drop_sampling() {
        for model in ["claude-opus-5-5", "claude-sonnet-5-5"] {
            let anthropic = build_anthropic_request(
                model,
                &json!({
                    "input": "hello",
                    "tool_choice": {"type": "auto"},
                    "temperature": 0.2,
                    "top_p": 0.8,
                    "top_k": 10
                }),
                true,
            )
            .unwrap();
            assert_eq!(anthropic["tool_choice"], json!({"type": "auto"}));
            assert!(anthropic.get("temperature").is_none());
            assert!(anthropic.get("top_p").is_none());
            assert!(anthropic.get("top_k").is_none());
            assert_eq!(anthropic["max_tokens"], 16384);
        }
    }

    #[test]
    fn anthropic_continuation_drops_foreign_reasoning_payloads() {
        let anthropic = build_anthropic_request(
            "claude-opus-5-5",
            &json!({
                "input": [
                    {"type":"reasoning", "encrypted_content":"bridge-chat:{\"opaque\":true}"},
                    {"type":"message", "role":"user", "content":"continue"}
                ]
            }),
            true,
        )
        .unwrap();
        assert_eq!(anthropic["messages"].as_array().unwrap().len(), 1);
        assert_eq!(anthropic["messages"][0]["role"], "user");
    }

    #[test]
    fn full_anthropic_descriptor_preserves_scoped_effort() {
        let presets: Value = serde_json::from_str(include_str!(
            "../../../packages/bridge-contracts/src/byok-presets.json"
        ))
        .unwrap();
        let descriptor = presets
            .as_array()
            .unwrap()
            .iter()
            .find(|provider| provider["id"] == "anthropic")
            .and_then(|provider| provider["modelDescriptors"].as_array())
            .and_then(|models| models.iter().find(|model| model["id"] == "claude-opus-5-5"))
            .cloned()
            .unwrap();
        let model: ByokModel = serde_json::from_value(descriptor).unwrap();
        let shaped = crate::byok_request::build(
            "anthropic",
            &model,
            &json!({
                "input": "hello",
                "reasoning": {"effort": "high"},
                "temperature": 0.2,
                "top_p": 0.8,
                "max_output_tokens": 32000
            }),
            "test-cache",
        )
        .unwrap();
        assert_eq!(shaped["output_config"]["effort"], "high");
        assert_eq!(shaped["thinking"]["display"], "summarized");
        assert_eq!(shaped["max_tokens"], 32000);
        assert!(shaped.get("temperature").is_none());
        assert!(shaped.get("top_p").is_none());
    }

    #[test]
    fn new_byok_presets_build_provider_native_requests() {
        let presets: Value = serde_json::from_str(include_str!(
            "../../../packages/bridge-contracts/src/byok-presets.json"
        ))
        .unwrap();
        for (provider_id, model_id, effort, output) in [
            ("openai", "gpt-6.2-astra", "high", 128000),
            ("openai", "gpt-6.2-sol", "high", 128000),
            ("anthropic", "claude-fable-5-2", "high", 128000),
            ("google-gemini", "gemini-4-carbon", "high", 65536),
            ("google-gemini", "gemini-4-neon", "xhigh", 65536),
            ("google-gemini", "gemini-4-hydrogen", "xhigh", 65536),
        ] {
            let provider = presets
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["id"] == provider_id)
                .unwrap();
            let descriptor = provider["modelDescriptors"]
                .as_array()
                .unwrap()
                .iter()
                .find(|m| m["id"] == model_id)
                .unwrap();
            let model: ByokModel = serde_json::from_value(descriptor.clone()).unwrap();
            validate_model(&model).unwrap();
            let mut input = json!({"input":"hello","max_output_tokens":output,"reasoning":{"effort":effort},"temperature":0.2,"top_p":0.8});
            let shaped =
                crate::byok_request::build(provider_id, &model, &input, "fixture").unwrap();
            match provider_id {
                "openai" => {
                    assert_eq!(shaped["model"], model_id);
                    assert_eq!(shaped["reasoning"]["effort"], effort);
                }
                "anthropic" => {
                    assert_eq!(shaped["model"], model_id);
                    assert_eq!(shaped["output_config"]["effort"], effort);
                    assert_eq!(shaped["max_tokens"], output);
                    assert!(shaped.get("temperature").is_none());
                    input["tool_choice"] = json!("required");
                    assert!(
                        crate::byok_request::build(provider_id, &model, &input, "fixture").is_err()
                    );
                }
                _ => {
                    assert!(
                        endpoint_for_model(model.protocol, model_id)
                            .unwrap()
                            .ends_with(":streamGenerateContent")
                    );
                    assert_eq!(
                        shaped["generationConfig"]["thinkingConfig"]["thinkingLevel"],
                        effort
                    );
                    assert_eq!(shaped["generationConfig"]["maxOutputTokens"], output);
                    assert!(shaped["generationConfig"].get("temperature").is_none());
                    assert!(shaped["generationConfig"].get("topP").is_none());
                }
            }
        }
    }

    #[test]
    fn anthropic_tool_loop_preserves_thinking_and_tool_result_order() {
        let anthropic = build_anthropic_request(
            "claude-sonnet-5-5",
            &json!({
                "input": [
                    {"type":"reasoning", "encrypted_content":"bridge-anthropic:{\"type\":\"thinking\",\"thinking\":\"inspect\",\"signature\":\"sig\"}"},
                    {"type":"function_call", "call_id":"call-1", "name":"shell", "arguments":"{\"cmd\":\"pwd\"}"},
                    {"type":"function_call_output", "call_id":"call-1", "output":"/workspace"}
                ],
                "tools": [{"type":"function", "name":"shell", "parameters":{"type":"object"}}],
                "tool_choice": "auto"
            }),
            true,
        )
        .unwrap();
        let messages = anthropic["messages"].as_array().unwrap();
        assert_eq!(messages[0]["role"], "assistant");
        assert_eq!(messages[0]["content"][0]["type"], "thinking");
        assert_eq!(messages[0]["content"][0]["signature"], "sig");
        assert_eq!(messages[0]["content"][1]["type"], "tool_use");
        assert_eq!(messages[1]["role"], "user");
        assert_eq!(messages[1]["content"][0]["type"], "tool_result");
    }

    #[test]
    fn anthropic_accepts_running_desktop_tool_inventory() {
        let input: Value =
            serde_json::from_str(include_str!("../testdata/desktop-anthropic-request.json"))
                .unwrap();
        for kind in ["function", "namespace", "web_search"] {
            let mut request = input.clone();
            request["tools"]
                .as_array_mut()
                .unwrap()
                .retain(|tool| tool["type"] == kind);
            assert!(
                build_anthropic_request("claude-opus-5-5", &request, true).is_ok(),
                "Running Desktop tool category rejected: {kind}"
            );
        }
        assert!(build_anthropic_request("claude-opus-5-5", &input, true).is_ok());
    }

    #[test]
    fn anthropic_accepts_chat_style_nested_function_tools() {
        let anthropic = build_anthropic_request(
            "claude-opus-5-5",
            &json!({
                "input": "hello",
                "tools": [{"type":"function","function":{"name":"shell","description":"run","parameters":{"type":"object"}}}],
                "tool_choice": {"type":"function","function":{"name":"shell"}}
            }),
            true,
        ).unwrap();
        assert_eq!(anthropic["tools"][0]["name"], "shell");
        assert_eq!(anthropic["tools"][0]["input_schema"]["type"], "object");
        assert_eq!(
            anthropic["tool_choice"],
            json!({"type":"tool","name":"shell"})
        );
    }

    #[test]
    fn anthropic_55_catalog_keeps_vision_limits_enabled() {
        let presets: Value = serde_json::from_str(include_str!(
            "../../../packages/bridge-contracts/src/byok-presets.json"
        ))
        .unwrap();
        let models = presets
            .as_array()
            .unwrap()
            .iter()
            .find(|provider| provider["id"] == "anthropic")
            .and_then(|provider| provider["modelDescriptors"].as_array())
            .unwrap();
        for model_id in ["claude-opus-5-5", "claude-sonnet-5-5"] {
            let model = models.iter().find(|model| model["id"] == model_id).unwrap();
            assert_eq!(model["capabilities"]["vision"], true);
            assert_eq!(model["limits"]["max_images"], 600);
            assert_eq!(model["limits"]["max_inline_image_bytes"], 10000000);
        }
    }
}

/// Authenticated read-only catalog lookup. Never generates tokens or follows a redirect.
pub async fn fetch_models(
    provider: &bridge_core::ByokProvider,
    secret: Option<&bridge_platform::vault::Secret>,
) -> Result<Vec<(String, String)>, bridge_core::ErrorCode> {
    use bridge_core::{ErrorCode, ProviderAuthStyle};
    use std::time::Duration;
    let base = validate_endpoint(&provider.base_url, provider.allow_insecure_loopback)
        .map_err(|_| ErrorCode::ByokEndpointInvalid)?;
    let presets: Value = serde_json::from_str(include_str!(
        "../../../packages/bridge-contracts/src/byok-presets.json"
    ))
    .map_err(|_| ErrorCode::ByokConfigInvalid)?;
    let preset = presets.as_array().and_then(|items| {
        items
            .iter()
            .find(|p| p["id"] == provider.id && p["baseUrl"] == base)
    });
    let path = preset
        .and_then(|p| p["discoveryPath"].as_str())
        .unwrap_or("/models");
    let mut endpoint = Url::parse(&base).map_err(|_| ErrorCode::ByokEndpointInvalid)?;
    if provider.id == "qwen" && preset.is_some() {
        endpoint.set_path(path);
    } else {
        endpoint.set_path(&format!(
            "{}{}",
            endpoint.path().trim_end_matches('/'),
            path
        ));
    }
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| ErrorCode::UpstreamUnavailable)?;
    let key = secret
        .map(|s| std::str::from_utf8(s.expose()))
        .transpose()
        .map_err(|_| ErrorCode::ByokCredentialRejected)?;
    if key.is_none() && !(provider.allow_insecure_loopback && is_loopback(&base)) {
        return Err(ErrorCode::ByokCredentialMissing);
    }
    let started = std::time::Instant::now();
    let mut models = std::collections::BTreeMap::new();
    for _ in 0..10 {
        let remaining = Duration::from_secs(10)
            .checked_sub(started.elapsed())
            .ok_or(ErrorCode::UpstreamUnavailable)?;
        let request = client.get(endpoint.clone()).timeout(remaining);
        let request = if let Some(key) = key {
            match provider.auth_style {
                ProviderAuthStyle::Bearer => request.bearer_auth(key),
                ProviderAuthStyle::XApiKey => request
                    .header("x-api-key", key)
                    .header("anthropic-version", "2023-06-01"),
                ProviderAuthStyle::GoogleApiKey => request.header("x-goog-api-key", key),
            }
        } else {
            request
        };
        let mut response = request
            .send()
            .await
            .map_err(|_| ErrorCode::UpstreamUnavailable)?;
        if is_credential_rejection_status(response.status().as_u16()) {
            return Err(ErrorCode::ByokCredentialRejected);
        }
        if !response.status().is_success() {
            return Err(ErrorCode::UpstreamUnavailable);
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| ErrorCode::UpstreamUnavailable)?
        {
            if bytes.len() + chunk.len() > 2_000_000 {
                return Err(ErrorCode::ByokConfigInvalid);
            }
            bytes.extend_from_slice(&chunk);
        }
        let value: Value =
            serde_json::from_slice(&bytes).map_err(|_| ErrorCode::ByokConfigInvalid)?;
        let items = value
            .get("data")
            .or_else(|| value.get("models"))
            .or_else(|| value.get("language_models"))
            .and_then(Value::as_array)
            .ok_or(ErrorCode::ByokConfigInvalid)?;
        for item in items {
            let id = item
                .get("id")
                .or_else(|| item.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim_start_matches("models/");
            if id.is_empty()
                || id.len() > 256
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-/:".contains(&b))
            {
                continue;
            }
            let label = item
                .get("display_name")
                .or_else(|| item.get("displayName"))
                .and_then(Value::as_str)
                .unwrap_or(id);
            models.insert(id.to_owned(), label.chars().take(256).collect::<String>());
            if models.len() > 2000 {
                return Err(ErrorCode::ByokConfigInvalid);
            }
        }
        if let Some(token) = value
            .get("nextPageToken")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            endpoint
                .query_pairs_mut()
                .clear()
                .append_pair("pageToken", token);
        } else if value.get("has_more").and_then(Value::as_bool) == Some(true) {
            let last = value
                .get("last_id")
                .and_then(Value::as_str)
                .ok_or(ErrorCode::ByokConfigInvalid)?;
            endpoint
                .query_pairs_mut()
                .clear()
                .append_pair("after_id", last);
        } else {
            return Ok(models.into_iter().collect());
        }
    }
    // Never report a truncated catalog as complete.
    Err(ErrorCode::ByokConfigInvalid)
}

/// Literal loopback only; hostnames resolving to private networks are not local consent.
pub fn is_loopback(base: &str) -> bool {
    Url::parse(base)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .is_some_and(|host| matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]" | "::1"))
}

/// An explicit, isolated connection probe. No coding history, tool calls, retries or renderer secrets.
pub struct ConnectionProbe {
    pub counters: crate::usage::Counters,
    pub rates: Option<Rates>,
    pub elapsed_ms: u32,
}
pub struct ModelProbe {
    pub model_id: String,
    pub elapsed_ms: u32,
    pub result: Result<ConnectionProbe, bridge_core::ErrorCode>,
}
pub async fn test_connection(
    provider: &bridge_core::ByokProvider,
    secret: Option<&bridge_platform::vault::Secret>,
    model_id: Option<&str>,
) -> Vec<ModelProbe> {
    use futures_util::{StreamExt, stream};
    stream::iter(
        provider
            .models
            .iter()
            .filter(|m| model_id.is_none_or(|id| id == m.id)),
    )
    .map(|model| async move {
        let started = std::time::Instant::now();
        let result = test_model(provider, secret, model).await;
        ModelProbe {
            model_id: model.id.clone(),
            elapsed_ms: result
                .as_ref()
                .map(|probe| probe.elapsed_ms)
                .unwrap_or_else(|_| {
                    u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX)
                }),
            result,
        }
    })
    .buffered(3)
    .collect()
    .await
}
pub async fn test_model(
    provider: &bridge_core::ByokProvider,
    secret: Option<&bridge_platform::vault::Secret>,
    model: &bridge_core::ByokModel,
) -> Result<ConnectionProbe, bridge_core::ErrorCode> {
    use bridge_core::{ErrorCode, ProviderAuthStyle, ProviderProtocol};
    use std::time::{Duration, Instant};
    let base = validate_endpoint(&provider.base_url, provider.allow_insecure_loopback)
        .map_err(|_| ErrorCode::ByokEndpointInvalid)?;
    if secret.is_none() && !(provider.allow_insecure_loopback && is_loopback(&base)) {
        return Err(ErrorCode::ByokCredentialMissing);
    }
    let mut model = model.clone();
    validate_model(&model).map_err(|_| ErrorCode::ByokConfigInvalid)?;
    if model.protocol != provider.protocol {
        return Err(ErrorCode::ByokProtocolUnsupported);
    }
    if let Some(options) = model.request_options.as_mut()
        && let Some(config) = model.reasoning.as_mut()
        && let Some(effort) = config.levels.first()
    {
        options.reasoning_effort = Some(
            serde_json::to_value(effort)
                .map_err(|_| ErrorCode::ByokConfigInvalid)?
                .as_str()
                .unwrap_or("low")
                .into(),
        );
        config.default = *effort;
    }
    model.parameters.clear();
    // Fable counts always-on thinking against the cap before emitting text.
    let output_limit = if model.id == "claude-fable-5-2" {
        1024
    } else {
        256
    };
    let input = serde_json::json!({"input":"Connection check. Reply with exactly this plain text, without quotes, Markdown or any other text: Test successful","max_output_tokens":output_limit,"stream":false,"store":false});
    let mut body =
        crate::byok_request::build(&provider.id, &model, &input, "bridge-connection-test")
            .map_err(|_| ErrorCode::ByokProtocolUnsupported)?;
    if model.protocol != ProviderProtocol::GeminiGenerateContent {
        body["stream"] = serde_json::json!(false);
        body.as_object_mut().unwrap().remove("stream_options");
    }
    let path = endpoint_for_model(model.protocol, &model.id)
        .map_err(|_| ErrorCode::ByokProtocolUnsupported)?
        .replace(":streamGenerateContent", ":generateContent");
    let endpoint = format!("{}{}", base.trim_end_matches('/'), path);
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_millis(
            provider.transport.connect_timeout_ms.into(),
        ))
        .read_timeout(Duration::from_millis(
            provider.transport.total_timeout_ms.into(),
        ))
        .timeout(Duration::from_millis(
            provider.transport.total_timeout_ms.into(),
        ))
        .build()
        .map_err(|_| ErrorCode::UpstreamUnavailable)?;
    let mut request = client.post(endpoint).json(&body);
    if let Some(secret) = secret {
        let key =
            std::str::from_utf8(secret.expose()).map_err(|_| ErrorCode::ByokCredentialRejected)?;
        request = match provider.auth_style {
            ProviderAuthStyle::Bearer => request.bearer_auth(key),
            ProviderAuthStyle::XApiKey => request
                .header("x-api-key", key)
                .header("anthropic-version", "2023-06-01"),
            ProviderAuthStyle::GoogleApiKey => request.header("x-goog-api-key", key),
        };
    }
    let mut rates = model.pricing.clone();
    if let Some(policy) = rates.as_mut().and_then(|rates| rates.byok_policy.as_mut()) {
        policy.cache_mode = model
            .request_options
            .as_ref()
            .map(|o| o.cache_mode.clone())
            .unwrap_or_else(|| "implicit".into());
        policy.service_tier = body["service_tier"].as_str().unwrap_or("standard").into();
        if provider.id == "qwen" && policy.cache_mode == "explicit_5m" {
            policy.service_tier = "explicit-cache".into();
        }
        if crate::byok_request::mixed_cache_ttls(&body) {
            policy.cache_mode = "mixed".into();
        }
    }
    crate::byok_pricing::freeze_time(&mut rates);
    let started = Instant::now();
    let mut response = tokio::time::timeout(
        Duration::from_millis(provider.transport.response_headers_timeout_ms.into()),
        request.send(),
    )
    .await
    .map_err(|_| ErrorCode::UpstreamUnavailable)?
    .map_err(|_| ErrorCode::UpstreamUnavailable)?;
    if is_credential_rejection_status(response.status().as_u16()) {
        return Err(ErrorCode::ByokCredentialRejected);
    }
    if !response.status().is_success() {
        return Err(ErrorCode::UpstreamUnavailable);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| ErrorCode::UpstreamUnavailable)?
    {
        if bytes.len() + chunk.len() > 256 * 1024 {
            return Err(ErrorCode::PayloadTooLarge);
        }
        bytes.extend_from_slice(&chunk);
    }
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|_| ErrorCode::UpstreamUnavailable)?;
    if !connection_reply_valid(model.protocol, &value) {
        return Err(ErrorCode::UpstreamUnavailable);
    }
    let usage = value
        .get("usage")
        .or_else(|| value.get("usageMetadata"))
        .unwrap_or(&Value::Null);
    let mut counters = crate::byok_pricing::counters(usage, model.protocol);
    counters.service_tier = value["service_tier"]
        .as_str()
        .or_else(|| usage["service_tier"].as_str())
        .map(str::to_owned);
    Ok(ConnectionProbe {
        counters,
        rates,
        elapsed_ms: u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX),
    })
}

/// Only final assistant text can satisfy the challenge. Never search the raw JSON:
/// prompts, reasoning, tools and error descriptions can contain the expected words.
fn connection_reply_valid(protocol: ProviderProtocol, value: &Value) -> bool {
    const EXPECTED: &str = "Test successful";
    let failed = |v: &Value| {
        v.get("error").is_some_and(|e| !e.is_null())
            || v.get("refusal")
                .is_some_and(|v| !v.is_null() && v.as_str() != Some(""))
    };
    if failed(value)
        || value
            .pointer("/base_resp/status_code")
            .is_some_and(|code| code.as_i64() != Some(0))
        || value
            .pointer("/promptFeedback/blockReason")
            .is_some_and(|reason| !reason.is_null())
    {
        return false;
    }
    let mut text = String::new();
    let valid = match protocol {
        ProviderProtocol::Responses | ProviderProtocol::LocalNative => {
            value["status"] == "completed"
                && value["output"].as_array().is_some_and(|items| {
                    let mut messages = 0;
                    for item in items {
                        if failed(item) {
                            return false;
                        }
                        match item["type"].as_str() {
                            Some("reasoning") => continue,
                            Some("message")
                                if item["role"] == "assistant"
                                    && item.get("status").is_none_or(|s| s == "completed") =>
                            {
                                messages += 1;
                                let Some(parts) = item["content"].as_array() else {
                                    return false;
                                };
                                for part in parts {
                                    if part["type"] != "output_text" || failed(part) {
                                        return false;
                                    }
                                    let Some(chunk) = part["text"].as_str() else {
                                        return false;
                                    };
                                    text.push_str(chunk);
                                }
                            }
                            _ => return false,
                        }
                    }
                    messages == 1
                })
        }
        ProviderProtocol::AnthropicMessages => {
            value["type"] == "message"
                && value["role"] == "assistant"
                && value["stop_reason"] == "end_turn"
                && value["content"].as_array().is_some_and(|parts| {
                    for part in parts {
                        if failed(part) {
                            return false;
                        }
                        match part["type"].as_str() {
                            Some("thinking" | "redacted_thinking") => continue,
                            Some("text") => {
                                let Some(chunk) = part["text"].as_str() else {
                                    return false;
                                };
                                text.push_str(chunk);
                            }
                            _ => return false,
                        }
                    }
                    true
                })
        }
        ProviderProtocol::ChatCompletions => value["choices"].as_array().is_some_and(|choices| {
            if choices.len() != 1 {
                return false;
            }
            let choice = &choices[0];
            let message = &choice["message"];
            if choice["finish_reason"] != "stop"
                || failed(choice)
                || failed(message)
                || message["role"] != "assistant"
                || message
                    .get("tool_calls")
                    .is_some_and(|v| !v.is_null() && v.as_array().is_none_or(|a| !a.is_empty()))
                || message.get("function_call").is_some_and(|v| !v.is_null())
            {
                return false;
            }
            if let Some(content) = message["content"].as_str() {
                text.push_str(content);
                true
            } else {
                false
            }
        }),
        ProviderProtocol::GeminiGenerateContent => {
            value["candidates"].as_array().is_some_and(|candidates| {
                if candidates.len() != 1 {
                    return false;
                }
                let candidate = &candidates[0];
                if candidate["finishReason"] != "STOP"
                    || candidate["content"]["role"] != "model"
                    || failed(candidate)
                {
                    return false;
                }
                candidate["content"]["parts"]
                    .as_array()
                    .is_some_and(|parts| {
                        for part in parts {
                            if failed(part)
                                || part.get("functionCall").is_some()
                                || part.get("inlineData").is_some()
                            {
                                return false;
                            }
                            if part["thought"] == true {
                                continue;
                            }
                            let Some(chunk) = part["text"].as_str() else {
                                return false;
                            };
                            text.push_str(chunk);
                        }
                        true
                    })
            })
        }
    };
    // Transport/model line endings are harmless; extra prose/quotes/formatting are not.
    valid && text.trim() == EXPECTED
}

#[cfg(test)]
mod connection_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn connection_challenge_checks_only_completed_assistant_text_for_every_protocol() {
        let cases = [
            (
                ProviderProtocol::Responses,
                json!({"status":"completed","output":[{"type":"reasoning","summary":[]},{"type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":"Test "},{"type":"output_text","text":"successful\n"}]}]}),
            ),
            (
                ProviderProtocol::LocalNative,
                json!({"status":"completed","output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Test successful"}]}]}),
            ),
            (
                ProviderProtocol::AnthropicMessages,
                json!({"type":"message","role":"assistant","stop_reason":"end_turn","content":[{"type":"thinking","thinking":"Checking..."},{"type":"text","text":"Test successful"}]}),
            ),
            (
                ProviderProtocol::ChatCompletions,
                json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":"Test successful"}}]}),
            ),
            (
                ProviderProtocol::GeminiGenerateContent,
                json!({"candidates":[{"finishReason":"STOP","content":{"role":"model","parts":[{"text":"Thinking","thought":true},{"text":"Test successful"}]}}]}),
            ),
        ];
        for (protocol, response) in cases {
            assert!(connection_reply_valid(protocol, &response), "{protocol:?}");
            let mut error = response.clone();
            error["error"] = json!({"message":"Test successful"});
            assert!(!connection_reply_valid(protocol, &error));
            let mut error = response.clone();
            error["base_resp"] = json!({"status_code": 2013});
            assert!(!connection_reply_valid(protocol, &error));
            for wrong in [
                "",
                "Model not available",
                "**Test successful**",
                "Test successful. Sorry, access denied",
                "test successful",
                "\"Test successful\"",
            ] {
                let mut wrong_response = response.clone();
                fn replace_text(v: &mut Value, text: &str) {
                    match v {
                        Value::Object(map) => {
                            for (key, value) in map.iter_mut() {
                                if key == "text" || key == "content" && value.is_string() {
                                    *value = json!(text);
                                } else {
                                    replace_text(value, text);
                                }
                            }
                        }
                        Value::Array(items) => {
                            for item in items {
                                replace_text(item, text);
                            }
                        }
                        _ => {}
                    }
                }
                replace_text(&mut wrong_response, wrong);
                assert!(!connection_reply_valid(protocol, &wrong_response));
            }
        }
    }

    #[test]
    fn success_marker_in_reasoning_errors_echoes_or_incomplete_output_never_passes() {
        for response in [
            json!({"status":"completed","input":"Test successful","output":[]}),
            json!({"status":"incomplete","output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Test successful"}]}]}),
            json!({"status":"completed","output":[{"type":"reasoning","summary":[{"text":"Test successful"}]}]}),
            json!({"status":"completed","output":[{"type":"message","role":"user","content":[{"type":"output_text","text":"Test successful"}]}]}),
            json!({"status":"completed","output":[{"type":"message","role":"assistant","content":[{"type":"refusal","refusal":"Test successful"}]}]}),
        ] {
            assert!(!connection_reply_valid(
                ProviderProtocol::Responses,
                &response
            ));
        }
        assert!(!connection_reply_valid(
            ProviderProtocol::ChatCompletions,
            &json!({"choices":[{"finish_reason":"length","message":{"role":"assistant","content":"Test successful"}}]})
        ));
        assert!(!connection_reply_valid(
            ProviderProtocol::GeminiGenerateContent,
            &json!({"candidates":[{"finishReason":"STOP","content":{"role":"model","parts":[{"text":"Test successful","thought":true}]}}]})
        ));
    }
}

pub fn test_timestamp() -> String {
    chrono::Utc::now().to_rfc3339()
}
