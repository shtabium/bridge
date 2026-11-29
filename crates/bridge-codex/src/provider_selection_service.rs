//! Independent binding consumer: route RPCs can wait on provider selection.
use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

const SELECTION_BINDING: &str = "shtabiumBridgeProviderSelection";

pub(super) struct ProviderSelectionService {
    active: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl ProviderSelectionService {
    pub(super) fn running(&self) -> bool {
        self.worker
            .as_ref()
            .is_some_and(|worker| !worker.is_finished())
    }

    pub(super) fn start(
        session: &DesktopUiSession,
        handler: impl Fn(&crate::config::ProviderSelectionRequest) -> Result<Value, String>
        + Send
        + 'static,
    ) -> Result<Self, String> {
        let mut connection = CdpConnection::connect(&session.target, &session.authority)?;
        connection.command("Runtime.enable", json!({}))?;
        connection.command(
            "Runtime.addBinding",
            json!({"name":SELECTION_BINDING,"executionContextName":WORLD}),
        )?;
        connection.finish_attach();
        let active = Arc::new(AtomicBool::new(true));
        let running = active.clone();
        let world = session.isolated_world.clone();
        let generation = session.context.process_generation;
        let installation = session.installation.clone();
        let authority = session.authority.clone();
        let worker = std::thread::spawn(move || {
            while running.load(Ordering::SeqCst) {
                let Ok(event) = connection.next_event_with_deadline(Duration::from_millis(250))
                else {
                    break;
                };
                if event["method"] == "Runtime.executionContextsCleared"
                    || (event["method"] == "Runtime.executionContextDestroyed"
                        && event["params"]["executionContextUniqueId"] == world.unique_id)
                {
                    break;
                }
                let params = &event["params"];
                if event["method"] != "Runtime.bindingCalled"
                    || params["name"] != SELECTION_BINDING
                    || params["executionContextId"].as_u64() != Some(world.id)
                {
                    continue;
                }
                let Some(raw) = params["payload"].as_str().filter(|raw| raw.len() <= 4096) else {
                    continue;
                };
                let Ok(request) = serde_json::from_str::<SelectionBindingRequest>(raw) else {
                    continue;
                };
                if request.generation != generation || !valid_request_id(&request.request_id) {
                    continue;
                }
                // Match the retained process and isolated generation before any disk effect.
                let reply = if verify_listener(&installation, authority.address.port())
                    .is_ok_and(|current| current == authority)
                {
                    handler(&request.selection)
                } else {
                    Err("Desktop process changed; provider selection was preserved".into())
                };
                let expression = match reply {
                    Ok(value) => format!(
                        "globalThis.__shtabiumBridgeHostResolve?.({}, {})",
                        json!(request.request_id),
                        value
                    ),
                    Err(error) => format!(
                        "globalThis.__shtabiumBridgeHostReject?.({}, {})",
                        json!(request.request_id),
                        json!(error)
                    ),
                };
                if connection.command("Runtime.evaluate", json!({"expression":expression,"uniqueContextId":world.unique_id,"returnByValue":true})).is_err() { break; }
            }
            let _ = connection.command("Runtime.removeBinding", json!({"name":SELECTION_BINDING}));
        });
        Ok(Self {
            active,
            worker: Some(worker),
        })
    }
}

impl Drop for ProviderSelectionService {
    fn drop(&mut self) {
        self.active.store(false, Ordering::SeqCst);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
