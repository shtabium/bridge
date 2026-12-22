//! Same-ID provider transitions. A missing reply never authorizes another mutation or fork.
use crate::{control::Control, routes};
use bridge_codex::{
    adapter::DesktopUiSession,
    engine::{
        SessionSettings, command_thread_provider_candidate,
        restored_command_thread_provider_candidate,
    },
};
use bridge_core::{seams::OperationRepository, *};
use bridge_platform::vault::{CredentialVault, PlatformVault};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

fn uncertain(message: &str) -> SafeError {
    SafeError {
        code: ErrorCode::OperationIndeterminate,
        message: message.into(),
        retryable: false,
        recovery: vec![Recovery::ReconcileOperation],
    }
}
fn receipt_unavailable() -> SafeError {
    let mut error = uncertain(
        "Bridge could not verify the previous switch in this Codex window. Check again in the original window.",
    );
    error
        .recovery
        .extend([Recovery::ReviewConflict, Recovery::RetryRead]);
    error
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_selection_refusal_refreshes_while_a_provider_refusal_offers_a_fork() {
        let stale = native_refusal(&json!({"selectionChanged": true}));
        assert_eq!(stale.code, ErrorCode::ContextChanged);
        assert_eq!(stale.recovery, vec![Recovery::RefreshContext]);

        let busy = native_refusal(&json!({"admissionBlocked": true}));
        assert_eq!(busy.code, ErrorCode::TurnBusy);
        assert!(busy.retryable);
        assert!(!busy.recovery.contains(&Recovery::OfferFork));

        let active = native_refusal(&json!({"admissionBlocked":true,"activeTurn":true}));
        assert_eq!(active.code, ErrorCode::TurnBusy);
        assert_eq!(active.recovery, vec![Recovery::OfferFork]);
        assert!(!active.retryable);

        let unavailable = native_refusal(&json!({"notSent": true}));
        assert_eq!(unavailable.code, ErrorCode::UpstreamUnavailable);
        assert!(unavailable.retryable);
        assert_eq!(unavailable.recovery, vec![Recovery::RetryRead]);

        let incompatible = native_refusal(&json!({"reason": "Provider mismatch"}));
        assert_eq!(incompatible.code, ErrorCode::HistoryIncompatible);
        assert_eq!(incompatible.recovery, vec![Recovery::OfferFork]);
    }

    #[test]
    fn a_lost_saved_provider_prepare_without_a_native_receipt_releases_retry() {
        let root = tempfile::tempdir().unwrap();
        let mut control = Control::open(root.path().into(), false).unwrap();
        let thread = ThreadId("source".into());
        let operation = OperationId("lost-provider-change".into());
        let mut destination = control.snapshot.selected.clone();
        destination.route = Route::Byok;
        let request = MutationEnvelope {
            api_version: 1,
            operation_id: operation.clone(),
            context: control.snapshot.context.clone(),
            expected_visible_thread: Some(thread),
            expected_visible_composer: None,
            expected_revision: control.snapshot.revision,
            command: Command::RoutePrepare {
                destination,
                context_preparation: Some(ContextPreparation::Automatic),
            },
        };
        let mut result = control.store.accept(&request).unwrap();
        result.state = OperationState::Indeterminate;
        control.store.store(&result).unwrap();
        let recovered = control
            .reconcile_unjournaled_saved_switch(&operation)
            .unwrap()
            .unwrap();
        assert_eq!(recovered.state, OperationState::Failed);
        assert_eq!(
            recovered.error.unwrap().code,
            ErrorCode::OperationNotAccepted
        );
        assert_eq!(
            control.store.get(&operation).unwrap().unwrap().state,
            OperationState::Failed
        );
        assert!(
            control
                .reconcile_unjournaled_saved_switch(&operation)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn pending_switch_survives_restart_and_blocks_fork_for_only_its_source() {
        let root = tempfile::tempdir().unwrap();
        let mut control = Control::open(root.path().into(), false).unwrap();
        let mut source = control.snapshot.context.clone();
        source.thread_id = Some(ThreadId("source".into()));
        source.session_id = Some(SessionId("switch".into()));
        let destination = Destination {
            route: Route::Native,
            model: None,
            policy: None,
            provider_id: None,
            model_ref: None,
            hosted_selection: None,
            reasoning_effort: None,
            model_parameters: Default::default(),
        };
        let operation = OperationId("switch".into());
        let request = MutationEnvelope {
            api_version: 1,
            operation_id: operation.clone(),
            context: source.clone(),
            expected_visible_thread: source.thread_id.clone(),
            expected_visible_composer: None,
            expected_revision: control.snapshot.revision,
            command: Command::ReturnNative,
        };
        let mut result = control.store.accept(&request).unwrap();
        result.state = OperationState::Indeterminate;
        control.store.store(&result).unwrap();
        control
            .save_thread_switch(&ThreadSwitch {
                operation: operation.clone(),
                source: source.clone(),
                destination,
                provider: "openai".into(),
                model: "native-model".into(),
                config: json!({}),
                native_model: None,
                developer_credential_ref: None,
                baseline: None,
                started: true,
                complete: false,
            })
            .unwrap();
        drop(control);
        let mut control = Control::open(root.path().into(), false).unwrap();
        let gateway = crate::gateway::test_gateway(&control);
        control.restore_switch_barriers(&gateway).unwrap();
        let mut reattached = control.snapshot.clone();
        reattached.context.process_generation =
            reattached.context.process_generation.wrapping_add(1);
        control.snapshot = reattached;
        control.routes = routes::Routes::default();
        assert!(control.switch_pauses.contains_key(&operation));
        let fork = OperationId("fork".into());
        let error = control.guard_pending_switch(&source, &fork).unwrap_err();
        assert_eq!(error.code, ErrorCode::ConfigConflict);
        assert_eq!(error.recovery, vec![Recovery::ReviewConflict]);
        assert_eq!(
            control.pending_thread_switch(&source, &fork).unwrap(),
            Some(operation.clone())
        );
        assert!(control.guard_pending_switch(&source, &operation).is_ok());
        source.thread_id = Some(ThreadId("other".into()));
        assert!(control.guard_pending_switch(&source, &fork).is_ok());

        let lookup = OperationId("reattached-switch".into());
        control
            .store
            .accept(&MutationEnvelope {
                operation_id: lookup.clone(),
                context: {
                    let mut context = control.snapshot.context.clone();
                    context.process_generation = context.process_generation.wrapping_sub(1);
                    context
                },
                expected_revision: control.snapshot.revision,
                ..request
            })
            .unwrap();
        control
            .store
            .put_thread_switch_lookup(&lookup, &operation)
            .unwrap();
        result.state = OperationState::Failed;
        result.error = Some(refused("The engine refused the original switch."));
        control.store.store(&result).unwrap();
        let recovered = control.reconcile_thread_switch(&lookup).unwrap().unwrap();
        assert_eq!(recovered.operation_id, lookup);
        assert_eq!(recovered.state, OperationState::Failed);
        assert_eq!(recovered.error.unwrap().recovery, vec![Recovery::OfferFork]);
        assert_eq!(recovered.context, control.snapshot.context);
        let original = control
            .reconcile_thread_switch(&operation)
            .unwrap()
            .unwrap();
        assert_eq!(original.state, OperationState::Failed);
        assert_eq!(original.error.unwrap().code, ErrorCode::HistoryIncompatible);
        assert_ne!(
            control.store.get(&lookup).unwrap().unwrap().context,
            recovered.context
        );
    }
}
fn refused(message: &str) -> SafeError {
    SafeError {
        code: ErrorCode::HistoryIncompatible,
        message: message.into(),
        retryable: false,
        recovery: vec![Recovery::OfferFork],
    }
}
fn selection_changed() -> SafeError {
    SafeError {
        code: ErrorCode::ContextChanged,
        message: "The selected chat changed during switching.".into(),
        retryable: true,
        recovery: vec![Recovery::RefreshContext],
    }
}
fn admission_blocked() -> SafeError {
    SafeError {
        code: ErrorCode::TurnBusy,
        message: "The chat is busy. Stop the current turn before switching.".into(),
        retryable: true,
        recovery: vec![Recovery::RetryRead],
    }
}
fn active_turn() -> SafeError {
    SafeError {
        code: ErrorCode::TurnBusy,
        message: "A response is running. You can continue in a fork.".into(),
        retryable: false,
        recovery: vec![Recovery::OfferFork],
    }
}
fn native_refusal(status: &Value) -> SafeError {
    if status["selectionChanged"] == true {
        return selection_changed();
    }
    if status["activeTurn"] == true {
        return active_turn();
    }
    if status["admissionBlocked"] == true {
        return admission_blocked();
    }
    if status["notSent"] == true || status["readTimedOut"] == true {
        return SafeError {
            code: ErrorCode::UpstreamUnavailable,
            message:
                "Codex could not prepare the new provider. The original chat is still connected."
                    .into(),
            retryable: true,
            recovery: vec![Recovery::RetryRead],
        };
    }
    if status["capacityReached"] == true {
        return SafeError {
            code: ErrorCode::OperationConflict,
            message: "Too many previous switches are still being checked.".into(),
            retryable: true,
            recovery: vec![Recovery::RefreshContext],
        };
    }
    refused(
        status["reason"]
            .as_str()
            .unwrap_or("This chat could not change provider in place."),
    )
}
fn same_thread(a: &Context, b: &Context) -> bool {
    a.installation_id == b.installation_id && a.host_id == b.host_id && a.thread_id == b.thread_id
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ThreadSwitch {
    operation: OperationId,
    source: Context,
    destination: Destination,
    provider: String,
    model: String,
    config: Value,
    native_model: Option<String>,
    #[serde(default)]
    developer_credential_ref: Option<CredentialRef>,
    baseline: Option<Value>,
    started: bool,
    complete: bool,
}
impl Control {
    fn save_thread_switch(&mut self, switch: &ThreadSwitch) -> Result<(), SafeError> {
        self.store.put_thread_switch(
            &switch.operation,
            &serde_json::to_value(switch).map_err(|_| uncertain("Switch journal unavailable"))?,
        )
    }
    pub(crate) fn guard_pending_switch(
        &self,
        source: &Context,
        operation: &OperationId,
    ) -> Result<(), SafeError> {
        if self.pending_thread_switch(source, operation)?.is_some() {
            return Err(SafeError {
                code: ErrorCode::ConfigConflict,
                message: "A previous switch for this chat is unresolved. Check it from the Switch button first.".into(),
                retryable: false,
                recovery: vec![Recovery::ReviewConflict],
            });
        }
        Ok(())
    }
    pub(crate) fn pending_thread_switch(
        &self,
        source: &Context,
        operation: &OperationId,
    ) -> Result<Option<OperationId>, SafeError> {
        for pending in self.store.reconcile_pending()? {
            if pending.operation_id == *operation {
                continue;
            }
            if let Some(value) = self
                .store
                .metadata("thread_switch", &pending.operation_id.0)?
            {
                let switch: ThreadSwitch = serde_json::from_value(value)
                    .map_err(|_| uncertain("Switch journal unavailable"))?;
                if same_thread(&switch.source, source) {
                    return Ok(Some(switch.operation));
                }
            }
        }
        Ok(None)
    }
    /// Restore admission barriers before exposing the gateway after helper restart.
    pub(crate) fn restore_switch_barriers(
        &mut self,
        gateway: &bridge_gateway::GatewayState,
    ) -> Result<(), String> {
        for pending in self
            .store
            .reconcile_pending()
            .map_err(|_| "Switch journal unavailable")?
        {
            if let Some(value) = self
                .store
                .metadata("thread_switch", &pending.operation_id.0)
                .map_err(|_| "Switch journal unavailable")?
            {
                let switch: ThreadSwitch =
                    serde_json::from_value(value).map_err(|_| "Invalid switch journal")?;
                if switch.complete {
                    continue;
                }
                self.hold_switch(&switch, gateway)
                    .map_err(|_| "Switch admission recovery failed")?;
            }
        }
        Ok(())
    }
    fn hold_switch(
        &mut self,
        switch: &ThreadSwitch,
        gateway: &bridge_gateway::GatewayState,
    ) -> Result<(), SafeError> {
        if self.switch_pauses.contains_key(&switch.operation) {
            return Ok(());
        }
        let pause = gateway
            .pause_thread(&switch.source)
            .map_err(|_| receipt_unavailable())?;
        self.scoped_resolver
            .stage_switch(&switch.source)
            .map_err(|_| receipt_unavailable())?;
        self.switch_pauses.insert(switch.operation.clone(), pause);
        Ok(())
    }
    pub(crate) fn switch_saved_thread(
        &mut self,
        request: &MutationEnvelope,
        result: &mut OperationResult,
        session: &mut DesktopUiSession,
        source: Context,
        destination: Destination,
        context: routes::SwitchContext,
    ) -> Result<(), SafeError> {
        if destination.route == Route::Native {
            return self.switch_saved_thread_inner(
                request,
                result,
                session,
                source,
                destination,
                None,
            );
        }
        // A Bridge-bound conversation already has a stable native provider.
        // Its model/provider change is an atomic gateway rebind for future
        // admissions, so it must not depend on native resume availability or
        // an idle response. Existing admitted requests retain their binding.
        if self.snapshot.selected.route != Route::Native {
            let text = self.prepare_switch_context(session, &source, context, true)?;
            return self.switch_saved_thread_inner(
                request,
                result,
                session,
                source,
                destination,
                text,
            );
        }
        if self.snapshot.selected.route == Route::Native
            && session.saved_provider_override_rejected()
        {
            self.route_baseline(session, &source, &destination)?;
            return Err(refused(
                "This Codex version keeps the provider of a saved chat.",
            ));
        }
        let thread = source
            .thread_id
            .as_ref()
            .ok_or_else(|| refused("Select a saved chat"))?;
        let status = session
            .switch_availability(thread)
            .map_err(|_| routes::route_unavailable())?;
        if status.active {
            self.snapshot.visible.turn_active = Some(true);
            self.snapshot.visible.active_response = status.response;
            self.snapshot.visible.switch_ready = Some(false);
            return Err(active_turn());
        }
        if !status.ready
            || !session
                .reserve_context(thread, &request.operation_id)
                .map_err(|_| routes::route_unavailable())?
        {
            return Err(admission_blocked());
        }
        let outcome = (|| {
            let text = self.prepare_switch_context(session, &source, context, false)?;
            self.switch_saved_thread_inner(request, result, session, source, destination, text)
        })();
        // If a native switch started, its receipt adopted the reservation and
        // owns release through rollback or verified commit. Otherwise release here.
        let _ = session.release_context(&request.operation_id);
        outcome
    }
    fn prepare_switch_context(
        &self,
        session: &mut DesktopUiSession,
        source: &Context,
        context: routes::SwitchContext,
        allow_active: bool,
    ) -> Result<Option<String>, SafeError> {
        match context {
            routes::SwitchContext::Automatic => {
                self.prepare_local_context(session, source, allow_active, true)
            }
            routes::SwitchContext::Reviewed(review, version) => self
                .approved_context(session, source, review, version)
                .map(Some),
            routes::SwitchContext::Compatible => {
                if self
                    .prepare_local_context(session, source, allow_active, false)?
                    .is_some()
                {
                    return Err(SafeError {
                        code: ErrorCode::ContextChanged,
                        message: "Context changed during preparation. Switch again to review it."
                            .into(),
                        retryable: false,
                        recovery: vec![],
                    });
                }
                Ok(None)
            }
        }
    }
    fn switch_saved_thread_inner(
        &mut self,
        request: &MutationEnvelope,
        result: &mut OperationResult,
        session: &mut DesktopUiSession,
        mut source: Context,
        destination: Destination,
        reviewed: Option<String>,
    ) -> Result<(), SafeError> {
        let (selected, selected_provider, _) = session
            .visible_conversation()
            .map_err(|_| routes::route_unavailable())?;
        if selected.thread_id != source.thread_id {
            return Err(selection_changed());
        }
        // Once a chat is already bound to Bridge's stable thread provider, a
        // provider/model change only needs a new scoped gateway binding. Older
        // Desktop builds cannot mutate the native provider in place, but they
        // can keep using that same Bridge provider identity; creating another
        // native fork here would lose the very continuity we are preserving.
        if self.snapshot.selected.route != Route::Native && destination.route != Route::Native {
            self.validate_route_destination(&destination)?;
            if !selected_provider.starts_with("shtabium_bridge_thread_") {
                return Err(selection_changed());
            }

            let thread = source
                .thread_id
                .as_ref()
                .ok_or_else(|| refused("Select a saved chat"))?;
            let (address, _) = self
                .gateway
                .clone()
                .ok_or_else(|| refused("Local gateway is unavailable"))?;
            source.session_id = Some(SessionId(request.operation_id.0.clone()));
            if let Some(text) = reviewed {
                self.write_context_transfer(&source, &text)?;
            }
            let (candidate, reference) = restored_command_thread_provider_candidate(
                &selected_provider,
                address.port(),
                &std::env::current_exe().map_err(|_| refused("Bridge executable unavailable"))?,
            )?;
            self.ensure_thread_provider(&candidate)?;
            self.scoped_resolver
                .stage_rebind(&source)
                .map_err(|_| SafeError {
                    code: ErrorCode::ConfigConflict,
                    message: "Provider binding is busy. Retry the switch.".into(),
                    retryable: true,
                    recovery: vec![Recovery::RefreshContext],
                })?;
            if let Err(mut error) = self.issue_route(
                source.clone(),
                &destination,
                &reference,
                self.developer_credential_ref.clone(),
            ) {
                self.scoped_resolver
                    .finish_switch(&source, false)
                    .map_err(|_| uncertain("Checking the original provider binding"))?;
                if error.code == ErrorCode::OperationIndeterminate {
                    error.code = ErrorCode::UpstreamUnavailable;
                    error.message = "The provider switch was rolled back. Retry the switch.".into();
                    error.retryable = true;
                    error.recovery = vec![Recovery::RefreshContext];
                }
                return Err(error);
            }
            if let Err(error) = self.persist_route(
                &source,
                &destination,
                self.routes.native_models.get(thread).cloned(),
                Some(candidate.provider_id().to_owned()),
                Some(self.developer_credential_ref.clone()),
            ) {
                let _ = self.scoped_resolver.finish_switch(&source, false);
                return Err(error);
            }
            self.scoped_resolver
                .finish_rebind(&source)
                .map_err(|_| uncertain("Switch credentials require reconciliation"))?;
            self.routes
                .children
                .insert(thread.clone(), destination.clone());
            self.snapshot.selected = destination.clone();
            self.snapshot.desired = destination;
            self.snapshot.engine_acknowledged = true;
            self.snapshot.observed_route = None;
            result.state = OperationState::Committed;
            result.error = None;
            return Ok(());
        }
        let baseline = self.route_baseline(session, &source, &destination)?;
        if destination.route == Route::Native
            && let Some(thread) = source.thread_id.as_ref()
        {
            let status = session
                .switch_availability(thread)
                .map_err(|_| crate::routes::route_unavailable())?;
            if status.active {
                self.snapshot.visible.turn_active = Some(true);
                self.snapshot.visible.active_response = status.response;
                self.snapshot.visible.switch_ready = Some(false);
                return Err(active_turn());
            }
            if !status.ready {
                return Err(admission_blocked());
            }
        }
        if session.saved_provider_override_rejected()
            && (destination.route != Route::Native || baseline.provider != "openai")
        {
            return Err(refused(
                "This Codex version keeps the provider of a saved chat.",
            ));
        }
        let thread = source
            .thread_id
            .as_ref()
            .ok_or_else(|| refused("Select a saved chat"))?;
        let native_model = self
            .routes
            .native_models
            .get(thread)
            .cloned()
            .or_else(|| (baseline.provider == "openai").then(|| baseline.model.clone()));
        let external = destination.route != Route::Native;
        let model = if external {
            destination
                .model_ref
                .as_ref()
                .map(|m| m.model_id.clone())
                .or_else(|| {
                    destination
                        .model
                        .as_ref()
                        .and_then(|m| serde_json::to_value(m).ok()?.as_str().map(str::to_owned))
                })
                .ok_or_else(|| refused("Select a destination model"))?
        } else {
            native_model
                .clone()
                .filter(|m| !m.is_empty())
                .or_else(|| session.native_default_model().ok())
                .ok_or_else(|| refused("Codex model settings are still loading"))?
        };
        let (address, _) = self
            .gateway
            .clone()
            .ok_or_else(|| refused("Local gateway is unavailable"))?;
        source.session_id = Some(SessionId(request.operation_id.0.clone()));
        if external && let Some(text) = reviewed {
            self.write_context_transfer(&source, &text)?;
        }
        let (provider, config) = if external {
            let (candidate, _) = command_thread_provider_candidate(
                &source,
                address.port(),
                &std::env::current_exe().map_err(|_| refused("Bridge executable unavailable"))?,
            )?;
            self.ensure_thread_provider(&candidate)?;
            (
                candidate.provider_id().to_owned(),
                candidate.config().clone(),
            )
        } else {
            ("openai".into(), json!({}))
        };
        let mut switch = ThreadSwitch {
            operation: request.operation_id.clone(),
            source,
            destination,
            provider,
            model,
            config,
            native_model,
            developer_credential_ref: external.then(|| self.developer_credential_ref.clone()),
            baseline: None,
            started: false,
            complete: false,
        };
        self.save_thread_switch(&switch)?;
        result.state = OperationState::Applying;
        self.store.store(result)?;
        self.advance_thread_switch(session, &mut switch, result)
    }
    fn advance_thread_switch(
        &mut self,
        session: &mut DesktopUiSession,
        switch: &mut ThreadSwitch,
        result: &mut OperationResult,
    ) -> Result<(), SafeError> {
        let (_, gateway) = self.gateway.clone().ok_or_else(receipt_unavailable)?;
        self.hold_switch(switch, &gateway)?;
        // Return control rather than waiting under the helper mutex: request
        // finalization may need that same mutex to record its usage outcome.
        if self.switch_pauses[&switch.operation].in_flight() != 0 {
            if switch.started {
                return Err(uncertain("Checking the current request…"));
            }
            return self.apply_switch_status(
                session,
                switch,
                result,
                json!({"state":"refused","admissionBlocked":true}),
            );
        }
        let external = switch.destination.route != Route::Native;
        if !switch.started {
            if external {
                let reference = format!("bridge-local-{}", switch.provider);
                if let Err(mut error) = self.issue_route(
                    switch.source.clone(),
                    &switch.destination,
                    &reference,
                    switch.developer_credential_ref.clone().unwrap_or_else(|| {
                        CredentialRef(bridge_services::responses::MANAGED_CREDENTIAL.into())
                    }),
                ) {
                    self.scoped_resolver
                        .finish_switch(&switch.source, false)
                        .map_err(|_| uncertain("Switch credentials require reconciliation"))?;
                    let _ = PlatformVault::default().remove(&reference);
                    self.switch_pauses.remove(&switch.operation);
                    result.state = OperationState::Failed;
                    // No Desktop provider mutation has been attempted.
                    error.code = ErrorCode::UpstreamUnavailable;
                    error.recovery.clear();
                    return Err(error);
                }
                self.switch_credentials.insert(switch.operation.clone());
            }
            switch.started = true;
            self.save_thread_switch(switch)?;
            let params = json!({"threadId":switch.source.thread_id.as_ref().unwrap().0,
                "modelProvider":switch.provider,"model":switch.model,"config":switch.config});
            let status = session
                .switch_thread(&switch.operation, params)
                .map_err(|_| uncertain("Checking switch…"))?;
            return self.apply_switch_status(session, switch, result, status);
        }
        let status = session
            .switch_thread_status(&switch.operation)
            .map_err(|_| uncertain("Checking switch…"))?;
        if status.is_null() {
            return Err(receipt_unavailable());
        }
        self.apply_switch_status(session, switch, result, status)
    }
    fn apply_switch_status(
        &mut self,
        session: &mut DesktopUiSession,
        switch: &mut ThreadSwitch,
        result: &mut OperationResult,
        status: Value,
    ) -> Result<(), SafeError> {
        if let Some(value) = status.get("baseline").filter(|v| !v.is_null()) {
            SessionSettings::from_reply(value)?;
            switch.baseline = Some(value.clone());
            self.save_thread_switch(switch)?;
        }
        match status["state"].as_str() {
            Some("committed") => {
                let effective = SessionSettings::from_reply(&status["effective"])?;
                let baseline_value = switch
                    .baseline
                    .as_ref()
                    .ok_or_else(|| uncertain("Original permissions are not confirmed"))?;
                let baseline = SessionSettings::from_reply(baseline_value)?;
                if Some(&effective.thread_id) != switch.source.thread_id.as_ref()
                    || effective.provider != switch.provider
                    || effective.model != switch.model
                    || !effective.preserves_policies(&baseline)
                    || ["approvalsReviewer", "activePermissionProfile"]
                        .iter()
                        .any(|key| baseline_value[*key] != status["effective"][*key])
                {
                    return Err(uncertain(
                        "Effective provider or permissions are not confirmed",
                    ));
                }
                let external = switch.destination.route != Route::Native;
                // Reissue after a helper restart, using the existing unique native provider.
                if external && !self.switch_credentials.contains(&switch.operation) {
                    self.issue_route(
                        switch.source.clone(),
                        &switch.destination,
                        &format!("bridge-local-{}", switch.provider),
                        switch.developer_credential_ref.clone().unwrap_or_else(|| {
                            CredentialRef(bridge_services::responses::MANAGED_CREDENTIAL.into())
                        }),
                    )?;
                    self.switch_credentials.insert(switch.operation.clone());
                }
                self.persist_route(
                    &switch.source,
                    &switch.destination,
                    switch.native_model.clone(),
                    external.then(|| switch.provider.clone()),
                    switch.developer_credential_ref.clone(),
                )?;
                self.scoped_resolver
                    .finish_switch(&switch.source, true)
                    .map_err(|_| uncertain("Switch credentials require reconciliation"))?;
                // Persist completion before the renderer-only release. If the
                // renderer disappears here, restart recovery can drop the
                // local pause without repeating the provider mutation.
                switch.complete = true;
                self.save_thread_switch(switch)?;
                session
                    .finish_thread_switch(&switch.operation)
                    .map_err(|_| uncertain("Checking switch finalization…"))?;
                if self.routes.visible_thread == switch.source.thread_id {
                    self.snapshot.selected = switch.destination.clone();
                    self.snapshot.desired = switch.destination.clone();
                    self.snapshot.engine_acknowledged = external;
                    self.snapshot.observed_route = None;
                }
                self.routes
                    .children
                    .insert(effective.thread_id, switch.destination.clone());
                if let (Some(thread), Some(model)) =
                    (&switch.source.thread_id, &switch.native_model)
                {
                    self.routes
                        .native_models
                        .insert(thread.clone(), model.clone());
                }
                self.switch_pauses.remove(&switch.operation);
                self.switch_credentials.remove(&switch.operation);
                result.state = OperationState::Committed;
                result.error = None;
                Ok(())
            }
            Some("refused") => {
                self.scoped_resolver
                    .finish_switch(&switch.source, false)
                    .map_err(|_| uncertain("Original route requires reconciliation"))?;
                if switch.destination.route != Route::Native {
                    let _ = PlatformVault::default()
                        .remove(&format!("bridge-local-{}", switch.provider));
                }
                self.switch_pauses.remove(&switch.operation);
                self.switch_credentials.remove(&switch.operation);
                result.state = OperationState::Failed;
                if status["activeTurn"] == true
                    && self.snapshot.visible.thread_id == switch.source.thread_id
                {
                    self.snapshot.visible.turn_active = Some(true);
                    self.snapshot.visible.active_response =
                        status["activeResponse"].as_str().map(str::to_owned);
                    self.snapshot.visible.switch_ready = Some(false);
                }
                Err(native_refusal(&status))
            }
            Some("blocked_permissions") => {
                let mut error = uncertain(
                    "Codex refused the switch, and the restored chat permissions differ. Review the permissions, then check the original switch again.",
                );
                error.recovery.push(Recovery::ReviewConflict);
                Err(error)
            }
            _ => Err(uncertain("Checking switch… No fork has been created.")),
        }
    }
    pub(crate) fn retire_switch_receipt(&mut self, result: &OperationResult) {
        // Renderer receipts are disposable only after the helper has durably
        // recorded the outcome. Reconciliation no longer needs the renderer.
        if matches!(
            result.state,
            OperationState::Committed | OperationState::Failed | OperationState::Cancelled
        ) && let Some(session) = self.routes.session.as_mut()
        {
            session.retire_thread_switch(&result.operation_id);
        }
    }
    pub(crate) fn settle_previous_saved_switches(
        &mut self,
        source: &Context,
        operation: &OperationId,
    ) -> Result<(), SafeError> {
        for pending in self.store.reconcile_pending()? {
            if pending.operation_id == *operation {
                continue;
            }
            let Some(original) = self.store.request(&pending.operation_id)? else {
                continue;
            };
            if original.expected_visible_thread == source.thread_id
                && original.context.installation_id == source.installation_id
                && original.context.host_id == source.host_id
            {
                self.reconcile_unjournaled_saved_switch(&pending.operation_id)?;
            }
        }
        Ok(())
    }

    /// Saved route preparation is read-only until a native switch journal or
    /// a durable replacement binding is written. A lost reply before either
    /// point must not keep the panel indefinitely in Check again.
    pub(crate) fn reconcile_unjournaled_saved_switch(
        &mut self,
        operation: &OperationId,
    ) -> Result<Option<OperationResult>, SafeError> {
        let Some(mut result) = self.store.get(operation)? else {
            return Ok(None);
        };
        if matches!(
            result.state,
            OperationState::Committed | OperationState::Failed | OperationState::Cancelled
        ) {
            return Ok(None);
        }
        let Some(original) = self.store.request(operation)? else {
            return Ok(None);
        };
        let Some(thread) = original.expected_visible_thread else {
            return Ok(None);
        };
        if !matches!(&original.command, Command::RoutePrepare { destination, .. } if destination.route != Route::Native)
            && !matches!(
                &original.command,
                Command::RouteCommit {
                    context_version: Some(_),
                    ..
                }
            )
        {
            return Ok(None);
        }
        // Native switches and operation aliases are reconciled by their own
        // durable receipts first. Never retire one based on a missing reply.
        if self
            .store
            .metadata("thread_switch", &operation.0)?
            .is_some()
            || self
                .store
                .metadata("thread_switch_lookup", &operation.0)?
                .is_some()
        {
            return Ok(None);
        }
        let mut source = original.context;
        if source.installation_id != self.snapshot.context.installation_id
            || source.host_id != self.snapshot.context.host_id
        {
            return Ok(None);
        }
        source.thread_id = Some(thread.clone());
        source.session_id = Some(SessionId(operation.0.clone()));
        let key = format!(
            "{}:{}:{}",
            source.installation_id.0, source.host_id.0, thread.0
        );
        let binding = self
            .store
            .metadata("route_binding", &key)?
            .map(serde_json::from_value::<bridge_storage::MetadataRecord>)
            .transpose()
            .map_err(|_| uncertain("Saved route binding is unreadable"))?;
        if let Some(bridge_storage::MetadataRecord::RouteBinding {
            context,
            destination,
            ..
        }) = binding
            && context.session_id == source.session_id
        {
            if !self
                .scoped_resolver
                .rebind_is_committed(&context)
                .map_err(|_| uncertain("Checking the saved provider binding"))?
            {
                self.scoped_resolver
                    .finish_rebind(&context)
                    .map_err(|_| uncertain("Checking the saved provider binding"))?;
            }
            self.routes
                .children
                .insert(thread.clone(), destination.clone());
            if self.snapshot.visible.thread_id.as_ref() == Some(&thread) {
                self.snapshot.selected = destination.clone();
                self.snapshot.desired = destination;
                self.snapshot.engine_acknowledged = true;
                self.snapshot.observed_route = None;
            }
            result.state = OperationState::Committed;
            result.error = None;
        } else {
            self.scoped_resolver
                .finish_switch(&source, false)
                .map_err(|_| uncertain("Checking the original provider binding"))?;
            if let Some(session) = self.routes.session.as_mut() {
                let _ = session.release_context(operation);
            }
            result.state = OperationState::Failed;
            result.error = Some(SafeError {
                code: ErrorCode::OperationNotAccepted,
                message: "Bridge did not commit this provider switch. Choose the provider again."
                    .into(),
                retryable: true,
                recovery: vec![Recovery::RefreshContext],
            });
        }
        self.store.store(&result)?;
        result.context = self.snapshot.context.clone();
        result.revision = self.snapshot.revision;
        result.snapshot = Some(self.snapshot.clone());
        Ok(Some(result))
    }
    pub(crate) fn reconcile_thread_switch(
        &mut self,
        operation: &OperationId,
    ) -> Result<Option<OperationResult>, String> {
        if let Some(original) = self
            .store
            .metadata("thread_switch_lookup", &operation.0)
            .map_err(|_| "Switch lookup unavailable")?
        {
            let original: OperationId =
                serde_json::from_value(original).map_err(|_| "Invalid switch lookup")?;
            let mut lookup = self
                .store
                .get(operation)
                .map_err(|_| "Switch lookup unavailable")?
                .ok_or("Switch lookup missing")?;
            let prior = match self.reconcile_original_thread_switch(&original)? {
                Some(result) => result,
                None => self
                    .reconcile_fork_creation(&original)?
                    .ok_or("Original continuation not found")?,
            };
            if !matches!(
                lookup.state,
                OperationState::Committed | OperationState::Failed | OperationState::Cancelled
            ) {
                // The earlier operation may have targeted a different route.
                // Refresh the view without claiming the new request ran.
                lookup.state = if prior.state == OperationState::Committed {
                    OperationState::Cancelled
                } else {
                    prior.state
                };
                lookup.error = prior.error;
                self.store
                    .store(&lookup)
                    .map_err(|_| "Switch lookup unavailable")?;
            }
            // The lookup's journal remains bound to the context that accepted
            // it. Refresh only the returned view for the requesting window.
            lookup.context = prior.context;
            lookup.revision = prior.revision;
            lookup.snapshot = prior.snapshot;
            return Ok(Some(lookup));
        }
        self.reconcile_original_thread_switch(operation)
    }
    fn reconcile_original_thread_switch(
        &mut self,
        operation: &OperationId,
    ) -> Result<Option<OperationResult>, String> {
        let Some(value) = self
            .store
            .metadata("thread_switch", &operation.0)
            .map_err(|_| "Switch journal unavailable")?
        else {
            return Ok(None);
        };
        let mut switch: ThreadSwitch =
            serde_json::from_value(value).map_err(|_| "Invalid switch journal")?;
        if switch.operation != *operation
            || switch.source.installation_id != self.snapshot.context.installation_id
            || switch.source.host_id != self.snapshot.context.host_id
        {
            return Err("Switch belongs to another installation".into());
        }
        let mut result = self
            .store
            .get(operation)
            .map_err(|_| "Switch result unavailable")?
            .ok_or("Switch result missing")?;
        if switch.complete
            && !matches!(
                result.state,
                OperationState::Committed | OperationState::Failed | OperationState::Cancelled
            )
        {
            let mut session = routes::session(self).map_err(|_| "Desktop unavailable")?;
            let status = session
                .switch_thread_status(operation)
                .map_err(|_| "Switch finalization unavailable")?;
            if !status.is_null() {
                session
                    .finish_thread_switch(operation)
                    .map_err(|_| "Switch finalization unavailable")?;
            }
            self.routes.session = Some(session);
            self.scoped_resolver
                .finish_switch(&switch.source, true)
                .map_err(|_| "Switch credentials require reconciliation")?;
            self.switch_pauses.remove(operation);
            self.switch_credentials.remove(operation);
            if let Some(thread) = &switch.source.thread_id {
                self.routes
                    .children
                    .insert(thread.clone(), switch.destination.clone());
                if let Some(model) = &switch.native_model {
                    self.routes
                        .native_models
                        .insert(thread.clone(), model.clone());
                }
            }
            self.refresh_route_selection();
            result.state = OperationState::Committed;
            result.error = None;
            self.store
                .store(&result)
                .map_err(|_| "Switch result unavailable")?;
        }
        if !matches!(
            result.state,
            OperationState::Committed | OperationState::Failed | OperationState::Cancelled
        ) {
            let mut session = routes::session(self).map_err(|_| "Desktop unavailable")?;
            let outcome = self.advance_thread_switch(&mut session, &mut switch, &mut result);
            self.routes.session = Some(session);
            match outcome {
                Ok(()) => {
                    result.state = OperationState::Committed;
                    result.error = None;
                }
                Err(error) => {
                    if result.state != OperationState::Failed {
                        result.state = OperationState::Indeterminate;
                    }
                    result.error = Some(error);
                }
            }
            self.store
                .store(&result)
                .map_err(|_| "Switch result unavailable")?;
        }
        if matches!(
            result.state,
            OperationState::Failed | OperationState::Cancelled
        ) {
            // A terminal failed/cancelled switch never owns a committed route.
            // Release its admission pause and make restart recovery skip the
            // obsolete journal. Indeterminate operations remain blocked until
            // an explicit reconciliation establishes their outcome.
            self.switch_pauses.remove(operation);
            self.switch_credentials.remove(operation);
            if !switch.complete {
                switch.complete = true;
                self.store
                    .put_thread_switch(
                        &switch.operation,
                        &serde_json::to_value(&switch).map_err(|_| "Switch journal unavailable")?,
                    )
                    .map_err(|_| "Switch journal unavailable")?;
            }
        }
        self.retire_switch_receipt(&result);
        result.context = self.snapshot.context.clone();
        result.revision = self.snapshot.revision;
        result.snapshot = Some(self.snapshot.clone());
        Ok(Some(result))
    }
}
