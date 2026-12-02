//! Opt-in local Desktop regression. No upstream network, real credentials or tool execution.
use axum::{Router, body::Bytes, routing::post};
use bridge_core::*;
use bridge_gateway::{scoped::ThreadScopedResolver, *};
use bridge_platform::vault::Secret;
use bridge_services::{responses::ResponsesAdapter, usage::Counters};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

struct Credentials;
impl CredentialSource for Credentials {
    fn get(&self, _: &CredentialRef) -> Result<Secret, ErrorCode> {
        Ok(Secret::new(b"local-synthetic-key".to_vec()).unwrap())
    }
}
#[derive(Default)]
struct Sink(Mutex<HashMap<(String, String), Value>>);
impl MetadataSink for Sink {
    fn provider_continuation(
        &self,
        _: &FrozenRequest,
        origin: &str,
        item: &str,
    ) -> Result<Option<Value>, ErrorCode> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .get(&(origin.into(), item.into()))
            .cloned())
    }
    fn save_provider_continuation(
        &self,
        _: &FrozenRequest,
        origin: &str,
        item: &str,
        value: &Value,
    ) -> Result<(), ErrorCode> {
        self.0
            .lock()
            .unwrap()
            .insert((origin.into(), item.into()), value.clone());
        Ok(())
    }
    fn admit(&self, _: &FrozenRequest) -> Result<(), ErrorCode> {
        Ok(())
    }
    fn record(
        &self,
        _: &FrozenRequest,
        _: RequestOutcome,
        _: Option<Counters>,
        _: Option<&str>,
    ) -> Result<(), ErrorCode> {
        Ok(())
    }
}

