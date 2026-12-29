//! Source-pinned probes of Desktop's own active app-server IPC. No standalone CLI process.
use crate::{adapter::DesktopUiSession, history::parse_thread};
use bridge_core::{
    Context, ErrorCode, ModelId, OperationId, Recovery, SafeError, ThreadId, TurnId,
    summary::ScopedHistory,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::Path;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManualAction {
    Resume,
    Fork,
    NewChat,
    Interrupt,
    Draft,
}
/// Privileged local helper authorization, deliberately not deserializable or renderer-controlled.
pub struct ManualProbePermit {
    context: Context,
    action: ManualAction,
    operation: OperationId,
    source_verified: bool,
}
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SessionSettings {
    pub thread_id: ThreadId,
    pub cwd: String,
    pub model: String,
    pub provider: String,
    pub approval_policy: Value,
    pub sandbox: Value,
    /// Native fork uses Desktop configuration directly, without a source resume.
    #[serde(default)]
    pub native_fork: bool,
}
#[derive(Clone)]
pub enum ProbeOutcome {
    Completed(Value),
    NotSent,
    Rejected,
    Unknown,
}
fn err(code: ErrorCode, message: &str) -> SafeError {
    SafeError {
        code,
        message: message.into(),
        retryable: false,
        recovery: vec![Recovery::ReconcileOperation],
    }
}
fn safe_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}
/// Quarantined provider definition candidate. Contains an environment-variable reference,
/// never a bearer value, native OAuth, or upstream API key. It performs no native writes.
/// Exact installed config field names occur in the bundled engine; semantics are supported
/// by official schema, with runtime application still requiring the developer qualification gate.
pub struct ThreadProviderCandidate {
    provider_id: String,
    config: Value,
}
impl ThreadProviderCandidate {
    pub fn provider_id(&self) -> &str {
        &self.provider_id
    }
    pub fn config(&self) -> &Value {
        &self.config
    }
    fn apply_thread_config(&self, config: &mut Value) {
        let target = config
            .as_object_mut()
            .expect("thread configuration is an object");
        for (key, value) in self.config.as_object().unwrap() {
            if let Some(feature) = key.strip_prefix("features.")
                && let Some(features) = target.get_mut("features").and_then(Value::as_object_mut)
            {
                features.remove(feature);
            }
            if let (Some(existing), Some(additions)) = (
                target.get_mut(key).and_then(Value::as_object_mut),
                value.as_object(),
            ) {
                existing.extend(additions.clone());
            } else {
                target.insert(key.clone(), value.clone());
            }
        }
    }
}
pub fn thread_provider_candidate(
    context: &Context,
    gateway_port: u16,
    credential_environment: &str,
) -> Result<ThreadProviderCandidate, SafeError> {
    let thread = context.thread_id.as_ref().ok_or_else(|| {
        err(
            ErrorCode::InvalidRequest,
            "Provider requires an exact thread",
        )
    })?;
    if gateway_port < 1024
        || credential_environment.len() > 128
        || !credential_environment.starts_with("SHTABIUM_BRIDGE_THREAD_")
        || !credential_environment
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    {
        return Err(err(
            ErrorCode::InvalidRequest,
            "Invalid local provider authority",
        ));
    }
    let scoped = serde_json::to_vec(context)
        .map_err(|_| err(ErrorCode::InvalidRequest, "Invalid context"))?;
    let provider_id = format!("shtabium_bridge_thread_{:x}", Sha256::digest(&scoped));
    if !safe_id(&thread.0) {
        return Err(err(ErrorCode::InvalidRequest, "Invalid thread identity"));
    }
    let definition = json!({"name":"Shtabium thread-scoped developer adapter","base_url":format!("http://127.0.0.1:{gateway_port}/v1"),"wire_api":"responses","env_key":credential_environment,"requires_openai_auth":false,"request_max_retries":0,"stream_max_retries":0,"supports_websockets":false});
    let mut definitions = serde_json::Map::new();
    definitions.insert(provider_id.clone(), definition);
    Ok(ThreadProviderCandidate {
        provider_id,
        // Unknown model IDs otherwise receive fallback metadata with direct,
        // eager MCP tools. Code mode alone still embeds every schema in exec.
        // Keep the native registry/executor and defer third-party definitions
        // inside it. These overrides travel with this external thread only;
        // ConfigEditor persists only the provider definition.
        // Desktop's native settings use dotted override keys. Matching that
        // representation ensures a stale native false cannot survive beside
        // a nested Bridge feature table and override it at serialization.
        config: json!({"model_providers":definitions,
            "features.code_mode_only":true,
            "features.code_mode_only_strict_3p_tools":true,
            "features.code_mode_tool_search":true
        }),
    })
}
/// Command-backed local authentication avoids relying on packaged GUI environment
/// inheritance. Only an OS-vault reference reaches native renderer IPC; the
/// command returns a local gateway bearer, never an upstream key.
pub fn command_thread_provider_candidate(
    context: &Context,
    gateway_port: u16,
    executable: &Path,
) -> Result<(ThreadProviderCandidate, String), SafeError> {
    if !executable.is_absolute() || executable.to_str().is_none() {
        return Err(err(
            ErrorCode::InvalidRequest,
            "Authentication command must be an absolute owned executable",
        ));
    }
    let mut candidate =
        thread_provider_candidate(context, gateway_port, "SHTABIUM_BRIDGE_THREAD_COMMAND")?;
    let reference = format!("bridge-local-{}", candidate.provider_id);
    let definition = candidate.config["model_providers"][&candidate.provider_id]
        .as_object_mut()
        .ok_or_else(|| err(ErrorCode::InvalidRequest, "Invalid provider definition"))?;
    definition.remove("env_key");
    definition.remove("requires_openai_auth");
    definition.insert("auth".into(),json!({"command":executable.to_str(),"args":["--bridge-local-token",reference],"timeout_ms":5000,"refresh_interval_ms":0}));
    Ok((candidate, reference))
}
pub fn is_thread_provider_id(id: &str) -> bool {
    id.strip_prefix("shtabium_bridge_thread_").is_some_and(|s| {
        s.len() == 64
            && s.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    })
}
/// Recreate the definition of an already-persisted Bridge route, not a new identity.
/// The helper supplies only provider IDs attested by its route metadata/header migration.
pub fn restored_command_thread_provider_candidate(
    provider_id: &str,
    gateway_port: u16,
    executable: &Path,
) -> Result<(ThreadProviderCandidate, String), SafeError> {
    if !is_thread_provider_id(provider_id) {
        return Err(err(
            ErrorCode::InvalidRequest,
            "Invalid saved provider identity",
        ));
    }
    let context = Context {
        installation_id: bridge_core::InstallationId("restore".into()),
        host_id: bridge_core::HostId("local".into()),
        thread_id: Some(ThreadId("restore".into())),
        session_id: None,
        process_generation: 1,
        target_id: None,
        renderer_generation: None,
    };
    let (mut candidate, _) = command_thread_provider_candidate(&context, gateway_port, executable)?;
    let mut definition = candidate.config["model_providers"][&candidate.provider_id].take();
    let reference = format!("bridge-local-{provider_id}");
    definition["auth"]["args"] = json!(["--bridge-local-token", reference]);
    candidate.provider_id = provider_id.into();
    candidate.config["model_providers"] = json!({provider_id:definition});
    Ok((candidate, reference))
}
/// Stable metadata only: survives helper/process/renderer generations.
pub fn creation_marker(operation: &OperationId) -> String {
    format!(
        "shtabium-recovery-{:x}",
        Sha256::digest(operation.0.as_bytes())
    )
}
pub struct NativeDesktopProbe<'a> {
    pub(crate) session: &'a mut DesktopUiSession,
    context: Context,
    gateway_not_started: bool,
}
impl<'a> NativeDesktopProbe<'a> {
    pub fn new(session: &'a mut DesktopUiSession, context: Context) -> Result<Self, SafeError> {
        session.validate_probe_context(&context)?;
        Ok(Self {
            session,
            context,
            gateway_not_started: false,
        })
    }
    /// Privileged helper must hold its single-writer lock and have no gateway started.
    /// Never expose this assertion as renderer IPC or infer it from an idle tab.
    pub fn confirm_gateway_not_started_for_local_probe(&mut self) {
        self.gateway_not_started = true;
    }
    /// Privileged helper must stop admission and observe zero inflight for this
    /// source thread (or the whole gateway). Hold that pause and the scope/writer
    /// lock until the probe completes. Other threads need not be drained.
    pub fn confirm_gateway_drained_for_local_probe(&mut self) {
        self.gateway_not_started = true;
    }
    pub fn idle_preflight(&mut self, id: &OperationId) -> Result<(), SafeError> {
        if !self.gateway_not_started {
            return Err(err(
                ErrorCode::TurnBusy,
                "No authoritative gateway drain proof",
            ));
        }
        let value = self.read_thread_state(&OperationId(format!("{}_boundary", id.0)))?;
        validate_idle_thread(&value)
    }
    /// Snapshot native metadata only. No source resume or turn-status preflight.
    pub fn fork_baseline(&mut self) -> Result<SessionSettings, SafeError> {
        let thread = self
            .context
            .thread_id
            .as_ref()
            .ok_or_else(|| err(ErrorCode::InvalidRequest, "No source thread"))?;
        let value = self.session.native_fork_context(thread).map_err(|_| {
            err(
                ErrorCode::CodexRouteUnavailable,
                "Codex could not read this chat. Try again.",
            )
        })?;
        Ok(SessionSettings {
            thread_id: thread.clone(),
            cwd: value["cwd"].as_str().unwrap_or_default().into(),
            model: value["model"].as_str().unwrap_or_default().into(),
            provider: value["provider"].as_str().unwrap_or_default().into(),
            approval_policy: Value::Null,
            sandbox: Value::Null,
            native_fork: true,
        })
    }
    pub(crate) fn child_idle_preflight(
        &mut self,
        thread: &ThreadId,
        id: &str,
    ) -> Result<(), SafeError> {
        self.recovered_child_preflight(thread, id, true)
    }
    pub(crate) fn recovered_child_preflight(
        &mut self,
        thread: &ThreadId,
        id: &str,
        empty: bool,
    ) -> Result<(), SafeError> {
        if !self.gateway_not_started {
            return Err(err(
                ErrorCode::TurnBusy,
                "No authoritative gateway drain proof",
            ));
        }
        let outcome = self.rpc_projected(
            "thread/read",
            json!({"threadId":thread.0,"includeTurns":true}),
            &format!("{}_child", id),
            false,
            true,
        )?;
        let ProbeOutcome::Completed(value) = outcome else {
            return Err(err(ErrorCode::TurnBusy, "Child boundary unavailable"));
        };
        if value["thread"]["id"].as_str() != Some(thread.0.as_str())
            || (empty
                && value["thread"]["turns"]
                    .as_array()
                    .is_none_or(|turns| !turns.is_empty()))
        {
            return Err(err(
                ErrorCode::TurnBusy,
                "New chat no longer has an empty history",
            ));
        }
        validate_idle_thread(&value)
    }
    pub(crate) fn permitted_operation<'p>(&self, permit: &'p ManualProbePermit) -> &'p OperationId {
        &permit.operation
    }
    pub fn context(&self) -> &Context {
        &self.context
    }
    /// Call only for an explicit local developer invocation, never from an injected capability/flag.
    pub fn authorize_local_manual_invocation(
        &self,
        action: ManualAction,
        operation: OperationId,
    ) -> Result<ManualProbePermit, SafeError> {
        if !safe_id(&operation.0) || operation.0.len() > 110 {
            return Err(err(
                ErrorCode::InvalidRequest,
                "Invalid manual operation ID",
            ));
        }
        Ok(ManualProbePermit {
            context: self.context.clone(),
            action,
            operation,
            source_verified: true,
        })
    }
    pub(crate) fn check_permit(
        &self,
        permit: &ManualProbePermit,
        action: ManualAction,
    ) -> Result<(), SafeError> {
        if !permit.source_verified || permit.context != self.context || permit.action != action {
            return Err(err(ErrorCode::ContextChanged, "Manual probe scope changed"));
        }
        Ok(())
    }
    pub(crate) fn rpc(
        &mut self,
        method: &str,
        params: Value,
        id: &str,
        mutation: bool,
    ) -> Result<ProbeOutcome, SafeError> {
        self.rpc_projected(method, params, id, mutation, false)
    }
    fn rpc_projected(
        &mut self,
        method: &str,
        params: Value,
        id: &str,
        mutation: bool,
        state_only: bool,
    ) -> Result<ProbeOutcome, SafeError> {
        if !safe_id(id) {
            return Err(err(ErrorCode::InvalidRequest, "Invalid probe ID"));
        }
        let source = rpc_script(method, &params, id, mutation, state_only)?;
        let response = if method == "thread/fork" {
            self.session.evaluate_native_with_deadline(
                &source,
                true,
                std::time::Duration::from_secs(60),
            )
        } else {
            self.session.evaluate_native(&source, true)
        }
        .map_err(|_| {
            err(
                if mutation {
                    ErrorCode::OperationIndeterminate
                } else {
                    ErrorCode::UpstreamUnavailable
                },
                if mutation {
                    "Desktop probe reply lost; reconcile before retry"
                } else {
                    "Desktop state could not be read. Your route and conversation were preserved; retry when Desktop is ready."
                },
            )
        })?;
        if response.get("exceptionDetails").is_some() {
            return Err(err(
                ErrorCode::UpstreamUnavailable,
                "Desktop IPC probe failed",
            ));
        }
        let reply = &response["result"]["value"];
        if method == "thread/delete"
            && reply["status"] == "rejected"
            && reply["reason"] == "dependent_history"
        {
            return Err(err(
                ErrorCode::UnsupportedBuild,
                "Codex refused permanent deletion because a fork still references the original history. The fork is ready; deletion was not confirmed.",
            ));
        }
        parse_outcome(reply)
    }
    pub fn read_thread(
        &mut self,
        include_turns: bool,
        read_id: &OperationId,
    ) -> Result<Value, SafeError> {
        self.read_scoped_thread(include_turns, read_id, false)
    }
    /// Routing needs turn status/count, never prompt, response or tool content.
    pub fn read_thread_state(&mut self, read_id: &OperationId) -> Result<Value, SafeError> {
        self.read_scoped_thread(true, read_id, true)
    }
    fn read_scoped_thread(
        &mut self,
        include_turns: bool,
        read_id: &OperationId,
        state_only: bool,
    ) -> Result<Value, SafeError> {
        let thread = self.context.thread_id.clone().ok_or_else(|| {
            err(
                ErrorCode::InvalidRequest,
                "Select an exact source conversation first",
            )
        })?;
        let params = json!({"threadId":thread.0,"includeTurns":include_turns});
        match self.rpc_projected("thread/read", params, &read_id.0, false, state_only)? {
            ProbeOutcome::Completed(value) => {
                if value["thread"]["id"].as_str() != Some(thread.0.as_str()) {
                    return Err(err(
                        ErrorCode::ContextChanged,
                        "History response belongs to another thread",
                    ));
                }
                Ok(value)
            }
            _ => Err(err(
                ErrorCode::UpstreamUnavailable,
                "Scoped history unavailable",
            )),
        }
    }
    pub fn history(&mut self, read_id: &OperationId) -> Result<ScopedHistory, SafeError> {
        let value = self.read_thread(true, read_id)?;
        parse_thread(&value, &self.context)
    }
    /// Explicit no-turn baseline resume captures actual effective policy fields for later comparisons.
    pub fn baseline_resume(
        &mut self,
        permit: &ManualProbePermit,
    ) -> Result<SessionSettings, SafeError> {
        self.check_permit(permit, ManualAction::Resume)?;
        self.idle_preflight(&permit.operation)?;
        let id = self
            .context
            .thread_id
            .as_ref()
            .ok_or_else(|| err(ErrorCode::InvalidRequest, "No source thread"))?;
        match self.rpc(
            "thread/resume",
            json!({"threadId":id.0}),
            &permit.operation.0,
            true,
        )? {
            ProbeOutcome::Completed(value) => SessionSettings::from_reply(&value),
            _ => Err(err(
                ErrorCode::OperationIndeterminate,
                "Baseline resume outcome unknown or unavailable",
            )),
        }
    }
    pub fn resume_provider(
        &mut self,
        permit: &ManualProbePermit,
        baseline: &SessionSettings,
        provider: &str,
        model: ModelId,
    ) -> Result<ProbeOutcome, SafeError> {
        self.check_permit(permit, ManualAction::Resume)?;
        self.idle_preflight(&permit.operation)?;
        self.validate_baseline(baseline)?;
        validate_provider(provider)?;
        self.rpc(
            "thread/resume",
            json!({"threadId":baseline.thread_id.0,"modelProvider":provider,"model":model}),
            &permit.operation.0,
            true,
        )
    }
    /// Explicit developer probe only: the native process must already hold the referenced
    /// thread-scoped local credential environment. Gateway resolver issuance is a separate gate.
    pub fn resume_thread_provider_candidate(
        &mut self,
        permit: &ManualProbePermit,
        baseline: &SessionSettings,
        candidate: &ThreadProviderCandidate,
        model: ModelId,
    ) -> Result<ProbeOutcome, SafeError> {
        self.check_permit(permit, ManualAction::Resume)?;
        self.validate_baseline(baseline)?;
        self.idle_preflight(&permit.operation)?;
        let expected_prefix = "shtabium_bridge_thread_";
        if !candidate.provider_id.starts_with(expected_prefix) || !safe_id(&candidate.provider_id) {
            return Err(err(ErrorCode::InvalidRequest, "Invalid scoped provider"));
        }
        // Rebuild/check contextual provider id: caller cannot swap thread identity.
        let expected = format!(
            "shtabium_bridge_thread_{:x}",
            Sha256::digest(serde_json::to_vec(&self.context).unwrap())
        );
        if candidate.provider_id != expected {
            return Err(err(
                ErrorCode::ContextChanged,
                "Scoped provider context changed",
            ));
        }
        self.rpc("thread/resume",json!({"threadId":baseline.thread_id.0,"modelProvider":candidate.provider_id,"model":model,"config":candidate.config}),&permit.operation.0,true)
    }
    pub fn fork_scoped_provider(
        &mut self,
        permit: &ManualProbePermit,
        baseline: &SessionSettings,
        candidate: Option<&ThreadProviderCandidate>,
        model: &str,
    ) -> Result<SessionSettings, SafeError> {
        self.check_permit(permit, ManualAction::Fork)?;
        self.validate_baseline(baseline)?;
        let mut params = baseline.fork_params()?;
        let provider = candidate.map_or("openai", ThreadProviderCandidate::provider_id);
        if let Some(candidate) = candidate {
            let expected = format!(
                "shtabium_bridge_thread_{:x}",
                Sha256::digest(serde_json::to_vec(&self.context).unwrap())
            );
            if candidate.provider_id != expected {
                return Err(err(ErrorCode::ContextChanged, "Provider context changed"));
            }
            candidate.apply_thread_config(&mut params["config"]);
        }
        params["threadId"] = json!(baseline.thread_id.0);
        params["modelProvider"] = json!(provider);
        params["model"] = json!(model);
        params["excludeTurns"] = json!(true);
        params["threadSource"] = json!(creation_marker(&permit.operation));
        let outcome = self.rpc("thread/fork", params, &permit.operation.0, true)?;
        let reply = match outcome {
            ProbeOutcome::Completed(reply) => reply,
            ProbeOutcome::NotSent | ProbeOutcome::Rejected => {
                return Err(err(
                    ErrorCode::CodexForkFailed,
                    "Codex did not create the fork. You can try switching again.",
                ));
            }
            ProbeOutcome::Unknown => {
                return Err(err(
                    ErrorCode::OperationIndeterminate,
                    "Fork outcome unavailable; reconcile before retrying",
                ));
            }
        };
        let child = SessionSettings::from_reply(&reply)?;
        if child.thread_id == baseline.thread_id
            || child.provider != provider
            || child.model != model
            || !child.preserves_fork_context(baseline)
        {
            return Err(err(
                ErrorCode::OperationIndeterminate,
                "Fork destination or policy acknowledgment mismatch; source preserved",
            ));
        }
        Ok(child)
    }
    pub fn archive_source_after_fork(
        &mut self,
        child: &SessionSettings,
        operation: &OperationId,
    ) -> Result<(), SafeError> {
        if Some(&child.thread_id) == self.context.thread_id.as_ref() {
            return Err(err(
                ErrorCode::ContextChanged,
                "Source and child must differ",
            ));
        }
        let source = self
            .context
            .thread_id
            .as_ref()
            .ok_or_else(|| err(ErrorCode::ContextChanged, "Source chat unavailable"))?;
        match self.rpc(
            "thread/archive",
            json!({"threadId":source.0}),
            &operation.0,
            true,
        )? {
            ProbeOutcome::Completed(_) => Ok(()),
            _ => Err(err(
                ErrorCode::OperationIndeterminate,
                "Fork exists; source archive outcome needs reconciliation",
            )),
        }
    }
    /// Delete only the reviewed source after its persisted child is selected.
    /// The installed schema separates forkedFromId from subagent parentThreadId.
    pub fn delete_source_after_fork(
        &mut self,
        child: &SessionSettings,
        operation: &OperationId,
    ) -> Result<(), SafeError> {
        let source = self
            .context
            .thread_id
            .clone()
            .ok_or_else(|| err(ErrorCode::ContextChanged, "Source chat unavailable"))?;
        if source == child.thread_id {
            return Err(err(
                ErrorCode::ContextChanged,
                "Source and child must differ",
            ));
        }
        if self.session.selected_local_thread().ok().as_ref() != Some(&child.thread_id) {
            return Err(err(
                ErrorCode::ContextChanged,
                "Selected chat changed; original kept",
            ));
        }
        match self.rpc(
            "thread/delete",
            json!({"threadId": source.0}),
            &operation.0,
            true,
        )? {
            ProbeOutcome::Completed(_) => Ok(()),
            ProbeOutcome::Rejected | ProbeOutcome::NotSent => Err(err(
                ErrorCode::UpstreamUnavailable,
                "Fork ready, but the original could not be deleted",
            )),
            ProbeOutcome::Unknown => Err(err(
                ErrorCode::OperationIndeterminate,
                "Fork ready; original deletion outcome needs reconciliation",
            )),
        }
    }
    pub fn fork(
        &mut self,
        permit: &ManualProbePermit,
        baseline: &SessionSettings,
        provider: &str,
        model: ModelId,
    ) -> Result<ProbeOutcome, SafeError> {
        self.check_permit(permit, ManualAction::Fork)?;
        self.validate_baseline(baseline)?;
        validate_provider(provider)?;
        let mut params = baseline.fork_params()?;
        params["threadId"] = json!(baseline.thread_id.0);
        params["modelProvider"] = json!(provider);
        params["model"] = json!(model);
        self.rpc("thread/fork", params, &permit.operation.0, true)
    }
    pub fn new_chat(
        &mut self,
        permit: &ManualProbePermit,
        baseline: &SessionSettings,
        provider: &str,
        model: ModelId,
    ) -> Result<ProbeOutcome, SafeError> {
        self.check_permit(permit, ManualAction::NewChat)?;
        self.idle_preflight(&permit.operation)?;
        self.validate_baseline(baseline)?;
        validate_provider(provider)?;
        // No policy downgrade: only carry supported conservative policies. Rich writable-root policy is an explicit gate.
        let sandbox = match baseline.sandbox["type"].as_str() {
            Some("readOnly") => "read-only",
            _ => {
                return Err(err(
                    ErrorCode::UnsupportedBuild,
                    "New-chat preservation of this rich sandbox policy requires exact-build evidence",
                ));
            }
        };
        if baseline.approval_policy == json!("never") {
            return Err(err(
                ErrorCode::UnsupportedBuild,
                "Never approval policy is not accepted as a probe shortcut",
            ));
        }
        self.rpc("thread/start",json!({"modelProvider":provider,"model":model,"cwd":baseline.cwd,"approvalPolicy":baseline.approval_policy,"sandbox":sandbox}),&permit.operation.0,true)
    }
    /// Explicit summary continuation with the same policy mapping as a fork.
    /// No coding input is part of thread/start.
    pub fn new_chat_scoped_provider(
        &mut self,
        permit: &ManualProbePermit,
        baseline: &SessionSettings,
        candidate: Option<&ThreadProviderCandidate>,
        model: &str,
    ) -> Result<ProbeOutcome, SafeError> {
        self.check_permit(permit, ManualAction::NewChat)?;
        self.validate_baseline(baseline)?;
        self.idle_preflight(&permit.operation)?;
        let mut params = baseline.continuation_params()?;
        let provider = candidate.map_or("openai", ThreadProviderCandidate::provider_id);
        if let Some(candidate) = candidate {
            let expected = format!(
                "shtabium_bridge_thread_{:x}",
                Sha256::digest(serde_json::to_vec(&self.context).unwrap())
            );
            if candidate.provider_id != expected {
                return Err(err(ErrorCode::ContextChanged, "Provider context changed"));
            }
            candidate.apply_thread_config(&mut params["config"]);
        }
        if model.is_empty() || model.len() > 128 {
            return Err(err(ErrorCode::InvalidRequest, "Invalid destination model"));
        }
        params["modelProvider"] = json!(provider);
        params["model"] = json!(model);
        params["threadSource"] = json!(creation_marker(&permit.operation));
        self.rpc("thread/start", params, &permit.operation.0, true)
    }
    pub fn interrupt(
        &mut self,
        permit: &ManualProbePermit,
        turn: &TurnId,
    ) -> Result<ProbeOutcome, SafeError> {
        self.check_permit(permit, ManualAction::Interrupt)?;
        if !safe_id(&turn.0) {
            return Err(err(ErrorCode::InvalidRequest, "Invalid captured turn"));
        }
        let state =
            self.read_thread_state(&OperationId(format!("{}_capture", permit.operation.0)))?;
        if !state["thread"]["turns"].as_array().is_some_and(|turns| {
            turns.iter().any(|candidate| {
                candidate["id"].as_str() == Some(turn.0.as_str())
                    && candidate["status"] == "inProgress"
            })
        }) {
            return Err(err(
                ErrorCode::ContextChanged,
                "Captured turn is no longer active",
            ));
        }
        let thread = self
            .context
            .thread_id
            .as_ref()
            .ok_or_else(|| err(ErrorCode::InvalidRequest, "No source thread"))?;
        self.rpc(
            "turn/interrupt",
            json!({"threadId":thread.0,"turnId":turn.0}),
            &permit.operation.0,
            true,
        )
    }
    /// Reconciliation reads the retained reply only; it never sends cleanup again.
    pub fn reconcile_cleanup(
        &mut self,
        operation: &OperationId,
    ) -> Result<ProbeOutcome, SafeError> {
        if !safe_id(&operation.0) {
            return Err(err(ErrorCode::InvalidRequest, "Invalid cleanup operation"));
        }
        let id = serde_json::to_string(&operation.0).unwrap();
        let source = format!(
            "(()=>{{return globalThis.__shtabiumDesktopProbeOperations?.get({id})?.reply??{{status:'unknown'}};}})()"
        );
        let response = self.session.evaluate_native(&source, false).map_err(|_| {
            err(
                ErrorCode::OperationIndeterminate,
                "Cleanup reconciliation unavailable",
            )
        })?;
        parse_outcome(&response["result"]["value"])
    }
    pub fn reconcile(&mut self, permit: &ManualProbePermit) -> Result<ProbeOutcome, SafeError> {
        if permit.context != self.context {
            return Err(err(
                ErrorCode::ContextChanged,
                "Manual probe generation changed",
            ));
        }
        let id = serde_json::to_string(&permit.operation.0).unwrap();
        let source = format!(
            "(async()=>{{const value=globalThis.__shtabiumDesktopProbeOperations?.get({id});if(value?.child&&value.reply?.status!=='completed'){{try{{const result=await globalThis.__shtabiumNativeRoute.forkResult(value.child);value.reply={{status:'completed',result}};}}catch{{}}}}return value?.reply??{{status:'unknown'}};}})()"
        );
        let response = self.session.evaluate_native(&source, true).map_err(|_| {
            err(
                ErrorCode::OperationIndeterminate,
                "Manual probe reconciliation unavailable",
            )
        })?;
        parse_outcome(&response["result"]["value"])
    }
    pub(crate) fn draft_operation_id(
        &self,
        permit: &ManualProbePermit,
    ) -> Result<String, SafeError> {
        self.check_permit(permit, ManualAction::Draft)?;
        Ok(permit.operation.0.clone())
    }
    fn validate_baseline(&self, baseline: &SessionSettings) -> Result<(), SafeError> {
        if self.context.thread_id.as_ref() != Some(&baseline.thread_id) {
            return Err(err(
                ErrorCode::ContextChanged,
                "Policy baseline belongs to another thread",
            ));
        }
        Ok(())
    }
}
fn validate_idle_thread(value: &Value) -> Result<(), SafeError> {
    let thread = &value["thread"];
    // A persisted, unloaded thread has no live turn/approval executor. Native
    // deletion refusals unload the source before rejecting the delete; requiring
    // `idle` alone prevented the user from switching that retained source again.
    // Persisted turn status can remain inProgress after an interrupted/quota-
    // failed turn. Live thread status is the executor authority; historical
    // inProgress entries must not keep an idle/unloaded chat permanently busy.
    if !matches!(
        thread["status"]["type"].as_str(),
        Some("idle" | "notLoaded")
    ) || !thread["turns"].is_array()
    {
        return Err(err(
            ErrorCode::TurnBusy,
            "The chat became active during the transition. Its route was preserved.",
        ));
    }
    Ok(())
}
fn validate_provider(provider: &str) -> Result<(), SafeError> {
    if provider != "shtabium_bridge" && provider != "openai" {
        return Err(err(
            ErrorCode::UnsupportedBuild,
            "Provider has no inspected probe mapping",
        ));
    }
    Ok(())
}
impl SessionSettings {
    /// Let the installed engine interpret its own native configuration, like
    /// Desktop's Fork action. Summary/new-chat policy mapping stays strict.
    pub fn fork_params(&self) -> Result<Value, SafeError> {
        if !self.native_fork {
            return self.continuation_params();
        }
        let mut params = json!({"config":{}});
        if !self.cwd.is_empty() {
            params["cwd"] = json!(self.cwd);
        }
        Ok(params)
    }
    pub fn preserves_fork_context(&self, previous: &Self) -> bool {
        if previous.native_fork {
            previous.cwd.is_empty() || self.cwd == previous.cwd
        } else {
            self.preserves_policies(previous)
        }
    }

