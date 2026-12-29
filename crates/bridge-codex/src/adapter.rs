use crate::capability::{
    CapabilityGraph, CapabilityPlan, CapabilityPlanVerifier, RouteCapabilityProvider,
};
use crate::cdp::{CdpConnection, Target, is_official_main_url, list_targets, scoped_main_target};
use bridge_core::support::SupportAction;
use bridge_core::{
    Capabilities, Command, Context, MutationEnvelope, OperationId, OperationResult, OperationState,
    Snapshot, validate_request,
};
use bridge_platform::{DesktopInstallation, EndpointAuthority, verify_listener};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
const WORLD: &str = "shtabium-bridge";
const BINDING: &str = "shtabiumBridgeRequest";
#[path = "language_service.rs"]
mod language_service;
#[path = "provider_selection_service.rs"]
mod provider_selection_service;
pub use language_service::LanguageRequest;

/// Source-inspected build only enables isolated UI diagnostics; it never certifies engine mutation.
pub fn permits_ui_probe(i: &DesktopInstallation) -> bool {
    // The UI probe is isolated and only accepts the validated official
    // package identity; newer package versions are allowed to proceed.
    i.validate().is_ok()
}
#[derive(Debug, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum DraftNativeReturn {
    Committed { released_arm: Option<OperationId> },
    ContextChanged,
    CreationPending,
    NotStarted,
}

