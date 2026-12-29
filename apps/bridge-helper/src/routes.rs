//! Explicit developer fork routing through the exact installed Desktop engine.
use crate::control::Control;
use bridge_codex::{
    adapter::{DesktopUiSession, DraftNativeReturn},
    engine::{
        ManualAction, NativeDesktopProbe, ProbeOutcome, SessionSettings,
        command_thread_provider_candidate,
    },
};
use bridge_core::{seams::OperationRepository, *};
use bridge_gateway::scoped::{DeveloperProbeTransport, ThreadBinding};
use bridge_platform::vault::{CredentialVault, PlatformVault};
use bridge_services::responses::is_managed_credential;
use std::collections::HashMap;

#[derive(Default)]
pub struct Routes {
    pub(crate) session: Option<DesktopUiSession>,
    last_read_failure: Option<&'static str>,
    pub(crate) prepared: HashMap<OperationId, Prepared>,
    context_reviews: HashMap<OperationId, (Context, Destination, ContextReview)>,
    fresh: HashMap<OperationId, (String, Destination, Option<String>, CredentialRef)>,
    pub(crate) children: HashMap<ThreadId, Destination>,
    pub(crate) native_models: HashMap<ThreadId, String>,
    armed: Option<ArmedRoute>,
    pub(crate) visible_thread: Option<ThreadId>,
}
#[derive(Clone)]
struct ArmedRoute {
    commit_operation: OperationId,
    confirmed: bool,
    operation: OperationId,
    composer: String,
    context: Context,
    destination: Destination,
    native_model: Option<String>,
    provider: String,
    credential_ref: CredentialRef,
}
pub(crate) struct Prepared {
    source: Context,
    pub(crate) baseline: SessionSettings,
    destination: Destination,
    cleanup: ForkCleanup,
    stop_response: Option<String>,
    credential_ref: Option<CredentialRef>,
    context_preparation: ContextPreparation,
    review: Option<ContextReview>,
}
pub(crate) struct ContextReview {
    id: SummaryId,
    fingerprint: String,
    force: bool,
    allow_active: bool,
}
pub(crate) enum SwitchContext {
    Automatic,
    Reviewed(ContextReview, Option<u32>),
    Compatible,
}
impl Routes {
    pub(crate) fn invalidate_renderer(&mut self) {
        self.session = None;
        self.prepared.clear();
        self.context_reviews.clear();
        self.fresh.clear();
        // Applying/indeterminate results remain in the durable journal. The
        // destroyed renderer's callbacks cannot authorize a new creation.
        self.armed = None;
        self.visible_thread = None;
    }
}
fn error(code: ErrorCode, message: &str) -> SafeError {
    SafeError {
        code,
        message: message.into(),
        retryable: false,
        recovery: vec![Recovery::OfferFork],
    }
}
pub(crate) fn route_unavailable() -> SafeError {
    SafeError {
        code: ErrorCode::CodexRouteUnavailable,
        message: "Codex could not read this chat. Reopen the panel and try again.".into(),
        retryable: true,
        recovery: vec![Recovery::RefreshContext],
    }
}
fn runtime_fingerprint(context: &Context) -> String {
    format!(
        "installation:{}:host:{}:generation:{}",
        context.installation_id.0, context.host_id.0, context.process_generation
    )
}
fn selected_chat_matches(request: &MutationEnvelope, visible: &VisibleConversation) -> bool {
    request.expected_visible_thread == visible.thread_id
        && match &visible.thread_id {
            Some(_) => request.expected_visible_composer.is_none(),
            None => {
                visible.composer_id.is_some()
                    && request.expected_visible_composer == visible.composer_id
            }
        }
}
pub(crate) fn session(control: &mut Control) -> Result<DesktopUiSession, SafeError> {
    // This connection is separate from the UI binding. Reattach a broken
    // reader to the same attested renderer, never replay a failed mutation.
    if let Some(session) = control
        .routes
        .session
        .take()
        .filter(|s| !s.needs_reconnect())
    {
        session.revalidate().map_err(|_| route_unavailable())?;
        return Ok(session);
    }
    let port = control
        .managed_port
        .ok_or_else(|| error(ErrorCode::UnsupportedBuild, "Attach Desktop first"))?;
    let installations = bridge_platform::discover()
        .map_err(|_| error(ErrorCode::UnsupportedBuild, "Desktop discovery unavailable"))?;
    if installations.len() != 1 {
        return Err(error(
            ErrorCode::UnsupportedBuild,
            "Expected one official Desktop installation",
        ));
    }
    let installation = installations[0].clone();
    let authority =
        bridge_platform::verify_listener(&installation, port).map_err(|_| route_unavailable())?;
    let mut context = control.snapshot.context.clone();
    context.thread_id = None;
    DesktopUiSession::attach(installation, authority, context).map_err(|_| {
        error(
            ErrorCode::UnsupportedBuild,
            "Desktop attachment unavailable",
        )
    })
}
fn history_error() -> SafeError {
    error(
        ErrorCode::ContextPreparationFailed,
        "Context could not be prepared. Original chat preserved.",
    )
}
fn history_fingerprint(history: &bridge_core::summary::ScopedHistory) -> Result<String, SafeError> {
    serde_json::to_vec(history)
        .map(|bytes| bridge_storage::securefs::hash(&bytes))
        .map_err(|_| history_error())
}
fn context_source(source: &Context) -> Context {
    let mut scoped = source.clone();
    scoped.session_id = None;
    scoped
}
impl Control {
    fn context_history(
        &self,
        session: &mut DesktopUiSession,
        source: &Context,
        force: bool,
        allow_active: bool,
    ) -> Result<Option<bridge_core::summary::ScopedHistory>, SafeError> {
        session
            .portable_history(&context_source(source), force, allow_active)
            .map_err(|_| history_error())
    }
    fn review_preview(
        &self,
        session: &mut DesktopUiSession,
        source: &Context,
        destination: &Destination,
        operation: &OperationId,
        mode: ContextPreparation,
        allow_active: bool,
    ) -> Result<Option<(ContextReview, Preview)>, SafeError> {
        if destination.route == Route::Native || mode == ContextPreparation::Automatic {
            return Ok(None);
        }
        let force = mode == ContextPreparation::ReviewCurrent;
        let Some(history) = self.context_history(session, source, force, allow_active)? else {
            return Ok(None);
        };
        let id = SummaryId(format!(
            "context-{}",
            bridge_storage::securefs::hash(operation.0.as_bytes())
        ));
        let content = crate::live_summary::vault(&self.base)?.prepare(
            id.clone(),
            &history,
            crate::live_summary::clock()?,
        )?;
        let fingerprint = history_fingerprint(&history)?;
        Ok(Some((
            ContextReview {
                id: id.clone(),
                fingerprint,
                force,
                allow_active,
            },
            Preview {
                source: history.source,
                destination: destination.clone(),
                content_transfer: true,
                restart_required: false,
                summary_id: Some(id),
                missing_history: content.gaps,
                expires_at: Some(content.expires_at.to_string()),
            },
        )))
    }
    fn discard_context_review(&self, source: &Context, review: &ContextReview) {
        if let (Ok(mut vault), Ok(now)) = (
            crate::live_summary::vault(&self.base),
            crate::live_summary::clock(),
        ) {
            let _ = vault.discard(&review.id, &context_source(source), now);
        }
    }
    pub(crate) fn approved_context(
        &self,
        session: &mut DesktopUiSession,
        source: &Context,
        review: ContextReview,
        version: Option<u32>,
    ) -> Result<String, SafeError> {
        let history = self
            .context_history(session, source, review.force, review.allow_active)?
            .ok_or_else(history_error)?;
        if history_fingerprint(&history)? != review.fingerprint {
            return Err(error(
                ErrorCode::ContextChanged,
                "History changed during review. Review again.",
            ));
        }
        let content = crate::live_summary::vault(&self.base)?.get(
            &review.id,
            &history.source,
            crate::live_summary::clock()?,
        )?;
        if Some(content.version) != version {
            return Err(error(
                ErrorCode::RevisionConflict,
                "Context review changed or was not confirmed.",
            ));
        }
        self.discard_context_review(source, &review);
        Ok(content.text)
    }
    pub(crate) fn prepare_local_context(
        &self,
        session: &mut DesktopUiSession,
        source: &Context,
        allow_active: bool,
        fallback: bool,
    ) -> Result<Option<String>, SafeError> {
        Ok(self
            .context_history(session, source, fallback, allow_active)?
            .map(|history| bridge_core::summary::build_summary(&history)))
    }
    pub(crate) fn copy_context_transfer(
        &self,
        source: &Context,
        child: &Context,
    ) -> Result<(), SafeError> {
        use bridge_core::summary::SummaryContentStore;
        let source_id = crate::summaries::transfer_id(source).ok_or_else(history_error)?;
        let child_id = crate::summaries::transfer_id(child).ok_or_else(history_error)?;
        let mut files = crate::summaries::ProtectedSummaryFiles::new(&self.base)
            .map_err(|_| history_error())?;
        let bytes = files.read(&source_id)?;
        files.write(&child_id, &bytes)
    }
    pub(crate) fn write_context_transfer(
        &self,
        source: &Context,
        text: &str,
    ) -> Result<(), SafeError> {
        use bridge_core::summary::SummaryContentStore;
        let id = crate::summaries::transfer_id(source).ok_or_else(history_error)?;
        crate::summaries::ProtectedSummaryFiles::new(&self.base)
            .map_err(|_| history_error())?
            .write(&id, text.as_bytes())
    }
}
impl Control {
    pub(crate) fn refresh_route_selection(&mut self) {
        let metadata = session(self).and_then(|mut session| {
            self.complete_created_route(&mut session)?;
            let metadata = session
                .visible_conversation()
                .map(|(mut visible, provider, parent)| {
                    if let Some(thread) = &visible.thread_id {
                        let mut context = self.snapshot.context.clone();
                        context.thread_id = Some(thread.clone());
                        let gateway_busy = self
                            .gateway
                            .as_ref()
                            .is_some_and(|(_, gateway)| gateway.thread_has_requests(&context));
                        let status = session.switch_availability(thread).unwrap_or_default();
                        visible.switch_ready = Some(!gateway_busy && status.ready);
                        visible.turn_active = Some(status.active);
                        visible.active_response = status.response;
                    }
                    (visible, provider, parent)
                })
                .map_err(|_| route_unavailable());
            self.routes.session = Some(session);
            metadata
        });
        let Ok((visible, provider, parent)) = metadata else {
            // Record one event per failure stage, never renderer exception text.
            let stage = match self.routes.session.as_ref() {
                None => "route_attach",
                Some(session) if session.needs_reconnect() => "route_connection",
                Some(session) if !session.capabilities().route_marker => "route_discovery",
                Some(_) => "route_selection",
            };
            if self.routes.last_read_failure != Some(stage) {
                let _ = self
                    .store
                    .diagnostic(stage, "UNAVAILABLE", crate::control::unix_now());
                self.routes.last_read_failure = Some(stage);
            }
            self.snapshot.visible = VisibleConversation::default();
            self.snapshot.engine_acknowledged = false;
            return;
        };
        self.routes.last_read_failure = None;
        let selected = visible.thread_id.clone();
        let mut context = self.snapshot.context.clone();
        context.thread_id = selected.clone();
        if let Some(parent) = parent
            && self
                .store
                .metadata(
                    "continuation_link",
                    &format!(
                        "{}:{}:{}",
                        context.installation_id.0,
                        context.host_id.0,
                        selected.as_ref().map_or("", |id| id.0.as_str())
                    ),
                )
                .ok()
                .flatten()
                .is_none()
        {
            let mut source = context.clone();
            source.thread_id = Some(parent);
            let _ = self.store.inherit_usage(&source, &context);
        }
        let destination = self
            .routes
            .armed
            .as_ref()
            .filter(|a| {
                a.confirmed
                    && selected.is_none()
                    && visible.composer_id.as_ref() == Some(&a.composer)
            })
            .map(|a| a.destination.clone())
            .or_else(|| {
                selected
                    .as_ref()
                    .and_then(|id| self.routes.children.get(id).cloned())
                    .or_else(|| {
                        self.store
                            .metadata(
                                "route_binding",
                                &format!(
                                    "{}:{}:{}",
                                    context.installation_id.0,
                                    context.host_id.0,
                                    selected.as_ref().map_or("", |id| id.0.as_str())
                                ),
                            )
                            .ok()
                            .flatten()
                            .and_then(|v| {
                                serde_json::from_value::<bridge_storage::MetadataRecord>(v).ok()
                            })
                            .and_then(|record| match record {
                                bridge_storage::MetadataRecord::RouteBinding {
                                    destination,
                                    native_model,
                                    ..
                                } => {
                                    if let (Some(id), Some(model)) = (&selected, native_model) {
                                        self.routes.native_models.insert(id.clone(), model);
                                    }
                                    let external = provider.starts_with("shtabium_bridge_thread_");
                                    (external == (destination.route != Route::Native))
                                        .then_some(destination)
                                }
                                _ => None,
                            })
                    })
            })
            .unwrap_or_else(|| Destination {
                hosted_selection: None,
                model_parameters: Default::default(),
                reasoning_effort: None,
                route: if provider.starts_with("shtabium_bridge_thread_") {
                    Route::Development
                } else {
                    Route::Native
                },
                model: None,
                policy: None,
                provider_id: None,
                model_ref: None,
            });
        if selected != self.routes.visible_thread {
            self.snapshot.observed_route = None;
        }
        self.routes.visible_thread = selected;
        self.snapshot.engine_acknowledged = provider.starts_with("shtabium_bridge_thread_");
        self.snapshot.selected = destination.clone();
        self.snapshot.desired = destination;
        self.snapshot.visible = visible;
        if let Ok((usage, metrics)) = self.store.usage_totals(&context) {
            self.snapshot.usage = usage;
            self.snapshot.metrics = metrics;
        }
    }
    pub(crate) fn route_command(
        &mut self,
        request: &MutationEnvelope,
        result: &mut OperationResult,
    ) -> Result<(), SafeError> {
        if self.backend_mode == bridge_services::hosted::BackendMode::Hosted
            && matches!(&request.command, Command::RoutePrepare { destination, .. } | Command::ForkPrepare { destination, .. } if destination.route == Route::Development)
        {
            return Err(error(
                ErrorCode::AuthRequired,
                "Developer routes are available only in demo mode",
            ));
        }
        let mut session = session(self)?;
        let outcome = self.route_command_in_session(request, result, &mut session);
        self.routes.session = Some(session);
        outcome
    }
    pub(crate) fn route_baseline(
        &self,
        session: &mut DesktopUiSession,
        source: &Context,
        destination: &Destination,
    ) -> Result<SessionSettings, SafeError> {
        self.validate_route_destination(destination)?;
        NativeDesktopProbe::new(session, source.clone())?.fork_baseline()
    }
    pub(crate) fn validate_route_destination(
        &self,
        destination: &Destination,
    ) -> Result<(), SafeError> {
        if destination.route == Route::Shtabium {
            self.validate_hosted(destination)?;
        }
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
        if destination.route == Route::Byok {
            let model_ref = destination
                .model_ref
                .as_ref()
                .ok_or_else(|| error(ErrorCode::InvalidRequest, "Choose a BYOK model"))?;
            let provider_id = destination
                .provider_id
                .as_ref()
                .unwrap_or(&model_ref.provider_id);
            let provider = self
                .snapshot
                .byok
                .as_ref()
                .and_then(|profile| profile.providers.iter().find(|p| &p.id == provider_id))
                .ok_or_else(|| {
                    error(
                        ErrorCode::ByokProviderUnavailable,
                        "BYOK provider is unavailable",
                    )
                })?;
            if !provider.enabled || !provider.credential_available() {
                return Err(error(
                    ErrorCode::ByokCredentialMissing,
                    "Add this provider key in Models before routing",
                ));
            }
            if !provider.models.iter().any(|m| {
                m.id == model_ref.model_id
                    && m.enabled
                    && !matches!(
                        m.lifecycle,
                        ModelLifecycle::Retired | ModelLifecycle::Deprecated
                    )
            }) {
                return Err(error(
                    ErrorCode::ByokModelUnpriced,
                    "Choose an enabled BYOK model",
                ));
            }
        }
        Ok(())
    }
    pub(crate) fn route_command_in_session(
        &mut self,
        request: &MutationEnvelope,
        result: &mut OperationResult,
        session: &mut DesktopUiSession,
    ) -> Result<(), SafeError> {
        let (visible, _, _) = session
            .visible_conversation()
            .map_err(|_| route_unavailable())?;
        if request.expected_visible_thread.is_none() && request.expected_visible_composer.is_none()
        {
            return Err(route_unavailable());
        }
        if !selected_chat_matches(request, &visible) {
            self.refresh_route_selection();
            return Err(error(
                ErrorCode::ContextChanged,
                "Selected conversation changed. Review this chat before switching.",
            ));
        }
        if visible.thread_id.is_none() {
            return self.fresh_route(request, result, session, visible.composer_id);
        }
        let thread = visible.thread_id.clone().ok_or_else(|| {
            error(
                ErrorCode::ContextChanged,
                "Selected conversation unavailable",
            )
        })?;
        let mut source = self.snapshot.context.clone();
        source.thread_id = Some(thread.clone());
        if matches!(
            &request.command,
            Command::ReturnNative
                | Command::RoutePrepare { .. }
                | Command::ForkPrepare { .. }
                | Command::ForkCommit { .. }
        ) && let Some(original) = self.pending_fork_for(&source, &request.operation_id)?
        {
            self.store
                .put_thread_switch_lookup(&request.operation_id, &original)?;
            result.state = OperationState::Applying;
            return Err(SafeError {
                code: ErrorCode::OperationIndeterminate,
                message: "Checking the original fork…".into(),
                retryable: false,
                recovery: vec![Recovery::ReconcileOperation],
            });
        }
        if matches!(
            &request.command,
            Command::ReturnNative | Command::RoutePrepare { .. }
        ) {
            if let Some(original) = self.pending_thread_switch(&source, &request.operation_id)? {
                // After reinjection this button may be the first new UI action.
                // Tie its reads to the original receipt; never start a second switch.
                self.store
                    .put_thread_switch_lookup(&request.operation_id, &original)?;
                result.state = OperationState::Applying;
                return Err(SafeError {
                    code: ErrorCode::OperationIndeterminate,
                    message: "Checking the original switch…".into(),
                    retryable: false,
                    recovery: vec![Recovery::ReconcileOperation],
                });
            }
        } else if !matches!(&request.command, Command::ForkPrepare { .. }) {
            self.guard_pending_switch(&source, &request.operation_id)?;
        }
        match &request.command {
            Command::ReturnNative => self.switch_saved_thread(
                request,
                result,
                session,
                source,
                Destination {
                    hosted_selection: None,
                    model_parameters: Default::default(),
                    reasoning_effort: None,
                    route: Route::Native,
                    model: None,
                    policy: None,
                    provider_id: None,
                    model_ref: None,
                },
                SwitchContext::Compatible,
            ),
            Command::RoutePrepare {
                destination,
                context_preparation,
            } => {
                let mode =
                    context_preparation.unwrap_or(if self.snapshot.selected == *destination {
                        ContextPreparation::ReviewCurrent
                    } else {
                        ContextPreparation::Automatic
                    });
                let stable_rebind = self.snapshot.selected.route != Route::Native
                    && destination.route != Route::Native;
                if stable_rebind {
                    self.settle_previous_saved_switches(&source, &request.operation_id)?;
                }
                // The native fork review retains ownership of active-turn and
                // known same-thread refusal choices, including source cleanup.
                if !stable_rebind
                    && mode != ContextPreparation::Automatic
                    && destination.route != Route::Native
                {
                    let status = session
                        .switch_availability(&thread)
                        .map_err(|_| route_unavailable())?;
                    if !status.ready
                        || (self.snapshot.selected.route == Route::Native
                            && session.saved_provider_override_rejected())
                    {
                        return self.switch_saved_thread(
                            request,
                            result,
                            session,
                            source,
                            destination.clone(),
                            SwitchContext::Compatible,
                        );
                    }
                }
                if let Some((review, preview)) = self.review_preview(
                    session,
                    &source,
                    destination,
                    &request.operation_id,
                    mode,
                    stable_rebind,
                )? {
                    let thread = source.thread_id.as_ref().ok_or_else(history_error)?;
                    if !stable_rebind
                        && !session
                            .reserve_context(thread, &request.operation_id)
                            .map_err(|_| history_error())?
                    {
                        self.discard_context_review(&source, &review);
                        return Err(error(
                            ErrorCode::TurnBusy,
                            "Wait for the current response before reviewing context.",
                        ));
                    }
                    self.routes
                        .context_reviews
                        .retain(|_, (previous, _, _)| previous.thread_id != source.thread_id);
                    self.routes.context_reviews.insert(
                        request.operation_id.clone(),
                        (source, destination.clone(), review),
                    );
                    result.preview = Some(preview);
                    return Ok(());
                }
                self.switch_saved_thread(
                    request,
                    result,
                    session,
                    source,
                    destination.clone(),
                    if mode == ContextPreparation::Automatic {
                        SwitchContext::Automatic
                    } else {
                        SwitchContext::Compatible
                    },
                )
            }
            Command::RouteCommit {
                prepared_operation_id,
                context_version,
            } => {
                let (prepared_source, destination, review) = self
                    .routes
                    .context_reviews
                    .remove(prepared_operation_id)
                    .ok_or_else(|| {
                        error(
                            ErrorCode::ContextChanged,
                            "Context review expired. Review again.",
                        )
                    })?;
                let _ = session.release_context(prepared_operation_id);
                if prepared_source != source {
                    self.discard_context_review(&prepared_source, &review);
                    return Err(error(
                        ErrorCode::ContextChanged,
                        "Conversation changed after review.",
                    ));
                }
                self.switch_saved_thread(
                    request,
                    result,
                    session,
                    source,
                    destination,
                    SwitchContext::Reviewed(review, *context_version),
                )
            }
            Command::ContextReviewCancel {
                prepared_operation_id,
            } => {
                if let Some((prepared_source, destination, review)) =
                    self.routes.context_reviews.remove(prepared_operation_id)
                {
                    if prepared_source != source {
                        self.routes.context_reviews.insert(
                            prepared_operation_id.clone(),
                            (prepared_source, destination, review),
                        );
                        return Err(error(
                            ErrorCode::ContextChanged,
                            "Context review belongs to another conversation.",
                        ));
                    }
                    let _ = session.release_context(prepared_operation_id);
                    self.discard_context_review(&prepared_source, &review);
                } else if self
                    .routes
                    .prepared
                    .get(prepared_operation_id)
                    .is_some_and(|prepared| prepared.source == source && prepared.review.is_some())
                    && let Some(prepared) = self.routes.prepared.remove(prepared_operation_id)
                    && let Some(review) = prepared.review
                {
                    self.discard_context_review(&source, &review);
                }
                Ok(())
            }
            Command::ForkPrepare {
                destination,
                cleanup,
                stop_response,
                context_preparation,
            } => {
                let mode = context_preparation.unwrap_or_default();
                let prepared_review = self.review_preview(
                    session,
                    &source,
                    destination,
                    &request.operation_id,
                    mode,
                    *cleanup == ForkCleanup::Keep,
                )?;
                let (review, preview) = match prepared_review {
                    Some((review, preview)) => (Some(review), Some(preview)),
                    None => (None, None),
                };
                let baseline = self.route_baseline(session, &source, destination)?;
                self.routes.prepared.insert(
                    request.operation_id.clone(),
                    Prepared {
                        source: source.clone(),
                        baseline,
                        destination: destination.clone(),
                        cleanup: *cleanup,
                        stop_response: stop_response.clone(),
                        credential_ref: (destination.route == Route::Development)
                            .then(|| self.developer_credential_ref.clone()),
                        context_preparation: mode,
                        review,
                    },
                );
                result.preview = Some(preview.unwrap_or(Preview {
                    source,
                    destination: destination.clone(),
                    content_transfer: destination.route != Route::Native,
                    restart_required: false,
                    summary_id: None,
                    missing_history: vec![],
                    expires_at: None,
                }));
                Ok(())
            }
            Command::ForkCommit {
                prepared_operation_id,
                context_version,
            } => {
                let prepared = self
                    .routes
                    .prepared
                    .remove(prepared_operation_id)
                    .ok_or_else(|| {
                        error(
                            ErrorCode::ContextChanged,
                            "The fork preview expired. Review this chat again; no fork was created.",
                        )
                    })?;
                if prepared.source != source {
                    return Err(error(
                        ErrorCode::ContextChanged,
                        "Conversation changed after preview; source preserved",
                    ));
                }
                let prepared_text = if let Some(review) = prepared.review {
                    Some(self.approved_context(session, &source, review, *context_version)?)
                } else if prepared.destination.route != Route::Native
                    && !prepared.baseline.native_fork
                {
                    // Native fork already carries the source rollout into the
                    // child. Do not read and summarize a long tool transcript
                    // just to recreate history that Desktop already inherited.
                    let text = self.prepare_local_context(
                        session,
                        &source,
                        prepared.cleanup == ForkCleanup::Keep,
                        prepared.context_preparation == ContextPreparation::Automatic,
                    )?;
                    if text.is_some()
                        && prepared.context_preparation != ContextPreparation::Automatic
                    {
                        return Err(history_error());
                    }
                    text
                } else {
                    None
                };
                let (address, _) = self
                    .gateway
                    .as_ref()
                    .ok_or_else(|| error(ErrorCode::UpstreamUnavailable, "Gateway unavailable"))?
                    .clone();
                // Each fork has its own provider/vault identity even when it shares a source.
                source.session_id = Some(SessionId(request.operation_id.0.clone()));
                {
                    let external = prepared.destination.route != Route::Native;
                    let candidate = if external {
                        Some(command_thread_provider_candidate(
                            &source,
                            address.port(),
                            &std::env::current_exe().map_err(|_| {
                                error(ErrorCode::UnsupportedBuild, "Executable unavailable")
                            })?,
                        )?)
                    } else {
                        None
                    };
                    let model = if external {
                        prepared
                            .destination
                            .model
                            .as_ref()
                            .map(|model| {
                                serde_json::to_value(model)
                                    .unwrap()
                                    .as_str()
                                    .unwrap()
                                    .to_owned()
                            })
                            .or_else(|| {
                                prepared
                                    .destination
                                    .model_ref
                                    .as_ref()
                                    .map(|model| model.model_id.clone())
                            })
                            .ok_or_else(|| error(ErrorCode::InvalidRequest, "Choose a model"))?
                    } else {
                        match self.routes.native_models.get(&thread).cloned().or_else(|| (prepared.baseline.provider == "openai").then(|| prepared.baseline.model.clone())) {
                            Some(model) if !model.is_empty() => model,
                            Some(_) | None => session.native_default_model().map_err(|_| error(ErrorCode::UnsupportedBuild, "Codex model settings are still loading. Your chat and draft are preserved."))?,
                        }
                    };
                    if let Some((candidate, _)) = &candidate {
                        self.ensure_thread_provider(candidate)?;
                    }
                    let mut creation = crate::live_fork::ForkCreation::new(
                        request.operation_id.clone(),
                        source.clone(),
                        prepared.baseline.clone(),
                        prepared.destination.clone(),
                        prepared.cleanup,
                        candidate
                            .as_ref()
                            .map_or("openai", |c| c.0.provider_id())
                            .into(),
                        model.clone(),
                        prepared.credential_ref.clone(),
                    );
                    if let Some(text) = &prepared_text {
                        self.write_context_transfer(&source, text)?;
                        creation.context_transfer = true;
                    }
                    // The stop choice is scoped to the exact response seen in
                    // the dialog. Never cancel all gateway requests for a thread.
                    if let Some(response) = prepared.stop_response {
                        if !session
                            .request_stop_for_fork(&thread, &request.operation_id, &response)
                            .map_err(|_| route_unavailable())?
                        {
                            return Err(error(
                                ErrorCode::OperationConflict,
                                "The response changed. Review the chat before stopping it.",
                            ));
                        }
                        creation.stop_response = Some(response);
                    }
                    self.save_fork_creation(&creation)?;
                    result.state = OperationState::Applying;
                    self.store.store(result)?;
                    let mut probe = NativeDesktopProbe::new(session, source.clone())?;
                    let permit = probe.authorize_local_manual_invocation(
                        ManualAction::Fork,
                        request.operation_id.clone(),
                    )?;
                    let child = match probe.fork_scoped_provider(
                        &permit,
                        &prepared.baseline,
                        candidate.as_ref().map(|c| &c.0),
                        &model,
                    ) {
                        Ok(child) => child,
                        Err(error) => {
                            if error.code == ErrorCode::CodexForkFailed {
                                result.state = OperationState::Failed;
                            }
                            return Err(error);
                        }
                    };
                    creation.child = Some(child.clone());
                    self.save_fork_creation(&creation)?;
                    if let Some((_, reference)) = candidate {
                        let mut child_context = source.clone();
                        child_context.thread_id = Some(child.thread_id.clone());
                        if creation.context_transfer {
                            self.copy_context_transfer(&source, &child_context)?;
                        }
                        if prepared.destination.route == Route::Shtabium {
                            self.issue_hosted(
                                child_context.clone(),
                                &prepared.destination,
                                &reference,
                            )?;
                        } else {
                            let credential = if prepared.destination.route == Route::Byok {
                                let model_ref =
                                    prepared.destination.model_ref.clone().ok_or_else(|| {
                                        error(ErrorCode::InvalidRequest, "Choose a BYOK model")
                                    })?;
                                let provider_id = prepared
                                    .destination
                                    .provider_id
                                    .clone()
                                    .unwrap_or_else(|| model_ref.provider_id.clone());
                                let provider = self
                                    .snapshot
                                    .byok
                                    .as_ref()
                                    .and_then(|profile| {
                                        profile.providers.iter().find(|p| p.id == provider_id)
                                    })
                                    .ok_or_else(|| {
                                        error(
                                            ErrorCode::ByokProviderUnavailable,
                                            "BYOK provider is unavailable",
                                        )
                                    })?;
                                let model_data = provider
                                    .models
                                    .iter()
                                    .find(|m| {
                                        m.id == model_ref.model_id
                                            && m.enabled
                                            && !matches!(
                                                m.lifecycle,
                                                ModelLifecycle::Retired
                                                    | ModelLifecycle::Deprecated
                                            )
                                    })
                                    .ok_or_else(|| {
                                        error(
                                            ErrorCode::ByokModelUnpriced,
                                            "BYOK model is unavailable",
                                        )
                                    })?;
                                let path = bridge_services::byok::endpoint_for_model(
                                    provider.protocol,
                                    &model_ref.model_id,
                                )
                                .map_err(|_| {
                                    error(
                                        ErrorCode::ByokProtocolUnsupported,
                                        "Provider protocol is not enabled",
                                    )
                                })?;
                                let endpoint = format!(
                                    "{}/{}",
                                    provider.base_url.trim_end_matches('/'),
                                    path.trim_start_matches('/')
                                );
                                self.scoped_resolver
                                    .issue_byok(
                                        child_context.clone(),
                                        self.snapshot.revision,
                                        provider_id,
                                        model_ref,
                                        provider.protocol,
                                        endpoint,
                                        provider.auth_style,
                                        provider.credential_ref.clone(),
                                        model_data.clone(),
                                        provider
                                            .transport
                                            .response_headers_timeout_ms
                                            .div_ceil(1000),
                                    )
                                    .map_err(|code| {
                                        error(
                                            code,
                                            "Scoped BYOK gateway issuance failed; source preserved",
                                        )
                                    })?
                            } else {
                                let model =
                                    prepared.destination.model.clone().ok_or_else(|| {
                                        error(ErrorCode::InvalidRequest, "Choose a model")
                                    })?;
                                let rates = self
                                    .snapshot
                                    .catalog
                                    .iter()
                                    .find(|entry| {
                                        entry.model == model && entry.channel == Channel::Cheaper
                                    })
                                    .and_then(|e| e.rates.clone());
                                let runtime = runtime_fingerprint(&child_context);
                                self.scoped_resolver
                                    .issue(
                                        ThreadBinding {
                                            byok_model: None,
                                            managed: None,
                                            context: child_context.clone(),
                                            revision: self.snapshot.revision,
                                            model,
                                            model_parameters: prepared
                                                .destination
                                                .model_parameters
                                                .clone(),
                                            reasoning_effort: prepared.destination.reasoning_effort,
                                            credential_ref: CredentialRef(
                                                "managed-development".into(),
                                            ),
                                            price_snapshot: rates,
                                            provider_id: None,
                                            model_ref: None,
                                            protocol: None,
                                            endpoint_identity: None,
                                            auth_style: None,
                                            response_headers_timeout_secs: 180,
                                        },
                                        &DeveloperProbeTransport {
                                            exact_build: runtime,
                                            explicitly_authorized: true,
                                            request_max_retries: 0,
                                            stream_max_retries: 0,
                                            supports_websockets: false,
                                        },
                                    )
                                    .map_err(|code| {
                                        error(
                                            code,
                                            "Scoped gateway issuance failed; source preserved",
                                        )
                                    })?
                            };
                            PlatformVault::default().put(&reference,credential.bearer).map_err(|_|error(ErrorCode::OperationIndeterminate,"Fork created but local credential storage failed; source preserved"))?;
                        }
                    }
                    let native_model = if !external {
                        Some(model.clone())
                    } else if prepared.baseline.provider == "openai" {
                        Some(prepared.baseline.model.clone())
                    } else {
                        self.routes.native_models.get(&thread).cloned()
                    };
                    if let Some(model) = native_model.clone() {
                        self.routes
                            .native_models
                            .insert(child.thread_id.clone(), model);
                    }
                    self.routes
                        .children
                        .insert(child.thread_id.clone(), prepared.destination.clone());
                    // Navigate only after route issuance. No draft submission or turn start.
                    session
                        .navigate_local_thread(&child.thread_id)
                        .map_err(|_| {
                            error(
                                ErrorCode::OperationIndeterminate,
                                "Fork created; navigation requires reconciliation",
                            )
                        })?;
                    if session.selected_local_thread().ok().as_ref() != Some(&child.thread_id) {
                        return Err(error(
                            ErrorCode::OperationIndeterminate,
                            "Fork created, but selected conversation is not confirmed; original preserved.",
                        ));
                    }
                    let mut child_context = source.clone();
                    child_context.thread_id = Some(child.thread_id.clone());
                    // Freeze attribution and persist the child route before any source cleanup.
                    self.store.inherit_usage(&source, &child_context)?;
                    self.persist_route(
                        &child_context,
                        &prepared.destination,
                        native_model,
                        external.then(|| child.provider.clone()),
                        prepared.credential_ref.clone(),
                    )?;
                    let (usage, metrics) = self.store.usage_totals(&child_context)?;
                    self.snapshot.usage = usage;
                    self.snapshot.metrics = metrics;
                    self.snapshot.visible = VisibleConversation {
                        thread_id: Some(child.thread_id.clone()),
                        ..Default::default()
                    };
                    self.routes.visible_thread = Some(child.thread_id.clone());
                    self.snapshot.selected = prepared.destination.clone();
                    self.snapshot.desired = prepared.destination.clone();
                    self.snapshot.engine_acknowledged = external;
                    self.snapshot.observed_route = None;
                    creation.routed = true;
                    self.save_fork_creation(&creation)?;
                    if prepared.cleanup != ForkCleanup::Keep {
                        self.store.put_record(
                            &request.operation_id.0,
                            &bridge_storage::MetadataRecord::ForkCleanup {
                                source: source.clone(),
                                destination: child_context.clone(),
                                cleanup: prepared.cleanup,
                            },
                        )?;
                        creation.cleanup_started = true;
                        self.save_fork_creation(&creation)?;
                        // The fork itself is ready; later errors concern only cleanup.
                        result.state = OperationState::Verifying;
                        let mut probe = NativeDesktopProbe::new(session, source.clone())?;
                        let cleanup_id = OperationId(format!("{}-cleanup", request.operation_id.0));
                        match prepared.cleanup {
                            ForkCleanup::Archive => {
                                probe.archive_source_after_fork(&child, &cleanup_id)?
                            }
                            ForkCleanup::Delete => {
                                probe.delete_source_after_fork(&child, &cleanup_id)?
                            }
                            ForkCleanup::Keep => unreachable!(),
                        }
                    }
                    creation.complete = true;
                    self.save_fork_creation(&creation)?;
                    Ok(())
                }
            }
            _ => Err(error(ErrorCode::InvalidRequest, "Unexpected route command")),
        }
    }
    pub(crate) fn reconcile_draft_native_return(
        &mut self,
        operation: &OperationId,
    ) -> Result<Option<OperationResult>, SafeError> {
        let Some(mut result) = self.store.get(operation)? else {
            return Ok(None);
        };
        if result.context != self.snapshot.context
            || !matches!(
                result.state,
                OperationState::Applying | OperationState::Indeterminate
            )
        {
            return Ok(None);
        }
        let Some(request) = self.store.request(operation)? else {
            return Ok(None);
        };
        let (Command::ReturnNative, Some(composer)) =
            (request.command, request.expected_visible_composer)
        else {
            return Ok(None);
        };
        let mut session = session(self)?;
        let status = session.disarm_empty_chat_status(&composer, operation);
        self.routes.session = Some(session);
        let status = status.map_err(|_| {
            error(
                ErrorCode::OperationIndeterminate,
                "Checking the draft return to Codex",
            )
        })?;
        let outcome = self.apply_draft_native_return(status);
        result.state = if outcome.is_ok() {
            OperationState::Committed
        } else {
            OperationState::Failed
        };
        result.error = outcome.err();
        self.refresh_route_selection();
        result.snapshot = self
            .snapshot
            .visible
            .composer_id
            .as_deref()
            .filter(|visible| *visible == composer)
            .map(|_| self.snapshot.clone());
        self.store.store(&result)?;
        if result.state == OperationState::Committed
            && let Some(session) = self.routes.session.as_mut()
        {
            session.retire_native_return(operation);
        }
        Ok(Some(result))
    }

