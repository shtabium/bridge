//! External gateway with an initially empty scoped resolver. Credentials are issued
//! only by privileged route wiring after exact-build safe-boundary checks.
use crate::control::Control;
use bridge_core::{seams::RequestMetadataRepository, *};
use bridge_gateway::*;
use bridge_platform::vault::{CredentialVault, PlatformVault, Secret};
use bridge_services::usage::estimate;
use bridge_services::{
    responses::{ResponsesAdapter, endpoint_for, is_managed_credential},
    usage::Counters,
};
use bridge_storage::MetadataRecord;
use std::sync::{Arc, Mutex, Weak};
struct VaultSource(Weak<Mutex<Control>>);
impl CredentialSource for VaultSource {
    fn get_for(&self, request: &FrozenRequest) -> Result<Secret, ErrorCode> {
        if let Some(managed) = &request.managed {
            if bridge_services::hosted::BackendMode::configured()
                != Ok(bridge_services::hosted::BackendMode::Hosted)
            {
                return Err(ErrorCode::AuthRequired);
            }
            return bridge_services::access::inference_secret(
                &PlatformVault::default(),
                &request.credential_ref.0,
                &managed.selection.access_id,
                request.endpoint_identity.as_deref().unwrap_or(""),
            )
            .map_err(|_| ErrorCode::AuthRequired);
        }
        if request.destination.route == Route::Byok {
            let provider = request
                .provider_id
                .as_ref()
                .ok_or(ErrorCode::AuthRequired)?;
            if request.credential_ref.0 != format!("byok.{provider}") {
                return Err(ErrorCode::AuthRequired);
            }
            let owner = self.0.upgrade().ok_or(ErrorCode::AuthRequired)?;
            let locked = owner.lock().map_err(|_| ErrorCode::AuthRequired)?;
            let configured = locked
                .snapshot
                .byok
                .as_ref()
                .and_then(|p| p.providers.iter().find(|p| &p.id == provider))
                .filter(|p| p.enabled && p.credential_available())
                .ok_or(ErrorCode::ByokCredentialMissing)?;
            if configured.allow_insecure_loopback
                && bridge_services::byok::is_loopback(&configured.base_url)
            {
                return PlatformVault::default()
                    .get(&request.credential_ref.0)
                    .or_else(|_| Secret::new(b"bridge-local-no-auth".to_vec()))
                    .map_err(|_| ErrorCode::AuthRequired);
            }
            return PlatformVault::default()
                .get(&request.credential_ref.0)
                .map_err(|_| ErrorCode::AuthRequired);
        }
        self.get(&request.credential_ref)
    }
    fn get(&self, reference: &CredentialRef) -> Result<Secret, ErrorCode> {
        if !is_managed_credential(reference)
            || bridge_services::hosted::BackendMode::configured()
                != Ok(bridge_services::hosted::BackendMode::Demo)
        {
            return Err(ErrorCode::AuthRequired);
        }
        PlatformVault::default()
            .get(&reference.0)
            .map_err(|_| ErrorCode::AuthRequired)
    }
}
struct DeveloperSink(Weak<Mutex<Control>>);
impl MetadataSink for DeveloperSink {
    fn history_recovery_message(&self) -> String {
        let language = self.0.upgrade().and_then(|owner| {
            owner
                .lock()
                .ok()
                .map(|control| crate::language::read(&control.base))
        });
        crate::language::history_recovery_message(language.as_ref())
    }