    /// Fork defaults do not inherit the source's effective writable-root policy.
    /// Carry every supported field explicitly, then compare the acknowledged reply.
    pub fn continuation_params(&self) -> Result<Value, SafeError> {
        let mut config = json!({});
        let sandbox = match self.sandbox["type"].as_str() {
            Some("workspaceWrite") => {
                let roots = self
                    .sandbox
                    .get("writableRoots")
                    .filter(|v| v.is_array())
                    .ok_or_else(|| err(ErrorCode::UnsupportedBuild, "Missing writable roots"))?;
                let boolean = |key: &str| {
                    self.sandbox
                        .get(key)
                        .and_then(Value::as_bool)
                        .ok_or_else(|| {
                            err(ErrorCode::UnsupportedBuild, "Incomplete sandbox policy")
                        })
                };
                config["sandbox_workspace_write"] = json!({
                    "writable_roots": roots,
                    "network_access": boolean("networkAccess")?,
                    "exclude_tmpdir_env_var": boolean("excludeTmpdirEnvVar")?,
                    "exclude_slash_tmp": boolean("excludeSlashTmp")?,
                });
                "workspace-write"
            }
            Some("readOnly")
                if self.sandbox.get("networkAccess").and_then(Value::as_bool) != Some(true) =>
            {
                "read-only"
            }
            _ => {
                return Err(err(
                    ErrorCode::UnsupportedBuild,
                    "Sandbox policy has no verified continuation mapping",
                ));
            }
        };
        Ok(
            json!({"cwd":self.cwd,"approvalPolicy":self.approval_policy,"sandbox":sandbox,"config":config}),
        )
    }
    pub fn from_reply(reply: &Value) -> Result<Self, SafeError> {
        let id = reply["thread"]["id"]
            .as_str()
            .filter(|s| safe_id(s))
            .ok_or_else(|| err(ErrorCode::InvalidRequest, "Missing thread identity"))?;
        let cwd = reply["cwd"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 4096)
            .ok_or_else(|| err(ErrorCode::InvalidRequest, "Missing effective cwd"))?;
        let approval = reply.get("approvalPolicy").cloned().ok_or_else(|| {
            err(
                ErrorCode::InvalidRequest,
                "Missing effective approval policy",
            )
        })?;
        let sandbox = reply.get("sandbox").cloned().ok_or_else(|| {
            err(
                ErrorCode::InvalidRequest,
                "Missing effective sandbox policy",
            )
        })?;
        if sandbox.get("type").and_then(Value::as_str).is_none() {
            return Err(err(
                ErrorCode::InvalidRequest,
                "Malformed effective sandbox",
            ));
        }
        Ok(Self {
            thread_id: ThreadId(id.into()),
            cwd: cwd.into(),
            model: reply["model"]
                .as_str()
                .ok_or_else(|| err(ErrorCode::InvalidRequest, "Missing model acknowledgment"))?
                .into(),
            provider: reply["modelProvider"]
                .as_str()
                .ok_or_else(|| err(ErrorCode::InvalidRequest, "Missing provider acknowledgment"))?
                .into(),
            approval_policy: approval,
            sandbox,
            native_fork: false,
        })
    }
    pub fn preserves_policies(&self, previous: &Self) -> bool {
        self.cwd == previous.cwd
            && self.approval_policy == previous.approval_policy
            && self.sandbox == previous.sandbox
    }
}
fn parse_outcome(reply: &Value) -> Result<ProbeOutcome, SafeError> {
    match reply["status"].as_str() {
        Some("completed") => Ok(ProbeOutcome::Completed(reply["result"].clone())),
        Some("not_sent") => Ok(ProbeOutcome::NotSent),
        Some("rejected") => Ok(ProbeOutcome::Rejected),
        Some("unknown") => Ok(ProbeOutcome::Unknown),
        _ => Err(err(
            ErrorCode::OperationIndeterminate,
            "Malformed Desktop probe outcome",
        )),
    }
}
fn rpc_script(
    method: &str,
    params: &Value,
    id: &str,
    mutation: bool,
    state_only: bool,
) -> Result<String, SafeError> {
    if !matches!(
        method,
        "thread/read"
            | "thread/resume"
            | "thread/fork"
            | "thread/start"
            | "thread/list"
            | "thread/loaded/list"
            | "thread/archive"
            | "thread/delete"
            | "turn/interrupt"
    ) {
        return Err(err(
            ErrorCode::InvalidRequest,
            "RPC method outside no-turn probe allowlist",
        ));
    }
    let request = json!({"type":"mcp-request","hostId":"local","request":{"id":id,"method":method,"params":params},"retainResponse":mutation,"timeoutMs":15000});
    let encoded = serde_json::to_string(&request).unwrap();
    if encoded.len() > 65536 {
        return Err(err(ErrorCode::PayloadTooLarge, "Probe payload too large"));
    }
    let projection = if method == "thread/list" {
        "({data:Array.isArray(value?.data)?value.data.map(t=>({id:t.id,cwd:t.cwd,modelProvider:t.modelProvider,model:t.model,threadSource:t.threadSource,parentThreadId:t.parentThreadId,forkedFromId:t.forkedFromId,ephemeral:t.ephemeral,createdAt:t.createdAt})):null,nextCursor:value?.nextCursor})"
    } else if method == "thread/read" && state_only {
        "({thread:{id:value?.thread?.id,status:value?.thread?.status,turns:Array.isArray(value?.thread?.turns)?value.thread.turns.map(t=>({id:t.id,status:t.status})):null}})"
    } else if method == "thread/read" && params["includeTurns"] == false {
        "({thread:{id:value?.thread?.id,cwd:value?.thread?.cwd,modelProvider:value?.thread?.modelProvider,model:value?.thread?.model,threadSource:value?.thread?.threadSource,parentThreadId:value?.thread?.parentThreadId,forkedFromId:value?.thread?.forkedFromId,ephemeral:value?.thread?.ephemeral,createdAt:value?.thread?.createdAt,status:value?.thread?.status,path:value?.thread?.path,historyMode:value?.thread?.historyMode,turns:[]}})"
    } else {
        "value"
    };
    let id = serde_json::to_string(id).unwrap();
    let fingerprint =
        serde_json::to_string(&format!("{:x}", Sha256::digest(encoded.as_bytes()))).unwrap();
    Ok(format!(
        r#"(async()=>{{
 if(!({frame_guard})(location.href)||window.top!==window||!window.electronBridge?.sendMessageFromView)throw Error('Desktop preload unavailable');
 const id={id};const fingerprint={fingerprint};const mutation={mutation};
 const registry=globalThis.__shtabiumDesktopProbeOperations??=new Map();
 const existing=registry.get(id);if(existing){{if(existing.fingerprint!==fingerprint)throw Error('Operation conflict');return existing.reply??{{status:'unknown'}};}}
 if(registry.size>=128)throw Error('Probe operation limit');
 const record={{fingerprint,reply:null,stage:'prepared'}};if(mutation)registry.set(id,record);
 const request={encoded};
 return await new Promise(resolve=>{{let finished=false;let timer;let expiry;
 const clean=()=>{{window.removeEventListener('message',listener);clearTimeout(expiry);}};
 const finish=reply=>{{if(mutation)record.reply=reply;if(!finished){{finished=true;clearTimeout(timer);resolve(reply);}}clean();}};
 const completed=value=>{{
   const projected={projection};
   // Bound scoped history before returning it through CDP; a rejected oversized read
   // never becomes a cached transcript in the mutation registry.
   if(!mutation&&new TextEncoder().encode(JSON.stringify(projected)).length>1024*1024)return finish({{status:'rejected'}});
   const result=mutation?{{thread:{{id:value?.thread?.id,forkedFromId:value?.thread?.forkedFromId,sessionId:value?.thread?.sessionId,cwd:value?.thread?.cwd,modelProvider:value?.thread?.modelProvider,model:value?.thread?.model,status:value?.thread?.status}},cwd:value?.cwd,modelProvider:value?.modelProvider,model:value?.model,approvalPolicy:value?.approvalPolicy,sandbox:value?.sandbox}}:projected;
   record.stage='acknowledged';finish({{status:'completed',result}});
 }};
 const rejected=error=>finish({{status:'rejected',reason: /forked history still references/i.test(String(error?.message??'')) ? 'dependent_history' : 'native_rejected'}});
 const listener=event=>{{const data=event.data;if(!data||data.hostId!=='local'||(event.source&&event.source!==window))return;
  if(data.type==='mcp-response'&&data.message?.id===id){{
   if(data.message.error)return rejected(data.message.error);
   completed(data.message.result);
  }}else if(data.type==='mcp-request-delivery'&&data.update?.delivery?.requestId===id&&data.update.type==='failed'&&data.update.delivery.stage==='not-sent')finish({{status:'not_sent'}});
 }};
 window.addEventListener('message',listener);
 timer=setTimeout(()=>{{if(!finished){{finished=true;resolve({{status:'unknown'}});if(!mutation)clean();}}}},request.request.method==='thread/fork'?45000:4000);
 expiry=setTimeout(clean,15*60*1000);
 Promise.resolve().then(async()=>{{
  const native=globalThis.__shtabiumNativeRoute;
  if(request.request.method==='thread/fork'&&native?.fork){{
   record.stage='native_fork';
   const value=await native.fork(request.request.params,child=>{{record.child=child;record.stage='child_created';}});
   return completed(value);
  }}
  if(request.request.method==='thread/delete'&&native?.deleteSource){{
   record.stage='native_delete';return completed(await native.deleteSource(request.request.params.threadId));
  }}
  if(request.request.method==='thread/archive'&&native?.archiveSource){{
   record.stage='native_archive';return completed(await native.archiveSource(request.request.params.threadId));
  }}
  if(native?.request){{record.stage='native_request';return completed(await native.request(request.request.method,request.request.params));}}
  record.stage='preload_delivery';
  try{{return window.electronBridge.sendMessageFromView(request);}}
  catch{{return finish({{status:'not_sent',reason:'ipc_serialization'}});}}
 }}).catch(error=>{{
  if(record.child)return finish({{status:'unknown',reason:'child_sync'}});
  if(error?.bridgeNotCreated||typeof error?.code==='number'||/forked history still references/i.test(String(error?.message??'')))return rejected(error);
  if(error?.delivery?.stage==='not-sent')return finish({{status:'not_sent'}});
  finish({{status:'unknown',reason:'native_delivery'}});
 }});
 }});
 }})()"#,
        frame_guard = include_str!("native-main-frame.js")
            .trim()
            .trim_end_matches(';')
    ))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_fork_runs_despite_unconfirmed_stop_and_without_source_resume() {
        let script = rpc_script(
            "thread/fork",
            &json!({"threadId":"external","cwd":"C:/work","modelProvider":"openai","model":"native-model","excludeTurns":true,"config":{}}),
            "force-fork-once", true, false,
        ).unwrap();
        let output = std::process::Command::new("node")
            .arg("crates/bridge-codex/tests/native-route.cjs")
            .current_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
            .env("BRIDGE_FORK_PROBE_SCRIPT", script)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    #[test]
    fn slow_native_fork_is_waited_for_and_never_replayed() {
        let script = rpc_script(
            "thread/fork",
            &json!({"threadId":"source","modelProvider":"openai","model":"native-model","excludeTurns":true,"config":{}}),
            "slow-fork-once", true, false,
        )
        .unwrap();
        let program = format!(
            r#"
const listeners=new Set();global.location={{href:'app://-/index.html'}};global.window=global;window.top=window;
window.addEventListener=(_,fn)=>listeners.add(fn);window.removeEventListener=(_,fn)=>listeners.delete(fn);
window.electronBridge={{sendMessageFromView:async()=>{{throw Error('Native fork must use the pinned Desktop method');}}}};
let calls=0;globalThis.__shtabiumNativeRoute={{fork:async(params,identity)=>{{calls++;await new Promise(resolve=>setTimeout(resolve,5000));identity('child');return {{thread:{{id:'child',forkedFromId:'source',cwd:'C:/work',modelProvider:'openai',model:'native-model'}},cwd:'C:/work',modelProvider:'openai',model:'native-model'}};}}}};
(async()=>{{const first=await {script};if(first.status!=='completed'||first.result.thread.id!=='child'||calls!==1)throw Error('Slow fork was not acknowledged');const second=await {script};if(second.status!=='completed'||calls!==1)throw Error('Reconciliation replayed native fork');}})().catch(error=>{{console.error(error);process.exitCode=1;}});
"#
        );
        let output = std::process::Command::new("node")
            .args(["-e", &program])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    #[test]
    fn external_thread_tool_profile_preserves_native_policy_and_other_settings() {
        let context = Context {
            installation_id: bridge_core::InstallationId("install".into()),
            host_id: bridge_core::HostId("local".into()),
            thread_id: Some(ThreadId("source".into())),
            session_id: None,
            process_generation: 2,
            target_id: None,
            renderer_generation: None,
        };
        let executable = std::env::current_exe().unwrap();
        let (candidate, _) =
            command_thread_provider_candidate(&context, 4000, &executable).unwrap();
        let mut config = json!({"features":{"unrelated":false,"code_mode_only":false},"features.code_mode_only":false,
            "model_providers":{"other":{"name":"Unrelated provider"}},
            "sandbox_workspace_write":{"network_access":false,"writable_roots":["C:/work"]}});
        let policy = config["sandbox_workspace_write"].clone();
        candidate.apply_thread_config(&mut config);
        assert_eq!(config["sandbox_workspace_write"], policy);
        assert_eq!(config["features"]["unrelated"], false);
        for flag in [
            "code_mode_only",
            "code_mode_only_strict_3p_tools",
            "code_mode_tool_search",
        ] {
            assert_eq!(config[format!("features.{flag}")], true);
            assert!(config["features"].get(flag).is_none());
        }
        assert_eq!(
            config["model_providers"]["other"]["name"],
            "Unrelated provider"
        );
        assert!(config.get("approval_policy").is_none());
        let (restored, _) =
            restored_command_thread_provider_candidate(candidate.provider_id(), 4001, &executable)
                .unwrap();
        for flag in [
            "code_mode_only",
            "code_mode_only_strict_3p_tools",
            "code_mode_tool_search",
        ] {
            assert_eq!(restored.config()[format!("features.{flag}")], true);
        }
        assert!(
            restored.config()["model_providers"]
                .get(candidate.provider_id())
                .is_some()
        );
    }
    #[test]
    fn openai_byok_responses_profile_keeps_deferred_tools_on_restore() {
        let context = Context {
            installation_id: bridge_core::InstallationId("install".into()),
            host_id: bridge_core::HostId("local".into()),
            thread_id: Some(ThreadId("openai-byok".into())),
            session_id: None,
            process_generation: 3,
            target_id: None,
            renderer_generation: None,
        };
        let executable = std::env::current_exe().unwrap();
        let (candidate, _) =
            command_thread_provider_candidate(&context, 4000, &executable).unwrap();
        let provider = &candidate.config()["model_providers"][candidate.provider_id()];
        assert_eq!(provider["wire_api"], "responses");
        let restored =
            restored_command_thread_provider_candidate(candidate.provider_id(), 4001, &executable);
        let (restored, _) = restored.unwrap();
        for flag in [
            "code_mode_only",
            "code_mode_only_strict_3p_tools",
            "code_mode_tool_search",
        ] {
            assert_eq!(restored.config()[format!("features.{flag}")], true);
        }
        assert_eq!(
            restored.config()["model_providers"][candidate.provider_id()]["wire_api"],
            "responses"
        );
    }
    #[test]
    fn inherited_native_fork_does_not_require_policy_translation() {
        let mut baseline = SessionSettings::from_reply(&json!({
            "thread":{"id":"source"},"cwd":"C:/work","model":"native", "modelProvider":"openai",
            "approvalPolicy":"on-request","sandbox":{"type":"newEnginePolicy"}
        }))
        .unwrap();
        assert!(baseline.continuation_params().is_err());
        baseline.native_fork = true;
        let params = baseline.fork_params().unwrap();
        assert_eq!(params, json!({"cwd":"C:/work","config":{}}));
        assert!(params.get("approvalPolicy").is_none());
        assert!(params.get("sandbox").is_none());
    }
    #[test]
    fn route_stop_uses_exact_native_interrupt_and_retains_its_acknowledgement() {
        let script = rpc_script(
            "turn/interrupt",
            &json!({"threadId":"source","turnId":"current-turn"}),
            "route-stop-once",
            true,
            false,
        )
        .unwrap();
        let program = format!(
            r#"
const listeners=new Set();global.location={{href:'app://-/index.html?initialRoute=%2Flocal%2Fsource'}};global.window=global;window.top=window;
window.addEventListener=(_,fn)=>listeners.add(fn);window.removeEventListener=(_,fn)=>listeners.delete(fn);
let calls=0;window.electronBridge={{sendMessageFromView:async req=>{{
 if(req.request.method!=='turn/interrupt'||req.request.params.threadId!=='source'||req.request.params.turnId!=='current-turn')throw Error('Wrong stop scope');
 calls++;queueMicrotask(()=>{{for(const fn of listeners)fn({{source:window,data:{{type:'mcp-response',hostId:'local',message:{{id:req.request.id,result:{{}}}}}}}});}});
}}}};
(async()=>{{for(let i=0;i<2;i++){{const reply=await {script};if(reply.status!=='completed')throw Error('Stop not acknowledged');}}if(calls!==1||listeners.size)throw Error('Stop replayed or listener leaked');}})().catch(e=>{{console.error(e);process.exitCode=1;}});
"#
        );
        let output = std::process::Command::new("node")
            .args(["-e", &program])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    #[test]
    fn recovery_index_reply_projects_out_unrelated_conversation_content() {
        let script = rpc_script(
            "thread/list",
            &json!({"limit":100}),
            "index-read",
            false,
            false,
        )
        .unwrap();
        let program = format!(
            r#"
const listeners=new Set();global.location={{href:'app://-/index.html'}};global.window=global;window.top=window;
window.addEventListener=(_,fn)=>listeners.add(fn);window.removeEventListener=(_,fn)=>listeners.delete(fn);
window.electronBridge={{sendMessageFromView:async req=>{{queueMicrotask(()=>{{for(const fn of listeners)fn({{source:window,data:{{type:'mcp-response',hostId:'local',message:{{id:req.request.id,result:{{data:[{{id:'child',threadSource:'marker',preview:'PRIVATE_PREVIEW',name:'PRIVATE_TITLE',turns:[{{text:'PRIVATE_TURN'}}]}}],nextCursor:null}}}}}}}});}});}}}};
(async()=>{{const reply=await {script};if(reply.status!=='completed'||reply.result.data[0].id!=='child'||JSON.stringify(reply).includes('PRIVATE_'))throw Error('Unrelated content escaped metadata projection');}})().catch(e=>{{console.error(e);process.exitCode=1;}});
"#
        );
        let output = std::process::Command::new("node")
            .args(["-e", &program])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    #[test]
    fn switching_reads_status_without_exporting_large_conversation_content() {
        let script = rpc_script(
            "thread/read",
            &json!({"threadId":"source","includeTurns":true}),
            "state-read",
            false,
            true,
        )
        .unwrap();
        let program = format!(
            r#"
const listeners=new Set();global.location={{href:'app://-/index.html'}};global.window=global;window.top=window;
window.addEventListener=(_,fn)=>listeners.add(fn);window.removeEventListener=(_,fn)=>listeners.delete(fn);
window.electronBridge={{sendMessageFromView:async req=>{{
 if(req.request.method!=='thread/read'||req.request.params.threadId!=='source'||!req.request.params.includeTurns)throw Error('Incorrect scoped read');
 queueMicrotask(()=>{{for(const fn of listeners)fn({{source:window,data:{{type:'mcp-response',hostId:'local',message:{{id:req.request.id,result:{{thread:{{id:'source',status:{{type:'idle'}},preview:'PRIVATE_PREVIEW',turns:[{{id:'active',status:'inProgress',items:[{{text:'PRIVATE_'.repeat(200000)}}]}}]}}}}}}}}}});}});
}}}};
(async()=>{{const reply=await {script};const text=JSON.stringify(reply);
 if(reply.status!=='completed'||reply.result.thread.id!=='source'||reply.result.thread.turns.length!==1||reply.result.thread.turns[0].status!=='inProgress'||text.includes('PRIVATE_')||text.length>1024)throw Error('Status read leaked content or lost activity');
 if(listeners.size)throw Error('Read listener leaked');
}})().catch(e=>{{console.error(e);process.exitCode=1;}});
"#
        );
        let output = std::process::Command::new("node")
            .args(["-e", &program])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    #[test]
    fn source_deletion_uses_native_scoped_api() {
        let encoded = rpc_script(
            "thread/delete",
            &json!({"threadId":"source"}),
            "delete-source",
            true,
            false,
        )
        .unwrap();
        assert!(encoded.contains("thread/delete"));
        assert!(!encoded.contains("deleteAll"));
        assert!(!encoded.contains("turn/start"));
    }
    #[test]
    fn fork_parameters_preserve_windows_sandbox_roots_and_exclusions() {
        let baseline = SessionSettings::from_reply(&json!({
            "thread":{"id":"source"},"cwd":"C:\\work", "model":"gpt-6.1-sol",
            "modelProvider":"openai", "approvalPolicy":"on-request",
            "sandbox":{"type":"workspaceWrite","writableRoots":["C:\\shared"],
                "networkAccess":false,"excludeTmpdirEnvVar":true,"excludeSlashTmp":true}
        }))
        .unwrap();
        let params = baseline.continuation_params().unwrap();
        assert_eq!(params["sandbox"], "workspace-write");
        assert_eq!(params["approvalPolicy"], "on-request");
        assert_eq!(
            params["config"]["sandbox_workspace_write"]["writable_roots"],
            json!(["C:\\shared"])
        );
        assert_eq!(
            params["config"]["sandbox_workspace_write"]["exclude_tmpdir_env_var"],
            true
        );
        assert_eq!(
            params["config"]["sandbox_workspace_write"]["exclude_slash_tmp"],
            true
        );
    }
    #[test]
    fn command_auth_is_scoped_and_contains_no_upstream_secret() {
        let context = serde_json::from_str::<bridge_core::MutationEnvelope>(include_str!(
            "../../../packages/bridge-contracts/src/request-fixture.json"
        ))
        .unwrap()
        .context;
        let path = std::env::current_exe().unwrap();
        let (candidate, reference) =
            command_thread_provider_candidate(&context, 32123, &path).unwrap();
        let provider = &candidate.config()["model_providers"][candidate.provider_id()];
        assert_eq!(
            provider["auth"]["args"],
            json!(["--bridge-local-token", reference])
        );
        assert_eq!(provider["request_max_retries"], 0);
        assert_eq!(provider["supports_websockets"], false);
        assert!(provider.get("env_key").is_none());
        assert!(provider.get("experimental_bearer_token").is_none());
        assert!(provider.get("requires_openai_auth").is_none());
        assert!(
            command_thread_provider_candidate(&context, 32123, Path::new("relative.exe")).is_err()
        );
        let mut other = context;
        other.thread_id = Some(ThreadId("other".into()));
        let (_, other_ref) = command_thread_provider_candidate(&other, 32123, &path).unwrap();
        assert_ne!(reference, other_ref);
    }
    #[test]
    fn no_turn_or_unknown_rpc_allowed() {
        assert!(rpc_script("turn/start", &json!({}), "probe", true, false).is_err());
        assert!(
            rpc_script(
                "thread/read",
                &json!({"threadId":"selected"}),
                "probe",
                false,
                false
            )
            .is_ok()
        );
    }
    #[test]
    fn effective_policy_comparison_detects_downgrade() {
        let value = json!({"thread":{"id":"source"},"cwd":"/project","model":"gpt-6.1-sol","modelProvider":"openai","approvalPolicy":"on-request","sandbox":{"type":"readOnly","networkAccess":false}});
        let original = SessionSettings::from_reply(&value).unwrap();
        let mut changed = original.clone();
        changed.approval_policy = json!("never");
        assert!(!changed.preserves_policies(&original));
    }
    #[test]
    fn boundary_and_provider_are_scoped_and_no_retry() {
        assert!(
            validate_idle_thread(&json!({"thread":{"status":{"type":"notLoaded"},"turns":[]}}))
                .is_ok()
        );
        assert!(
            validate_idle_thread(&json!({"thread":{"status":{"type":"systemError"},"turns":[]}}))
                .is_err()
        );
        assert!(
            validate_idle_thread(
                &json!({"thread":{"status":{"type":"notLoaded"},"turns":[{"status":"inProgress"}]}})
            )
            .is_ok()
        );
        assert!(
            validate_idle_thread(&json!({"thread":{"status":{"type":"idle"},"turns":[]}})).is_ok()
        );
        assert!(validate_idle_thread(&json!({"thread":{"status":{"type":"active","activeFlags":["waitingOnApproval"]},"turns":[]}})).is_err());
        assert!(
            validate_idle_thread(
                &json!({"thread":{"status":{"type":"idle"},"turns":[{"status":"inProgress"}]}})
            )
            .is_ok()
        );
        let context = Context {
            installation_id: bridge_core::InstallationId("install".into()),
            host_id: bridge_core::HostId("local".into()),
            thread_id: Some(ThreadId("source".into())),
            session_id: None,
            process_generation: 2,
            target_id: None,
            renderer_generation: None,
        };
        let a = thread_provider_candidate(&context, 4000, "SHTABIUM_BRIDGE_THREAD_A").unwrap();
        let mut other = context.clone();
        other.thread_id = Some(ThreadId("other".into()));
        let b = thread_provider_candidate(&other, 4000, "SHTABIUM_BRIDGE_THREAD_B").unwrap();
        assert_ne!(a.provider_id, b.provider_id);
        let definition = &a.config["model_providers"][&a.provider_id];
        assert_eq!(definition["request_max_retries"], 0);
        assert_eq!(definition["stream_max_retries"], 0);
        assert_eq!(definition["requires_openai_auth"], false);
        assert_eq!(definition["supports_websockets"], false);
        assert!(definition.get("http_headers").is_none());
    }
}
