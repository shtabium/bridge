//! Durable continuation logic. Engine adapters never send a coding turn through this interface.
use crate::{seams::*, *};
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    SameThread,
    Fork,
    NewChat { summary_id: SummaryId },
    ReturnNative,
}
#[derive(Debug, Clone)]
pub struct KnownBoundary {
    pub known: bool,
    pub state: Boundary,
}
#[derive(Debug, Clone)]
pub struct Applied {
    pub context: Context,
    pub destination: Destination,
    pub policies_preserved: bool,
    pub history_preserved: bool,
    pub draft_inserted: bool,
}
#[derive(Debug, Clone)]
pub enum ApplyOutcome {
    Applied(Box<Applied>),
    Failed(SafeError),
    Indeterminate,
}
/// A negative reconciliation result must prove no side effect; absence of a reply is Unknown.
#[derive(Debug, Clone)]
pub enum Reconciliation {
    Applied(Box<Applied>),
    NotApplied,
    Unknown,
}
pub trait ContinuationEngine {
    fn capabilities(&self, context: &Context) -> Capabilities;
    fn boundary(&mut self, context: &Context) -> Result<KnownBoundary, SafeError>;
    fn apply(
        &mut self,
        action: &Action,
        operation: &OperationId,
        source: &Context,
        destination: &Destination,
    ) -> ApplyOutcome;
    fn reconcile(
        &mut self,
        action: &Action,
        operation: &OperationId,
        source: &Context,
        destination: &Destination,
    ) -> Result<Reconciliation, SafeError>;
}
fn error(code: ErrorCode, message: &str, recovery: Vec<Recovery>) -> SafeError {
    SafeError {
        code,
        message: message.into(),
        retryable: false,
        recovery,
    }
}
fn validate(request: &MutationEnvelope, snapshot: &Snapshot) -> Result<(), SafeError> {
    validate_request(
        &serde_json::to_vec(request)
            .map_err(|_| error(ErrorCode::InvalidRequest, "Invalid request", vec![]))?,
        &snapshot.context,
        snapshot.revision,
    )
    .map(|_| ())
    .map_err(|code| {
        error(
            code,
            "Conversation context or revision changed",
            vec![Recovery::RefreshContext],
        )
    })
}
fn capability(action: &Action, c: &Capabilities) -> bool {
    c.verified_build
        && match action {
            Action::SameThread | Action::ReturnNative => c.same_thread,
            Action::Fork => c.fork,
            Action::NewChat { .. } => c.new_chat && c.draft_insert,
        }
}
fn unsupported(action: &Action) -> SafeError {
    error(
        ErrorCode::UnsupportedBuild,
        "This Desktop capability has no live verification for the current build",
        match action {
            Action::SameThread => vec![Recovery::OfferFork, Recovery::OfferSummary],
            Action::Fork => vec![Recovery::OfferSummary],
            _ => vec![Recovery::ReturnNative],
        },
    )
}
fn is_pending_mutation(state: &OperationState) -> bool {
    matches!(
        state,
        OperationState::Applying | OperationState::Verifying | OperationState::Indeterminate
    )
}
/// Prepare is read-only apart from persisting Bridge-owned intent. It never calls apply.
pub fn prepare<R: OperationRepository + BindingRepository>(
    repository: &mut R,
    engine: &impl ContinuationEngine,
    request: &MutationEnvelope,
    current: &Snapshot,
) -> Result<OperationResult, SafeError> {
    if OperationRepository::get(repository, &request.operation_id)?.is_some() {
        return repository.accept(request);
    }
    validate(request, current)?;
    let (action, destination) = match &request.command {
        Command::RoutePrepare { destination, .. } => (Action::SameThread, destination),
        Command::ForkPrepare { destination, .. } => (Action::Fork, destination),
        _ => {
            return Err(error(
                ErrorCode::InvalidRequest,
                "Expected a prepare command",
                vec![],
            ));
        }
    };
    let mut outcome = repository.accept(request)?;
    if !capability(&action, &engine.capabilities(&current.context)) {
        outcome.state = OperationState::Failed;
        outcome.error = Some(unsupported(&action));
        repository.store(&outcome)?;
        return Ok(outcome);
    }
    outcome.preview = Some(Preview {
        source: current.context.clone(),
        destination: destination.clone(),
        content_transfer: destination.route != current.selected.route,
        restart_required: false,
        summary_id: None,
        missing_history: vec![],
        expires_at: None,
    });
    repository.store(&outcome)?;
    Ok(outcome)
}
fn plan<R: OperationRepository>(
    repository: &R,
    request: &MutationEnvelope,
    current: &Snapshot,
) -> Result<(Action, Preview), SafeError> {
    match &request.command {
        Command::RouteCommit {
            prepared_operation_id,
            ..
        }
        | Command::ForkCommit {
            prepared_operation_id,
            ..
        } => {
            let original = repository.request(prepared_operation_id)?.ok_or_else(|| {
                error(
                    ErrorCode::InvalidRequest,
                    "Exact prepared intent unavailable",
                    vec![],
                )
            })?;
            let expected_kind = matches!(
                (&request.command, &original.command),
                (Command::RouteCommit { .. }, Command::RoutePrepare { .. })
                    | (Command::ForkCommit { .. }, Command::ForkPrepare { .. })
            );
            if !expected_kind
                || original.context != current.context
                || original.expected_revision != current.revision
            {
                return Err(error(
                    ErrorCode::ContextChanged,
                    "Prepared transition kind or source changed",
                    vec![Recovery::RefreshContext],
                ));
            }
            let prepared = repository.get(prepared_operation_id)?.ok_or_else(|| {
                error(
                    ErrorCode::InvalidRequest,
                    "Prepared operation missing",
                    vec![],
                )
            })?;
            if prepared.state != OperationState::Preparing
                || prepared.context != current.context
                || prepared.revision != current.revision
            {
                return Err(error(
                    ErrorCode::ContextChanged,
                    "Prepared operation is stale",
                    vec![Recovery::RefreshContext],
                ));
            }
            let preview = prepared.preview.ok_or_else(|| {
                error(
                    ErrorCode::InvalidRequest,
                    "Missing prepared preview",
                    vec![],
                )
            })?;
            let intent_destination = match &original.command {
                Command::RoutePrepare { destination, .. }
                | Command::ForkPrepare { destination, .. } => destination,
                _ => unreachable!(),
            };
            if &preview.destination != intent_destination || preview.source != original.context {
                return Err(error(
                    ErrorCode::OperationConflict,
                    "Prepared preview changed immutable intent",
                    vec![],
                ));
            }
            Ok((
                if matches!(request.command, Command::RouteCommit { .. }) {
                    Action::SameThread
                } else {
                    Action::Fork
                },
                preview,
            ))
        }
        Command::NewChatCommit {
            summary_id,
            destination,
            ..
        } => Ok((
            Action::NewChat {
                summary_id: summary_id.clone(),
            },
            Preview {
                source: current.context.clone(),
                destination: destination.clone(),
                content_transfer: true,
                restart_required: false,
                summary_id: Some(summary_id.clone()),
                missing_history: vec![],
                expires_at: None,
            },
        )),
        Command::ReturnNative => Ok((
            Action::ReturnNative,
            Preview {
                source: current.context.clone(),
                destination: Destination {
                    hosted_selection: None,
                    model_parameters: Default::default(),
                    reasoning_effort: None,
                    route: Route::Native,
                    model: None,
                    policy: None,
                    provider_id: None,
                    model_ref: None,
                },
                content_transfer: false,
                restart_required: false,
                summary_id: None,
                missing_history: vec![],
                expires_at: None,
            },
        )),
        _ => Err(error(
            ErrorCode::InvalidRequest,
            "Expected a continuation commit",
            vec![],
        )),
    }
}
fn same_thread_scope(a: &Context, b: &Context) -> bool {
    a.installation_id == b.installation_id && a.host_id == b.host_id && a.thread_id == b.thread_id
}
/// Caller holds a privileged per-thread writer lock across this operation and supplies all
/// durable pending records for the stable thread scope, including older generations/sessions.
/// Unresolved prior effects block every new transition, even after a renderer restart.
pub fn commit<R: OperationRepository + BindingRepository>(
    repository: &mut R,
    engine: &mut impl ContinuationEngine,
    request: &MutationEnvelope,
    current: &Snapshot,
    pending: &[OperationResult],
) -> Result<OperationResult, SafeError> {
    if let Some(existing) = OperationRepository::get(repository, &request.operation_id)? {
        let recorded = repository.accept(request)?;
        if existing.state != OperationState::WaitingForBoundary {
            return Ok(recorded);
        }
    }
    validate(request, current)?;
    if pending.iter().any(|op| {
        same_thread_scope(&op.context, &current.context)
            && op.operation_id != request.operation_id
            && is_pending_mutation(&op.state)
    }) {
        return Err(error(
            ErrorCode::OperationIndeterminate,
            "A previous transition must be reconciled first",
            vec![Recovery::ReconcileOperation],
        ));
    }
    let (action, preview) = plan(repository, request, current)?;
    let mut outcome = repository.accept(request)?;
    outcome.preview = Some(preview.clone());
    if !capability(&action, &engine.capabilities(&current.context)) {
        outcome.state = OperationState::Failed;
        outcome.error = Some(unsupported(&action));
        repository.store(&outcome)?;
        return Ok(outcome);
    }
    if action != Action::Fork {
        let boundary = engine.boundary(&current.context)?;
        if !boundary.known || !boundary.state.is_idle() {
            outcome.state = OperationState::WaitingForBoundary;
            outcome.error = Some(error(
                ErrorCode::TurnBusy,
                "Waiting for a confirmed idle boundary",
                vec![Recovery::WaitForBoundary],
            ));
            repository.store(&outcome)?;
            return Ok(outcome);
        }
    }
    outcome.state = OperationState::Applying;
    outcome.error = None;
    repository.store(&outcome)?;
    match engine.apply(
        &action,
        &request.operation_id,
        &current.context,
        &preview.destination,
    ) {
        ApplyOutcome::Applied(applied) => finish(repository, &action, current, outcome, *applied),
        ApplyOutcome::Failed(failure) => {
            outcome.state = OperationState::Failed;
            outcome.error = Some(failure);
            repository.store(&outcome)?;
            Ok(outcome)
        }
        ApplyOutcome::Indeterminate => mark_unknown(repository, outcome),
    }
}
fn mark_unknown<R: OperationRepository>(
    repository: &mut R,
    mut outcome: OperationResult,
) -> Result<OperationResult, SafeError> {
    outcome.state = OperationState::Indeterminate;
    outcome.error = Some(error(
        ErrorCode::OperationIndeterminate,
        "Transition outcome is unknown; no automatic retry or send",
        vec![Recovery::ReconcileOperation],
    ));
    repository.store(&outcome)?;
    Ok(outcome)
}
fn finish<R: OperationRepository + BindingRepository>(
    repository: &mut R,
    action: &Action,
    current: &Snapshot,
    mut outcome: OperationResult,
    applied: Applied,
) -> Result<OperationResult, SafeError> {
    let child = matches!(action, Action::Fork | Action::NewChat { .. });
    let identity_ok = applied.context.installation_id == current.context.installation_id
        && applied.context.host_id == current.context.host_id
        && applied.context.process_generation == current.context.process_generation
        && applied.context.thread_id.is_some()
        && if child {
            applied.context.thread_id != current.context.thread_id
        } else {
            applied.context == current.context
        };
    let requested = &outcome
        .preview
        .as_ref()
        .ok_or_else(|| error(ErrorCode::InvalidRequest, "Missing intent", vec![]))?
        .destination;
    if !identity_ok
        || !applied.policies_preserved
        || &applied.destination != requested
        || (!matches!(action, Action::NewChat { .. }) && !applied.history_preserved)
        || (matches!(action, Action::NewChat { .. }) && !applied.draft_inserted)
    {
        return mark_unknown(repository, outcome);
    }
    outcome.state = OperationState::Verifying;
    repository.store(&outcome)?;
    let expected = if child {
        0
    } else {
        repository
            .request(&outcome.operation_id)?
            .ok_or_else(|| {
                error(
                    ErrorCode::InvalidRequest,
                    "Original intent unavailable",
                    vec![],
                )
            })?
            .expected_revision
    };
    let mut snapshot = current.clone();
    snapshot.context = applied.context.clone();
    snapshot.revision = expected
        .checked_add(1)
        .ok_or_else(|| error(ErrorCode::RevisionConflict, "Revision exhausted", vec![]))?;
    snapshot.desired = applied.destination.clone();
    snapshot.selected = applied.destination;
    snapshot.engine_acknowledged = true;
    snapshot.observed_route = None;
    snapshot.actual_channel = None;
    snapshot.boundary = Boundary::default();
    if let Some(existing) = BindingRepository::get(repository, &snapshot.context)? {
        if existing != snapshot
            && repository
                .compare_and_set(&snapshot.context, expected, &snapshot)
                .is_err()
        {
            return mark_unknown(repository, outcome);
        }
    } else if repository
        .compare_and_set(&snapshot.context, expected, &snapshot)
        .is_err()
    {
        return mark_unknown(repository, outcome);
    }
    outcome.revision = if child {
        current.revision
    } else {
        snapshot.revision
    };
    outcome.snapshot = Some(snapshot);
    outcome.state = OperationState::Committed;
    outcome.error = None;
    repository.store(&outcome)?;
    Ok(outcome)
}
/// Reconciliation never calls apply and never sends a coding turn.
pub fn reconcile<R: OperationRepository + BindingRepository>(
    repository: &mut R,
    engine: &mut impl ContinuationEngine,
    request: &MutationEnvelope,
    current: &Snapshot,
) -> Result<OperationResult, SafeError> {
    let outcome = OperationRepository::get(repository, &request.operation_id)?
        .ok_or_else(|| error(ErrorCode::InvalidRequest, "Operation missing", vec![]))?;
    repository.accept(request)?;
    if !is_pending_mutation(&outcome.state) {
        return Ok(outcome);
    }
    if outcome.context != current.context {
        return Err(error(
            ErrorCode::ContextChanged,
            "Original generation must be reconciled explicitly",
            vec![Recovery::ReconcileOperation],
        ));
    }
    let (action, preview) = plan_for_reconcile(repository, request, &outcome, current)?;
    match engine.reconcile(
        &action,
        &request.operation_id,
        &outcome.context,
        &preview.destination,
    )? {
        Reconciliation::Applied(applied) => finish(repository, &action, current, outcome, *applied),
        Reconciliation::NotApplied => {
            let mut outcome = outcome;
            outcome.state = OperationState::Failed;
            outcome.error = Some(error(
                ErrorCode::UpstreamUnavailable,
                "Confirmed transition did not apply",
                vec![],
            ));
            repository.store(&outcome)?;
            Ok(outcome)
        }
        Reconciliation::Unknown => mark_unknown(repository, outcome),
    }
}
fn plan_for_reconcile<R: OperationRepository>(
    repository: &R,
    request: &MutationEnvelope,
    outcome: &OperationResult,
    current: &Snapshot,
) -> Result<(Action, Preview), SafeError> {
    let preview = outcome.preview.clone().ok_or_else(|| {
        error(
            ErrorCode::InvalidRequest,
            "Missing transition intent",
            vec![],
        )
    })?;
    let action = match &request.command {
        Command::RouteCommit { .. } => Action::SameThread,
        Command::ForkCommit { .. } => Action::Fork,
        Command::NewChatCommit { summary_id, .. } => Action::NewChat {
            summary_id: summary_id.clone(),
        },
        Command::ReturnNative => Action::ReturnNative,
        _ => return plan(repository, request, current),
    };
    Ok((action, preview))
}
pub fn cancel(
    repository: &mut impl OperationRepository,
    context: &Context,
    id: &OperationId,
) -> Result<OperationResult, SafeError> {
    let mut outcome = repository
        .get(id)?
        .ok_or_else(|| error(ErrorCode::InvalidRequest, "Operation missing", vec![]))?;
    if &outcome.context != context {
        return Err(error(
            ErrorCode::ContextChanged,
            "Operation belongs to another context",
            vec![],
        ));
    }
    if !matches!(
        outcome.state,
        OperationState::Preparing | OperationState::WaitingForBoundary
    ) {
        return Err(error(
            ErrorCode::OperationIndeterminate,
            "Applied or unknown effects cannot be cancelled locally",
            vec![Recovery::ReconcileOperation],
        ));
    }
    outcome.state = OperationState::Cancelled;
    outcome.error = None;
    repository.store(&outcome)?;
    Ok(outcome)
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    #[derive(Default)]
    struct Memory {
        requests: HashMap<String, MutationEnvelope>,
        ops: HashMap<String, OperationResult>,
        bindings: HashMap<String, Snapshot>,
    }
    fn key(c: &Context) -> String {
        serde_json::to_string(c).unwrap()
    }
    impl OperationRepository for Memory {
        fn accept(&mut self, r: &MutationEnvelope) -> Result<OperationResult, SafeError> {
            if let Some(old) = self.requests.get(&r.operation_id.0) {
                if old != r {
                    return Err(error(ErrorCode::OperationConflict, "Conflict", vec![]));
                }
                return Ok(self.ops[&r.operation_id.0].clone());
            }
            let result = OperationResult {
                api_version: 1,
                operation_id: r.operation_id.clone(),
                context: r.context.clone(),
                revision: r.expected_revision,
                state: OperationState::Preparing,
                error: None,
                snapshot: None,
                preview: None,
                checkout_id: None,
                payment: None,
            };
            self.requests.insert(r.operation_id.0.clone(), r.clone());
            self.ops.insert(r.operation_id.0.clone(), result.clone());
            Ok(result)
        }
        fn get(&self, id: &OperationId) -> Result<Option<OperationResult>, SafeError> {
            Ok(self.ops.get(&id.0).cloned())
        }
        fn request(&self, id: &OperationId) -> Result<Option<MutationEnvelope>, SafeError> {
            Ok(self.requests.get(&id.0).cloned())
        }
        fn store(&mut self, r: &OperationResult) -> Result<(), SafeError> {
            self.ops.insert(r.operation_id.0.clone(), r.clone());
            Ok(())
        }
    }
    impl BindingRepository for Memory {
        fn get(&self, c: &Context) -> Result<Option<Snapshot>, SafeError> {
            Ok(self.bindings.get(&key(c)).cloned())
        }
        fn compare_and_set(
            &mut self,
            c: &Context,
            revision: u32,
            s: &Snapshot,
        ) -> Result<(), SafeError> {
            if self.bindings.get(&key(c)).map_or(0, |old| old.revision) != revision {
                return Err(error(ErrorCode::RevisionConflict, "Conflict", vec![]));
            }
            self.bindings.insert(key(c), s.clone());
            Ok(())
        }
    }
    struct Engine {
        busy: bool,
        unknown: bool,
        applies: usize,
    }
    impl ContinuationEngine for Engine {
        fn capabilities(&self, _: &Context) -> Capabilities {
            Capabilities {
                verified_build: true,
                same_thread: true,
                fork: true,
                new_chat: true,
                draft_insert: true,
                ..Default::default()
            }
        }
        fn boundary(&mut self, _: &Context) -> Result<KnownBoundary, SafeError> {
            Ok(KnownBoundary {
                known: true,
                state: Boundary {
                    active_turn: self.busy,
                    ..Default::default()
                },
            })
        }
        fn apply(
            &mut self,
            action: &Action,
            _: &OperationId,
            source: &Context,
            dest: &Destination,
        ) -> ApplyOutcome {
            self.applies += 1;
            if self.unknown {
                return ApplyOutcome::Indeterminate;
            }
            ApplyOutcome::Applied(Box::new(applied(action, source, dest)))
        }
        fn reconcile(
            &mut self,
            action: &Action,
            _: &OperationId,
            source: &Context,
            dest: &Destination,
        ) -> Result<Reconciliation, SafeError> {
            Ok(Reconciliation::Applied(Box::new(applied(
                action, source, dest,
            ))))
        }
    }
    fn applied(action: &Action, source: &Context, dest: &Destination) -> Applied {
        let mut c = source.clone();
        if matches!(action, Action::Fork | Action::NewChat { .. }) {
            c.thread_id = Some(ThreadId("child".into()));
        }
        Applied {
            context: c,
            destination: dest.clone(),
            policies_preserved: true,
            history_preserved: true,
            draft_inserted: true,
        }
    }
    fn snapshot() -> Snapshot {
        Snapshot {
            language: None,
            app_update: None,
            hosted_customer_id: None,
            hosted_feed: None,
            hosted_referral: None,
            hosted_catalog: None,
            demo_mode: Some(false),
            visible: VisibleConversation::default(),
            metrics: UsageMetrics::default(),
            context: Context {
                installation_id: InstallationId("install".into()),
                host_id: HostId("local".into()),
                thread_id: Some(ThreadId("source".into())),
                session_id: None,
                process_generation: 2,
                target_id: None,
                renderer_generation: None,
            },
            revision: 0,
            development_mode: false,
            capabilities: Capabilities::default(),
            boundary: Boundary::default(),
            desired: Destination {
                hosted_selection: None,
                model_parameters: Default::default(),
                reasoning_effort: None,
                route: Route::Native,
                model: None,
                policy: None,
                provider_id: None,
                model_ref: None,
            },
            selected: Destination {
                hosted_selection: None,
                model_parameters: Default::default(),
                reasoning_effort: None,
                route: Route::Native,
                model: None,
                policy: None,
                provider_id: None,
                model_ref: None,
            },
            engine_acknowledged: false,
            observed_route: None,
            actual_channel: None,
            account: AccountState::SignedOut,
            connection_profile: ConnectionProfile::Shtabium,
            balance: Balance {
                amount: None,
                observed_at: None,
                stale: true,
                authority: Authority::DirectEstimate,
            },
            usage: Usage {
                byok_details: None,
                input_tokens: None,
                cached_input_tokens: None,
                output_tokens: None,
                reasoning_tokens: None,
                cost: None,
                state: CostState::Unavailable,
                authority: Authority::DirectEstimate,
            },
            catalog: vec![],
            byok: None,
        }
    }
    fn req(id: &str, s: &Snapshot, command: Command) -> MutationEnvelope {
        MutationEnvelope {
            api_version: 1,
            operation_id: OperationId(id.into()),
            context: s.context.clone(),
            expected_visible_thread: None,
            expected_visible_composer: None,
            expected_revision: s.revision,
            command,
        }
    }
    #[test]
    fn independent_fork_commits_while_source_is_busy_without_duplicate_creation() {
        let s = snapshot();
        let mut repository = Memory::default();
        let mut engine = Engine {
            busy: true,
            unknown: false,
            applies: 0,
        };
        let prepare_request = req(
            "fork-preview",
            &s,
            Command::ForkPrepare {
                destination: s.selected.clone(),
                context_preparation: None,
                cleanup: ForkCleanup::Keep,
                stop_response: None,
            },
        );
        let mut unsafe_stop = prepare_request.clone();
        if let Command::ForkPrepare {
            stop_response,
            cleanup,
            ..
        } = &mut unsafe_stop.command
        {
            *stop_response = Some("response-1".into());
            *cleanup = ForkCleanup::Delete;
        }
        assert_eq!(
            crate::validate_request(
                &serde_json::to_vec(&unsafe_stop).unwrap(),
                &unsafe_stop.context,
                unsafe_stop.expected_revision
            ),
            Err(ErrorCode::InvalidRequest)
        );
        prepare(&mut repository, &engine, &prepare_request, &s).unwrap();
        let request = req(
            "fork-active",
            &s,
            Command::ForkCommit {
                prepared_operation_id: prepare_request.operation_id,
                context_version: None,
            },
        );
        for _ in 0..2 {
            assert_eq!(
                commit(&mut repository, &mut engine, &request, &s, &[])
                    .unwrap()
                    .state,
                OperationState::Committed
            );
        }
        assert_eq!(engine.applies, 1);
    }
    #[test]
    fn busy_boundary_waits_then_same_id_applies_once() {
        let s = snapshot();
        let r = req("return", &s, Command::ReturnNative);
        let mut m = Memory::default();
        let mut e = Engine {
            busy: true,
            unknown: false,
            applies: 0,
        };
        assert_eq!(
            commit(&mut m, &mut e, &r, &s, &[]).unwrap().state,
            OperationState::WaitingForBoundary
        );
        assert_eq!(e.applies, 0);
        e.busy = false;
        assert_eq!(
            commit(&mut m, &mut e, &r, &s, &[]).unwrap().state,
            OperationState::Committed
        );
        commit(&mut m, &mut e, &r, &s, &[]).unwrap();
        assert_eq!(e.applies, 1);
        let mut changed = r.clone();
        changed.context.process_generation += 1;
        assert_eq!(
            commit(&mut m, &mut e, &changed, &s, &[]).unwrap_err().code,
            ErrorCode::OperationConflict
        );
    }
    #[test]
    fn unknown_child_is_reconciled_without_replay_and_preserves_source() {
        let s = snapshot();
        let r = req(
            "new",
            &s,
            Command::NewChatCommit {
                summary_version: 1,
                summary_id: SummaryId("summary".into()),
                destination: s.selected.clone(),
            },
        );
        let mut m = Memory::default();
        m.bindings.insert(key(&s.context), s.clone());
        let mut e = Engine {
            busy: false,
            unknown: true,
            applies: 0,
        };
        let unknown = commit(&mut m, &mut e, &r, &s, &[]).unwrap();
        assert_eq!(unknown.state, OperationState::Indeterminate);
        commit(&mut m, &mut e, &r, &s, &[]).unwrap();
        assert_eq!(e.applies, 1);
        let other = req("other", &s, Command::ReturnNative);
        assert_eq!(
            commit(&mut m, &mut e, &other, &s, &[unknown])
                .unwrap_err()
                .code,
            ErrorCode::OperationIndeterminate
        );
        let done = reconcile(&mut m, &mut e, &r, &s).unwrap();
        assert_eq!(done.state, OperationState::Committed);
        assert_eq!(
            done.snapshot.unwrap().context.thread_id,
            Some(ThreadId("child".into()))
        );
        assert_eq!(m.bindings[&key(&s.context)], s);
        assert_eq!(e.applies, 1);
    }
    #[test]
    fn prepared_destination_tampering_and_stale_revision_fail_closed() {
        let s = snapshot();
        let mut m = Memory::default();
        let mut e = Engine {
            busy: false,
            unknown: false,
            applies: 0,
        };
        let p = req(
            "prepare",
            &s,
            Command::RoutePrepare {
                destination: s.selected.clone(),
                context_preparation: None,
            },
        );
        prepare(&mut m, &e, &p, &s).unwrap();
        m.ops
            .get_mut("prepare")
            .unwrap()
            .preview
            .as_mut()
            .unwrap()
            .destination
            .model = Some(ModelId::Sol);
        let r = req(
            "commit",
            &s,
            Command::RouteCommit {
                prepared_operation_id: p.operation_id,
                context_version: None,
            },
        );
        assert_eq!(
            commit(&mut m, &mut e, &r, &s, &[]).unwrap_err().code,
            ErrorCode::OperationConflict
        );
        assert_eq!(e.applies, 0);
        let mut newer = s.clone();
        newer.revision = 1;
        assert_eq!(
            commit(
                &mut m,
                &mut e,
                &req("stale", &s, Command::ReturnNative),
                &newer,
                &[]
            )
            .unwrap_err()
            .code,
            ErrorCode::RevisionConflict
        );
    }
    #[test]
    fn unresolved_old_generation_blocks_same_thread_but_not_another() {
        let s = snapshot();
        let mut m = Memory::default();
        let mut e = Engine {
            busy: false,
            unknown: true,
            applies: 0,
        };
        let unknown = commit(
            &mut m,
            &mut e,
            &req("old", &s, Command::ReturnNative),
            &s,
            &[],
        )
        .unwrap();
        let mut newer = s.clone();
        newer.context.process_generation += 1;
        newer.context.session_id = Some(SessionId("new-session".into()));
        assert_eq!(
            commit(
                &mut m,
                &mut e,
                &req("new", &newer, Command::ReturnNative),
                &newer,
                std::slice::from_ref(&unknown)
            )
            .unwrap_err()
            .code,
            ErrorCode::OperationIndeterminate
        );
        assert_eq!(e.applies, 1);
        newer.context.thread_id = Some(ThreadId("another-thread".into()));
        let result = commit(
            &mut m,
            &mut e,
            &req("other", &newer, Command::ReturnNative),
            &newer,
            &[unknown],
        )
        .unwrap();
        assert_eq!(result.state, OperationState::Indeterminate);
        assert_eq!(e.applies, 2);
    }
    #[test]
    fn crash_after_binding_cas_does_not_increment_revision_twice() {
        let s = snapshot();
        let r = req("return", &s, Command::ReturnNative);
        let mut m = Memory::default();
        let mut e = Engine {
            busy: false,
            unknown: false,
            applies: 0,
        };
        let mut done = commit(&mut m, &mut e, &r, &s, &[]).unwrap();
        let current = done.snapshot.clone().unwrap();
        done.state = OperationState::Verifying;
        m.store(&done).unwrap();
        let reconciled = reconcile(&mut m, &mut e, &r, &current).unwrap();
        assert_eq!(reconciled.snapshot.unwrap().revision, 1);
        assert_eq!(e.applies, 1);
    }
}