    fn apply_draft_native_return(&mut self, status: DraftNativeReturn) -> Result<(), SafeError> {
        match status {
            DraftNativeReturn::Committed { released_arm } => {
                if self
                    .routes
                    .armed
                    .as_ref()
                    .is_some_and(|armed| released_arm.as_ref() == Some(&armed.operation))
                {
                    self.routes.armed = None;
                }
                Ok(())
            }
            DraftNativeReturn::ContextChanged | DraftNativeReturn::NotStarted => {
                Err(error(ErrorCode::ContextChanged, "Selected draft changed"))
            }
            DraftNativeReturn::CreationPending => {
                Err(error(ErrorCode::TurnBusy, "Fresh chat creation is pending"))
            }
        }
    }

    pub(crate) fn reconcile_fresh_route(
        &mut self,
        operation: &OperationId,
    ) -> Result<Option<OperationResult>, SafeError> {
        let Some(armed) = self
            .routes
            .armed
            .clone()
            .filter(|a| &a.commit_operation == operation)
        else {
            return Ok(None);
        };
        let Some(mut result) = self.store.get(operation)? else {
            return Ok(None);
        };
        if !matches!(
            result.state,
            OperationState::Indeterminate | OperationState::Applying
        ) {
            return Ok(Some(result));
        }
        let mut session = session(self)?;
        let status = session.armed_chat_status(&armed.operation);
        self.routes.session = Some(session);
        let status = status.map_err(|_| {
            error(
                ErrorCode::OperationIndeterminate,
                "Composer route check pending",
            )
        })?;
        // A null receipt also revokes the native preparation in the same
        // renderer call, so a late arm write cannot race a terminal rejection.
        if status.is_null() {
            self.routes.armed = None;
            self.routes.fresh.remove(&armed.operation);
            self.refresh_route_selection();
            result.state = OperationState::Failed;
            result.error = Some(error(
                ErrorCode::ContextChanged,
                "The fresh composer route could not be confirmed. Choose the route again.",
            ));
            if self.snapshot.visible.composer_id.as_ref() == Some(&armed.composer) {
                result.snapshot = Some(self.snapshot.clone());
            }
            self.store.store(&result)?;
            return Ok(Some(result));
        }
        let expected_model = armed
            .destination
            .model
            .as_ref()
            .map(|model| serde_json::to_value(model).unwrap())
            .or_else(|| {
                armed
                    .destination
                    .model_ref
                    .as_ref()
                    .map(|model| serde_json::json!(model.model_id))
            });
        if status["composer_id"].as_str() == Some(armed.composer.as_str())
            && status["operation_id"].as_str() == Some(armed.operation.0.as_str())
            && status["state"] == "committed"
            && status["provider_id"].as_str() == Some(armed.provider.as_str())
            && expected_model.as_ref() == Some(&status["model"])
        {
            self.routes.armed.as_mut().unwrap().confirmed = true;
            self.routes.fresh.remove(&armed.operation);
            self.refresh_route_selection();
            result.state = OperationState::Committed;
            result.error = None;
            if self.snapshot.visible.composer_id.as_ref() == Some(&armed.composer) {
                result.snapshot = Some(self.snapshot.clone());
            } else if let Some(snapshot) = result.snapshot.as_mut() {
                // Keep this operation's composer snapshot; do not attribute a
                // completed old selection to the chat currently on screen.
                snapshot.selected = armed.destination.clone();
                snapshot.desired = armed.destination.clone();
                snapshot.engine_acknowledged = false;
            }
            self.store.store(&result)?;
        }
        if status["operation_id"].as_str() == Some(armed.operation.0.as_str())
            && status["state"] == "rejected"
        {
            self.routes.armed = None;
            self.routes.fresh.remove(&armed.operation);
            self.refresh_route_selection();
            result.state = OperationState::Failed;
            let message = status["error"].as_str().map_or_else(
                || "Composer changed. Choose the route again in this chat.".into(),
                |reason| format!("Fresh composer route rejected: {reason}"),
            );
            result.error = Some(error(ErrorCode::ContextChanged, &message));
            if self.snapshot.visible.composer_id.as_ref() == Some(&armed.composer) {
                result.snapshot = Some(self.snapshot.clone());
            }
            self.store.store(&result)?;
        }
        Ok(Some(result))
    }
    pub(crate) fn reconcile_fork_cleanup(
        &mut self,
        operation: &OperationId,
    ) -> Result<Option<OperationResult>, SafeError> {
        let Some(value) = self.store.metadata("fork_cleanup", &operation.0)? else {
            return Ok(None);
        };
        let bridge_storage::MetadataRecord::ForkCleanup {
            source,
            destination,
            ..
        } = serde_json::from_value(value)
            .map_err(|_| error(ErrorCode::InvalidRequest, "Cleanup intent unavailable"))?
        else {
            return Ok(None);
        };
        let Some(mut result) = self.store.get(operation)? else {
            return Ok(None);
        };
        if !matches!(
            result.state,
            OperationState::Indeterminate | OperationState::Applying | OperationState::Verifying
        ) {
            return Ok(Some(result));
        }
        let mut session = session(self)?;
        let outcome = (|| {
            let mut probe = NativeDesktopProbe::new(&mut session, source)?;
            probe.reconcile_cleanup(&OperationId(format!("{}-cleanup", operation.0)))
        })();
        self.routes.session = Some(session);
        match outcome? {
            ProbeOutcome::Completed(_) => {
                result.state = OperationState::Committed;
                result.error = None;
            }
            ProbeOutcome::Rejected | ProbeOutcome::NotSent => {
                result.state = OperationState::Failed;
                result.error = Some(error(
                    ErrorCode::UpstreamUnavailable,
                    "Fork ready, but original cleanup did not complete",
                ));
            }
            ProbeOutcome::Unknown => return Ok(Some(result)),
        }
        self.refresh_route_selection();
        // Reconciliation never navigates or changes a different selected chat.
        if self.snapshot.visible.thread_id == destination.thread_id {
            result.snapshot = Some(self.snapshot.clone());
        }
        self.store.store(&result)?;
        Ok(Some(result))
    }
    fn complete_created_route(&mut self, session: &mut DesktopUiSession) -> Result<(), SafeError> {
        let value = session
            .created_chat()
            .map_err(|_| error(ErrorCode::ContextChanged, "Created draft route unavailable"))?;
        if value.is_null() {
            return Ok(());
        }
        let armed = self.routes.armed.clone().ok_or_else(|| {
            error(
                ErrorCode::ContextChanged,
                "Created route has no authorized draft",
            )
        })?;
        if value["operation_id"].as_str() != Some(armed.operation.0.as_str())
            || value["provider_id"].as_str() != Some(armed.provider.as_str())
            || value["composer_id"].as_str() != Some(armed.composer.as_str())
        {
            return Err(error(
                ErrorCode::ContextChanged,
                "Created route identity changed",
            ));
        }
        let thread = ThreadId(
            value["thread_id"]
                .as_str()
                .ok_or_else(|| error(ErrorCode::ContextChanged, "Created thread unavailable"))?
                .into(),
        );
        let mut context = armed.context;
        context.thread_id = Some(thread.clone());
        let info = NativeDesktopProbe::new(session, context.clone())?.read_thread(
            false,
            &OperationId(format!("{}-created", armed.operation.0)),
        )?;
        if info["thread"]["modelProvider"].as_str() != Some(armed.provider.as_str())
            || info["thread"]["ephemeral"] == true
        {
            return Err(error(
                ErrorCode::ContextChanged,
                "Created provider mismatch",
            ));
        }
        self.issue_route(
            context.clone(),
            &armed.destination,
            &format!("bridge-local-{}", armed.provider),
            armed.credential_ref.clone(),
        )?;
        self.persist_route(
            &context,
            &armed.destination,
            armed.native_model,
            Some(armed.provider.clone()),
            Some(armed.credential_ref.clone()),
        )?;
        self.routes
            .children
            .insert(thread.clone(), armed.destination.clone());
        self.settle_created_route_operation(
            &armed.commit_operation,
            &armed.destination,
            &armed.composer,
        )?;
        session
            .acknowledge_created_chat(&thread, &armed.provider)
            .map_err(|_| {
                error(
                    ErrorCode::OperationIndeterminate,
                    "Route persisted; native submit acknowledgment requires reconciliation",
                )
            })?;
        self.routes.armed = None;
        Ok(())
    }
    fn settle_created_route_operation(
        &mut self,
        operation: &OperationId,
        destination: &Destination,
        composer: &str,
    ) -> Result<(), SafeError> {
        // The child provider and durable route have already been verified. Keep
        // that proof after acknowledge() releases the in-memory armed record.
        if let Some(mut result) = self.store.get(operation)?
            && matches!(
                result.state,
                OperationState::Indeterminate
                    | OperationState::Applying
                    | OperationState::Verifying
            )
        {
            result.state = OperationState::Committed;
            result.error = None;
            if let Some(snapshot) = result.snapshot.as_mut() {
                snapshot.selected = destination.clone();
                snapshot.desired = destination.clone();
                snapshot.visible.composer_id = Some(composer.into());
            }
            self.store.store(&result)?;
        }
        Ok(())
    }
    pub(crate) fn persist_route(
        &mut self,
        context: &Context,
        destination: &Destination,
        native_model: Option<String>,
        provider_id: Option<String>,
        developer_credential_ref: Option<CredentialRef>,
    ) -> Result<(), SafeError> {
        self.store.put_record(
            &format!(
                "{}:{}:{}",
                context.installation_id.0,
                context.host_id.0,
                context.thread_id.as_ref().map_or("", |id| id.0.as_str())
            ),
            &bridge_storage::MetadataRecord::RouteBinding {
                context: context.clone(),
                destination: destination.clone(),
                native_model,
                provider_id,
                developer_credential_ref,
            },
        )
    }
    pub(crate) fn issue_route(
        &self,
        context: Context,
        destination: &Destination,
        reference: &str,
        credential_ref: CredentialRef,
    ) -> Result<(), SafeError> {
        if destination.route == Route::Shtabium {
            return self.issue_hosted(context, destination, reference);
        }
        if destination.route == Route::Byok {
            let model_ref = destination
                .model_ref
                .clone()
                .ok_or_else(|| error(ErrorCode::InvalidRequest, "Choose a BYOK model"))?;
            let provider_id = destination
                .provider_id
                .clone()
                .unwrap_or_else(|| model_ref.provider_id.clone());
            let provider = self
                .snapshot
                .byok
                .as_ref()
                .and_then(|profile| profile.providers.iter().find(|p| p.id == provider_id))
                .ok_or_else(|| {
                    error(
                        ErrorCode::ByokProviderUnavailable,
                        "BYOK provider is unavailable",
                    )
                })?;
            if !provider.enabled || !provider.credential_available() {
                return Err(error(
                    ErrorCode::ByokCredentialMissing,
                    "Add this provider key in Models before routing",
                ));
            }
            let model = provider
                .models
                .iter()
                .find(|m| {
                    m.id == model_ref.model_id
                        && m.enabled
                        && !matches!(
                            m.lifecycle,
                            ModelLifecycle::Retired | ModelLifecycle::Deprecated
                        )
                })
                .ok_or_else(|| {
                    error(ErrorCode::ByokModelUnpriced, "Select an enabled BYOK model")
                })?;
            let path =
                bridge_services::byok::endpoint_for_model(provider.protocol, &model_ref.model_id)
                    .map_err(|_| {
                    error(
                        ErrorCode::ByokProtocolUnsupported,
                        "Provider protocol is not enabled",
                    )
                })?;
            let endpoint = format!(
                "{}/{}",
                provider.base_url.trim_end_matches('/'),
                path.trim_start_matches('/')
            );
            let credential = self
                .scoped_resolver
                .issue_byok(
                    context,
                    self.snapshot.revision,
                    provider_id.clone(),
                    model_ref,
                    provider.protocol,
                    endpoint,
                    provider.auth_style,
                    provider.credential_ref.clone(),
                    model.clone(),
                    provider
                        .transport
                        .response_headers_timeout_ms
                        .div_ceil(1000),
                )
                .map_err(|code| error(code, "Scoped BYOK gateway issuance failed"))?;
            return PlatformVault::default()
                .put(reference, credential.bearer)
                .map_err(|_| {
                    error(
                        ErrorCode::OperationIndeterminate,
                        "Route created but scoped credential storage requires reconciliation",
                    )
                });
        }
        let model = destination
            .model
            .clone()
            .ok_or_else(|| error(ErrorCode::InvalidRequest, "Choose a model"))?;
        let rates = self
            .snapshot
            .catalog
            .iter()
            .find(|e| e.model == model && e.channel == Channel::Cheaper)
            .and_then(|e| e.rates.clone())
            .filter(|_| is_managed_credential(&credential_ref));
        let runtime = runtime_fingerprint(&context);
        let credential = self
            .scoped_resolver
            .issue(
                ThreadBinding {
                    byok_model: None,
                    managed: None,
                    context,
                    revision: self.snapshot.revision,
                    model,
                    model_parameters: destination.model_parameters.clone(),
                    reasoning_effort: destination.reasoning_effort,
                    credential_ref,
                    price_snapshot: rates,
                    provider_id: None,
                    model_ref: None,
                    protocol: None,
                    endpoint_identity: None,
                    auth_style: None,
                    response_headers_timeout_secs: 180,
                },
                &DeveloperProbeTransport {
                    exact_build: runtime,
                    explicitly_authorized: true,
                    request_max_retries: 0,
                    stream_max_retries: 0,
                    supports_websockets: false,
                },
            )
            .map_err(|code| error(code, "Scoped route issuance failed"))?;
        PlatformVault::default()
            .put(reference, credential.bearer)
            .map_err(|_| {
                error(
                    ErrorCode::OperationIndeterminate,
                    "Chat created; credential storage requires reconciliation",
                )
            })
    }
    fn fresh_route(
        &mut self,
        request: &MutationEnvelope,
        result: &mut OperationResult,
        session: &mut DesktopUiSession,
        visible_composer: Option<String>,
    ) -> Result<(), SafeError> {
        match &request.command {
            Command::ReturnNative => {
                let Some(composer) = visible_composer.as_deref() else {
                    return Err(error(
                        ErrorCode::ContextChanged,
                        "Select an available local draft",
                    ));
                };
                result.state = OperationState::Applying;
                self.store.store(result)?;
                let status = session
                    .disarm_empty_chat(composer, &request.operation_id)
                    .map_err(|_| {
                        error(
                            ErrorCode::OperationIndeterminate,
                            "Checking the draft return to Codex",
                        )
                    })?;
                if let Err(failure) = self.apply_draft_native_return(status) {
                    result.state = OperationState::Failed;
                    return Err(failure);
                }
                self.snapshot.selected = Destination {
                    hosted_selection: None,
                    model_parameters: Default::default(),
                    reasoning_effort: None,
                    route: Route::Native,
                    model: None,
                    policy: None,
                    provider_id: None,
                    model_ref: None,
                };
                self.snapshot.desired = self.snapshot.selected.clone();
                self.snapshot.engine_acknowledged = false;
                Ok(())
            }
            Command::RoutePrepare { destination, .. } => {
                if destination.route == Route::Byok {
                    let Some(model_ref) = destination.model_ref.as_ref() else {
                        return Err(error(ErrorCode::InvalidRequest, "Choose a BYOK model"));
                    };
                    let provider_id = destination
                        .provider_id
                        .as_ref()
                        .unwrap_or(&model_ref.provider_id);
                    let provider = self
                        .snapshot
                        .byok
                        .as_ref()
                        .and_then(|p| p.providers.iter().find(|p| &p.id == provider_id))
                        .ok_or_else(|| {
                            error(
                                ErrorCode::ByokProviderUnavailable,
                                "BYOK provider is unavailable",
                            )
                        })?;
                    if !provider.enabled || !provider.credential_available() {
                        return Err(error(
                            ErrorCode::ByokCredentialMissing,
                            "Add this provider key in Models before routing",
                        ));
                    }
                    if !provider.models.iter().any(|m| {
                        m.id == model_ref.model_id
                            && m.enabled
                            && !matches!(
                                m.lifecycle,
                                ModelLifecycle::Retired | ModelLifecycle::Deprecated
                            )
                    }) {
                        return Err(error(
                            ErrorCode::ByokModelUnpriced,
                            "Choose an enabled BYOK model",
                        ));
                    }
                } else if destination.route == Route::Shtabium {
                    self.validate_hosted(destination)?;
                } else if destination.route != Route::Development || destination.model.is_none() {
                    return Err(error(
                        ErrorCode::UnsupportedBuild,
                        "Select an Shtabium API development model",
                    ));
                }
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
                let composer = visible_composer.as_deref().ok_or_else(|| {
                    error(ErrorCode::ContextChanged, "Select an available local draft")
                })?;
                let (identity, native_model) = session
                    .prepare_empty_chat(&request.operation_id, composer)
                    .map_err(|_| route_unavailable())?;
                self.routes.fresh.clear();
                self.routes.fresh.insert(
                    request.operation_id.clone(),
                    (
                        identity,
                        destination.clone(),
                        native_model,
                        self.developer_credential_ref.clone(),
                    ),
                );
                self.snapshot.visible = VisibleConversation {
                    composer_id: Some(composer.into()),
                    ..VisibleConversation::default()
                };
                result.preview = Some(Preview {
                    source: self.snapshot.context.clone(),
                    destination: destination.clone(),
                    content_transfer: false,
                    restart_required: false,
                    summary_id: None,
                    missing_history: vec![],
                    expires_at: None,
                });
                Ok(())
            }
            Command::RouteCommit {
                prepared_operation_id,
                ..
            } => {
                let (identity, destination, native_model, credential_ref) = self
                    .routes
                    .fresh
                    .get(prepared_operation_id)
                    .cloned()
                    .ok_or_else(|| {
                        error(
                            ErrorCode::ContextChanged,
                            "The route preview expired. Choose the route again; no chat or turn was created.",
                        )
                    })?;
                if visible_composer.as_deref() != Some(identity.as_str()) {
                    return Err(error(
                        ErrorCode::ContextChanged,
                        "Selected draft changed. Choose the route on the current draft.",
                    ));
                }
                let (address, _gateway) = self
                    .gateway
                    .as_ref()
                    .ok_or_else(|| error(ErrorCode::UpstreamUnavailable, "Gateway unavailable"))?
                    .clone();
                {
                    let mut setup = self.snapshot.context.clone();
                    setup.thread_id = Some(ThreadId(request.operation_id.0.clone()));
                    setup.session_id = Some(SessionId(request.operation_id.0.clone()));
                    let (candidate, _reference) = command_thread_provider_candidate(
                        &setup,
                        address.port(),
                        &std::env::current_exe().map_err(|_| {
                            error(ErrorCode::UnsupportedBuild, "Executable unavailable")
                        })?,
                    )?;
                    let model_id = destination
                        .model
                        .as_ref()
                        .map(|model| serde_json::to_value(model).unwrap())
                        .or_else(|| {
                            destination
                                .model_ref
                                .as_ref()
                                .map(|model| serde_json::json!(model.model_id))
                        })
                        .ok_or_else(|| error(ErrorCode::InvalidRequest, "Choose a model"))?;
                    self.ensure_thread_provider(&candidate)?;
                    result.state = OperationState::Applying;
                    self.store.store(result)?;
                    // Retain the intended identity before the CDP write. A lost
                    // reply is settled by reading adapter state, never re-arming.
                    self.routes.armed = Some(ArmedRoute {
                        commit_operation: request.operation_id.clone(),
                        confirmed: false,
                        operation: prepared_operation_id.clone(),
                        composer: identity,
                        context: setup,
                        destination: destination.clone(),
                        native_model,
                        provider: candidate.provider_id().into(),
                        credential_ref,
                    });
                    let armed_composer = session
                        .arm_empty_chat(
                            prepared_operation_id,
                            &candidate,
                            model_id.as_str().unwrap(),
                        )
                        .map_err(|_| {
                            error(
                                ErrorCode::OperationIndeterminate,
                                "Checking the prepared composer route; no chat or turn was created",
                            )
                        })?;
                    self.snapshot.visible = VisibleConversation {
                        composer_id: Some(armed_composer.clone()),
                        ..VisibleConversation::default()
                    };
                    self.routes.armed.as_mut().unwrap().composer = armed_composer;
                    self.routes.armed.as_mut().unwrap().confirmed = true;
                    self.routes.fresh.remove(prepared_operation_id);
                    self.snapshot.selected = destination.clone();
                    self.snapshot.desired = destination;
                    self.snapshot.engine_acknowledged = false;
                    self.snapshot.observed_route = None;
                    Ok(())
                }
            }
            _ => Err(error(
                ErrorCode::InvalidRequest,
                "This operation requires a saved local chat",
            )),
        }
    }
}

