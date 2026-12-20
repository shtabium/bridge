//! Content-free preference channel, independent of Control and native routing.
use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

#[derive(Deserialize, Debug)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum LanguageRequest {
    Get,
    Set {
        preference: String,
        expected_revision: u32,
        operation_id: String,
    },
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    request_id: String,
    generation: u32,
    language: LanguageRequest,
}
const LANGUAGE_BINDING: &str = "shtabiumBridgeLanguage";
pub(super) struct LanguageService {
    active: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl LanguageService {
    pub(super) fn running(&self) -> bool {
        self.worker
            .as_ref()
            .is_some_and(|worker| !worker.is_finished())
    }

    pub(super) fn start(
        session: &DesktopUiSession,
        handler: impl Fn(&LanguageRequest) -> Result<bridge_core::UiLanguage, String> + Send + 'static,
    ) -> Result<Self, String> {
        let mut connection = CdpConnection::connect(&session.target, &session.authority)?;
        connection.command("Runtime.enable", json!({}))?;
        connection.command(
            "Runtime.addBinding",
            json!({"name":LANGUAGE_BINDING,"executionContextName":WORLD}),
        )?;
        connection.finish_attach();
        let active = Arc::new(AtomicBool::new(true));
        let running = active.clone();
        let world = session.isolated_world.clone();
        let generation = session.context.process_generation;
        let installation = session.installation.clone();
        let authority = session.authority.clone();
        let worker = std::thread::spawn(move || {
            let mut observed = None;
            let mut next_observation = Instant::now();
            // Bounded session receipts prevent duplicate effects; uncertain replies
            // reconcile with Get, including after reconnection, never another Set.
            let mut operations =
                HashMap::<String, (String, Result<bridge_core::UiLanguage, String>)>::new();
            while running.load(Ordering::SeqCst) {
                let event = match connection.next_event_with_deadline(Duration::from_millis(100)) {
                    Ok(event) => event,
                    Err(_) => break,
                };
                if event["method"] == "Runtime.executionContextsCleared"
                    || (event["method"] == "Runtime.executionContextDestroyed"
                        && event["params"]["executionContextUniqueId"] == world.unique_id)
                {
                    break;
                }
                if Instant::now() >= next_observation {
                    next_observation = Instant::now() + Duration::from_secs(1);
                    if let Ok(value) = handler(&LanguageRequest::Get) {
                        let value = json!(value);
                        if observed.as_ref() != Some(&value) {
                            let result = connection.command("Runtime.evaluate", json!({"expression":format!("globalThis.__shtabiumBridgeHostLanguageChanged?.({value})"),"uniqueContextId":world.unique_id,"returnByValue":true}));
                            if connection.is_broken() {
                                break;
                            }
                            if result.is_ok() {
                                observed = Some(value);
                            }
                        }
                    }
                }
                let params = &event["params"];
                if event["method"] != "Runtime.bindingCalled"
                    || params["name"] != LANGUAGE_BINDING
                    || params["executionContextId"].as_u64() != Some(world.id)
                {
                    continue;
                }
                let Some(raw) = params["payload"].as_str().filter(|raw| raw.len() <= 2048) else {
                    continue;
                };
                let Ok(request) = serde_json::from_str::<Request>(raw) else {
                    continue;
                };
                if request.generation != generation || !valid_request_id(&request.request_id) {
                    continue;
                }
                let reply = if !verify_listener(&installation, authority.address.port())
                    .is_ok_and(|current| current == authority)
                {
                    Err("Desktop process changed; language was preserved".into())
                } else if let LanguageRequest::Set { operation_id, .. } = &request.language {
                    let fingerprint = format!("{:?}", request.language);
                    if let Some((previous, result)) = operations.get(operation_id) {
                        if previous == &fingerprint {
                            result.clone()
                        } else {
                            Err("Language operation identity conflict".into())
                        }
                    } else if !valid_request_id(operation_id) || operations.len() >= 1024 {
                        Err("Invalid language operation or session limit reached".into())
                    } else {
                        let result = handler(&request.language);
                        operations.insert(operation_id.clone(), (fingerprint, result.clone()));
                        result
                    }
                } else {
                    handler(&request.language)
                };
                let expression = match reply {
                    Ok(value) => format!(
                        "globalThis.__shtabiumBridgeHostResolve?.({}, {})",
                        json!(request.request_id),
                        json!(value)
                    ),
                    Err(error) => format!(
                        "globalThis.__shtabiumBridgeHostReject?.({}, {})",
                        json!(request.request_id),
                        json!(error)
                    ),
                };
                let _ = connection.command("Runtime.evaluate",json!({"expression":expression,"uniqueContextId":world.unique_id,"returnByValue":true}));
                if connection.is_broken() {
                    break;
                }
            }
            let _ = connection.command("Runtime.removeBinding", json!({"name":LANGUAGE_BINDING}));
        });
        Ok(Self {
            active,
            worker: Some(worker),
        })
    }
}
impl Drop for LanguageService {
    fn drop(&mut self) {
        self.active.store(false, Ordering::SeqCst);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
