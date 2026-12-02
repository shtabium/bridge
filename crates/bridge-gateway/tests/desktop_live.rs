//! Opt-in Desktop-to-provider probe. Never runs as part of a normal test suite.
//! The caller supplies an isolated Desktop thread and either an OS-vault reference or reader command.
use bridge_core::*;
use bridge_gateway::{scoped::ThreadScopedResolver, *};
use bridge_platform::vault::Secret;
use bridge_services::{responses::ResponsesAdapter, usage::Counters};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

struct VaultCommand {
    reference: String,
    command: Option<String>,
    args: Vec<String>,
}
impl CredentialSource for VaultCommand {
    fn get(&self, reference: &CredentialRef) -> Result<Secret, ErrorCode> {
        if reference.0 != self.reference {
            return Err(ErrorCode::AuthRequired);
        }
        let Some(command) = &self.command else {
            use bridge_platform::vault::{CredentialVault, PlatformVault};
            return PlatformVault::default()
                .get(&self.reference)
                .map_err(|_| ErrorCode::ByokCredentialMissing);
        };
        let result = std::process::Command::new(command)
            .args(&self.args)
            .output()
            .map_err(|_| ErrorCode::ByokCredentialMissing)?;
        if !result.status.success() {
            return Err(ErrorCode::ByokCredentialMissing);
        }
        Secret::new(result.stdout).map_err(|_| ErrorCode::ByokCredentialMissing)
    }
}
/// Opt-in structural diagnostics for this isolated probe only. Never record
/// provider text, signatures or tool arguments; the production transport is unchanged.
struct ShapeTransport {
    inner: ResponsesAdapter,
    path: PathBuf,
}
impl bridge_services::responses::ResponsesTransport for ShapeTransport {
    fn send(
        &self,
        body: axum::body::Bytes,
        credential: Secret,
        reference: CredentialRef,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<
                        bridge_services::responses::UpstreamResponse,
                        bridge_services::responses::UpstreamError,
                    >,
                > + Send
                + '_,
        >,
    > {
        self.inner.send(body, credential, reference)
    }
    fn send_byok(
        &self,
        endpoint: Option<&str>,
        protocol: ProviderProtocol,
        auth: ProviderAuthStyle,
        body: axum::body::Bytes,
        credential: Secret,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<
                        bridge_services::responses::UpstreamResponse,
                        bridge_services::responses::UpstreamError,
                    >,
                > + Send
                + '_,
        >,
    > {
        use futures_util::StreamExt;
        let path = self.path.clone();
        let future = self
            .inner
            .send_byok(endpoint, protocol, auth, body, credential);
        Box::pin(async move {
            let mut response = future.await?;
            let mut upstream = response.body;
            let mut kinds = std::collections::BTreeMap::new();
            kinds.insert(
                "exec".into(),
                bridge_services::byok_request::ToolIdentity {
                    namespace: None,
                    name: "exec".into(),
                    custom: true,
                    search: false,
                },
            );
            let mut parser = bridge_services::byok_stream::ResponseStream::new(
                protocol,
                "probe".into(),
                kinds,
                1_048_576,
            );
            let record = move |value: Value| {
                use std::io::Write;
                let mut file = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path)
                    .unwrap();
                writeln!(file, "{value}").unwrap();
            };
            record(json!({"http_status":response.status,"content_type":response.content_type}));
            response.body = Box::pin(async_stream::stream! {
                let mut buffer=Vec::new();
                while let Some(chunk)=upstream.next().await {
                    if let Ok(bytes)=&chunk {
                        buffer.extend_from_slice(bytes);
                        while let Some((end,width))=buffer.windows(2).position(|w|w==b"\n\n").map(|i|(i,2)).into_iter().chain(buffer.windows(4).position(|w|w==b"\r\n\r\n").map(|i|(i,4))).min_by_key(|v|v.0) {
                            let frame=buffer.drain(..end+width).collect::<Vec<_>>();
                            let text=String::from_utf8_lossy(&frame);
                            let data=text.lines().filter_map(|l|l.strip_prefix("data:").map(str::trim_start)).collect::<Vec<_>>().join("\n");
                            if let Ok(value)=serde_json::from_str::<Value>(&data) {
                                let candidates=value["candidates"].as_array().into_iter().flatten().map(|c|json!({"keys":c.as_object().map(|m|m.keys().cloned().collect::<Vec<_>>()),"finish_reason":c["finishReason"],"parts":c["content"]["parts"].as_array().into_iter().flatten().map(|p|json!({"keys":p.as_object().map(|m|m.keys().cloned().collect::<Vec<_>>()),"call_name":p["functionCall"]["name"],"argument_keys":p["functionCall"]["args"].as_object().map(|m|m.keys().cloned().collect::<Vec<_>>()),"call_keys":p["functionCall"].as_object().map(|m|m.keys().cloned().collect::<Vec<_>>()),"args_object":p["functionCall"]["args"].is_object(),"has_input_string":p["functionCall"]["args"]["input"].is_string()})).collect::<Vec<_>>()})).collect::<Vec<_>>();
                                record(json!({"frame_keys":value.as_object().map(|m|m.keys().cloned().collect::<Vec<_>>()),"candidates":candidates,"has_error":value.get("error").is_some_and(|v|!v.is_null()),"error_code":value["error"]["code"],"usage":{"input":value["usageMetadata"]["promptTokenCount"],"output":value["usageMetadata"]["candidatesTokenCount"],"thinking":value["usageMetadata"]["thoughtsTokenCount"],"total":value["usageMetadata"]["totalTokenCount"]}}));
                            } else {record(json!({"non_json_frame":true,"bytes":data.len()}));}
                        }
                        if let Err(error)=parser.feed(bytes) {record(json!({"translation_feed_error":format!("{error:?}")}));}
                    } else {record(json!({"transport_read_error":true}));}
                    yield chunk;
                }
                record(json!({"translation_finish_error":parser.finish().err().map(|e|format!("{e:?}")),"unframed_bytes":buffer.len()}));
            });
            Ok(response)
        })
    }
}

#[derive(Default)]
struct ProbeSink {
    state: Mutex<(u32, u32, u32)>,
    private: Mutex<std::collections::HashMap<(String, String), Value>>,
}
impl MetadataSink for ProbeSink {
    fn provider_continuation(
        &self,
        _: &FrozenRequest,
        origin: &str,
        item: &str,
    ) -> Result<Option<Value>, ErrorCode> {
        Ok(self
            .private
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
        self.private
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
        outcome: RequestOutcome,
        _: Option<Counters>,
        _: Option<&str>,
    ) -> Result<(), ErrorCode> {
        let mut state = self.state.lock().unwrap();
        match outcome {
            RequestOutcome::Running => state.0 += 1,
            RequestOutcome::CompletionObserved => state.1 += 1,
            _ => state.2 += 1,
        }
        Ok(())
    }
}
#[tokio::test]
#[ignore = "paid live probe: explicit authorization, Desktop and OS credential reader required"]
async fn desktop_provider_live_probe() {
    let path = PathBuf::from(
        std::env::var_os("BRIDGE_DESKTOP_PROBE_CONFIG").expect("Explicit probe config required"),
    );
    let config: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let provider = config["provider"]
        .as_str()
        .unwrap_or("anthropic")
        .to_owned();
    let reference = format!("byok.{provider}");
    let model: ByokModel = serde_json::from_value(config["model"].clone()).unwrap();
    let endpoint = config["endpoint"].as_str().unwrap().to_owned();
    assert!(
        endpoint.starts_with("https://"),
        "Live endpoint must use HTTPS"
    );
    let resolver = Arc::new(ThreadScopedResolver::default());
    let context = serde_json::from_str::<MutationEnvelope>(include_str!(
        "../../../packages/bridge-contracts/src/request-fixture.json"
    ))
    .unwrap()
    .context;
    let issued = resolver
        .issue_byok(
            context,
            1,
            provider.clone(),
            ModelRef {
                provider_id: provider.clone(),
                model_id: model.id.clone(),
            },
            model.protocol,
            endpoint,
            serde_json::from_value(config["auth_style"].clone()).unwrap(),
            CredentialRef(reference.clone()),
            model,
            180,
        )
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let sink = Arc::new(ProbeSink::default());
    let state = GatewayState::new(
        address,
        resolver,
        Arc::new(VaultCommand {
            reference,
            command: config["credential_command"].as_str().map(str::to_owned),
            args: config
                .get("credential_args")
                .map(|v| serde_json::from_value(v.clone()).unwrap())
                .unwrap_or_default(),
        }),
        if let Some(path) = config["shape_file"].as_str() {
            Arc::new(ShapeTransport {
                inner: ResponsesAdapter::new().unwrap(),
                path: PathBuf::from(path),
            }) as Arc<dyn bridge_services::responses::ResponsesTransport>
        } else {
            Arc::new(ResponsesAdapter::new().unwrap())
        },
        sink.clone(),
        GatewayLimits::default(),
    )
    .unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });
    let ready = PathBuf::from(config["ready_file"].as_str().unwrap());
    let token = ready.with_extension("token");
    let done = ready.with_extension("done");
    // This is a disposable local gateway bearer, never the upstream key.
    // The engine reads it through command auth; no bearer enters renderer state.
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&token)
            .unwrap();
        file.write_all(issued.bearer.expose()).unwrap();
    }
    #[cfg(not(unix))]
    std::fs::write(&token, issued.bearer.expose()).unwrap();
    std::fs::write(
        &ready,
        serde_json::to_vec(&json!({"port":address.port()})).unwrap(),
    )
    .unwrap();
    println!(
        "Isolated Desktop gateway ready; upstream credentials remain in OS storage/in-memory transport."
    );
    let deadline = tokio::time::Instant::now() + Duration::from_secs(600);
    while !done.exists() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let desktop_verified = std::fs::read(&done)
        .ok()
        .and_then(|v| serde_json::from_slice::<Value>(&v).ok())
        .is_some_and(|v| v["desktop_verified"] == true);
    let state = *sink.state.lock().unwrap();
    println!(
        "Live gateway outcomes: admitted={}, completed={}, failed_or_unknown={}",
        state.0, state.1, state.2
    );
    server.abort();
    let _ = std::fs::remove_file(token);
    let _ = std::fs::remove_file(ready);
    let _ = std::fs::remove_file(done);
    assert!(
        desktop_verified,
        "Desktop acceptance was not confirmed by the probe controller"
    );
    assert!(state.1 > 0, "No successful live inference observed");
    assert_eq!(
        state.2, 0,
        "Live stream failed or delivery remained unknown"
    );
}