    fn reviewed_context(&self, request: &FrozenRequest) -> Option<String> {
        use bridge_core::summary::SummaryContentStore;
        let owner = self.0.upgrade()?;
        let base = owner.lock().ok()?.base.clone();
        let id = crate::summaries::transfer_id(&request.context)?;
        let store = crate::summaries::ProtectedSummaryFiles::new(&base).ok()?;
        String::from_utf8(store.read(&id).ok()?).ok()
    }
    fn provider_continuation(
        &self,
        request: &FrozenRequest,
        origin: &str,
        item: &str,
    ) -> Result<Option<serde_json::Value>, ErrorCode> {
        let owner = self.0.upgrade().ok_or(ErrorCode::OperationIndeterminate)?;
        let control = owner
            .lock()
            .map_err(|_| ErrorCode::OperationIndeterminate)?;
        control
            .store
            .provider_continuation(&request.context, origin, item)
            .map_err(|e| e.code)
    }
    fn save_provider_continuation(
        &self,
        request: &FrozenRequest,
        origin: &str,
        item: &str,
        value: &serde_json::Value,
    ) -> Result<(), ErrorCode> {
        let owner = self.0.upgrade().ok_or(ErrorCode::OperationIndeterminate)?;
        let mut control = owner
            .lock()
            .map_err(|_| ErrorCode::OperationIndeterminate)?;
        control
            .store
            .put_provider_continuation(&request.context, origin, item, value)
            .map_err(|e| e.code)
    }
    fn prepare_compaction(
        &self,
        request: &mut FrozenRequest,
        body: &serde_json::Value,
    ) -> Result<(), ErrorCode> {
        if request.destination.route != Route::Byok {
            return Err(ErrorCode::InvalidRequest);
        }
        let owner = self.0.upgrade().ok_or(ErrorCode::OperationIndeterminate)?;
        let control = owner
            .lock()
            .map_err(|_| ErrorCode::OperationIndeterminate)?;
        let provider = control
            .snapshot
            .byok
            .as_ref()
            .and_then(|profile| {
                profile
                    .providers
                    .iter()
                    .find(|p| Some(&p.id) == request.provider_id.as_ref())
            })
            .ok_or(ErrorCode::ByokProviderUnavailable)?;
        let source_model = request
            .model_ref
            .as_ref()
            .ok_or(ErrorCode::InvalidRequest)?;
        let source_path =
            bridge_services::byok::endpoint_for_model(provider.protocol, &source_model.model_id)
                .map_err(|_| ErrorCode::ByokProtocolUnsupported)?;
        if request.credential_ref != provider.credential_ref
            || request.protocol != Some(provider.protocol)
            || request.auth_style != Some(provider.auth_style)
            || source_model.provider_id != provider.id
            || request.endpoint_identity.as_deref()
                != Some(
                    format!("{}{}", provider.base_url.trim_end_matches('/'), source_path).as_str(),
                )
        {
            return Err(ErrorCode::AuthRequired);
        }
        let tokens = (control.snapshot.context.installation_id == request.context.installation_id
            && control.snapshot.context.host_id == request.context.host_id
            && control.snapshot.visible.thread_id == request.context.thread_id)
            .then_some(control.snapshot.visible.context_tokens)
            .flatten();
        let model = bridge_services::compaction::select_model(provider, tokens, body)?;
        request.model_ref = Some(ModelRef {
            provider_id: provider.id.clone(),
            model_id: model.id.clone(),
        });
        let path = bridge_services::byok::endpoint_for_model(provider.protocol, &model.id)
            .map_err(|_| ErrorCode::ByokProtocolUnsupported)?;
        request.endpoint_identity = Some(format!(
            "{}{}",
            provider.base_url.trim_end_matches('/'),
            path
        ));
        request.price_snapshot = model.pricing.clone();
        bridge_services::byok_pricing::freeze_time(&mut request.price_snapshot);
        request.byok_model = Some(model);
        Ok(())
    }
    fn admit(&self, request: &FrozenRequest) -> Result<(), ErrorCode> {
        if let Some(managed) = &request.managed {
            let owner = self.0.upgrade().ok_or(ErrorCode::OperationIndeterminate)?;
            let locked = owner
                .lock()
                .map_err(|_| ErrorCode::OperationIndeterminate)?;
            if locked.backend_mode != bridge_services::hosted::BackendMode::Hosted
                || request.context.thread_id.is_none()
                || request.destination.route != Route::Shtabium
                || !crate::account::identity_key()
                    .is_ok_and(|(_, customer)| customer == managed.customer_id)
            {
                return Err(ErrorCode::AuthRequired);
            }
            return Ok(());
        }
        if request.destination.route == Route::Byok {
            let owner = self.0.upgrade().ok_or(ErrorCode::OperationIndeterminate)?;
            let locked = owner
                .lock()
                .map_err(|_| ErrorCode::OperationIndeterminate)?;
            let provider = locked
                .snapshot
                .byok
                .as_ref()
                .and_then(|p| {
                    p.providers
                        .iter()
                        .find(|p| Some(&p.id) == request.provider_id.as_ref())
                })
                .filter(|p| p.enabled && p.credential_available())
                .ok_or(ErrorCode::ByokCredentialMissing)?;
            let model = request
                .model_ref
                .as_ref()
                .and_then(|r| {
                    provider.models.iter().find(|m| {
                        m.id == r.model_id
                            && m.enabled
                            && !matches!(
                                m.lifecycle,
                                ModelLifecycle::Retired | ModelLifecycle::Deprecated
                            )
                    })
                })
                .ok_or(ErrorCode::ByokProviderUnavailable)?;
            let path = bridge_services::byok::endpoint_for_model(provider.protocol, &model.id)
                .map_err(|_| ErrorCode::ByokProtocolUnsupported)?;
            let endpoint = format!("{}{}", provider.base_url.trim_end_matches('/'), path);
            if request.context.thread_id.is_none()
                || request.credential_ref != provider.credential_ref
                || request.endpoint_identity.as_deref() != Some(endpoint.as_str())
            {
                return Err(ErrorCode::AuthRequired);
            }
            return Ok(());
        }
        if self
            .0
            .upgrade()
            .ok_or(ErrorCode::OperationIndeterminate)?
            .lock()
            .map_err(|_| ErrorCode::OperationIndeterminate)?
            .backend_mode
            != bridge_services::hosted::BackendMode::Demo
        {
            return Err(ErrorCode::AuthRequired);
        }
        if request.destination.route != Route::Development
            || request.context.thread_id.is_none()
            || endpoint_for(&request.credential_ref).is_none()
        {
            return Err(ErrorCode::InvalidRequest);
        }
        Ok(())
    }
    fn record(
        &self,
        request: &FrozenRequest,
        outcome: RequestOutcome,
        counters: Option<Counters>,
        upstream_id: Option<&str>,
    ) -> Result<(), ErrorCode> {
        let owner = self.0.upgrade().ok_or(ErrorCode::OperationIndeterminate)?;
        let mut control = owner
            .lock()
            .map_err(|_| ErrorCode::OperationIndeterminate)?;
        if let Some(managed) = &request.managed {
            let previous = control
                .store
                .metadata("managed_request", &request.request_id.0)
                .map_err(|e| e.code)?;
            let previous = previous.and_then(|v| serde_json::from_value::<MetadataRecord>(v).ok());
            let (mut usage, receipt_revision, terminal) = match previous {
                Some(MetadataRecord::ManagedRequest {
                    usage,
                    receipt_revision,
                    terminal,
                    ..
                }) => (usage, receipt_revision, terminal),
                _ => (
                    Usage {
                        byok_details: None,
                        input_tokens: None,
                        cached_input_tokens: None,
                        output_tokens: None,
                        reasoning_tokens: None,
                        cost: None,
                        state: CostState::Pending,
                        authority: Authority::ServerAuthoritative,
                    },
                    0,
                    false,
                ),
            };
            if let Some(counters) = counters {
                if !terminal
                    && outcome == RequestOutcome::CompletionObserved
                    && let Some(cost) = managed.price.as_ref().and_then(|price| {
                        bridge_services::hosted_usage::estimate_price(&counters, price)
                    })
                {
                    usage.cost = Some(cost);
                    usage.state = CostState::Estimated;
                    usage.authority = Authority::DirectEstimate;
                }
                usage.input_tokens = counters.input;
                usage.cached_input_tokens = counters.cached_input;
                usage.output_tokens = counters.output;
                usage.reasoning_tokens = counters.reasoning;
            }
            control
                .store
                .put_record(
                    &request.request_id.0,
                    &MetadataRecord::ManagedRequest {
                        request: request.request_id.clone(),
                        context: request.context.clone(),
                        access_id: managed.selection.access_id.clone(),
                        customer_id: managed.customer_id.clone(),
                        server_request_id: upstream_id.map(str::to_owned),
                        usage: usage.clone(),
                        receipt_revision,
                        terminal,
                    },
                )
                .map_err(|e| e.code)?;
            control
                .store
                .record(&request.request_id, &request.context, &usage)
                .map_err(|e| e.code)?;
            if control.routes.visible_thread == request.context.thread_id {
                let (total, metrics) = control
                    .store
                    .usage_totals(&request.context)
                    .map_err(|e| e.code)?;
                control.snapshot.usage = total;
                control.snapshot.metrics = metrics;
                if outcome == RequestOutcome::CompletionObserved {
                    control.snapshot.observed_route = Some(Route::Shtabium);
                }
            }
            // Usage is local immediately; account balance/catalog keep their
            // coalesced background cadence rather than refreshing per chunk/call.
            control
                .usage_dirty
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            return Ok(());
        }
        let counters = counters.unwrap_or_default();
        let cost = if outcome == RequestOutcome::CompletionObserved {
            request
                .price_snapshot
                .as_ref()
                .and_then(|rates| estimate(&counters, rates))
        } else {
            None
        };
        let usage = Usage {
            byok_details: request
                .price_snapshot
                .as_ref()
                .and_then(|rates| bridge_services::byok_pricing::details(&counters, rates)),
            input_tokens: counters.input,
            cached_input_tokens: counters.cached_input,
            output_tokens: counters.output,
            reasoning_tokens: counters.reasoning,
            state: if cost.is_some() {
                CostState::Estimated
            } else {
                CostState::Unavailable
            },
            cost,
            authority: Authority::DirectEstimate,
        };
        control
            .store
            .put_record(
                &request.request_id.0,
                &MetadataRecord::Attempt {
                    request: request.request_id.clone(),
                    attempt: request.attempt_id.clone(),
                    context: request.context.clone(),
                    turn: request.turn_id.clone(),
                    model: request.destination.model.clone(),
                    route: request.destination.route.clone(),
                    route_revision: request.revision,
                    policy: request.policy_id.clone(),
                    rates: request.price_snapshot.clone(),
                    lifecycle: format!("{outcome:?}"),
                    upstream: upstream_id.map(|id| UpstreamRequestId(id.into())),
                    counters: Some(usage.clone()),
                },
            )
            .map_err(|e| e.code)?;
        control
            .store
            .record(&request.request_id, &request.context, &usage)
            .map_err(|e| e.code)?;
        if usage.cost.is_some()
            && control.backend_mode == bridge_services::hosted::BackendMode::Demo
        {
            control
                .store
                .record_developer_expense(&request.request_id, &request.context, &usage)
                .map_err(|e| e.code)?;
        }
        if control.backend_mode == bridge_services::hosted::BackendMode::Demo {
            control.snapshot.balance = control.store.developer_balance().map_err(|e| e.code)?;
        }
        let totals = control
            .store
            .usage_totals(&control.snapshot.context)
            .map_err(|e| e.code)?
            .1;
        control.snapshot.metrics.byok_total_spent = totals.byok_total_spent;
        control.snapshot.metrics.byok_unknown_cost_requests = totals.byok_unknown_cost_requests;
        control.snapshot.metrics.lifetime_tokens = totals.lifetime_tokens;
        control.snapshot.metrics.lifetime_known_tokens = totals.lifetime_known_tokens;
        control.snapshot.metrics.lifetime_unknown_requests = totals.lifetime_unknown_requests;
        let current = &control.snapshot.context;
        if current.installation_id == request.context.installation_id
            && current.host_id == request.context.host_id
            && control.routes.visible_thread == request.context.thread_id
        {
            if outcome == RequestOutcome::CompletionObserved {
                control.snapshot.observed_route = Some(Route::Development);
            }
            let (total, metrics) = control
                .store
                .usage_totals(&request.context)
                .map_err(|e| e.code)?;
            control.snapshot.usage = total;
            control.snapshot.metrics = metrics;
        }
        control
            .usage_dirty
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
}
pub fn start(control: &Arc<Mutex<Control>>) -> Result<(), String> {
    crate::byok::start_connection_tests(control);
    crate::hosted_session::start(control)?;
    let runtime = tokio::runtime::Runtime::new().map_err(|_| "Gateway runtime unavailable")?;
    let base = control
        .lock()
        .map_err(|_| "Helper state unavailable")?
        .base
        .clone();
    let listener = crate::gateway_listener::bind(&base)?;
    listener
        .set_nonblocking(true)
        .map_err(|_| "Gateway socket setup unavailable")?;
    let listener = {
        let _entered = runtime.enter();
        tokio::net::TcpListener::from_std(listener)
            .map_err(|_| "Gateway socket setup unavailable")?
    };
    let address = listener
        .local_addr()
        .map_err(|_| "Gateway address unavailable")?;
    let state = GatewayState::new(
        address,
        control
            .lock()
            .map_err(|_| "Helper state unavailable")?
            .scoped_resolver
            .clone(),
        Arc::new(VaultSource(Arc::downgrade(control))),
        Arc::new(ResponsesAdapter::new().map_err(|_| "External adapter unavailable")?),
        Arc::new(DeveloperSink(Arc::downgrade(control))),
        GatewayLimits::default(),
    )
    .map_err(|_| "External gateway configuration invalid")?;
    {
        let mut control = control.lock().map_err(|_| "Helper state unavailable")?;
        if !control.snapshot.development_mode {
            bridge_codex::config::ConfigEditor::new(crate::codex_config()?, control.base.join("recovery"), true)
                .map_err(|_| "Provider selection recovery unavailable")?
                .recover_provider_selection()
                .map_err(|_| "Provider selection requires ownership-aware recovery; current settings were preserved")?;
        }
        control.gateway = Some((address, state.clone()));
        control.restore_saved_providers(address.port())?;
        control.restore_switch_barriers(&state)?;
    }
    std::thread::spawn(move || {
        runtime.block_on(async {
            let _ = axum::serve(listener, router(state)).await;
        })
    });
    Ok(())
}

#[cfg(test)]
pub(crate) fn test_gateway(control: &Control) -> GatewayState {
    GatewayState::new(
        "127.0.0.1:61488".parse().unwrap(),
        control.scoped_resolver.clone(),
        Arc::new(VaultSource(Weak::new())),
        Arc::new(ResponsesAdapter::new().unwrap()),
        Arc::new(DeveloperSink(Weak::new())),
        GatewayLimits::default(),
    )
    .unwrap()
}

#[cfg(test)]
mod byok_gateway_tests {
    use super::*;