impl Control {
    pub(crate) fn reasoning_command(
        &mut self,
        request: &MutationEnvelope,
    ) -> Result<(), SafeError> {
        let Command::ReasoningSet {
            parameters,
            model,
            effort,
            thread_id,
            composer_id,
        } = &request.command
        else {
            return Err(error(
                ErrorCode::InvalidRequest,
                "Invalid reasoning command",
            ));
        };
        if !bridge_services::catalog::reasoning(model)
            .levels
            .contains(effort)
        {
            return Err(error(
                ErrorCode::InvalidRequest,
                "Unsupported model thinking level",
            ));
        }
        let mut session = session(self)?;
        let response = (|| {
            let (visible, provider, _) = session.visible_conversation().map_err(|_| {
                error(
                    ErrorCode::ContextChanged,
                    "Selected conversation unavailable",
                )
            })?;
            if visible.thread_id != *thread_id
                || visible.composer_id != *composer_id
                || visible.thread_id.is_none()
                || !provider.starts_with("shtabium_bridge_thread_")
            {
                return Err(error(
                    ErrorCode::ContextChanged,
                    "Conversation changed; select its thinking level again",
                ));
            }
            let mut context = request.context.clone();
            context.thread_id = thread_id.clone();
            let key = format!(
                "{}:{}:{}",
                context.installation_id.0,
                context.host_id.0,
                thread_id.as_ref().unwrap().0
            );
            let record = self
                .store
                .metadata("route_binding", &key)?
                .ok_or_else(|| error(ErrorCode::ContextChanged, "Saved route unavailable"))?;
            let bridge_storage::MetadataRecord::RouteBinding {
                mut destination,
                native_model,
                provider_id,
                developer_credential_ref,
                ..
            } = serde_json::from_value(record)
                .map_err(|_| error(ErrorCode::ContextChanged, "Saved route unavailable"))?
            else {
                return Err(error(ErrorCode::ContextChanged, "Saved route unavailable"));
            };
            if destination.route != Route::Development || destination.model.as_ref() != Some(model)
            {
                return Err(error(
                    ErrorCode::ContextChanged,
                    "Model changed; review its thinking level",
                ));
            }
            // These preferences are consumed only when the resolver admits a new
            // request. Existing FrozenRequests own independent copies. No native
            // thread setting/turn is mutated, so active output/tools need not wait.
            destination.reasoning_effort = Some(*effort);
            if let Some(parameters) = parameters {
                validate_model_parameters(model, parameters)
                    .map_err(|code| error(code, "Unsupported model settings"))?;
                destination.model_parameters = parameters.clone();
            }
            // Persist intent first; in-memory binding update is idempotent.
            self.persist_route(
                &context,
                &destination,
                native_model,
                provider_id,
                developer_credential_ref,
            )?;
            self.scoped_resolver
                .set_reasoning(&context, model, *effort, parameters.as_ref())
                .map_err(|code| {
                    error(
                        code,
                        "Thinking level is saved; reconnect this route before sending",
                    )
                })?;
            self.routes
                .children
                .insert(thread_id.clone().unwrap(), destination.clone());
            self.snapshot.selected = destination.clone();
            self.snapshot.desired = destination;
            Ok(())
        })();
        self.routes.session = Some(session);
        response
    }
}

