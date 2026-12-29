//! Explicit summary recovery. Content stays in the protected vault; durable
//! creation intents contain metadata only and are never replayed.
use crate::{
    control::Control,
    routes,
    summaries::{self, ProtectedSummaryFiles},
};
use bridge_codex::{
    adapter::DesktopUiSession,
    draft::DraftOutcome,
    engine::{
        ManualAction, NativeDesktopProbe, ProbeOutcome, SessionSettings,
        command_thread_provider_candidate, creation_marker,
        restored_command_thread_provider_candidate,
    },
};
use bridge_core::{seams::OperationRepository, summary::*, *};
use bridge_platform::vault::{CredentialVault, PlatformVault};
use bridge_storage::securefs;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

fn error(code: ErrorCode, message: &str) -> SafeError {
    SafeError {
        code,
        message: message.into(),
        retryable: false,
        recovery: vec![Recovery::OfferSummary],
    }
}
fn unavailable() -> SafeError {
    error(
        ErrorCode::OperationIndeterminate,
        "New-chat recovery requires reconciliation; prepared context and source are retained",
    )
}
pub(crate) fn clock() -> Result<u64, SafeError> {
    summaries::now().map_err(|_| unavailable())
}
pub(crate) fn vault(base: &Path) -> Result<SummaryVault<ProtectedSummaryFiles>, SafeError> {
    Ok(SummaryVault::new(
        ProtectedSummaryFiles::new(base).map_err(|_| unavailable())?,
    ))
}
fn identity(operation: &OperationId) -> String {
    securefs::hash(operation.0.as_bytes())
}
fn native_id(operation: &OperationId) -> OperationId {
    OperationId(format!("new-chat-{}", identity(operation)))
}
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
enum Stage {
    Creating,
    Created,
    DraftApplying,
    Complete,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    operation: OperationId,
    source: Context,
    summary_id: SummaryId,
    summary_version: u32,
    destination: Destination,
    baseline: SessionSettings,
    provider: String,
    model: String,
    #[serde(default)]
    developer_credential_ref: Option<CredentialRef>,
    child: Option<SessionSettings>,
    #[serde(default)]
    creation_marker: Option<String>,
    stage: Stage,
}
fn journal_path(base: &Path, operation: &OperationId) -> PathBuf {
    base.join("summary-operations")
        .join(format!("{}.json", identity(operation)))
}
fn save(base: &Path, journal: &Journal) -> Result<(), SafeError> {
    let path = journal_path(base, &journal.operation);
    securefs::protected_dir(path.parent().unwrap()).map_err(|_| unavailable())?;
    let bytes = serde_json::to_vec(journal).map_err(|_| unavailable())?;
    if bytes.len() > 65536 {
        return Err(unavailable());
    }
    let pending = path.with_extension("pending");
    if pending.exists() {
        fs::remove_file(&pending).map_err(|_| unavailable())?;
    }
    securefs::create_protected(&pending, &bytes)
        .and_then(|()| securefs::replace(&pending, &path))
        .map_err(|_| unavailable())
}
fn load(base: &Path, operation: &OperationId) -> Result<Option<Journal>, SafeError> {
    let path = journal_path(base, operation);
    let meta = match fs::symlink_metadata(&path) {
        Ok(value) => value,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(unavailable()),
    };
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > 65536 {
        return Err(unavailable());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(|_| unavailable())?
        .take(65537)
        .read_to_end(&mut bytes)
        .map_err(|_| unavailable())?;
    let journal: Journal = serde_json::from_slice(&bytes).map_err(|_| unavailable())?;
    if journal.operation != *operation {
        return Err(unavailable());
    }
    Ok(Some(journal))
}
fn selected_source(
    control: &Control,
    session: &mut DesktopUiSession,
) -> Result<Context, SafeError> {
    let thread = session.selected_local_thread().map_err(|_| {
        error(
            ErrorCode::ContextChanged,
            "Select the saved source conversation first",
        )
    })?;
    if control.snapshot.visible.thread_id.as_ref() != Some(&thread) {
        return Err(error(
            ErrorCode::ContextChanged,
            "Selected source conversation changed; review again",
        ));
    }
    summaries::source_context(&control.snapshot.context, &thread.0)
        .map_err(|_| error(ErrorCode::InvalidRequest, "Invalid source identity"))
}
impl Control {
    pub(crate) fn summary_content(
        &mut self,
        request: &SummaryContentRequest,
    ) -> Result<SummaryContentReply, String> {
        let raw = serde_json::to_vec(request).map_err(|_| "Invalid content request")?;
        validate_content_request(&raw, &self.snapshot.context, self.snapshot.revision)
            .map_err(|_| "Stale content request")?;
        let mut session = routes::session(self).map_err(|_| "Desktop unavailable")?;
        let response = (|| {
            let source = selected_source(self, &mut session)?;
            if source.thread_id.as_ref() != Some(&request.source_thread_id) {
                return Err(error(ErrorCode::ContextChanged, "Summary source changed"));
            }
            let mut vault = vault(&self.base)?;
            let content = match &request.operation {
                SummaryContentAction::Read => vault.get(&request.summary_id, &source, clock()?)?,
                _ => vault.edit_operation(request, &source, clock()?)?,
            };
            Ok(SummaryContentReply {
                summary_id: content.id,
                version: content.version,
                text: content.text,
            })
        })();
        self.routes.session = Some(session);
        response.map_err(|_: SafeError| "Prepared context unavailable or changed".into())
    }
    pub(crate) fn summary_command(
        &mut self,
        request: &MutationEnvelope,
        result: &mut OperationResult,
    ) -> Result<(), SafeError> {
        let mut session = routes::session(self)?;
        let response = self.summary_in_session(request, result, &mut session);
        self.routes.session = Some(session);
        response
    }
    fn summary_in_session(
        &mut self,
        request: &MutationEnvelope,
        result: &mut OperationResult,
        session: &mut DesktopUiSession,
    ) -> Result<(), SafeError> {
        let mut source = selected_source(self, session)?;
        self.guard_pending_switch(&source, &request.operation_id)?;
        if matches!(request.command, Command::SummaryPrepare) {
            let id = SummaryId(format!("summary-{}", identity(&request.operation_id)));
            let mut probe = NativeDesktopProbe::new(session, source.clone())?;
            let history = probe.history(&OperationId(format!(
                "history-{}",
                identity(&request.operation_id)
            )))?;
            let content = vault(&self.base)?.prepare(id, &history, clock()?)?;
            result.preview = Some(Preview {
                source,
                destination: self.snapshot.selected.clone(),
                content_transfer: true,
                restart_required: false,
                summary_id: Some(content.id),
                missing_history: content.gaps,
                expires_at: Some(content.expires_at.to_string()),
            });
            return Ok(());
        }
        let Command::NewChatCommit {
            summary_id,
            summary_version,
            destination,
        } = &request.command
        else {
            return Err(error(
                ErrorCode::InvalidRequest,
                "Unexpected summary command",
            ));
        };
        if load(&self.base, &request.operation_id)?.is_some() {
            return Err(unavailable());
        }
        if summary_id.0.starts_with("context-") {
            return Err(error(
                ErrorCode::InvalidRequest,
                "This preview belongs to a route switch.",
            ));
        }
        let content = vault(&self.base)?.get(summary_id, &source, clock()?)?;
        if content.version != *summary_version {
            return Err(error(
                ErrorCode::RevisionConflict,
                "Prepared context changed; review the saved version",
            ));
        }
        if destination.route == Route::Shtabium {
            return Err(error(
                ErrorCode::UnsupportedBuild,
                "Hosted routing is unavailable; choose the Shtabium API development route",
            ));
        }
        let external = destination.route != Route::Native;
        if destination.route == Route::Development
            && PlatformVault::default()
                .get(&self.developer_credential_ref.0)
                .is_err()
        {
            return Err(error(
                ErrorCode::AuthRequired,
                "Add your Shtabium API access key in Bridge diagnostics first",
            ));
        }
        let (address, gateway) = self
            .gateway
            .clone()
            .ok_or_else(|| error(ErrorCode::UpstreamUnavailable, "Local gateway unavailable"))?;
        gateway.stop_admission();
        if gateway.in_flight() != 0 {
            gateway.resume_admission();
            return Err(error(
                ErrorCode::TurnBusy,
                "Wait for external requests to finish",
            ));
        }
        let response = (|| {
            let mut probe = NativeDesktopProbe::new(session, source.clone())?;
            probe.confirm_gateway_drained_for_local_probe();
            let permit = probe.authorize_local_manual_invocation(
                ManualAction::Resume,
                OperationId(format!("baseline-{}", identity(&request.operation_id))),
            )?;
            let baseline = probe.baseline_resume(&permit)?;
            let model = if external {
                serde_json::to_value(
                    destination
                        .model
                        .as_ref()
                        .ok_or_else(|| error(ErrorCode::InvalidRequest, "Choose a model"))?,
                )
                .unwrap()
                .as_str()
                .unwrap()
                .to_owned()
            } else if baseline.provider == "openai" {
                baseline.model.clone()
            } else {
                session.native_default_model().map_err(|_| {
                    error(
                        ErrorCode::UnsupportedBuild,
                        "Native model settings are not ready",
                    )
                })?
            };
            source.session_id = Some(SessionId(request.operation_id.0.clone()));
            let candidate = if external {
                Some(command_thread_provider_candidate(
                    &source,
                    address.port(),
                    &std::env::current_exe().map_err(|_| unavailable())?,
                )?)
            } else {
                None
            };
            if let Some((candidate, _)) = &candidate {
                self.ensure_thread_provider(candidate)?;
            }
            let mut journal = Journal {
                operation: request.operation_id.clone(),
                source,
                summary_id: summary_id.clone(),
                summary_version: *summary_version,
                destination: destination.clone(),
                baseline,
                provider: candidate
                    .as_ref()
                    .map_or("openai", |c| c.0.provider_id())
                    .into(),
                model,
                developer_credential_ref: external.then(|| self.developer_credential_ref.clone()),
                child: None,
                creation_marker: Some(creation_marker(&native_id(&request.operation_id))),
                stage: Stage::Creating,
            };
            // This intent is durable before the only thread/start call.
            save(&self.base, &journal)?;
            result.state = OperationState::Applying;
            self.store.store(result)?;
            let mut probe = NativeDesktopProbe::new(session, journal.source.clone())?;
            probe.confirm_gateway_drained_for_local_probe();
            let permit = probe.authorize_local_manual_invocation(
                ManualAction::NewChat,
                native_id(&request.operation_id),
            )?;
            let outcome = probe.new_chat_scoped_provider(
                &permit,
                &journal.baseline,
                candidate.as_ref().map(|c| &c.0),
                &journal.model,
            )?;
            let witness = probe.verify_created_chat_model(
                &permit,
                &outcome,
                &journal.baseline,
                &journal.provider,
                &journal.model,
            )?;
            journal.child = Some(witness.settings().clone());
            journal.stage = Stage::Created;
            save(&self.base, &journal)?;
            self.finish_summary(session, &mut journal, false)
        })();
        gateway.resume_admission();
        response
    }
    fn finish_summary(
        &mut self,
        session: &mut DesktopUiSession,
        journal: &mut Journal,
        reconciling: bool,
    ) -> Result<(), SafeError> {
        let mut source = journal.source.clone();
        source.process_generation = self.snapshot.context.process_generation;
        source.target_id = self.snapshot.context.target_id.clone();
        source.renderer_generation = self.snapshot.context.renderer_generation.clone();
        let child = journal.child.clone().ok_or_else(unavailable)?;
        let selected = session.selected_local_thread().map_err(|_| unavailable())?;
        if source.thread_id.as_ref() != Some(&selected) && child.thread_id != selected {
            return Err(error(
                ErrorCode::ContextChanged,
                "Another conversation is selected; return to the source or created chat to reconcile",
            ));
        }
        let mut original = journal.source.clone();
        original.session_id = None;
        let mut content = vault(&self.base)?.get(&journal.summary_id, &original, clock()?)?;
        if content.version != journal.summary_version {
            return Err(error(
                ErrorCode::RevisionConflict,
                "Prepared context changed after creation; source and child retained",
            ));
        }
        let mut child_context = source.clone();
        child_context.thread_id = Some(child.thread_id.clone());
        let external = journal.destination.route != Route::Native;
        let developer_ref = external.then(|| {
            journal.developer_credential_ref.clone().unwrap_or_else(|| {
                CredentialRef(bridge_services::responses::MANAGED_CREDENTIAL.into())
            })
        });
        // Verify current effective child settings on recovery; never trust a stale
        // journal as proof of the current sandbox/provider.
        let settings = if reconciling {
            let mut probe = NativeDesktopProbe::new(session, child_context.clone())?;
            probe.confirm_gateway_drained_for_local_probe();
            let permit = probe.authorize_local_manual_invocation(
                ManualAction::Resume,
                OperationId(format!("verify-{}", identity(&journal.operation))),
            )?;
            probe.baseline_resume(&permit)?
        } else {
            child
        };
        let mut probe = NativeDesktopProbe::new(session, source.clone())?;
        probe.confirm_gateway_drained_for_local_probe();
        let permit = probe.authorize_local_manual_invocation(
            ManualAction::NewChat,
            native_id(&journal.operation),
        )?;
        let reply = json!({"thread":{"id":settings.thread_id},"cwd":settings.cwd,"model":settings.model,"modelProvider":settings.provider,"approvalPolicy":settings.approval_policy,"sandbox":settings.sandbox});
        let witness = probe.verify_created_chat_model(
            &permit,
            &ProbeOutcome::Completed(reply),
            &journal.baseline,
            &journal.provider,
            &journal.model,
        )?;
        if external {
            let (address, _) = self.gateway.as_ref().ok_or_else(unavailable)?;
            let (candidate, reference) = restored_command_thread_provider_candidate(
                &journal.provider,
                address.port(),
                &std::env::current_exe().map_err(|_| unavailable())?,
            )?;
            self.ensure_thread_provider(&candidate)?;
            self.issue_route(
                child_context.clone(),
                &journal.destination,
                &reference,
                developer_ref.clone().unwrap(),
            )?;
        }
        self.persist_route(
            &child_context,
            &journal.destination,
            (!external).then(|| journal.model.clone()),
            external.then(|| journal.provider.clone()),
            developer_ref,
        )?;
        self.store.inherit_usage(&journal.source, &child_context)?;
        content.source = source; // The protected original was validated above, before this scoped in-memory rebind.
        let draft = probe.authorize_local_manual_invocation(
            ManualAction::Draft,
            OperationId(format!("draft-{}", identity(&journal.operation))),
        )?;
        let outcome = if journal.stage == Stage::DraftApplying || journal.stage == Stage::Complete {
            probe.reconcile_initial_draft(&draft, &witness, &content)?
        } else {
            journal.stage = Stage::DraftApplying;
            save(&self.base, journal)?;
            probe.insert_initial_draft(&draft, &witness, &content, clock()?)?
        };
        match outcome {
            DraftOutcome::Inserted => {
                journal.stage = Stage::Complete;
                save(&self.base, journal)?;
            }
            DraftOutcome::ExistingDraftPreserved => {
                return Err(error(
                    ErrorCode::OperationIndeterminate,
                    "Created chat already has a different draft. It was preserved; copy your prepared context or review that chat",
                ));
            }
            DraftOutcome::NotReady => {
                // The editor check positively proved that no input command was
                // issued. Reconciliation may retry insertion into this child.
                journal.stage = Stage::Created;
                save(&self.base, journal)?;
                return Err(unavailable());
            }
            _ => return Err(unavailable()),
        }
        self.snapshot.selected = journal.destination.clone();
        self.snapshot.desired = journal.destination.clone();
        self.snapshot.engine_acknowledged = external;
        self.snapshot.observed_route = None;
        self.refresh_summary_snapshot(session);
        Ok(())
    }
    fn refresh_summary_snapshot(&mut self, session: &mut DesktopUiSession) {
        if let Ok((visible, _, _)) = session.visible_conversation() {
            self.routes.visible_thread = visible.thread_id.clone();
            self.snapshot.visible = visible;
        }
    }
    pub(crate) fn reconcile_summary(
        &mut self,
        operation: &OperationId,
    ) -> Result<Option<OperationResult>, String> {
        let Some(mut journal) = load(&self.base, operation)
            .map_err(|_| "Protected continuation journal unavailable")?
        else {
            return Ok(None);
        };
        let mut result = self
            .store
            .get(operation)
            .map_err(|_| "Operation read failed")?
            .ok_or("Continuation operation missing")?;
        if result.state == OperationState::Committed {
            result.context = self.snapshot.context.clone();
            result.revision = self.snapshot.revision;
            result.snapshot = Some(self.snapshot.clone());
            return Ok(Some(result));
        }
        if journal.source.installation_id != self.snapshot.context.installation_id
            || journal.source.host_id != self.snapshot.context.host_id
        {
            return Err("Continuation belongs to another installation".into());
        }
        let mut session = routes::session(self).map_err(|_| "Desktop unavailable")?;
        let response = (|| {
            let (_, gateway) = self.gateway.clone().ok_or_else(unavailable)?;
            gateway.stop_admission();
            if gateway.in_flight() != 0 {
                gateway.resume_admission();
                return Err(error(
                    ErrorCode::TurnBusy,
                    "Wait for external requests to finish",
                ));
            }
            let response = (|| {
                if journal.child.is_none() {
                    let mut source = journal.source.clone();
                    source.process_generation = self.snapshot.context.process_generation;
                    source.target_id = self.snapshot.context.target_id.clone();
                    source.renderer_generation = self.snapshot.context.renderer_generation.clone();
                    let mut probe = NativeDesktopProbe::new(&mut session, source)?;
                    let permit = probe.authorize_local_manual_invocation(
                        ManualAction::NewChat,
                        native_id(operation),
                    )?;
                    // Read the retained reply or discover the exact durable marker.
                    // Neither path issues another thread/start.
                    let outcome = match probe.reconcile(&permit)? {
                        ProbeOutcome::Unknown => {
                            if journal.creation_marker.as_deref()
                                != Some(creation_marker(&native_id(operation)).as_str())
                            {
                                return Err(unavailable());
                            }
                            match probe.find_created_chat(
                                &permit,
                                &journal.baseline,
                                &journal.provider,
                                &journal.model,
                            )? {
                                Some(settings) => {
                                    journal.child = Some(settings);
                                    journal.stage = Stage::Created;
                                    save(&self.base, &journal)?;
                                    return self.finish_summary(&mut session, &mut journal, true);
                                }
                                None => return Err(unavailable()),
                            }
                        }
                        value => value,
                    };
                    let witness = probe.verify_created_chat_model(
                        &permit,
                        &outcome,
                        &journal.baseline,
                        &journal.provider,
                        &journal.model,
                    )?;
                    journal.child = Some(witness.settings().clone());
                    journal.stage = Stage::Created;
                    save(&self.base, &journal)?;
                }
                self.finish_summary(&mut session, &mut journal, true)
            })();
            gateway.resume_admission();
            response
        })();
        self.routes.session = Some(session);
        match response {
            Ok(()) => {
                result.state = OperationState::Committed;
                result.error = None;
            }
            Err(error) => {
                result.state = OperationState::Indeterminate;
                result.error = Some(error);
            }
        }
        let mut receipt = result.clone();
        receipt.revision = self.snapshot.revision;
        receipt.snapshot = None;
        self.store
            .store(&receipt)
            .map_err(|_| "Continuation result requires reconciliation")?;
        receipt.context = self.snapshot.context.clone();
        receipt.snapshot = Some(self.snapshot.clone());
        Ok(Some(receipt))
    }
}