    #[test]
    fn selecting_byok_resumes_gateway_after_previous_session_stopped_admission() {
        let root = tempfile::tempdir().unwrap();
        let control = Arc::new(Mutex::new(
            Control::open_mode(
                root.path().into(),
                false,
                bridge_services::hosted::BackendMode::Demo,
            )
            .unwrap(),
        ));
        let address = "127.0.0.1:61488".parse().unwrap();
        let state = GatewayState::new(
            address,
            control.lock().unwrap().scoped_resolver.clone(),
            Arc::new(VaultSource(Arc::downgrade(&control))),
            Arc::new(ResponsesAdapter::new().unwrap()),
            Arc::new(DeveloperSink(Arc::downgrade(&control))),
            GatewayLimits::default(),
        )
        .unwrap();
        state.stop_admission();
        assert!(!state.is_admitting());
        control.lock().unwrap().gateway = Some((address, state.clone()));
        control
            .lock()
            .unwrap()
            .select_launch_profile(Some("byok"))
            .unwrap();
        assert!(
            state.is_admitting(),
            "BYOK launch must not keep the previous session's shutdown latch"
        );
        state.stop_admission();
        control.lock().unwrap().shutdown = true;
        assert!(
            control
                .lock()
                .unwrap()
                .select_launch_profile(Some("byok"))
                .is_err()
        );
        assert!(
            !state.is_admitting(),
            "A real helper shutdown must stay closed"
        );
    }