#[cfg(test)]
mod operation_tests {
    use super::*;

    #[test]
    fn route_selection_uses_the_request_and_live_chat_not_a_previous_window_cache() {
        let root = tempfile::tempdir().unwrap();
        let mut control = Control::open(root.path().into(), false).unwrap();
        control.routes.visible_thread = Some(ThreadId("previous-window".into()));
        let mut request = MutationEnvelope {
            api_version: 1,
            operation_id: OperationId("route-current".into()),
            context: control.snapshot.context.clone(),
            expected_visible_thread: Some(ThreadId("current-chat".into())),
            expected_visible_composer: None,
            expected_revision: control.snapshot.revision,
            command: Command::ReturnNative,
        };
        let mut live = VisibleConversation {
            thread_id: Some(ThreadId("current-chat".into())),
            ..VisibleConversation::default()
        };
        assert!(selected_chat_matches(&request, &live));
        live.thread_id = Some(ThreadId("another-chat".into()));
        assert!(!selected_chat_matches(&request, &live));
        request.context.host_id = HostId("another-window".into());
        assert!(!selected_chat_matches(&request, &live));
        live.thread_id = None;
        assert!(!selected_chat_matches(&request, &live));
        request.expected_visible_thread = None;
        request.expected_visible_composer = Some("original-draft".into());
        live.composer_id = Some("replacement-draft".into());
        assert!(!selected_chat_matches(&request, &live));
        live.composer_id = Some("original-draft".into());
        assert!(selected_chat_matches(&request, &live));
    }

