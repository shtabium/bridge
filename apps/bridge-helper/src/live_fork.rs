//! Durable saved-chat fork creation and no-replay recovery.
use crate::{control::Control, routes};
use bridge_codex::{
    adapter::DesktopUiSession,
    engine::{
        ManualAction, NativeDesktopProbe, ProbeOutcome, SessionSettings,
        restored_command_thread_provider_candidate,
    },
};
use bridge_core::{seams::OperationRepository, *};
use serde::{Deserialize, Serialize};

fn uncertain(message: &str) -> SafeError {
    SafeError {
        code: ErrorCode::OperationIndeterminate,
        message: message.into(),
        retryable: false,
        recovery: vec![Recovery::ReconcileOperation],
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ForkCreation {
    operation: OperationId,
    source: Context,
    baseline: SessionSettings,
    destination: Destination,
    cleanup: ForkCleanup,
    #[serde(default)]
    pub(crate) stop_response: Option<String>,
    provider: String,
    model: String,
    #[serde(default)]
    developer_credential_ref: Option<CredentialRef>,
    #[serde(default)]
    pub(crate) context_transfer: bool,
    pub(crate) child: Option<SessionSettings>,
    pub(crate) routed: bool,
    pub(crate) cleanup_started: bool,
    pub(crate) complete: bool,
}
impl ForkCreation {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        operation: OperationId,
        source: Context,
        baseline: SessionSettings,
        destination: Destination,
        cleanup: ForkCleanup,
        provider: String,
        model: String,
        developer_credential_ref: Option<CredentialRef>,
    ) -> Self {
        Self {
            operation,
            source,
            baseline,
            destination,
            cleanup,
            stop_response: None,
            provider,
            model,
            developer_credential_ref,
            context_transfer: false,
            child: None,
            routed: false,
            cleanup_started: false,
            complete: false,
        }
    }
}
impl Control {
    pub(crate) fn pending_fork_for(
        &self,
        source: &Context,
        operation: &OperationId,
    ) -> Result<Option<OperationId>, SafeError> {
        for pending in self.store.reconcile_pending()? {
            if pending.operation_id == *operation {
                continue;
            }
            let Some(value) = self
                .store
                .metadata("fork_creation", &pending.operation_id.0)?
            else {
                continue;
            };
            let fork: ForkCreation = serde_json::from_value(value)
                .map_err(|_| uncertain("Original fork journal unavailable"))?;
            if fork.source.installation_id == source.installation_id
                && fork.source.host_id == source.host_id
                && fork.source.thread_id == source.thread_id
            {
                return Ok(Some(pending.operation_id));
            }
        }
        Ok(None)
    }
    pub(crate) fn save_fork_creation(&mut self, creation: &ForkCreation) -> Result<(), SafeError> {
        self.store.put_fork_creation(
            &creation.operation,
            &serde_json::to_value(creation).map_err(|_| uncertain("Invalid fork journal"))?,
        )
    }
    pub(crate) fn reconcile_fork_creation(
        &mut self,
        operation: &OperationId,
    ) -> Result<Option<OperationResult>, String> {
        let Some(value) = self
            .store
            .metadata("fork_creation", &operation.0)
            .map_err(|_| "Fork journal unavailable")?
        else {
            return Ok(None);
        };
        let mut creation: ForkCreation =
            serde_json::from_value(value).map_err(|_| "Invalid fork journal")?;
        if creation.operation != *operation
            || creation.source.installation_id != self.snapshot.context.installation_id
            || creation.source.host_id != self.snapshot.context.host_id
            || (creation.source.process_generation == self.snapshot.context.process_generation
                && creation.source.target_id != self.snapshot.context.target_id)
        {
            return Err("Fork operation belongs to another installation".into());
        }
        let mut result = self
            .store
            .get(operation)
            .map_err(|_| "Fork operation unavailable")?
            .ok_or("Fork operation missing")?;
        if matches!(
            result.state,
            OperationState::Committed | OperationState::Failed | OperationState::Cancelled
        ) {
            return Ok(Some(self.current_result(result)));
        }
        if creation.complete {
            let mut receipt = result.clone();
            receipt.revision = self.snapshot.revision;
            receipt.snapshot = None;
            receipt.state = OperationState::Committed;
            receipt.error = None;
            self.store
                .store(&receipt)
                .map_err(|_| "Fork result unavailable")?;
            return Ok(Some(self.current_result(receipt)));
        }
        if creation.cleanup_started && !creation.complete {
            // Cleanup is a separate native mutation. Read its retained outcome;
            // never repeat archive/delete because the child creation was found.
            if let Some(result) = self
                .reconcile_fork_cleanup(operation)
                .map_err(|_| "Fork cleanup requires reconciliation")?
            {
                return Ok(Some(self.current_result(result)));
            }
            return Ok(Some(self.current_result(result)));
        }
        let mut session = routes::session(self).map_err(|_| "Desktop unavailable")?;
        // A receipt read must never interrupt the source, including a newer response.
        let outcome = self.finish_recovered_fork(&mut session, &mut creation);
        self.routes.session = Some(session);
        match outcome {
            Ok(()) => {
                result.state = OperationState::Committed;
                result.error = None;
            }
            Err(error) => {
                result.state =
                    if error.code == ErrorCode::CodexForkFailed && creation.child.is_none() {
                        OperationState::Failed
                    } else {
                        OperationState::Indeterminate
                    };
                result.error = Some(error);
            }
        }
        let mut receipt = result.clone();
        receipt.state = result.state;
        receipt.error = result.error.clone();
        receipt.revision = self.snapshot.revision;
        receipt.snapshot = None;
        self.store
            .store(&receipt)
            .map_err(|_| "Fork result requires reconciliation")?;
        Ok(Some(self.current_result(receipt)))
    }
    fn current_result(&self, mut result: OperationResult) -> OperationResult {
        result.context = self.snapshot.context.clone();
        result.revision = self.snapshot.revision;
        result.snapshot = Some(self.snapshot.clone());
        result
    }
    fn finish_recovered_fork(
        &mut self,
        session: &mut DesktopUiSession,
        creation: &mut ForkCreation,
    ) -> Result<(), SafeError> {
        let mut source = creation.source.clone();
        source.process_generation = self.snapshot.context.process_generation;
        source.target_id = self.snapshot.context.target_id.clone();
        source.renderer_generation = self.snapshot.context.renderer_generation.clone();
        // Creation belongs to the captured source and renderer, not whichever
        // chat native navigation happens to show while its reply settles.
        // Reconcile its retained identity before navigating to the child.
        if creation.child.is_none() {
            let mut probe = NativeDesktopProbe::new(session, source.clone())?;
            let permit = probe.authorize_local_manual_invocation(
                ManualAction::Fork,
                creation.operation.clone(),
            )?;
            let child = match probe.reconcile(&permit)? {
                ProbeOutcome::Completed(reply) => SessionSettings::from_reply(&reply)?,
                ProbeOutcome::Unknown => probe
                    .find_created_fork(
                        &permit,
                        &creation.baseline,
                        &creation.provider,
                        &creation.model,
                    )?
                    .ok_or_else(|| {
                        uncertain("Created fork has not been found; creation was not repeated")
                    })?,
                ProbeOutcome::NotSent | ProbeOutcome::Rejected => {
                    return Err(SafeError {
                        code: ErrorCode::CodexForkFailed,
                        message: "Codex did not create the fork. You can try switching again."
                            .into(),
                        retryable: true,
                        recovery: vec![Recovery::OfferFork],
                    });
                }
            };
            if child.thread_id == creation.baseline.thread_id
                || !child.preserves_fork_context(&creation.baseline)
                || child.provider != creation.provider
                || child.model != creation.model
            {
                return Err(uncertain("Recovered fork policies or destination changed"));
            }
            creation.child = Some(child);
            self.save_fork_creation(creation)?;
        }
        let child = creation.child.as_ref().unwrap().clone();
        let mut child_context = source.clone();
        child_context.thread_id = Some(child.thread_id.clone());
        let external = creation.destination.route != Route::Native;
        let developer_ref = external.then(|| {
            creation
                .developer_credential_ref
                .clone()
                .unwrap_or_else(|| {
                    CredentialRef(bridge_services::responses::MANAGED_CREDENTIAL.into())
                })
        });
        if external {
            if creation.context_transfer {
                self.copy_context_transfer(&source, &child_context)?;
            }
            let address = self
                .gateway
                .as_ref()
                .ok_or_else(|| uncertain("Gateway unavailable"))?
                .0;
            let (candidate, reference) = restored_command_thread_provider_candidate(
                &creation.provider,
                address.port(),
                &std::env::current_exe().map_err(|_| uncertain("Executable unavailable"))?,
            )?;
            self.ensure_thread_provider(&candidate)?;
            self.issue_route(
                child_context.clone(),
                &creation.destination,
                &reference,
                developer_ref.clone().unwrap(),
            )?;
        }
        self.persist_route(
            &child_context,
            &creation.destination,
            (!external).then(|| creation.model.clone()),
            external.then(|| creation.provider.clone()),
            developer_ref,
        )?;
        self.store.inherit_usage(&source, &child_context)?;
        self.routes
            .children
            .insert(child.thread_id.clone(), creation.destination.clone());
        creation.routed = true;
        self.save_fork_creation(creation)?;
        session
            .navigate_local_thread(&child.thread_id)
            .map_err(|_| uncertain("Fork recovered; navigation needs reconciliation"))?;
        if session.selected_local_thread().ok().as_ref() != Some(&child.thread_id) {
            return Err(uncertain("Fork recovered; selected chat unconfirmed"));
        }
        if creation.cleanup != ForkCleanup::Keep {
            self.store.put_record(
                &creation.operation.0,
                &bridge_storage::MetadataRecord::ForkCleanup {
                    source: source.clone(),
                    destination: child_context.clone(),
                    cleanup: creation.cleanup,
                },
            )?;
            creation.cleanup_started = true;
            self.save_fork_creation(creation)?;
            let mut probe = NativeDesktopProbe::new(session, source)?;
            let operation = OperationId(format!("{}-cleanup", creation.operation.0));
            match creation.cleanup {
                ForkCleanup::Archive => probe.archive_source_after_fork(&child, &operation)?,
                ForkCleanup::Delete => probe.delete_source_after_fork(&child, &operation)?,
                ForkCleanup::Keep => (),
            }
        }
        creation.complete = true;
        self.save_fork_creation(creation)?;
        self.refresh_route_selection();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn completed_creation_survives_restart_and_rebases_receipt_without_replaying_cleanup() {
        let root = tempfile::tempdir().unwrap();
        let mut control = Control::open(root.path().into(), false).unwrap();
        let operation = OperationId("durable-fork".into());
        let request = MutationEnvelope {
            api_version: 1,
            operation_id: operation.clone(),
            context: control.snapshot.context.clone(),
            expected_visible_thread: None,
            expected_visible_composer: None,
            expected_revision: control.snapshot.revision,
            command: Command::ForkCommit {
                prepared_operation_id: OperationId("prepared".into()),
                context_version: None,
            },
        };
        let mut result = control.store.accept(&request).unwrap();
        result.state = OperationState::Applying;
        control.store.store(&result).unwrap();
        let mut source = request.context.clone();
        source.thread_id = Some(ThreadId("source".into()));
        let baseline = SessionSettings {
            thread_id: ThreadId("source".into()),
            cwd: "C:\\work".into(),
            model: "native".into(),
            provider: "openai".into(),
            approval_policy: json!("on-request"),
            sandbox: json!({"type":"readOnly"}),
            native_fork: false,
        };
        let mut creation = ForkCreation::new(
            operation.clone(),
            source,
            baseline,
            Destination {
                hosted_selection: None,
                route: Route::Native,
                model: None,
                policy: None,
                provider_id: None,
                model_ref: None,
                model_parameters: Default::default(),
                reasoning_effort: None,
            },
            ForkCleanup::Archive,
            "openai".into(),
            "native".into(),
            None,
        );
        creation.child = Some(SessionSettings {
            thread_id: ThreadId("child".into()),
            ..creation.baseline.clone()
        });
        creation.routed = true;
        creation.cleanup_started = true;
        creation.complete = true;
        control.save_fork_creation(&creation).unwrap();
        drop(control);
        let mut control = Control::open(root.path().into(), false).unwrap();
        control.snapshot.context.process_generation += 1;
        assert_eq!(
            control
                .pending_fork_for(&creation.source, &OperationId("next-switch".into()))
                .unwrap(),
            Some(operation.clone())
        );
        let result = control
            .reconcile_fork_creation(&operation)
            .unwrap()
            .unwrap();
        assert_eq!(result.state, OperationState::Committed);
        assert_eq!(result.operation_id, operation);
        assert_eq!(result.context, control.snapshot.context);
        assert!(
            control
                .pending_fork_for(&creation.source, &OperationId("next-switch".into()))
                .unwrap()
                .is_none()
        );
        assert!(control.routes.session.is_none()); // No Desktop RPC was needed.
        let mut foreign = creation;
        foreign.source.installation_id = InstallationId("other-installation".into());
        control.save_fork_creation(&foreign).unwrap();
        assert!(control.reconcile_fork_creation(&operation).is_err());
    }
}