    #[test]
    fn compaction_freezes_only_this_request_on_its_own_provider() {
        let root = tempfile::tempdir().unwrap();
        let control = Arc::new(Mutex::new(
            Control::open_mode(
                root.path().into(),
                false,
                bridge_services::hosted::BackendMode::Demo,
            )
            .unwrap(),
        ));
        let sink = DeveloperSink(Arc::downgrade(&control));
        let mut provider = crate::byok::profile()
            .providers
            .into_iter()
            .find(|p| p.protocol == ProviderProtocol::Responses)
            .unwrap();
        provider.enabled = true;
        provider.credential_status = CredentialStatus::Valid;
        let mut main = provider.models[0].clone();
        main.id = "main".into();
        main.enabled = true;
        main.parameters.clear();
        main.reasoning = None;
        main.pricing.as_mut().unwrap().byok_policy = None;
        main.pricing.as_mut().unwrap().input.decimal = "10".into();
        main.pricing.as_mut().unwrap().output.decimal = "10".into();
        let mut cheap = main.clone();
        cheap.id = "cheap-tested".into();
        cheap.pricing.as_mut().unwrap().input.decimal = "1".into();
        cheap.pricing.as_mut().unwrap().output.decimal = "1".into();
        provider.models = vec![main.clone(), cheap.clone()];
        provider.available_models = Some(vec![main.id.clone(), cheap.id.clone()]);
        provider.last_test = Some(ByokConnectionTest {
            full_test: None,
            models: provider
                .models
                .iter()
                .map(|m| ByokModelTest {
                    model_id: m.id.clone(),
                    success: true,
                    tested_at: "synthetic".into(),
                    elapsed_ms: 1,
                    error_code: None,
                })
                .collect(),
            tested_at: "synthetic".into(),
            success: true,
            elapsed_ms: 2,
            error_code: None,
        });
        let mut context = control.lock().unwrap().snapshot.context.clone();
        context.thread_id = Some(ThreadId("scoped-thread".into()));
        let reference = ModelRef {
            provider_id: provider.id.clone(),
            model_id: main.id.clone(),
        };
        let mut request = FrozenRequest {
            context: context.clone(),
            request_id: RequestId("compact-test".into()),
            attempt_id: AttemptId("compact-attempt".into()),
            turn_id: None,
            destination: Destination {
                route: Route::Byok,
                model: None,
                policy: None,
                provider_id: Some(provider.id.clone()),
                model_ref: Some(reference.clone()),
                hosted_selection: None,
                reasoning_effort: None,
                model_parameters: Default::default(),
            },
            policy_id: None,
            revision: 1,
            credential_ref: provider.credential_ref.clone(),
            price_snapshot: main.pricing.clone(),
            provider_id: Some(provider.id.clone()),
            model_ref: Some(reference),
            protocol: Some(provider.protocol),
            endpoint_identity: Some(format!(
                "{}/responses",
                provider.base_url.trim_end_matches('/')
            )),
            auth_style: Some(provider.auth_style),
            response_headers_timeout_secs: provider
                .transport
                .response_headers_timeout_ms
                .div_ceil(1000),
            managed: None,
            byok_model: Some(main),
        };
        let destination = request.destination.clone();
        let mut wrong_provider = provider.clone();
        wrong_provider.id = "other-provider".into();
        wrong_provider.models[1]
            .pricing
            .as_mut()
            .unwrap()
            .input
            .decimal = "0".into();
        {
            let mut locked = control.lock().unwrap();
            locked.snapshot.byok = Some(crate::byok::profile());
            locked.snapshot.byok.as_mut().unwrap().providers = vec![wrong_provider, provider];
        }
        for status in [
            CredentialStatus::Present,
            CredentialStatus::Unknown,
            CredentialStatus::Checking,
            CredentialStatus::Valid,
        ] {
            let mut locked = control.lock().unwrap();
            let provider = &mut locked.snapshot.byok.as_mut().unwrap().providers[1];
            provider.credential_status = status;
            provider.last_test = None;
            drop(locked);
            sink.admit(&request).unwrap();
        }
        for status in [
            CredentialStatus::Missing,
            CredentialStatus::Invalid,
            CredentialStatus::Revoked,
        ] {
            control
                .lock()
                .unwrap()
                .snapshot
                .byok
                .as_mut()
                .unwrap()
                .providers[1]
                .credential_status = status;
            assert_eq!(sink.admit(&request), Err(ErrorCode::ByokCredentialMissing));
        }
        control
            .lock()
            .unwrap()
            .snapshot
            .byok
            .as_mut()
            .unwrap()
            .providers[1]
            .credential_status = CredentialStatus::Unknown;
        sink.prepare_compaction(
            &mut request,
            &serde_json::json!({"model":"main","input":"synthetic history"}),
        )
        .unwrap();
        assert_eq!(request.model_ref.as_ref().unwrap().model_id, "cheap-tested");
        assert_eq!(
            request.model_ref.as_ref().unwrap().provider_id,
            destination.provider_id.clone().unwrap()
        );
        assert_eq!(request.destination, destination);
        assert_eq!(request.context, context);
        assert_eq!(request.byok_model.as_ref().unwrap().id, "cheap-tested");
        sink.admit(&request).unwrap();
    }