#[tokio::test]
#[ignore = "requires owner's running debug Desktop and BRIDGE_DESKTOP_PROBE_DIR; synthetic local inference only"]
async fn portable_history_in_running_desktop() {
    let directory = std::path::PathBuf::from(
        std::env::var("BRIDGE_DESKTOP_PROBE_DIR").expect("explicit probe directory"),
    );
    std::fs::create_dir_all(&directory).unwrap();
    for name in ["stop", "selection", "selected", "ready.json"] {
        let _ = std::fs::remove_file(directory.join(name));
    }
    let observations = Arc::new(Mutex::new(Vec::<Value>::new()));
    let upstream = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_address = upstream.local_addr().unwrap();
    let mut app = Router::new();
    for path in ["/v1/messages", "/v1/chat/completions", "/v1/responses"] {
        let observed = observations.clone();
        app=app.route(path,post(move |body:Bytes| {let observed=observed.clone(); async move {
            let input:Value=serde_json::from_slice(&body).unwrap();
            let text=input.to_string();
            let protocol=if input.get("messages").is_some(){if input.get("max_tokens").is_some() && input.get("stream_options").is_none(){"anthropic"}else{"chat"}}else{"responses"};
            observed.lock().unwrap().push(json!({"protocol":protocol,"model":input["model"],"hasPriorAnswer":text.contains("Local synthetic answer"),"hasOwnSignature":text.contains("local-signature"),"hasForeignMarker":text.contains("bridge-anthropic:"),"toolBytes":input.get("tools").map(|v|v.to_string().len())}));
            let events=match protocol {
                "anthropic"=>vec![
                    json!({"type":"message_start","message":{"usage":{"input_tokens":10,"output_tokens":0}}}),
                    json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"Local reasoning","signature":"local-signature"}}),
                    json!({"type":"content_block_stop","index":0}),
                    json!({"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}),
                    json!({"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Local synthetic answer A."}}),
                    json!({"type":"content_block_stop","index":1}),
                    json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":4}}),
                    json!({"type":"message_stop"})],
                "chat"=>vec![json!({"choices":[{"index":0,"delta":{"content":"Local synthetic answer B."},"finish_reason":null}]}),json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}],"usage":{"prompt_tokens":12,"completion_tokens":4,"total_tokens":16}})],
                _=>vec![json!({"type":"response.output_item.done","output_index":0,"item":{"id":"msg_portable_response","type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":"Local synthetic answer C.","annotations":[]}]}}),json!({"type":"response.completed","response":{"id":"resp_portable","status":"completed","output":[],"usage":{"input_tokens":14,"output_tokens":4,"total_tokens":18}}})],
            };
            let mut frames=events.iter().map(|v|format!("data: {v}\n\n")).collect::<String>();
            if protocol=="chat" {frames.push_str("data: [DONE]\n\n");}
            ([("content-type","text/event-stream")],frames)
        }}));
    }
    let upstream_task = tokio::spawn(async move { axum::serve(upstream, app).await.unwrap() });
    let resolver = Arc::new(ThreadScopedResolver::default());
    let mut context = serde_json::from_str::<MutationEnvelope>(include_str!(
        "../../../packages/bridge-contracts/src/request-fixture.json"
    ))
    .unwrap()
    .context;
    context.session_id = Some(SessionId("desktop-portable-local".into()));
    let presets: Value = serde_json::from_str(include_str!(
        "../../../packages/bridge-contracts/src/byok-presets.json"
    ))
    .unwrap();
    let template = presets
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "anthropic")
        .unwrap()["modelDescriptors"][0]
        .clone();
    let issue = |selection: &str, revision| {
        let mut model: ByokModel = serde_json::from_value(template.clone()).unwrap();
        model.protocol = match selection {
            "chat" => ProviderProtocol::ChatCompletions,
            "responses" => ProviderProtocol::Responses,
            _ => ProviderProtocol::AnthropicMessages,
        };
        model.id = match selection {
            "chat" => "local-chat-model",
            "responses" => "local-response-model",
            _ => "claude-opus-5-5",
        }
        .into();
        model.reasoning = None;
        model.parameters.clear();
        model.parameters.insert("cache.mode".into(), "off".into());
        model.request_options = None;
        let path = match selection {
            "chat" => "chat/completions",
            "responses" => "responses",
            _ => "messages",
        };
        resolver
            .issue_byok(
                context.clone(),
                revision,
                selection.into(),
                ModelRef {
                    provider_id: selection.into(),
                    model_id: model.id.clone(),
                },
                model.protocol,
                format!("http://{upstream_address}/v1/{path}"),
                ProviderAuthStyle::Bearer,
                CredentialRef(format!("byok.{selection}")),
                model,
                180,
            )
            .unwrap()
    };
    let credential = issue("anthropic", 1);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let state = GatewayState::new(
        address,
        resolver.clone(),
        Arc::new(Credentials),
        Arc::new(ResponsesAdapter::new().unwrap()),
        Arc::new(Sink::default()),
        GatewayLimits::default(),
    )
    .unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });
    std::fs::write(directory.join("ready.json"),json!({"address":address.to_string(),"bearer":std::str::from_utf8(credential.bearer.expose()).unwrap()}).to_string()).unwrap();
    let mut revision = 1;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(300);
    loop {
        if directory.join("stop").exists() {
            break;
        }
        if let Ok(selection) = std::fs::read_to_string(directory.join("selection")) {
            std::fs::remove_file(directory.join("selection")).unwrap();
            let selection = selection.trim();
            assert!(["chat", "responses", "anthropic"].contains(&selection));
            resolver.stage_switch(&context).unwrap();
            revision += 1;
            let _credential = issue(selection, revision);
            resolver.finish_rebind(&context).unwrap();
            std::fs::write(directory.join("selected"), selection).unwrap();
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "Desktop probe deadline"
        );
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let result = observations.lock().unwrap().clone();
    std::fs::write(
        directory.join("observed.json"),
        serde_json::to_vec_pretty(&result).unwrap(),
    )
    .unwrap();
    assert!(
        result.len() >= 4,
        "exercise Anthropic, chat, Responses and return to Anthropic"
    );
    assert!(result.iter().any(|v| v["protocol"] == "responses"
        && v["hasPriorAnswer"] == true
        && v["hasForeignMarker"] == false));
    assert!(
        result.last().unwrap()["hasOwnSignature"] == true,
        "own signature must survive the round trip"
    );
    server.abort();
    upstream_task.abort();
}