    #[test]
    fn delayed_native_return_receipt_does_not_clear_a_newer_arm() {
        let root = tempfile::tempdir().unwrap();
        let mut control = Control::open(root.path().into(), false).unwrap();
        let new_arm = OperationId("new-preparation".into());
        control.routes.armed = Some(ArmedRoute {
            commit_operation: OperationId("new-commit".into()),
            confirmed: true,
            operation: new_arm.clone(),
            composer: "draft".into(),
            context: control.snapshot.context.clone(),
            destination: control.snapshot.selected.clone(),
            native_model: None,
            provider: "new-provider".into(),
            credential_ref: CredentialRef("new-key".into()),
        });
        control
            .apply_draft_native_return(DraftNativeReturn::Committed {
                released_arm: Some(OperationId("previous-preparation".into())),
            })
            .unwrap();
        assert_eq!(control.routes.armed.as_ref().unwrap().operation, new_arm);
        control
            .apply_draft_native_return(DraftNativeReturn::Committed {
                released_arm: Some(new_arm),
            })
            .unwrap();
        assert!(control.routes.armed.is_none());
        assert_eq!(
            control
                .apply_draft_native_return(DraftNativeReturn::NotStarted)
                .unwrap_err()
                .code,
            ErrorCode::ContextChanged,
        );
    }