    #[test]
    fn startup_reconciles_only_completed_unpriced_byok_with_frozen_rates() {
        let root = tempfile::tempdir().unwrap();
        let mut control = Control::open_mode(
            root.path().into(),
            false,
            bridge_services::hosted::BackendMode::Demo,
        )
        .unwrap();
        let mut context = control.snapshot.context.clone();
        context.thread_id = Some(ThreadId("historical-byok".into()));
        let provider = crate::byok::bundled_providers()
            .into_iter()
            .find(|p| p.id == "openai")
            .unwrap();
        let mut rates = provider.models[0].pricing.clone().unwrap();
        rates.byok_policy.as_mut().unwrap().admitted_at = Some("2026-10-25T00:00:00Z".into());
        for (id, route, lifecycle, input, known) in [
            (
                "repair",
                Route::Byok,
                "CompletionObserved",
                Some(1000),
                None,
            ),
            (
                "known",
                Route::Byok,
                "CompletionObserved",
                Some(1000),
                Some("7"),
            ),
            ("interrupted", Route::Byok, "Unknown", Some(1000), None),
            ("no-input", Route::Byok, "CompletionObserved", None, None),
            (
                "hosted",
                Route::Shtabium,
                "CompletionObserved",
                Some(1000),
                None,
            ),
            (
                "other-host",
                Route::Byok,
                "CompletionObserved",
                Some(1000),
                None,
            ),
        ] {
            let mut owner = context.clone();
            if id == "other-host" {
                owner.host_id = HostId("other-host".into());
            }
            let usage = Usage {
                input_tokens: input,
                output_tokens: Some(20),
                cached_input_tokens: None,
                reasoning_tokens: None,
                byok_details: None,
                cost: known.map(|decimal| Money {
                    decimal: decimal.into(),
                    currency: "USD".into(),
                    scale: 6,
                    rounding: Rounding::HalfEven,
                }),
                authority: if route == Route::Shtabium {
                    Authority::ServerAuthoritative
                } else {
                    Authority::DirectEstimate
                },
                state: if known.is_some() {
                    CostState::Estimated
                } else {
                    CostState::Unavailable
                },
            };
            let request = RequestId(id.into());
            control
                .store
                .put_record(
                    id,
                    &MetadataRecord::Attempt {
                        request: request.clone(),
                        attempt: AttemptId(id.into()),
                        context: owner.clone(),
                        turn: None,
                        model: None,
                        route,
                        route_revision: 1,
                        policy: None,
                        rates: Some(rates.clone()),
                        lifecycle: lifecycle.into(),
                        upstream: None,
                        counters: Some(usage.clone()),
                    },
                )
                .unwrap();
            control.store.record(&request, &owner, &usage).unwrap();
        }
        drop(control);
        let mut control = Control::open_mode(
            root.path().into(),
            false,
            bridge_services::hosted::BackendMode::Demo,
        )
        .unwrap();
        let metrics = control.store.usage_totals(&context).unwrap().1;
        assert_eq!(metrics.byok_total_spent.unwrap().decimal, "7.011");
        assert_eq!(metrics.byok_unknown_cost_requests, Some(2));
        let repaired = control
            .store
            .metadata("attempt", "repair")
            .unwrap()
            .unwrap();
        assert_eq!(repaired["counters"]["cost"]["decimal"], "0.011");
        assert_eq!(repaired["counters"]["state"], "estimated");
        assert!(repaired["counters"]["cached_input_tokens"].is_null());
        for id in ["interrupted", "no-input", "hosted", "other-host"] {
            assert!(
                control.store.metadata("attempt", id).unwrap().unwrap()["counters"]["cost"]
                    .is_null(),
                "{id} must remain unchanged"
            );
        }
        assert_eq!(
            control
                .store
                .reconcile_byok_estimates(&context, bridge_services::usage::estimate_recorded)
                .unwrap(),
            0
        );
    }
    #[test]
    fn startup_repairs_recognized_discount_history_and_keeps_original_evidence() {
        let root = tempfile::tempdir().unwrap();
        let mut control = Control::open_mode(
            root.path().into(),
            false,
            bridge_services::hosted::BackendMode::Demo,
        )
        .unwrap();
        let mut context = control.snapshot.context.clone();
        context.thread_id = Some(ThreadId("discount-history".into()));
        let provider = crate::byok::bundled_providers()
            .into_iter()
            .find(|p| p.id == "openai")
            .unwrap();
        let mut rates = provider
            .models
            .iter()
            .find(|m| m.id == "gpt-6.1-sol")
            .unwrap()
            .pricing
            .clone()
            .unwrap();
        rates.version = "jsonc".into();
        rates.byok_policy.as_mut().unwrap().admitted_at = Some("2026-10-25T00:00:00Z".into());
        let original = rates.clone();
        rates.input.decimal = "0.04".into();
        rates.output.decimal = "0.2".into();
        rates.cached_input.as_mut().unwrap().decimal = "0.002".into();
        for v in &mut rates.byok_policy.as_mut().unwrap().variants {
            if v.input.decimal == original.input.decimal {
                v.input = rates.input.clone();
            }
            if v.output.decimal == original.output.decimal {
                v.output = rates.output.clone();
            }
            if v.cache_read.as_ref().unwrap().decimal
                == original.cached_input.as_ref().unwrap().decimal
            {
                v.cache_read = rates.cached_input.clone();
            }
        }
        let counters = Counters {
            input: Some(247430),
            cached_input: Some(247025),
            cache_creation: Some(402),
            output: Some(249),
            ..Default::default()
        };
        let old_cost = bridge_services::usage::estimate(&counters, &rates).unwrap();
        assert_eq!(old_cost.decimal, "0.00154897");
        let usage = Usage {
            input_tokens: counters.input,
            output_tokens: counters.output,
            cached_input_tokens: counters.cached_input,
            reasoning_tokens: None,
            byok_details: bridge_services::byok_pricing::details(&counters, &rates),
            cost: Some(old_cost),
            state: CostState::Estimated,
            authority: Authority::DirectEstimate,
        };
        for (id, route, lifecycle, host, custom) in [
            ("broken", Route::Byok, "CompletionObserved", "local", false),
            (
                "hosted",
                Route::Shtabium,
                "CompletionObserved",
                "local",
                false,
            ),
            ("interrupted", Route::Byok, "Unknown", "local", false),
            ("remote", Route::Byok, "CompletionObserved", "remote", false),
            ("custom", Route::Byok, "CompletionObserved", "local", true),
        ] {
            let mut owner = context.clone();
            owner.host_id = HostId(host.into());
            let mut rates = rates.clone();
            if custom {
                rates.byok_policy.as_mut().unwrap().variants[0]
                    .cache_write_30m
                    .as_mut()
                    .unwrap()
                    .decimal = "0.3".into();
            }
            let request = RequestId(id.into());
            control
                .store
                .put_record(
                    id,
                    &MetadataRecord::Attempt {
                        request: request.clone(),
                        attempt: AttemptId(id.into()),
                        context: owner.clone(),
                        turn: None,
                        model: None,
                        route,
                        route_revision: 1,
                        policy: None,
                        rates: Some(rates),
                        lifecycle: lifecycle.into(),
                        upstream: None,
                        counters: Some(usage.clone()),
                    },
                )
                .unwrap();
            control.store.record(&request, &owner, &usage).unwrap();
        }
        drop(control);
        let mut control = Control::open_mode(
            root.path().into(),
            false,
            bridge_services::hosted::BackendMode::Demo,
        )
        .unwrap();
        let repaired = control
            .store
            .metadata("attempt", "broken")
            .unwrap()
            .unwrap();
        assert_eq!(repaired["counters"]["cost"]["decimal"], "0.00056407");
        assert_eq!(
            control
                .store
                .metadata("byok_tariff_repair_v1", "broken")
                .unwrap()
                .unwrap()["usage"]["cost"]["decimal"],
            "0.00154897"
        );
        for id in ["hosted", "interrupted", "remote", "custom"] {
            assert_eq!(
                control.store.metadata("attempt", id).unwrap().unwrap()["counters"]["cost"]["decimal"],
                "0.00154897"
            );
            assert!(
                control
                    .store
                    .metadata("byok_tariff_repair_v1", id)
                    .unwrap()
                    .is_none()
            );
        }
        assert_eq!(
            control
                .store
                .repair_byok_tariffs(
                    &context,
                    bridge_services::byok_pricing::repair_recorded_discount
                )
                .unwrap(),
            0
        );
        drop(control);
        let control = Control::open_mode(
            root.path().into(),
            false,
            bridge_services::hosted::BackendMode::Demo,
        )
        .unwrap();
        assert_eq!(
            control
                .store
                .metadata("attempt", "broken")
                .unwrap()
                .unwrap()["counters"]["cost"]["decimal"],
            "0.00056407"
        );
    }
    #[test]
    fn byok_fork_records_running_and_completed_requests_with_real_store() {
        let root = tempfile::tempdir().unwrap();
        let control = Arc::new(Mutex::new(
            Control::open_mode(
                root.path().into(),
                false,
                bridge_services::hosted::BackendMode::Demo,
            )
            .unwrap(),
        ));
        let sink = DeveloperSink(Arc::downgrade(&control));
        for provider in crate::byok::profile().providers {
            for model in provider.models {
                let mut context = control.lock().unwrap().snapshot.context.clone();
                context.thread_id = Some(ThreadId("byok-fork-child".into()));
                let request = FrozenRequest {
                    context,
                    request_id: RequestId(format!("request-{}-{}", provider.id, model.id)),
                    attempt_id: AttemptId("attempt-fork".into()),
                    turn_id: None,
                    destination: Destination {
                        route: Route::Byok,
                        model: None,
                        policy: None,
                        provider_id: Some(provider.id.clone()),
                        model_ref: Some(ModelRef {
                            provider_id: provider.id.clone(),
                            model_id: model.id.clone(),
                        }),
                        hosted_selection: None,
                        reasoning_effort: None,
                        model_parameters: Default::default(),
                    },
                    policy_id: None,
                    revision: 1,
                    credential_ref: provider.credential_ref.clone(),
                    price_snapshot: model.pricing.clone(),
                    provider_id: Some(provider.id.clone()),
                    model_ref: Some(ModelRef {
                        provider_id: provider.id.clone(),
                        model_id: model.id.clone(),
                    }),
                    protocol: Some(provider.protocol),
                    endpoint_identity: Some(format!("{}/responses", provider.base_url)),
                    auth_style: Some(provider.auth_style),
                    response_headers_timeout_secs: provider
                        .transport
                        .response_headers_timeout_ms
                        .div_ceil(1000),
                    managed: None,
                    byok_model: Some(model.clone()),
                };
                sink.record(&request, RequestOutcome::Running, None, None)
                    .unwrap_or_else(|error| {
                        panic!("{} / {} running: {error:?}", provider.id, model.id)
                    });
                sink.record(
                    &request,
                    RequestOutcome::CompletionObserved,
                    Some(Counters {
                        input: Some(100),
                        output: Some(20),
                        ..Default::default()
                    }),
                    Some("upstream-test"),
                )
                .unwrap_or_else(|error| {
                    panic!("{} / {} completed: {error:?}", provider.id, model.id)
                });
            }
        }
    }
}