pub struct DesktopUiSession {
    connection: CdpConnection,
    support_dispatch: crate::support_dispatch::SupportDispatch,
    selection_service: Option<provider_selection_service::ProviderSelectionService>,
    language_service: Option<language_service::LanguageService>,
    #[cfg(windows)]
    process_handle: usize,
    installation: DesktopInstallation,
    authority: EndpointAuthority,
    target: Target,
    context: Context,
    revision: u32,
    world_id: u64,
    main_world: crate::cdp::ExecutionWorld,
    isolated_world: crate::cdp::ExecutionWorld,
    script_id: Option<String>,
    disposed: bool,
    cleanup_complete: bool,
    document_destroyed: bool,
    installed_fingerprint: Option<String>,
    route_capabilities: Capabilities,
    route_diagnostic: Option<Value>,
    failed_discovery: Option<std::time::Instant>,
    capability_graph: CapabilityGraph,
    operations: OperationCache,
    workspace_action_at: Option<std::time::Instant>,
    workspace_home_attempts: u8,
}
#[derive(Default)]
struct OperationCache {
    unsettled: HashMap<String, (Vec<u8>, Value)>,
}
enum BindingFailure {
    NotAccepted(&'static str),
    Uncertain(&'static str),
}
impl OperationCache {
    fn resolve(
        &mut self,
        request: &MutationEnvelope,
        context: &Context,
        revision: u32,
        handler: impl FnOnce(&MutationEnvelope) -> Result<OperationResult, String>,
    ) -> Result<Value, BindingFailure> {
        let lookup = matches!(request.command, Command::OperationGet { .. });
        let read = request.command.is_snapshot_read() || lookup;
        let operation = &request.operation_id.0;
        let mut fingerprint = None;
        if !read {
            let bytes = serde_json::to_vec(request)
                .map_err(|_| BindingFailure::NotAccepted("Invalid envelope"))?;
            if let Some((old, value)) = self.unsettled.get(operation) {
                if *old != bytes {
                    return Err(BindingFailure::Uncertain("Operation ID conflict"));
                }
                return Ok(value.clone());
            }
            if self.unsettled.len() >= 1024 {
                return Err(BindingFailure::NotAccepted(
                    "Too many unresolved session operations",
                ));
            }
            fingerprint = Some(bytes);
        }
        let result = handler(request).map_err(|_| BindingFailure::Uncertain("Read failed"))?;
        if !matches_operation_result(request, &result, context, revision) {
            return Err(BindingFailure::Uncertain("Read result context mismatch"));
        }
        let terminal = matches!(
            result.state,
            OperationState::Committed | OperationState::Failed | OperationState::Cancelled
        );
        let value = serde_json::to_value(&result)
            .map_err(|_| BindingFailure::Uncertain("Invalid typed read result"))?;
        // The helper has already stored terminal outcomes in SQLite. Retain
        // only pending replies here, where a replay must not re-enter a
        // mutation that might be waiting on its native receipt.
        if terminal {
            if lookup {
                self.unsettled.remove(&result.operation_id.0);
            }
        } else if let Some(bytes) = fingerprint {
            self.unsettled
                .insert(operation.clone(), (bytes, value.clone()));
        }
        Ok(value)
    }
}
#[derive(Deserialize, Default)]
pub struct SwitchAvailability {
    pub ready: bool,
    pub active: bool,
    pub response: Option<String>,
}

impl DesktopUiSession {
    pub fn native_route_supported(&self) -> bool {
        self.capability_graph.route_state != "unavailable"
    }
    pub fn attach(
        installation: DesktopInstallation,
        authority: EndpointAuthority,
        context: Context,
    ) -> Result<Self, String> {
        authority.validate(&installation)?;
        if !permits_ui_probe(&installation) {
            return Err("Unverified build: UI probe disabled".into());
        }
        if context.host_id.0 != "local" || context.thread_id.is_some() {
            return Err(
                "UI probe requires local unbound context; DOM thread inference is forbidden".into(),
            );
        }
        let observed = verify_listener(&installation, authority.address.port())?;
        if observed != authority {
            return Err("Listener process changed".into());
        }
        let target = scoped_main_target(
            &list_targets(&authority)?,
            &authority,
            context.target_id.as_deref(),
        )?;
        let mut connection = CdpConnection::connect(&target, &authority)?;
        connection.command("Page.enable", json!({}))?;
        connection.command("Runtime.enable", json!({}))?;
        let tree = connection.command("Page.getFrameTree", json!({}))?;
        let frame = &tree["frameTree"]["frame"];
        if !is_official_main_url(frame["url"].as_str().unwrap_or(""))
            || frame.get("parentId").is_some()
        {
            return Err("Unexpected Desktop main frame".into());
        }
        let frame_id = frame["id"].as_str().ok_or("Missing main frame")?;
        let world = connection.command(
            "Page.createIsolatedWorld",
            json!({"frameId":frame_id,"worldName":WORLD,"grantUniveralAccess":false}),
        )?;
        let world_id = world["executionContextId"]
            .as_u64()
            .ok_or("Missing isolated context")?;
        let main_world = connection.execution_world(frame_id, None)?;
        let isolated_world = connection.execution_world(frame_id, Some(WORLD))?;
        if isolated_world.id != world_id
            || context
                .renderer_generation
                .as_deref()
                .is_some_and(|generation| generation != main_world.unique_id)
        {
            return Err("Desktop renderer generation changed".into());
        }
        connection.finish_attach();
        #[cfg(windows)]
        let process_handle = unsafe {
            windows_sys::Win32::System::Threading::OpenProcess(0x00100000, 0, authority.owner_pid)
        };
        #[cfg(windows)]
        if process_handle.is_null() {
            return Err("Desktop lifetime unavailable".into());
        }
        Ok(Self {
            connection,
            support_dispatch: Default::default(),
            selection_service: None,
            language_service: None,
            #[cfg(windows)]
            process_handle: process_handle as usize,
            installation,
            authority,
            target,
            context,
            revision: 0,
            world_id,
            main_world,
            isolated_world,
            script_id: None,
            disposed: false,
            cleanup_complete: false,
            document_destroyed: false,
            installed_fingerprint: None,
            route_capabilities: Capabilities::default(),
            route_diagnostic: None,
            failed_discovery: None,
            capability_graph: CapabilityGraph::default(),
            operations: OperationCache::default(),
            workspace_action_at: None,
            workspace_home_attempts: 0,
        })
    }
    pub(crate) fn validate_probe_context(
        &self,
        context: &Context,
    ) -> Result<(), bridge_core::SafeError> {
        if self.disposed
            || context.installation_id != self.context.installation_id
            || context.host_id.0 != "local"
            || context.process_generation != self.context.process_generation
            || context.target_id != self.context.target_id
            || context.renderer_generation != self.context.renderer_generation
        {
            return Err(bridge_core::SafeError {
                code: bridge_core::ErrorCode::ContextChanged,
                message: "Desktop probe context changed".into(),
                retryable: false,
                recovery: vec![],
            });
        }
        Ok(())
    }
    pub(crate) fn evaluate_native(
        &mut self,
        source: &str,
        await_promise: bool,
    ) -> Result<Value, String> {
        self.evaluate_native_with_deadline(
            source,
            await_promise,
            std::time::Duration::from_secs(if await_promise { 15 } else { 5 }),
        )
    }
    pub(crate) fn evaluate_native_with_deadline(
        &mut self,
        source: &str,
        await_promise: bool,
        deadline: std::time::Duration,
    ) -> Result<Value, String> {
        self.revalidate()?;
        self.connection.command_with_deadline(
            "Runtime.evaluate",
            json!({"expression":source,"uniqueContextId":self.main_world.unique_id,"awaitPromise":await_promise,"returnByValue":true}),
            deadline,
        )
    }
    pub(crate) fn native_input_text(&mut self, text: &str) -> Result<(), String> {
        self.revalidate()?;
        self.connection
            .command("Input.insertText", json!({"text":text}))
            .map(|_| ())
    }
    /// Read the source-pinned native router state, never infer inference identity from DOM text.
    pub fn selected_local_thread(&mut self) -> Result<bridge_core::ThreadId, String> {
        self.selected_route_metadata()
            .and_then(|(id, _)| id.ok_or_else(|| "New composer has no saved thread".into()))
    }
    /// Read metadata only; this never owns/disposes the app's RPC client.
    pub fn selected_route_metadata(
        &mut self,
    ) -> Result<(Option<bridge_core::ThreadId>, String), String> {
        let (visible, provider, _) = self.visible_conversation()?;
        Ok((visible.thread_id, provider))
    }
    fn ensure_native_route(&mut self) -> Result<(), String> {
        if self.route_capabilities.route_marker {
            return Ok(());
        }
        // Avoid blocking every snapshot behind another full module scan while
        // Desktop is mounting or this renderer is temporarily unsupported.
        if self
            .failed_discovery
            .is_some_and(|last| last.elapsed() < std::time::Duration::from_secs(3))
        {
            return Err("Codex route discovery is cooling down".into());
        }
        let result = self.discover_native_route();
        self.failed_discovery = result.is_err().then(std::time::Instant::now);
        result
    }
    fn discover_native_route(&mut self) -> Result<(), String> {
        self.route_diagnostic = None;
        // app:// module chunks are absent from PerformanceResourceTiming on
        // current Desktop builds. Ask CDP for the already parsed script URLs;
        // the renderer adapter still validates every candidate by its native
        // exports before using it.
        self.connection.enable_script_discovery()?;
        let loaded_script_urls = serde_json::to_string(self.connection.loaded_script_urls());
        self.connection.disable_script_discovery()?;
        let loaded_script_urls =
            loaded_script_urls.map_err(|_| "Desktop module list unavailable")?;
        let source = include_str!("native-route.js");
        let admission = include_str!("provider-admission.js");
        let metadata = include_str!("metadata-routing.js");
        let engine_scope = serde_json::to_string(&json!([
            self.context.installation_id,
            self.authority.owner_pid,
            self.authority.address.port(),
            self.context.process_generation
        ]))
        .map_err(|_| "Engine identity unavailable")?;
        let source = format!(
            "globalThis.__shtabiumEngineScope={engine_scope};globalThis.__shtabiumRouteLoadedScriptUrls={loaded_script_urls};\n{metadata}\n{admission}\n{source}"
        );
        let reply = self.evaluate_native(&source, true)?;
        if let Some(details) = reply.get("exceptionDetails") {
            let message = details["exception"]["description"]
                .as_str()
                .or_else(|| details["text"].as_str())
                .unwrap_or("renderer initialization failed");
            self.route_diagnostic = Some(json!({
                "schema": 1,
                "route": {"state":"unavailable", "reason":
                    format!("Native route adapter initialization failed: {message}")},
                "capabilities": self.route_capabilities.clone(),
            }));
            return Err("Switching is unavailable in this Desktop session. Keep this chat open and update Bridge.".into());
        }
        if reply["result"]["value"] != true {
            return Err("Native route adapter initialization returned no confirmation".into());
        }
        let capability_reply =
            self.evaluate_native("globalThis.__shtabiumNativeRoute?.capabilities()", true)?;
        if capability_reply.get("exceptionDetails").is_some() {
            return Err("Route initialized but capability report is unavailable".into());
        }
        let report = capability_reply["result"]["value"].clone();
        if !report.is_object() {
            return Err("Route initialized but returned no capability report".into());
        }
        self.capability_graph = CapabilityGraph::from_diagnostic(&report);
        self.route_capabilities = Capabilities {
            verified_build: self.capability_graph.route_state == "discovered",
            same_thread: self
                .capability_graph
                .is_available(crate::capability::Capability::ProtocolThreadOperations),
            fork: self
                .capability_graph
                .is_available(crate::capability::Capability::ForkSavedConversation),
            history: self
                .capability_graph
                .is_available(crate::capability::Capability::ReadThreadMetadata),
            new_chat: self
                .capability_graph
                .is_available(crate::capability::Capability::PrepareFreshComposer),
            draft_insert: self
                .capability_graph
                .is_available(crate::capability::Capability::NavigateSavedConversation),
            quota_anchor: self
                .capability_graph
                .is_available(crate::capability::Capability::RestoreNativeControls),
            route_marker: self.capability_graph.route_state == "discovered",
        };
        self.route_diagnostic = Some(report);
        Ok(())
    }
    fn native_route_call(&mut self, method: &str, args: Value) -> Result<Value, String> {
        self.ensure_native_route()?;
        let reply = self.evaluate_native(
            &format!(
                "globalThis.__shtabiumNativeRoute[{}](...{})",
                serde_json::to_string(method).unwrap(),
                args
            ),
            true,
        )?;
        if reply.get("exceptionDetails").is_some() {
            let reason = reply["exceptionDetails"]["exception"]["description"]
                .as_str()
                .or_else(|| reply["exceptionDetails"]["text"].as_str())
                .unwrap_or("Desktop rejected the route operation");
            let reason = reason.lines().next().unwrap_or(reason);
            let reason: String = reason.chars().take(180).collect();
            return Err(format!("Desktop route operation failed: {reason}"));
        }
        reply["result"]
            .get("value")
            .cloned()
            .ok_or_else(|| "Native route result unavailable".into())
    }
    pub fn reserve_context(
        &mut self,
        thread: &bridge_core::ThreadId,
        operation: &bridge_core::OperationId,
    ) -> Result<bool, String> {
        Ok(self.native_route_call("reserveContext", json!([thread.0, operation.0]))? == true)
    }
    pub fn release_context(&mut self, operation: &bridge_core::OperationId) -> Result<(), String> {
        self.native_route_call("releaseContext", json!([operation.0]))?;
        Ok(())
    }
    pub fn portable_history(
        &mut self,
        context: &bridge_core::Context,
        review_current: bool,
        allow_active: bool,
    ) -> Result<Option<bridge_core::summary::ScopedHistory>, String> {
        let thread = context.thread_id.as_ref().ok_or("No selected chat")?;
        let reply = self.native_route_call(
            "portableHistory",
            json!([thread.0, review_current, allow_active]),
        )?;
        if reply.is_null() {
            if review_current {
                return Err("Context review unavailable".into());
            }
            return Ok(None);
        }
        let mut history =
            crate::history::parse_thread(&reply, context).map_err(|_| "History unavailable")?;
        history.gaps.push("Compressed history: only visible text excerpts included. Check previous actions and attachments.".into());
        if reply["omitted"] == true {
            history
                .gaps
                .push("Some turns omitted by review size limit.".into());
        }
        Ok(Some(history))
    }
    pub fn saved_switch_admission_blocked(&mut self) -> Result<bool, String> {
        self.native_route_call("switchAdmissionBlocked", json!([]))?
            .as_bool()
            .ok_or_else(|| "Saved switch admission status unavailable".into())
    }
    pub fn switch_thread(
        &mut self,
        operation: &bridge_core::OperationId,
        params: Value,
    ) -> Result<Value, String> {
        self.ensure_native_route()?;
        self.native_route_call("switchThread", json!([operation.0, params]))
    }
    pub fn saved_provider_override_rejected(&self) -> bool {
        // ConfigManager::load_for_resume in this verified engine requires a
        // persisted thread to keep its saved provider. Fork has its own rules.
        self.route_diagnostic
            .as_ref()
            .and_then(|report| report["engine_version"].as_str())
            == Some("0.171.0-alpha.13")
    }
    pub fn switch_thread_status(
        &mut self,
        operation: &bridge_core::OperationId,
    ) -> Result<Value, String> {
        self.native_route_call("switchThreadStatus", json!([operation.0]))
    }
    pub fn finish_thread_switch(
        &mut self,
        operation: &bridge_core::OperationId,
    ) -> Result<(), String> {
        if self.native_route_call("finishSwitch", json!([operation.0]))? != true {
            return Err("Switch finalization is unconfirmed".into());
        }
        Ok(())
    }
    pub fn retire_thread_switch(&mut self, operation: &bridge_core::OperationId) {
        let _ = self.native_route_call("retireSwitch", json!([operation.0]));
    }
    pub fn visible_conversation(
        &mut self,
    ) -> Result<
        (
            bridge_core::VisibleConversation,
            String,
            Option<bridge_core::ThreadId>,
        ),
        String,
    > {
        let value = self.native_route_call("metadata", json!([]))?;
        let visible = serde_json::from_value(value.clone())
            .map_err(|_| "Visible conversation unavailable")?;
        let provider = value["provider"]
            .as_str()
            .ok_or("Provider unavailable")?
            .to_owned();
        let parent = value["parent"]
            .as_str()
            .map(|s| bridge_core::ThreadId(s.into()));
        Ok((visible, provider, parent))
    }
    pub fn switch_availability(
        &mut self,
        thread: &bridge_core::ThreadId,
    ) -> Result<SwitchAvailability, String> {
        serde_json::from_value(self.native_route_call("switchAvailability", json!([thread.0]))?)
            .map_err(|_| "Chat execution state unavailable".into())
    }
    pub fn request_stop_for_fork(
        &mut self,
        thread: &bridge_core::ThreadId,
        operation: &bridge_core::OperationId,
        response: &str,
    ) -> Result<bool, String> {
        Ok(self.native_route_call(
            "requestStopForFork",
            json!([thread.0, operation.0, response]),
        )? == true)
    }
    pub fn native_fork_context(&mut self, thread: &bridge_core::ThreadId) -> Result<Value, String> {
        self.native_route_call("forkContext", json!([thread.0]))
    }
    pub fn native_default_model(&mut self) -> Result<String, String> {
        self.native_route_call("nativeModel", json!([]))?
            .as_str()
            .filter(|model| !model.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| "Native model settings unavailable".into())
    }
    pub fn prepare_empty_chat(
        &mut self,
        operation: &bridge_core::OperationId,
        composer: &str,
    ) -> Result<(String, Option<String>), String> {
        let value = self.native_route_call("prepare", json!([operation.0, composer]))?;
        let identity = value["composer_id"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| "Composer identity unavailable".to_owned())?;
        Ok((identity, value["native_model"].as_str().map(str::to_owned)))
    }
    pub fn arm_empty_chat(
        &mut self,
        prepared: &bridge_core::OperationId,
        candidate: &crate::engine::ThreadProviderCandidate,
        model: &str,
    ) -> Result<String, String> {
        let value = self.native_route_call(
            "arm",
            json!([
                prepared.0,
                candidate.provider_id(),
                candidate.config(),
                model
            ]),
        )?;
        if value["creation"] != "deferred-until-submit" {
            return Err("Native route arming unacknowledged".into());
        }
        value["composer_id"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| "Composer identity unavailable after arming".into())
    }
    pub fn disarm_empty_chat(
        &mut self,
        composer: &str,
        operation: &OperationId,
    ) -> Result<DraftNativeReturn, String> {
        serde_json::from_value(self.native_route_call("disarm", json!([composer, operation.0]))?)
            .map_err(|_| "Native composer return was not confirmed".into())
    }
    pub fn disarm_empty_chat_status(
        &mut self,
        composer: &str,
        operation: &OperationId,
    ) -> Result<DraftNativeReturn, String> {
        serde_json::from_value(
            self.native_route_call("disarmStatus", json!([composer, operation.0]))?,
        )
        .map_err(|_| "Native composer return status unavailable".into())
    }
    pub fn retire_native_return(&mut self, operation: &OperationId) {
        let _ = self.native_route_call("retireNativeReturn", json!([operation.0]));
    }
    pub fn armed_chat_status(
        &mut self,
        prepared: &bridge_core::OperationId,
    ) -> Result<Value, String> {
        self.native_route_call("armedStatus", json!([prepared.0]))
    }
    pub fn created_chat(&mut self) -> Result<Value, String> {
        self.native_route_call("created", json!([]))
    }
    pub fn acknowledge_created_chat(
        &mut self,
        thread: &bridge_core::ThreadId,
        provider: &str,
    ) -> Result<(), String> {
        self.native_route_call("acknowledge", json!([thread.0, provider]))?;
        Ok(())
    }
    pub fn navigate_local_thread(&mut self, thread: &bridge_core::ThreadId) -> Result<(), String> {
        if self.native_route_call("navigate", json!([thread.0]))? != true {
            return Err("Navigation unacknowledged".into());
        }
        Ok(())
    }
    pub fn capabilities(&self) -> Capabilities {
        self.route_capabilities.clone()
    }
    pub fn route_diagnostic(&self) -> Option<&Value> {
        self.route_diagnostic.as_ref()
    }
    pub fn capability_graph(&self) -> &CapabilityGraph {
        &self.capability_graph
    }
    pub fn runtime_fingerprint(&self) -> String {
        use sha2::{Digest, Sha256};
        // Bounded storage key including the actual renderer and Desktop build;
        // a PID/target alone is reused across updates and document reloads.
        let identity = json!({
            "installation": self.context.installation_id,
            "desktop_version": self.installation.package_version,
            "engine_version": self.route_diagnostic.as_ref().and_then(|v|v.get("engine_version")),
            "desktop_family": self.installation.package_family,
            "executable": self.authority.executable,
            "host": self.context.host_id,
            "owner_pid": self.authority.owner_pid,
            "target": self.target.id,
            "process_generation": self.context.process_generation,
            "renderer_generation": self.main_world.unique_id,
            "bridge_version": env!("CARGO_PKG_VERSION"),
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
        });
        format!("{:x}", Sha256::digest(identity.to_string().as_bytes()))
    }
    pub fn accepts_capability_plan<V: CapabilityPlanVerifier>(
        &self,
        plan: &CapabilityPlan,
        verifier: &V,
    ) -> Result<bool, String> {
        verifier.verify(plan)?;
        Ok(self
            .capability_graph
            .accepts_plan(plan, &self.runtime_fingerprint()))
    }
    /// Retry route discovery for the current renderer generation. This is an
    /// explicit capability operation; UI transport remains usable when it
    /// reports unavailable and callers can reconcile after navigation/reload.
    pub fn probe_route_capabilities(&mut self) -> Result<Capabilities, String> {
        if self.route_capabilities.route_marker {
            return Ok(self.route_capabilities.clone());
        }
        match self.ensure_native_route() {
            Ok(()) => Ok(self.route_capabilities.clone()),
            Err(error) => {
                if self.route_diagnostic.is_none() {
                    self.route_diagnostic = Some(json!({
                        "schema": 1,
                        "route": {"state": "unavailable", "reason": error},
                        "capabilities": self.route_capabilities.clone(),
                    }));
                }
                if let Some(report) = self.route_diagnostic.as_ref() {
                    self.capability_graph = CapabilityGraph::from_diagnostic(report);
                }
                Err(error)
            }
        }
    }
    pub fn target(&self) -> &Target {
        &self.target
    }
    pub fn context(&self) -> &Context {
        &self.context
    }
    pub fn bind_runtime_identity(&mut self) {
        self.context.target_id = Some(self.target.id.clone());
        self.context.renderer_generation = Some(self.main_world.unique_id.clone());
    }
    /// Bundle is a Bridge-owned local asset, never renderer-provided code. Initial snapshot must contain no credentials/content.
    pub fn install(&mut self, bundle: &str, snapshot: &Snapshot) -> Result<(), String> {
        if self.disposed {
            return Err("Session disposed".into());
        }
        if snapshot.context != self.context {
            return Err("UI-only probe snapshot authority mismatch".into());
        }
        crate::bundle::validate(bundle)?;
        use sha2::{Digest, Sha256};
        let source = host_script(bundle, snapshot, self.native_route_supported())?;
        let fingerprint = format!("{:x}", Sha256::digest(source.as_bytes()));
        if let Some(installed) = &self.installed_fingerprint {
            return if installed == &fingerprint {
                Ok(())
            } else {
                Err("Reinstallation requires a new process generation".into())
            };
        }
        self.revalidate()?;
        // UI transport is deliberately independent from native route
        // discovery. A renderer can still attach and expose account,
        // diagnostics and composer controls while route probing is pending
        // or unsupported; route-dependent actions probe explicitly.
        let quota = self.evaluate_native(include_str!("quota-presentation.js"), true)?;
        if quota.get("exceptionDetails").is_some() {
            let _ = self.evaluate_native("globalThis.__shtabiumQuotaPresentation?.dispose()", true);
            return Err("Native quota presentation discovery failed".into());
        }
        self.revision = snapshot.revision;
        if let Err(error) = install_transport(
            &mut self.connection,
            &self.isolated_world.unique_id,
            &source,
        ) {
            let _ = self.evaluate_native("globalThis.__shtabiumQuotaPresentation?.dispose()", true);
            self.disposed = true;
            return Err(error);
        }
        self.installed_fingerprint = Some(fingerprint);
        // Route capability discovery is independent from UI transport. A
        // changing Desktop chunk cannot take down the account, diagnostics or
        // native UI surface. The diagnostic is read-only and can be retried
        // after lazy chunks or a renderer generation become available.
        let diagnostic_source = format!(
            "globalThis.__shtabiumRendererGeneration={};{}",
            serde_json::to_string(&self.runtime_fingerprint()).unwrap_or_else(|_| "null".into()),
            include_str!("capability-diagnostic.js")
        );
        let diagnostic = self.evaluate_native(&diagnostic_source, true);
        self.route_diagnostic = diagnostic.ok()
            .and_then(|reply| reply.get("result").and_then(|v| v.get("value")).cloned())
            .or_else(|| Some(json!({"schema": 1, "route": {"state": "unavailable", "reason": "diagnostic probe failed"}})));
        // Keep an already-qualified adapter graph authoritative. The
        // structural diagnostic is supplemental evidence and must not turn a
        // discovered route back into `unavailable`.
        if !self.route_capabilities.route_marker
            && let Some(report) = self.route_diagnostic.as_ref()
        {
            self.capability_graph = CapabilityGraph::from_diagnostic(report);
        }
        Ok(())
    }
    /// Read structural readiness only; never inspect the native draft or history.
    pub fn ui_ready(&mut self) -> Result<bool, String> {
        let result = self.connection.command("Runtime.evaluate", json!({
            "expression": "document.readyState !== 'loading' && !!document.body && document.body.childElementCount > 0",
            "uniqueContextId": self.isolated_world.unique_id, "returnByValue": true
        }))?;
        Ok(result["result"]["value"].as_bool() == Some(true))
    }

    pub fn composer_ready(&mut self) -> Result<bool, String> {
        let result = self.connection.command("Runtime.evaluate", json!({
            "expression": "(()=>{const e=[...document.querySelectorAll('[data-codex-composer][contenteditable=\"true\"]')].filter(e=>e.getClientRects().length>0&&getComputedStyle(e).visibility!==\"hidden\");return e.length===1&&!!e[0].closest('[data-composer-layout][data-composer-surface-variant]')?.parentElement})()",
            "uniqueContextId": self.isolated_world.unique_id, "returnByValue": true
        }))?;
        Ok(result["result"]["value"].as_bool() == Some(true))
    }

    /// Ask the official renderer to expose its Codex composer when the ChatGPT
    /// workspace currently owns the visible view. The picker is addressed by
    /// its semantic menu role and the stable product brand names, rather than
    /// localized labels, generated IDs or React internals. The same action is
    /// safe when the picker is already on Codex: it selects Codex again and
    /// lets Desktop create/show its current New Chat composer.
    pub fn request_codex_composer(&mut self) -> Result<bool, String> {
        // No fixed sleeps and no one-shot "attempted" flag: the launcher can
        // retry after the native picker mounts. Every action is scoped to this
        // renderer and never submits a composer or changes another window.
        let result = self.connection.command(
            "Runtime.evaluate",
            json!({
                "expression": include_str!("native-workspace.js"),
                "uniqueContextId": self.isolated_world.unique_id, "returnByValue": true
            }),
        )?;
        let value = &result["result"]["value"];
        if value["kind"] == "ready" {
            return Ok(true);
        }
        if self
            .workspace_action_at
            .is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(300))
        {
            return Ok(false);
        }
        if value["kind"] == "home" {
            if self.workspace_home_attempts >= 3 {
                return Err("Codex workspace recovery exhausted its Home navigation budget; open Codex manually and retry".into());
            }
            self.workspace_home_attempts += 1;
        }
        if matches!(
            value["kind"].as_str(),
            Some("home" | "picker" | "codex_item")
        ) {
            let x = value["x"]
                .as_f64()
                .ok_or("Mode picker geometry unavailable")?;
            let y = value["y"]
                .as_f64()
                .ok_or("Mode picker geometry unavailable")?;
            for event_type in ["mousePressed", "mouseReleased"] {
                self.connection.command(
                    "Input.dispatchMouseEvent",
                    json!({"type":event_type,"x":x,"y":y,"button":"left","clickCount":1}),
                )?;
            }
            self.workspace_action_at = Some(std::time::Instant::now());
        }
        Ok(false)
    }

    pub fn revalidate(&self) -> Result<(), String> {
        if self.disposed {
            return Err("Desktop session disposed".into());
        }
        #[cfg(windows)]
        let _ = &self.installation;
        #[cfg(windows)]
        if unsafe {
            windows_sys::Win32::System::Threading::WaitForSingleObject(self.process_handle as _, 0)
        } != windows_sys::Win32::Foundation::WAIT_TIMEOUT
        {
            return Err("Desktop process lifetime ended".into());
        }
        #[cfg(not(windows))]
        let current = verify_listener(&self.installation, self.authority.address.port())?;
        #[cfg(not(windows))]
        if current != self.authority {
            return Err("Desktop listener ownership changed".into());
        }
        let target = scoped_main_target(
            &list_targets(&self.authority)?,
            &self.authority,
            Some(&self.target.id),
        )?;
        if target.id != self.target.id {
            return Err("Desktop target changed".into());
        }
        Ok(())
    }
    /// Handle one binding event. Callback is restricted to validated read-only management commands.
    pub fn handle_next(
        &mut self,
        handler: impl FnOnce(&MutationEnvelope) -> Result<OperationResult, String>,
        content_handler: impl FnOnce(
            &bridge_core::summary::SummaryContentRequest,
        )
            -> Result<bridge_core::summary::SummaryContentReply, String>,
        support_handler: impl FnOnce(
            &bridge_core::support::SupportRequest,
        ) -> Result<bridge_core::support::SupportReply, String>
        + Send
        + 'static,
        credential_handler: impl FnOnce(&str, &str) -> Result<Value, String>,
    ) -> Result<(), String> {
        if self.disposed {
            return Err("Session disposed".into());
        }
        while let Some(completed) = self.support_dispatch.next_completed() {
            match completed.result {
                Ok(reply) => self.resolve(&completed.request_id, &reply)?,
                Err(error) => self.reject(&completed.request_id, &error)?,
            }
        }
        let event = self
            .connection
            .next_event_with_deadline(std::time::Duration::from_millis(
                if self.support_dispatch.has_pending() {
                    10
                } else {
                    250
                },
            ))?;
        if event["method"] == "Runtime.executionContextsCleared"
            || (event["method"] == "Runtime.executionContextDestroyed"
                && [&self.main_world, &self.isolated_world]
                    .iter()
                    .any(|world| {
                        event["params"]["executionContextUniqueId"].as_str()
                            == Some(world.unique_id.as_str())
                            || event["params"]["executionContextId"].as_u64() == Some(world.id)
                    }))
        {
            // Context events attest the old world is gone. A navigation
            // notification alone need not destroy it (for example on restore).
            self.document_destroyed = true;
            return Err("Desktop navigation invalidated generation; reconnect required".into());
        }
        if event["method"] != "Runtime.bindingCalled" {
            return Ok(());
        }
        let params = &event["params"];
        if params["name"] != BINDING || params["executionContextId"].as_u64() != Some(self.world_id)
        {
            return Ok(());
        }
        let raw = params["payload"]
            .as_str()
            .ok_or("Invalid binding payload")?;
        if raw.len() > 65536 {
            return Ok(());
        }
        if let Ok(binding) = serde_json::from_str::<SummaryBindingRequest>(raw) {
            if raw.len() > 65536
                || binding.generation != self.context.process_generation
                || !valid_request_id(&binding.request_id)
            {
                return Ok(());
            }
            let encoded =
                serde_json::to_vec(&binding.summary).map_err(|_| "Invalid content request")?;
            if bridge_core::summary::validate_content_request(
                &encoded,
                &self.context,
                self.revision,
            )
            .is_err()
            {
                return self.reject(&binding.request_id, "Invalid or stale content request");
            }
            self.revalidate()?;
            return match content_handler(&binding.summary) {
                Ok(reply) => self.resolve(
                    &binding.request_id,
                    &serde_json::to_value(reply).map_err(|_| "Invalid content reply")?,
                ),
                Err(_) => self.reject(
                    &binding.request_id,
                    "Prepared context unavailable or changed; review again",
                ),
            };
        }
        if let Ok(binding) = serde_json::from_str::<SupportBindingRequest>(raw) {
            if raw.len() > 65536
                || binding.generation != self.context.process_generation
                || !valid_request_id(&binding.request_id)
            {
                return Ok(());
            }
            let encoded =
                serde_json::to_vec(&binding.support).map_err(|_| "Invalid support request")?;
            if bridge_core::support::validate_request(&binding.support, &self.context).is_err()
                || encoded.len() > 65536
            {
                return self.reject(&binding.request_id, "Invalid or stale support request");
            }
            self.revalidate()?;
            let request_id = binding.request_id.clone();
            let metadata = matches!(
                binding.support.action,
                bridge_core::support::SupportAction::WidgetSession
                    | bridge_core::support::SupportAction::ReferralCopy
                    | bridge_core::support::SupportAction::Tickets { .. }
                    | bridge_core::support::SupportAction::Ticket { .. }
                    | bridge_core::support::SupportAction::Messages { .. }
                    | bridge_core::support::SupportAction::Read { .. }
                    | bridge_core::support::SupportAction::Feed { .. }
                    | bridge_core::support::SupportAction::DiscardSend { .. }
            );
            if let Err(error) = self.support_dispatch.submit(request_id, metadata, move || {
                support_handler(&binding.support)
                    .map_err(|error| safe_support_error(&binding.support.action, &error))
                    .and_then(|reply| {
                        serde_json::to_value(reply).map_err(|_| "Invalid support reply".into())
                    })
            }) {
                return self.reject(&binding.request_id, &error);
            }
            return Ok(());
        }
        if let Ok(binding) = serde_json::from_str::<CredentialBindingRequest>(raw) {
            if raw.len() > 65536
                || binding.generation != self.context.process_generation
                || !valid_request_id(&binding.request_id)
                || !valid_provider_id(&binding.credential.provider_id)
                || binding.credential.secret.is_empty()
                || binding.credential.secret.len() > 4096
            {
                return Ok(());
            }
            self.revalidate()?;
            return match credential_handler(
                &binding.credential.provider_id,
                &binding.credential.secret,
            ) {
                Ok(reply) => self.resolve(&binding.request_id, &reply),
                Err(_) => self.reject(&binding.request_id, "Secure credential storage failed"),
            };
        }
        let result = match validate_binding(raw, &self.context, self.revision) {
            Ok(request) => request,
            Err(_) => {
                if raw.len() <= 65536
                    && let Ok(value) = serde_json::from_str::<Value>(raw)
                    && let Some(id) = value["request_id"]
                        .as_str()
                        .filter(|id| valid_request_id(id))
                {
                    self.reject_not_accepted(id, "Invalid or unsupported request")?;
                }
                return Ok(());
            }
        };
        self.revalidate()?;
        match self
            .operations
            .resolve(&result.envelope, &self.context, self.revision, handler)
        {
            Ok(value) => self.resolve(&result.request_id, &value),
            Err(BindingFailure::NotAccepted(message)) => {
                self.reject_not_accepted(&result.request_id, message)
            }
            Err(BindingFailure::Uncertain(message)) => self.reject(&result.request_id, message),
        }
    }
    /// Metadata invalidation only. The existing session remains the sole CDP owner.
    pub fn notify_usage_changed(&mut self) -> Result<(), String> {
        self.revalidate()?;
        self.connection.command("Runtime.evaluate", json!({"expression":"globalThis.__shtabiumBridgeHostUsageChanged?.()", "uniqueContextId": self.isolated_world.unique_id, "returnByValue":true}))?;
        Ok(())
    }
    pub fn notify_account_changed(&mut self) -> Result<(), String> {
        self.revalidate()?;
        self.connection.command("Runtime.evaluate", json!({"expression":"globalThis.__shtabiumBridgeHostAccountChanged?.()", "uniqueContextId":self.isolated_world.unique_id,"returnByValue":true}))?;
        Ok(())
    }
    fn resolve(&mut self, request_id: &str, value: &Value) -> Result<(), String> {
        let encoded = match encode_reply(value) {
            Ok(encoded) => encoded,
            Err(message) => {
                self.reject(request_id, message)?;
                return Ok(());
            }
        };
        let script = format!(
            "globalThis.__shtabiumBridgeHostResolve({}, {})",
            serde_json::to_string(request_id).unwrap(),
            encoded
        );
        self.connection.command(
            "Runtime.evaluate",
            json!({"expression":script,"uniqueContextId":self.isolated_world.unique_id,"returnByValue":true}),
        )?;
        Ok(())
    }
    fn reject_not_accepted(&mut self, id: &str, message: &str) -> Result<(), String> {
        self.connection.command("Runtime.evaluate", json!({
            "expression": format!("globalThis.__shtabiumBridgeHostReject?.({}, {}, 'REQUEST_NOT_ACCEPTED')", json!(id), json!(message)),
            "uniqueContextId": self.isolated_world.unique_id, "returnByValue": true,
        })).map(|_| ())
    }
    fn reject(&mut self, id: &str, message: &str) -> Result<(), String> {
        let expression = format!(
            "globalThis.__shtabiumBridgeHostReject?.({}, {})",
            serde_json::to_string(id).unwrap(),
            serde_json::to_string(message).unwrap()
        );
        self.connection
            .command(
                "Runtime.evaluate",
                json!({"expression":expression,"uniqueContextId":self.isolated_world.unique_id,"returnByValue":true}),
            )
            .map(|_| ())
    }
    /// Focus only this session's validated main target, including multiwindow sessions.
    pub fn bring_to_front(&mut self) -> Result<(), String> {
        self.connection.command("Page.bringToFront", json!({}))?;
        Ok(())
    }
    pub fn needs_reconnect(&self) -> bool {
        self.document_destroyed
            || self.connection.is_broken()
            || self
                .language_service
                .as_ref()
                .is_some_and(|service| !service.running())
            || self
                .selection_service
                .as_ref()
                .is_some_and(|service| !service.running())
    }

    pub fn dispose(&mut self) -> Result<(), String> {
        if self.cleanup_complete {
            return Ok(());
        }
        self.disposed = true;
        // A positively absent target has no surviving document/owned roots,
        // even when another window keeps the Electron main process alive.
        if !verify_listener(&self.installation, self.authority.address.port())
            .is_ok_and(|authority| authority == self.authority)
        {
            self.selection_service.take();
            self.language_service.take();
            return Err("Desktop listener ownership changed during cleanup".into());
        }
        let targets = list_targets(&self.authority)?;
        let Some(target) = targets.iter().find(|target| target.id == self.target.id) else {
            self.cleanup_complete = true;
            return Ok(());
        };
        if self.connection.is_broken() {
            let mut connection = CdpConnection::connect(target, &self.authority)?;
            connection.command("Page.enable", json!({}))?;
            connection.command("Runtime.enable", json!({}))?;
            let tree = connection.command("Page.getFrameTree", json!({}))?;
            let frame = tree["frameTree"]["frame"]["id"]
                .as_str()
                .ok_or("Missing cleanup frame")?;
            let main = connection.execution_world(frame, None)?;
            if main.unique_id != self.main_world.unique_id {
                self.document_destroyed = true;
            }
            // Registrations are owned by the original debugger connection.
            self.script_id = None;
            self.connection = connection;
        }
        cleanup_transport(
            &mut self.connection,
            &self.isolated_world.unique_id,
            &self.main_world.unique_id,
            &mut self.script_id,
            self.document_destroyed,
        )?;
        self.selection_service.take();
        self.language_service.take();
        self.cleanup_complete = true;
        Ok(())
    }

    /// Language has no conversation dependency and stays responsive during route RPCs.
    pub fn start_language_service(
        &mut self,
        handler: impl Fn(&LanguageRequest) -> Result<bridge_core::UiLanguage, String> + Send + 'static,
    ) -> Result<(), String> {
        self.revalidate()?;
        self.language_service = Some(language_service::LanguageService::start(self, handler)?);
        Ok(())
    }

    /// A separate CDP consumer must serve selection while a route operation waits.
    pub fn start_provider_selection_service(
        &mut self,
        handler: impl Fn(&crate::config::ProviderSelectionRequest) -> Result<Value, String>
        + Send
        + 'static,
    ) -> Result<(), String> {
        if self.selection_service.is_some() {
            return Err("Provider selection service already installed".into());
        }
        self.revalidate()?;
        self.selection_service = Some(provider_selection_service::ProviderSelectionService::start(
            self, handler,
        )?);
        Ok(())
    }
}

impl RouteCapabilityProvider for DesktopUiSession {
    fn capability_graph(&self) -> &CapabilityGraph {
        DesktopUiSession::capability_graph(self)
    }
    fn route_capabilities(&self) -> Capabilities {
        DesktopUiSession::capabilities(self)
    }
    fn probe_route_capabilities(&mut self) -> Result<Capabilities, String> {
        DesktopUiSession::probe_route_capabilities(self)
    }
}
/// Attempt every owned cleanup even if one reply fails. Retain registration
/// identity on failure so retry can reconcile it; never release ownership on
/// an unacknowledged disposal of a live world.
fn cleanup_transport(
    connection: &mut CdpConnection,
    isolated_world: &str,
    main_world: &str,
    script_id: &mut Option<String>,
    document_destroyed: bool,
) -> Result<(), String> {
    let mut failure = None;
    if !document_destroyed {
        for params in [
            json!({"expression":"globalThis.__shtabiumBridgeHost?.dispose()","uniqueContextId":isolated_world,"returnByValue":true}),
            json!({"expression":"globalThis.__shtabiumNativeRoute?.dispose()","uniqueContextId":main_world,"returnByValue":true}),
            json!({"expression":"globalThis.__shtabiumQuotaPresentation?.dispose()","uniqueContextId":main_world,"returnByValue":true}),
        ] {
            match connection.command("Runtime.evaluate", params) {
                Ok(reply) if reply.get("exceptionDetails").is_none() => {}
                _ => {
                    failure = Some("UI cleanup unconfirmed; retry before reconnecting".to_string())
                }
            }
        }
    }
    if let Err(error) = connection.command("Runtime.removeBinding", json!({"name":BINDING})) {
        failure = Some(error);
    }
    if let Some(id) = script_id.as_ref() {
        match connection.command(
            "Page.removeScriptToEvaluateOnNewDocument",
            json!({"identifier":id}),
        ) {
            Ok(_) => *script_id = None,
            Err(error) => failure = Some(error),
        }
    }
    failure.map_or(Ok(()), Err)
}

fn install_transport(
    connection: &mut CdpConnection,
    isolated_world: &str,
    source: &str,
) -> Result<(), String> {
    let result = (|| {
        connection.command(
            "Runtime.addBinding",
            json!({"name":BINDING,"executionContextName":WORLD}),
        )?;
        let reply = connection.command(
            "Runtime.evaluate",
            json!({"expression":source,"uniqueContextId":isolated_world,"returnByValue":true}),
        )?;
        if reply.get("exceptionDetails").is_some() {
            let description = reply["exceptionDetails"]["exception"]["description"]
                .as_str()
                .unwrap_or("");
            if description.contains("Composer anchor missing or ambiguous") {
                return Err("Open one local chat with its composer visible; the verified composer anchor is missing or ambiguous".into());
            }
            return Err("UI mount failed".into());
        }
        Ok(())
    })();
    if result.is_err() {
        let _=connection.command("Runtime.evaluate",json!({"expression":"globalThis.__shtabiumBridgeHost?.dispose()","uniqueContextId":isolated_world,"returnByValue":true}));
        let _ = connection.command("Runtime.removeBinding", json!({"name":BINDING}));
    }
    result
}
fn safe_support_error(action: &SupportAction, error: &str) -> String {
    if matches!(action, SupportAction::Files { .. }) {
        if let Some(code) = support_error_code(error).filter(|code| {
            matches!(
                *code,
                "invalid_request"
                    | "invalid_file_size"
                    | "file_size_exceeded"
                    | "upload_content_conflict"
                    | "upload_expired"
                    | "upload_busy"
                    | "upload_conflict"
                    | "upload_timeout"
                    | "upload_network"
                    | "upload_rejected"
                    | "not_found"
                    | "unauthorized"
                    | "rate_limited"
                    | "helpdesk_rate_limited"
                    | "helpdesk_unavailable"
                    | "helpdesk_channel_unavailable"
                    | "helpdesk_network"
                    | "support_widget_unavailable"
            )
        }) {
            return format!("Support file request failed (code: {code}).");
        }
        // These fixed diagnostics contain no server body, URL, credential or content.
        const SAFE: &[&str] = &[
            "Finish or release another file transfer first",
            "Download session expired",
            "Download expired; request the file again",
            "Invalid download offset",
            "Invalid Core file content type",
            "Oversized Core file response",
            "Incomplete Core file response",
            "File transfer interrupted; inspect its original status",
            "Core did not authorize or confirm this file transfer; refresh its status",
            "File transfer was not confirmed; inspect the original upload before retrying",
            "Invalid Core support policy",
            "File transfer identity conflict",
        ];
        if SAFE.contains(&error) {
            return error.into();
        }
        return "The attachment could not be loaded. Refresh the conversation to check its current availability.".into();
    }
    if matches!(action, SupportAction::Feed { .. }) {
        return "Notifications are temporarily unavailable. Please try again.".into();
    }
    let checkout = matches!(
        action,
        SupportAction::TopupQuote { .. }
            | SupportAction::TopupPolicy
            | SupportAction::TopupOrder { .. }
            | SupportAction::TopupAttempt { .. }
            | SupportAction::TopupRead { .. }
            | SupportAction::TopupOpen { .. }
    );
    let code = support_error_code(error);
    if checkout {
        return match code {
            Some("verified_email_required") => "Verify your account email, then resume this checkout with its saved request ID.".into(),
            Some("payment_method_unavailable") => "This payment method is unavailable in Core. Resume this checkout after it is enabled.".into(),
            Some("quote_expired") => "This quote expired before Core accepted the order. Refresh the original checkout before starting another.".into(),
            Some(code) => format!("Core could not confirm this checkout (code: {code}). Resume the original checkout or refresh its status."),
            None if error == "Top-ups are currently unavailable" =>
                "Top-ups are disabled in Core. The checkout cannot start until a payment method is enabled.".into(),
            None if error == "Top-up terms are unavailable" =>
                "Core has no published top-up terms. Checkout is unavailable until they are configured.".into(),
            None if error == "Checkout origin unavailable" =>
                "Core has no payment checkout origin. Checkout is unavailable until it is configured.".into(),
            None if error == "Invalid top-up policy" =>
                "Core returned an invalid top-up policy. Checkout is unavailable until its configuration is corrected.".into(),
            None if error == "Top-ups are currently unavailable." =>
                "Top-ups are disabled in Core. The checkout cannot start until a payment method is enabled.".into(),
            None if error.starts_with("Core operation is ") => "Core is still processing this checkout. Resume it with the saved request ID.".into(),
            None if error.starts_with("Core at ") =>
                "Bridge could not reach Core for this checkout. Resume the saved request after connectivity returns.".into(),
            None if error.starts_with("Core response was interrupted") =>
                "Core's checkout response was interrupted. Resume the saved request.".into(),
            None if error == "Core returned an invalid receipt"
                || error == "Invalid Core operation response"
                || error == "Invalid Core quote"
                || error == "Invalid payment options" =>
                "Bridge could not validate Core's checkout response. Resume the saved request and report a contract error if it repeats.".into(),
            None if error == "Untrusted checkout URL" =>
                "Core returned a payment destination outside the configured checkout origin. Checkout is blocked.".into(),
            None if error == "System browser unavailable" || error == "System browser rejected checkout" =>
                "Windows or macOS could not open the payment page in the system browser. You can retry the same payment link.".into(),
            None => "Checkout result is unavailable. Resume the original checkout or refresh its status.".into(),
        };
    }
    match code {
        Some(code) => format!(
            "Core could not confirm this support request (code: {code}). Retry with the same request ID."
        ),
        None if error.starts_with("Core operation is ") => {
            "Core is still processing this support request. Retry with the same request ID.".into()
        }
        None => "Support request was not confirmed; retry with the same request ID".into(),
    }
}

fn support_error_code(error: &str) -> Option<&str> {
    error
        .rsplit_once("(Core code: ")
        .and_then(|(_, tail)| tail.strip_suffix(")."))
        .filter(|code| {
            !code.is_empty()
                && code.len() <= 64
                && code.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
        })
}

fn valid_request_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 80 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}
fn valid_provider_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BindingRequest {
    request_id: String,
    generation: u32,
    envelope: MutationEnvelope,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SummaryBindingRequest {
    request_id: String,
    generation: u32,
    summary: bridge_core::summary::SummaryContentRequest,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SupportBindingRequest {
    request_id: String,
    generation: u32,
    support: bridge_core::support::SupportRequest,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CredentialBindingRequest {
    request_id: String,
    generation: u32,
    credential: CredentialPayload,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SelectionBindingRequest {
    request_id: String,
    generation: u32,
    selection: crate::config::ProviderSelectionRequest,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CredentialPayload {
    provider_id: String,
    secret: String,
}
fn matches_operation_result(
    request: &MutationEnvelope,
    result: &OperationResult,
    context: &Context,
    revision: u32,
) -> bool {
    let expected_id = match &request.command {
        Command::OperationGet { operation_id, .. } => operation_id,
        _ => &request.operation_id,
    };
    result.api_version == 1
        && &result.context == context
        && &result.operation_id == expected_id
        && (result.revision == revision
            || matches!(
                request.command,
                Command::BridgeHide
                    | Command::BridgeQuit
                    | Command::AuthSignOut
                    | Command::LanguageSet { .. }
                    | Command::ContextGet
                    | Command::OperationGet { .. }
            ))
}
fn validate_binding(raw: &str, context: &Context, revision: u32) -> Result<BindingRequest, String> {
    if raw.len() > 65536 {
        return Err("Binding payload oversized".into());
    }
    let request: BindingRequest =
        serde_json::from_str(raw).map_err(|_| "Invalid binding schema")?;
    if request.generation != context.process_generation
        || request.request_id.is_empty()
        || request.request_id.len() > 80
        || !request
            .request_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err("Stale or invalid binding request".into());
    }
    let mut validated = request.envelope.clone();
    if matches!(
        validated.command,
        Command::BridgeHide
            | Command::BridgeQuit
            | Command::AuthSignOut
            | Command::LanguageSet { .. }
            | Command::ContextGet
            | Command::OperationGet { .. }
    ) {
        // Window lifecycle is independent of concurrent conversation revisions.
        // Preserve the original envelope for operation deduplication.
        validated.expected_revision = revision;
    }
    validate_request(
        &serde_json::to_vec(&validated).map_err(|_| "Invalid envelope")?,
        context,
        revision,
    )
    .map_err(|_| "Invalid privileged context or revision")?;
    if !matches!(
        request.envelope.command,
        Command::ContextGet
            | Command::CapabilitiesGet
            | Command::RouteGet
            | Command::CatalogGet
            | Command::AccountGet
            | Command::UsageGet
            | Command::BalanceGet
            | Command::DiagnosticsPreview
            | Command::OperationGet { .. }
            | Command::RoutePrepare { .. }
            | Command::RouteCommit { .. }
            | Command::ContextReviewCancel { .. }
            | Command::ForkPrepare { .. }
            | Command::ForkCommit { .. }
            | Command::ReturnNative
            | Command::ReasoningSet { .. }
            | Command::HostedPreferencesSet { .. }
            | Command::SummaryPrepare
            | Command::NewChatCommit { .. }
            | Command::BridgeHide
            | Command::BridgeQuit
            | Command::AuthSignOut
            | Command::LanguageSet { .. }
            | Command::AppearanceSet { .. }
            | Command::ProfileGet
            | Command::ProfileSet { .. }
            | Command::ByokConfigGet
            | Command::ByokConfigValidate
            | Command::ByokConfigReload
            | Command::ByokProviderList
            | Command::ByokProviderCreate { .. }
            | Command::ByokProviderUpdate { .. }
            | Command::ByokProviderRemove { .. }
            | Command::ByokProviderValidate { .. }
            | Command::ByokProviderDiscover { .. }
            | Command::ByokCredentialPut { .. }
            | Command::ByokCredentialStatus { .. }
            | Command::ByokCredentialRotate { .. }
            | Command::ByokCredentialRemove { .. }
            | Command::ByokModelCreate { .. }
            | Command::ByokModelUpdate { .. }
            | Command::ByokModelRemove { .. }
            | Command::ByokModelValidate { .. }
            | Command::ByokPolicyGet
            | Command::ByokPolicySet { .. }
            | Command::ByokBudgetGet
            | Command::ByokBudgetSet { .. }
    ) {
        return Err("Engine and durable mutations disabled in UI-only probe".into());
    }
    Ok(request)
}
fn encode_reply(value: &Value) -> Result<String, &'static str> {
    let encoded = serde_json::to_string(value).map_err(|_| "Invalid result")?;
    if encoded.len() > bridge_core::MANAGEMENT_RESPONSE_MAX_BYTES {
        return Err("Read result oversized");
    }
    Ok(encoded)
}
fn host_script(
    bundle: &str,
    snapshot: &Snapshot,
    native_route_available: bool,
) -> Result<String, String> {
    let data = serde_json::to_string(snapshot).map_err(|_| "Invalid initial snapshot")?;
    Ok(host_script_source(bundle, &data, native_route_available))
}
fn host_script_source(bundle: &str, data: &str, native_route_available: bool) -> String {
    format!(
        r#"(()=>{{
 if(!({frame_guard})(location.href)||window.top!==window)throw Error('Unsupported main frame');
 globalThis.__shtabiumBridgeHost?.dispose();
 try{{globalThis.__shtabiumNativeRoute?.dispose();}}catch(_){{/* Reattach must not inherit a stale fresh-send gate. */}}
 const nativeRouteAvailable={native_route_available};const initial={data};const pending=new Map();let sequence=0;let alive=true;let mounted;const listeners=new Set();const languageListeners=new Set();let navigationTimer,latestNavigation;const navigation=e=>{{if(e.source!==window||e.data?.type!=='shtabium-bridge-navigation'||!alive||!Number.isSafeInteger(e.data.sequence))return;latestNavigation=e.data.sequence;if(navigationTimer!==undefined)return;navigationTimer=setTimeout(()=>{{navigationTimer=undefined;if(alive)for(const listener of listeners)listener({{event_id:'navigation-'+latestNavigation,context:initial.context,revision:initial.revision,timestamp:String(Date.now()),operation_id:null}});}},32);}};window.addEventListener('message',navigation);
 const send=fields=>new Promise((resolve,reject)=>{{if(!alive)return reject(Error('Disposed'));const command=fields.envelope?.command?.command;const critical=['bridge_hide','bridge_quit','operation_get','auth_sign_out'].includes(command);if(pending.size>=8||(!critical&&pending.size>=6)||(fields.selection&&[...pending.values()].filter(p=>p.selection).length>=2))return reject(Error('Too many requests'));const request_id=String(++sequence)+'-'+String(initial.context.process_generation);const fileAction=fields.support?.action?.action==='files'?fields.support.action.request.action:null;const routeRequest=['operation_get','context_get','route_prepare','return_native','fork_prepare'].includes(command);const forkRequest=['fork_prepare','fork_commit'].includes(command);const timeout=['commit','download'].includes(fileAction)?310000:forkRequest?70000:command==='operation_get'?30000:routeRequest?8000:30000;const timer=setTimeout(()=>{{pending.delete(request_id);reject(Error('Request timed out; reconcile operation'));}},timeout);pending.set(request_id,{{resolve,reject,timer,selection:!!fields.selection}});globalThis[fields.language?'shtabiumBridgeLanguage':fields.selection?'shtabiumBridgeProviderSelection':'{BINDING}'](JSON.stringify({{request_id,generation:initial.context.process_generation,...fields}}));}});
 const providerSelection=e=>{{if(!alive||e.source!==window||e.data?.type!=='shtabium-provider-request'||typeof e.data.id!=='string'||e.data.id.length>128)return;const id=e.data.id;const selection=e.data.selection;if(!selection||typeof selection.operation_id!=='string'||selection.operation_id.length>128||!(selection.provider===null||typeof selection.provider==='string'&&selection.provider.length<=512)||!(selection.expected_revision===null||typeof selection.expected_revision==='string'&&selection.expected_revision.length<=512))return;send({{selection:{{operation_id:selection.operation_id,provider:selection.provider,expected_revision:selection.expected_revision,read_only:selection.read_only===true,invalidate_previous_revision:selection.invalidate_previous_revision===true}}}}).then(result=>window.postMessage({{type:'shtabium-provider-reply',id,result}},location.origin),error=>window.postMessage({{type:'shtabium-provider-reply',id,error:String(error?.message??error)}},location.origin));}};window.addEventListener('message',providerSelection);
 globalThis.__shtabiumBridgeHostUsageChanged=()=>{{if(!alive)return;for(const listener of listeners)listener({{event_id:'usage-'+(++sequence),context:initial.context,revision:initial.revision,timestamp:String(Date.now()),operation_id:null}});}};
 globalThis.__shtabiumBridgeHostAccountChanged=()=>{{if(!alive)return;for(const listener of listeners)listener({{event_id:'account-'+(++sequence),context:initial.context,revision:initial.revision,timestamp:String(Date.now()),operation_id:null}});}};
 globalThis.__shtabiumBridgeHostLanguageChanged=value=>{{if(alive)for(const listener of languageListeners)listener(value);}};
 const host={{language:{{read:()=>send({{language:{{command:"get"}}}}),write:(preference,expected_revision)=>send({{language:{{command:"set",preference,expected_revision,operation_id:"language-"+crypto.randomUUID()}}}}),subscribe:listener=>{{languageListeners.add(listener);return()=>languageListeners.delete(listener);}}}},nativeRouteAvailable,subscribe:listener=>{{listeners.add(listener);return()=>listeners.delete(listener);}},generation:initial.context.process_generation, snapshot:async context=>{{if(JSON.stringify(context)!==JSON.stringify(initial.context))throw Error('Context changed');const reply=await host.invoke({{api_version:1,operation_id:'snapshot-'+crypto.randomUUID(),context,expected_revision:initial.revision,command:{{command:'context_get'}}}});if(!reply.snapshot)throw Error('Snapshot unavailable');return reply.snapshot;}}, invoke:envelope=>send({{envelope}}),content:summary=>send({{summary}}),support:support=>send({{support}}),credential:(provider_id,secret)=>send({{credential:{{provider_id,secret}}}}),dispose:()=>{{alive=false;clearTimeout(navigationTimer);window.removeEventListener('message',navigation);window.removeEventListener('message',providerSelection);listeners.clear();languageListeners.clear();delete globalThis.__shtabiumBridgeHostLanguageChanged;let cleanupError;try{{mounted?.dispose();mounted=undefined;}}catch(error){{cleanupError=error;}}for(const p of pending.values()){{clearTimeout(p.timer);p.reject(Error('Disposed'));}}pending.clear();delete globalThis.__shtabiumBridgeHostUsageChanged;delete globalThis.__shtabiumBridgeHostAccountChanged;delete globalThis.__shtabiumBridgeHostResolve;delete globalThis.__shtabiumBridgeHostReject;if(!cleanupError)delete globalThis.__shtabiumBridgeHost;if(cleanupError)throw cleanupError;}}}};
 globalThis.__shtabiumBridgeHost=host;
 globalThis.__shtabiumBridgeHostResolve=(id,result)=>{{const p=pending.get(id);if(!p||!alive)return;clearTimeout(p.timer);pending.delete(id);p.resolve(result);}};
 globalThis.__shtabiumBridgeHostReject=(id,message,code)=>{{const p=pending.get(id);if(!p||!alive)return;clearTimeout(p.timer);pending.delete(id);p.reject(Object.assign(Error(message),{{code}}));}};
 try{{
 {bundle}
 const placement=ShtabiumBridgeInjection.findComposer(document);
 const anchor=placement?.scope ?? document.body;
 if(!anchor||anchor.closest('[contenteditable="true"]'))throw Error('UI anchor unavailable');
 mounted=ShtabiumBridgeInjection.mountHost({{anchor,context:initial.context,host}});
 return {{generation:host.generation,mounted:true}};
 }}catch(error){{host.dispose();throw error;}}
 }})()"#,
        frame_guard = include_str!("native-main-frame.js")
            .trim()
            .trim_end_matches(';')
    )
}
impl Drop for DesktopUiSession {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.process_handle as _);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bridge_core::{HostId, InstallationId};
    #[test]
    fn notification_errors_do_not_expose_support_protocol_or_server_content() {
        let action = SupportAction::Feed {
            request: bridge_core::feed::FeedAction::Notice { id: "item".into() },
        };
        let message = safe_support_error(&action, "secret server diagnostic");
        assert!(message.starts_with("Notifications"));
        assert!(!message.contains("secret"));
        assert!(!message.contains("request ID"));
        assert!(!message.contains("Support"));
    }
    #[test]
    fn file_errors_retain_fixed_transport_diagnostics_without_server_content() {
        let action = SupportAction::Files {
            request: bridge_core::support_files::FileAction::Download {
                file_id: "file".into(),
            },
        };
        assert_eq!(
            safe_support_error(&action, "Invalid Core file content type"),
            "Invalid Core file content type"
        );
        let hidden = safe_support_error(&action, "server secret token or private body");
        assert!(!hidden.contains("secret"));
        assert!(!hidden.contains("same request ID"));
        assert_eq!(
            safe_support_error(&action, "private response (Core code: file_size_exceeded)."),
            "Support file request failed (code: file_size_exceeded)."
        );
    }
    #[test]
    fn checkout_errors_preserve_safe_core_codes_without_exposing_transport_details() {
        let action = SupportAction::TopupRead {
            order_id: "order".into(),
        };
        assert_eq!(
            safe_support_error(
                &action,
                "Shtabium is unavailable. Keep this request and retry later. (Core code: dependency_unavailable)."
            ),
            "Core could not confirm this checkout (code: dependency_unavailable). Resume the original checkout or refresh its status."
        );
        assert_eq!(
            safe_support_error(
                &action,
                "Core at internal.example could not be reached for GET /v1/topups/orders/x: transport details"
            ),
            "Bridge could not reach Core for this checkout. Resume the saved request after connectivity returns."
        );
        assert_eq!(
            safe_support_error(
                &SupportAction::TopupPolicy,
                "Top-ups are currently unavailable"
            ),
            "Top-ups are disabled in Core. The checkout cannot start until a payment method is enabled."
        );
        assert_eq!(
            safe_support_error(
                &SupportAction::RecoverSend {
                    submission_key: "original".into()
                },
                "Core operation is pending"
            ),
            "Core is still processing this support request. Retry with the same request ID."
        );
    }
    #[test]
    fn byok_catalog_reply_exceeds_request_budget_but_preserves_response_bound() {
        let catalog: Value = serde_json::from_str(include_str!(
            "../../../packages/bridge-contracts/src/byok-presets.json"
        ))
        .unwrap();
        let value = json!({"snapshot": {"byok": {"providers": catalog}}});
        let encoded = encode_reply(&value).unwrap();
        assert!(encoded.len() > 65536);
        assert_eq!(serde_json::from_str::<Value>(&encoded).unwrap(), value);
        let oversized = Value::String("x".repeat(bridge_core::MANAGEMENT_RESPONSE_MAX_BYTES));
        assert_eq!(encode_reply(&oversized), Err("Read result oversized"));
        let mut request =
            include_str!("../../../packages/bridge-contracts/src/request-fixture.json").to_owned();
        request.push_str(&" ".repeat(65537));
        let context = Context {
            installation_id: InstallationId("installation".into()),
            host_id: HostId("host".into()),
            thread_id: None,
            session_id: None,
            process_generation: 1,
            target_id: None,
            renderer_generation: None,
        };
        assert_eq!(
            validate_binding(&request, &context, 0).err(),
            Some("Binding payload oversized".into())
        );
    }
    #[test]
    fn workspace_probe_waits_for_late_picker_and_recovers_from_other_composer() {
        let script = format!(
            r#"
(async()=>{{
const assert = require('node:assert/strict');
const {{Window}} = await import(require.resolve('happy-dom', {{paths:[process.cwd()]}}));
const w = new Window({{settings:{{enableJavaScriptEvaluation:true}}}});
w.HTMLElement.prototype.getClientRects = function() {{ return this.hidden ? [] : [{{}}]; }};
const probe = {};
let readyState = 'loading';
Object.defineProperty(w.document, 'readyState', {{get:()=>readyState}});
w.document.body.innerHTML = '<button aria-haspopup="menu">ChatGPT</button>';
for (let retry=0; retry<4; retry++) assert.equal(w.eval(probe).kind, 'loading');
readyState = 'complete';
w.document.body.innerHTML = '';
assert.equal(w.eval(probe).kind, 'loading');
w.document.body.innerHTML = '<button aria-haspopup="menu">ChatGPT</button>';
assert.equal(w.eval(probe).kind, 'picker');
for (const role of ['menuitem', 'menuitemradio', 'option']) {{
 w.document.body.innerHTML = '<button aria-haspopup="listbox">ChatGPT</button><div role="'+role+'">Codex</div>';
 assert.equal(w.eval(probe).kind, 'codex_item');
}}
w.document.body.innerHTML = '<div data-codex-composer contenteditable="true">Preserved native draft</div><button aria-haspopup="menu">ChatGPT</button>';
assert.equal(w.eval(probe).kind, 'ready');
assert.equal(w.document.querySelector('[data-codex-composer]').textContent, 'Preserved native draft');
w.document.querySelector('[data-codex-composer]').hidden = true;
assert.equal(w.eval(probe).kind, 'picker');
w.document.body.innerHTML = '<div class="composer-surface"><div role="textbox" contenteditable="true">Existing ChatGPT draft</div><button aria-haspopup="menu">ChatGPT</button></div>';
assert.equal(w.eval(probe).kind, 'picker');
w.document.body.innerHTML = '<textarea aria-label="ChatGPT message">Existing ChatGPT draft</textarea><button aria-haspopup="menu">ChatGPT</button>';
assert.equal(w.eval(probe).kind, 'picker');
w.document.body.innerHTML = '<button aria-haspopup="menu">Other app</button><div role="menuitem">Other model</div>';
assert.equal(w.eval(probe).kind, 'missing');
w.document.body.innerHTML = '<nav data-app-navigation-rail="true"><button data-sidebar-destination="builtin:home">Home</button></nav>';
assert.equal(w.eval(probe).kind, 'home');
await w.happyDOM.close();
}})().catch(error=>{{console.error(error);process.exitCode=1;}});
"#,
            serde_json::to_string(include_str!("native-workspace.js")).unwrap()
        );
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let output = std::process::Command::new("node")
            .arg("-e")
            .arg(script)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    #[test]
    fn newer_official_desktop_can_attach_ui_without_engine_capabilities() {
        #[cfg(target_os = "macos")]
        let installation = DesktopInstallation {
            package_name: "com.openai.codex".into(),
            package_version: "26.1023.51421".into(),
            package_family: "2DC432GLL2".into(),
            install_location: std::path::PathBuf::from("/Applications/ChatGPT.app"),
            application_id: "ChatGPT".into(),
            executable_relative_path: std::path::PathBuf::from("Contents/MacOS/ChatGPT"),
        };
        #[cfg(not(target_os = "macos"))]
        let installation = DesktopInstallation {
            package_name: "OpenAI.Codex".into(),
            package_version: "26.1007.9446.0".into(),
            package_family: "OpenAI.Codex_2p2nqsd0c76g0".into(),
            install_location: std::path::PathBuf::from("/official"),
            application_id: "App".into(),
            executable_relative_path: std::path::PathBuf::from("app/ChatGPT.exe"),
        };
        assert!(permits_ui_probe(&installation));
    }
    #[test]
    fn actual_bundle_mounts_in_host_scope_and_disposes_owned_ui() {
        use std::process::Command;
        let script = host_script_source("__TEST_BUNDLE__", "globalThis.__fixture", true);
        let program = format!(
            r#"
(async()=>{{
const {{buildSync}}=require(require.resolve('esbuild',{{paths:[process.cwd()]}}));
const {{Window}}=await import(require.resolve('happy-dom',{{paths:[process.cwd()]}}));
const bundle=buildSync({{entryPoints:['packages/bridge-inject/src/index.ts'],bundle:true,minify:true,charset:'utf8',write:false,platform:'browser',format:'iife',globalName:'ShtabiumBridgeInjection'}}).outputFiles[0].text;
if(!bundle.length)throw Error('Production injection is empty');
const fixtureCode=buildSync({{entryPoints:['packages/bridge-contracts/src/mock.ts'],bundle:true,write:false,platform:'node',format:'cjs'}}).outputFiles[0].text;
const m={{exports:{{}}}};new Function('module','exports',fixtureCode)(m,m.exports);
const w=new Window({{url:'app://-/index.html?initialRoute=%2Flocal%2Fthread-1',settings:{{enableJavaScriptEvaluation:true}}}});
w.structuredClone=structuredClone;w.__fixture=m.exports.mockSnapshot();w.__fixture.development_mode=false;
w.document.body.innerHTML='<div id="slot"><div data-composer-layout data-composer-surface-variant="default"><div data-codex-composer contenteditable="true" id="editor">Existing native draft</div><button id="native" data-composer-navigation-target="reasoning" aria-haspopup="menu">Native control</button></div></div>';
w.HTMLElement.prototype.getClientRects=function(){{return this.hidden?[]:[{{}}];}};
const hidden=w.document.querySelector('#editor').cloneNode(true);hidden.hidden=true;w.document.querySelector('[data-composer-layout]').append(hidden);
const result=w.eval({script}.replace('__TEST_BUNDLE__',()=>bundle));
if(!result.mounted||w.document.querySelectorAll('[data-shtabium-bridge="owned"]').length!==1)throw Error('host did not mount actual bundle');
if(w.document.querySelector('[data-shtabium-bridge="owned"]').parentElement.id!=='slot'||w.document.querySelector('#editor').textContent!=='Existing native draft')throw Error('host modified native editor or mounted inside it');
let languageWrites=0;const preference={{preference:'en',revision:0,system_languages:['en']}};
w.shtabiumBridgeLanguage=raw=>{{const request=JSON.parse(raw);if(request.generation!==w.__fixture.context.process_generation)throw Error('language generation lost');if(request.language.command==='set'){{languageWrites++;preference.preference=request.language.preference;preference.revision++;if(!request.language.operation_id.startsWith('language-'))throw Error('language mutation identity absent');}}w.__shtabiumBridgeHostResolve(request.request_id,{{...preference}});}};
await w.__shtabiumBridgeHost.language.read();
await w.__shtabiumBridgeHost.language.write('de',0);
if(languageWrites!==1||preference.preference!=='de')throw Error('language did not use independent binding');
let languageEvent;const stopLanguage=w.__shtabiumBridgeHost.language.subscribe(value=>{{languageEvent=value;}});
w.__shtabiumBridgeHostLanguageChanged({{...preference}});stopLanguage();
if(languageEvent?.preference!=='de')throw Error('language observation absent');
let usageEvent;const stopUsage=w.__shtabiumBridgeHost.subscribe(event=>{{usageEvent=event;}});
w.__shtabiumBridgeHostUsageChanged();stopUsage();
if(!usageEvent?.event_id.startsWith('usage-')||usageEvent.context.process_generation!==w.__fixture.context.process_generation||Object.keys(usageEvent).sort().join(',')!=='context,event_id,operation_id,revision,timestamp')throw Error('usage invalidation missing or carries content');
let accountEvent;const stopAccount=w.__shtabiumBridgeHost.subscribe(event=>{{accountEvent=event;}});
w.__shtabiumBridgeHostAccountChanged();stopAccount();
if(!accountEvent?.event_id.startsWith('account-')||accountEvent.context.process_generation!==w.__fixture.context.process_generation||Object.keys(accountEvent).sort().join(',')!=='context,event_id,operation_id,revision,timestamp')throw Error('account invalidation missing or carries content');
w.__shtabiumBridgeHost.dispose();
if(w.__shtabiumBridgeHostUsageChanged||w.__shtabiumBridgeHostLanguageChanged||w.__shtabiumBridgeHostAccountChanged)throw Error('account, preference or usage callback survived disposal');
if(w.document.querySelector('[data-shtabium-bridge="owned"]')||!w.document.querySelector('#native'))throw Error('cleanup removed native controls or left owned UI');
const clone=w.document.querySelector('#editor').cloneNode(true);w.document.querySelector('[data-composer-layout]').append(clone);
w.eval({script}.replace('__TEST_BUNDLE__',()=>bundle));
if(w.document.querySelectorAll('[data-shtabium-bridge="owned"]').length!==1||w.document.querySelector('[data-shtabium-bridge="owned"]').parentElement!==w.document.body)throw Error('ambiguous editors must retain one independent UI surface');
w.__shtabiumBridgeHost.dispose();
clone.remove();
w.shtabiumBridgeRequest=()=>{{}};
w.__cleanupAttempts=0;
const failingBundle='const ShtabiumBridgeInjection={{findComposer:()=>null,mountHost:()=>({{dispose:()=>{{if(++globalThis.__cleanupAttempts===1)throw Error("fixture cleanup failure");}}}})}};';
w.eval({script}.replace('__TEST_BUNDLE__',()=>failingBundle));
const host=w.__shtabiumBridgeHost;
const originalTimeout=w.setTimeout;
let lookupTimeout;
w.setTimeout=(callback,delay)=>{{lookupTimeout=delay;return originalTimeout(callback,1);}};
const timedOut=await host.invoke({{command:{{command:'operation_get'}}}}).catch(error=>error.message);
w.setTimeout=originalTimeout;
if(lookupTimeout!==30000||timedOut!=='Request timed out; reconcile operation')throw Error('operation status cannot wait for bounded fork reconciliation');
const pending=host.invoke({{}}).catch(error=>error.message);
let failed=false;try{{host.dispose();}}catch{{failed=true;}}
if(!failed||w.__shtabiumBridgeHost!==host||await pending!=='Disposed')throw Error('failed cleanup lost retry ownership or pending request');
host.dispose();
if(w.__shtabiumBridgeHost||w.__cleanupAttempts!==2)throw Error('failed mounted cleanup was not retried');
await w.happyDOM.close();
}})().catch(e=>{{console.error(e);process.exit(1);}});
"#,
            script = serde_json::to_string(&script).unwrap()
        );
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let fixture = tempfile::Builder::new().suffix(".cjs").tempfile().unwrap();
        std::fs::write(fixture.path(), program).unwrap();
        let output = Command::new("node")
            .arg(fixture.path())
            .current_dir(root)
            .output()
            .expect("Node/esbuild/happy-dom required for host fixture");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    #[test]
    fn native_quota_presentation_uses_semantics_and_restores_markers() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let output = std::process::Command::new("node")
            .arg("crates/bridge-codex/tests/quota-presentation.cjs")
            .current_dir(root)
            .output()
            .expect("Node/happy-dom required for quota presentation fixture");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    #[test]
    fn native_route_quota_isolation_cache_and_restore() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        for args in [&[][..], &["--mounted-quota"][..]] {
            let output = std::process::Command::new("node")
                .arg("crates/bridge-codex/tests/native-route.cjs")
                .args(args)
                .current_dir(root)
                .output()
                .expect("Node/happy-dom required for native route fixture");
            assert!(
                output.status.success(),
                "{:?}: {}",
                args,
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
    #[test]
    fn metadata_routes_native_first_and_never_retries_uncertain_outcomes() {
        let output = std::process::Command::new("node")
            .args(["--test", "crates/bridge-codex/tests/metadata-routing.cjs"])
            .current_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
    #[test]
    fn focused_provider_admission_serializes_windows_and_fences_unknown_outcomes() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let output = std::process::Command::new("node")
            .args(["--test", "crates/bridge-codex/tests/provider-admission.cjs"])
            .current_dir(root)
            .output()
            .expect("Node required for admission fixture");
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    #[test]
    fn partial_mount_failure_removes_binding() {
        use std::{net::TcpListener, path::PathBuf};
        use tungstenite::Message;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            let mut methods = Vec::new();
            for index in 0..4 {
                let request: Value =
                    serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
                methods.push(request["method"].as_str().unwrap().to_string());
                if request["method"] == "Runtime.evaluate" {
                    assert_eq!(request["params"]["uniqueContextId"], "isolated-7");
                    assert!(request["params"].get("contextId").is_none());
                }
                let result = if index == 1 {
                    json!({"exceptionDetails":{"text":"mount failed"}})
                } else {
                    json!({})
                };
                ws.send(Message::Text(
                    json!({"id":request["id"],"result":result})
                        .to_string()
                        .into(),
                ))
                .unwrap();
            }
            methods
        });
        let authority = EndpointAuthority {
            address,
            owner_pid: 1,
            executable: PathBuf::from("/official"),
            package_version: "v".into(),
        };
        let target = Target {
            id: "main".into(),
            kind: "page".into(),
            url: "app://-/index.html".into(),
            websocket_url: Some(format!("ws://{address}/devtools/page/main")),
        };
        let mut connection = CdpConnection::connect(&target, &authority).unwrap();
        assert!(install_transport(&mut connection, "isolated-7", "trusted bundle").is_err());
        assert_eq!(
            server.join().unwrap(),
            vec![
                "Runtime.addBinding",
                "Runtime.evaluate",
                "Runtime.evaluate",
                "Runtime.removeBinding"
            ]
        );
    }
    #[test]
    fn cleanup_attempts_all_effects_retains_failed_script_and_skips_destroyed_world() {
        for destroyed in [false, true] {
            use std::{net::TcpListener, path::PathBuf};
            use tungstenite::Message;
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let server = std::thread::spawn(move || {
                let (stream, _) = listener.accept().unwrap();
                let mut ws = tungstenite::accept(stream).unwrap();
                let mut methods = Vec::new();
                // First removal loses its acknowledgement; retry must keep the ID.
                for index in 0..if destroyed { 4 } else { 7 } {
                    let request: Value =
                        serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
                    let method = request["method"].as_str().unwrap();
                    methods.push(method.to_string());
                    if method == "Runtime.evaluate" {
                        assert_eq!(
                            request["params"]["uniqueContextId"],
                            if index == 0 { "isolated-7" } else { "main-7" }
                        );
                        assert!(request["params"].get("contextId").is_none());
                    }
                    let first_script = method == "Page.removeScriptToEvaluateOnNewDocument"
                        && index == if destroyed { 1 } else { 4 };
                    let reply = if first_script {
                        json!({"id":request["id"],"error":{"message":"lost acknowledgement"}})
                    } else if !destroyed && index == 0 {
                        json!({"id":request["id"],"result":{"exceptionDetails":{"text":"cleanup failed"}}})
                    } else {
                        json!({"id":request["id"],"result":{}})
                    };
                    ws.send(Message::Text(reply.to_string().into())).unwrap();
                }
                methods
            });
            let authority = EndpointAuthority {
                address,
                owner_pid: 1,
                executable: PathBuf::from("/official"),
                package_version: "v".into(),
            };
            let target = Target {
                id: "main".into(),
                kind: "page".into(),
                url: "app://-/index.html".into(),
                websocket_url: Some(format!("ws://{address}/devtools/page/main")),
            };
            let mut connection = CdpConnection::connect(&target, &authority).unwrap();
            let mut script = Some("owned-script".to_string());
            assert!(
                cleanup_transport(
                    &mut connection,
                    "isolated-7",
                    "main-7",
                    &mut script,
                    destroyed
                )
                .is_err()
            );
            assert_eq!(script.as_deref(), Some("owned-script"));
            // A later positive navigation observation allows registration-only cleanup.
            cleanup_transport(&mut connection, "isolated-7", "main-7", &mut script, true).unwrap();
            assert!(script.is_none());
            let methods = server.join().unwrap();
            assert_eq!(
                methods.iter().filter(|m| *m == "Runtime.evaluate").count(),
                if destroyed { 0 } else { 3 }
            );
            assert_eq!(
                methods
                    .iter()
                    .filter(|m| *m == "Runtime.removeBinding")
                    .count(),
                2
            );
            assert_eq!(
                methods
                    .iter()
                    .filter(|m| *m == "Page.removeScriptToEvaluateOnNewDocument")
                    .count(),
                2
            );
        }
    }
    #[test]
    fn operation_lookup_accepts_original_identity_and_rejects_foreign_results() {
        let context = Context {
            installation_id: InstallationId("install".into()),
            host_id: HostId("local".into()),
            thread_id: None,
            session_id: None,
            process_generation: 7,
            target_id: None,
            renderer_generation: None,
        };
        let mut request = MutationEnvelope {
            api_version: 1,
            operation_id: bridge_core::OperationId("lookup".into()),
            context: context.clone(),
            expected_visible_thread: None,
            expected_visible_composer: None,
            expected_revision: 0,
            command: Command::OperationGet {
                operation_id: bridge_core::OperationId("original-switch".into()),
                abandon_if_missing_before: None,
            },
        };
        let mut result = OperationResult {
            api_version: 1,
            operation_id: bridge_core::OperationId("original-switch".into()),
            context: context.clone(),
            revision: 0,
            state: bridge_core::OperationState::Committed,
            error: None,
            snapshot: None,
            preview: None,
            checkout_id: None,
            payment: None,
        };
        let mut cache = OperationCache::default();
        for n in 0..1024 {
            cache.unsettled.insert(n.to_string(), (vec![], Value::Null));
        }
        let mut pending = result.clone();
        pending.state = bridge_core::OperationState::Applying;
        assert_eq!(
            cache
                .resolve(&request, &context, 0, |_| Ok(pending))
                .ok()
                .unwrap()["state"],
            "applying"
        );
        assert_eq!(
            cache
                .resolve(&request, &context, 0, |_| Ok(result.clone()))
                .ok()
                .unwrap()["state"],
            "committed",
            "a repeated lookup must see the latest journal state even at capacity"
        );
        assert_eq!(cache.unsettled.len(), 1024);
        let write = MutationEnvelope {
            command: Command::ReturnNative,
            ..request.clone()
        };
        assert!(matches!(
            cache.resolve(&write, &context, 0, |_| panic!(
                "full cache admitted a mutation"
            )),
            Err(BindingFailure::NotAccepted(_))
        ));
        assert!(matches_operation_result(&request, &result, &context, 0));
        result.operation_id = request.operation_id.clone();
        assert!(!matches_operation_result(&request, &result, &context, 0));
        request.command = Command::ReturnNative;
        assert!(matches_operation_result(&request, &result, &context, 0));
        result.context.process_generation += 1;
        assert!(!matches_operation_result(&request, &result, &context, 0));
    }
    #[test]
    fn completed_switches_do_not_fill_the_session_cache_and_replay_stays_deduplicated() {
        use bridge_core::seams::OperationRepository;
        let root = tempfile::tempdir().unwrap();
        let mut store = bridge_storage::Store::open(&root.path().join("bridge.db")).unwrap();
        let context = Context {
            installation_id: InstallationId("install".into()),
            host_id: HostId("local".into()),
            thread_id: None,
            session_id: None,
            process_generation: 1,
            target_id: None,
            renderer_generation: None,
        };
        let request = MutationEnvelope {
            api_version: 1,
            operation_id: OperationId("unresolved-switch".into()),
            context: context.clone(),
            expected_visible_thread: None,
            expected_visible_composer: Some("draft".into()),
            expected_revision: 0,
            command: Command::ReturnNative,
        };
        let mut cache = OperationCache::default();
        let mut pending = store.accept(&request).unwrap();
        pending.state = OperationState::Applying;
        store.store(&pending).unwrap();
        assert!(
            cache
                .resolve(&request, &context, 0, |_| Ok(pending.clone()))
                .is_ok()
        );
        let returned = |id| MutationEnvelope {
            operation_id: OperationId(format!("return-{id}")),
            ..request.clone()
        };
        let mut mutations = 0;
        let mut handle_switch = |request: &MutationEnvelope| {
            let mut result = store.accept(request).map_err(|error| error.message)?;
            if result.state == OperationState::Preparing {
                mutations += 1;
                result.state = OperationState::Committed;
                store.store(&result).map_err(|error| error.message)?;
            }
            Ok(result)
        };
        for n in 0..1025 {
            assert!(
                cache
                    .resolve(&returned(n), &context, 0, &mut handle_switch)
                    .is_ok()
            );
        }
        assert_eq!(cache.unsettled.len(), 1);
        assert!(
            cache
                .resolve(&returned(0), &context, 0, &mut handle_switch)
                .is_ok()
        );
        assert_eq!(mutations, 1025);
        assert!(
            cache
                .resolve(&request, &context, 0, |_| panic!("pending switch replayed"))
                .is_ok()
        );
        pending.state = OperationState::Committed;
        store.store(&pending).unwrap();
        let lookup = MutationEnvelope {
            operation_id: OperationId("lookup-switch".into()),
            command: Command::OperationGet {
                operation_id: request.operation_id,
                abandon_if_missing_before: None,
            },
            ..request
        };
        assert!(cache.resolve(&lookup, &context, 0, |_| Ok(pending)).is_ok());
        assert!(cache.unsettled.is_empty());
    }

    #[test]
    fn binding_generation_and_mutation_guard() {
        let context = Context {
            installation_id: InstallationId("install".into()),
            host_id: HostId("local".into()),
            thread_id: None,
            session_id: None,
            process_generation: 7,
            target_id: None,
            renderer_generation: None,
        };
        let mut raw = json!({"request_id":"1-7","generation":7,"envelope":{"api_version":1,"operation_id":"op","context":context,"expected_revision":0,"command":{"method":"context_get"}}});
        // Use actual serde encoding rather than assume tagged command schema.
        raw["envelope"]["command"] = serde_json::to_value(Command::ContextGet).unwrap();
        assert!(validate_binding(&raw.to_string(), &context, 0).is_ok());
        for command in [
            Command::BridgeHide,
            Command::BridgeQuit,
            Command::AuthSignOut,
            Command::LanguageSet {
                preference: "de".into(),
                expected_language_revision: 2,
            },
        ] {
            raw["envelope"]["command"] = serde_json::to_value(command).unwrap();
            assert!(validate_binding(&raw.to_string(), &context, 0).is_ok());
            assert!(validate_binding(&raw.to_string(), &context, 4).is_ok());
            let mut foreign = raw.clone();
            foreign["envelope"]["context"]["process_generation"] = json!(8);
            assert!(validate_binding(&foreign.to_string(), &context, 0).is_err());
        }
        raw["envelope"]["command"] = serde_json::to_value(Command::ReasoningSet {
            parameters: None,
            model: bridge_core::ModelId::Astra,
            effort: bridge_core::ReasoningEffort::Max,
            thread_id: Some(bridge_core::ThreadId("thread".into())),
            composer_id: Some("composer".into()),
        })
        .unwrap();
        assert!(validate_binding(&raw.to_string(), &context, 0).is_ok());
        raw["generation"] = json!(6);
        assert!(validate_binding(&raw.to_string(), &context, 0).is_err());
        raw["generation"] = json!(7);
        raw["envelope"]["command"] = serde_json::to_value(Command::AuthBegin).unwrap();
        assert!(validate_binding(&raw.to_string(), &context, 0).is_err());
    }
}