    #[test]
    fn created_route_receipt_remains_committed_after_armed_state_is_released() {
        let root = tempfile::tempdir().unwrap();
        let mut control = Control::open(root.path().into(), false).unwrap();
        let request = MutationEnvelope {
            api_version: 1,
            operation_id: OperationId("lost-arm-reply".into()),
            context: control.snapshot.context.clone(),
            expected_visible_thread: None,
            expected_visible_composer: None,
            expected_revision: 0,
            command: Command::RouteCommit {
                prepared_operation_id: OperationId("prepared".into()),
                context_version: None,
            },
        };
        let mut result = control.store.accept(&request).unwrap();
        result.state = OperationState::Indeterminate;
        result.snapshot = Some(control.snapshot.clone());
        control.store.store(&result).unwrap();
        let mut destination = control.snapshot.selected.clone();
        destination.route = Route::Development;
        destination.model = Some(ModelId::Sol);
        control
            .settle_created_route_operation(
                &request.operation_id,
                &destination,
                "stabilized-composer",
            )
            .unwrap();
        assert!(control.routes.armed.is_none());
        let result = control.store.get(&request.operation_id).unwrap().unwrap();
        assert_eq!(result.state, OperationState::Committed);
        assert_eq!(result.snapshot.as_ref().unwrap().selected, destination);
        assert_eq!(
            result.snapshot.unwrap().visible.composer_id.as_deref(),
            Some("stabilized-composer")
        );
    }
}
