//! Privileged developer-only issuer. Never expose this API through inference or renderer IPC.
//! A bearer identifies one frozen thread/provider, not a logical request or active UI tab.
//! It lives until explicit rotation/revocation or helper exit; elapsed time does
//! not silently break an open conversation.
use crate::{FrozenRequest, FrozenResolver};
use bridge_core::*;
use bridge_platform::vault::Secret;
use bridge_services::responses::is_managed_credential;
use std::{collections::HashMap, sync::Mutex};

/// Captured by the privileged helper after source-pinned provider preparation. This is
/// a developer probe attestation, not live qualification or permission to advertise support.
pub struct DeveloperProbeTransport {
    pub exact_build: String,
    pub explicitly_authorized: bool,
    pub request_max_retries: u32,
    pub stream_max_retries: u32,
    pub supports_websockets: bool,
}
#[derive(Clone)]
pub struct ThreadBinding {
    pub byok_model: Option<ByokModel>,
    pub managed: Option<bridge_services::managed::ManagedAdmission>,
    pub context: Context,
    pub revision: u32,
    pub model: ModelId,
    pub reasoning_effort: Option<ReasoningEffort>,
    pub model_parameters: std::collections::BTreeMap<String, String>,
    pub credential_ref: CredentialRef,
    pub price_snapshot: Option<Rates>,
    pub provider_id: Option<String>,
    pub model_ref: Option<ModelRef>,
    pub protocol: Option<ProviderProtocol>,
    pub endpoint_identity: Option<String>,
    pub auth_style: Option<ProviderAuthStyle>,
    pub response_headers_timeout_secs: u32,
}
/// No Debug or serialization: the local token belongs only in the scoped engine child
/// environment or another exact-schema privileged auth path, never renderer/config/logs.
pub struct IssuedThreadCredential {
    pub bearer: Secret,
}
#[derive(Default)]
pub struct ThreadScopedResolver {
    bindings: Mutex<HashMap<String, ActiveBinding>>,
    staged: Mutex<Vec<StagedSwitch>>,
}
struct StagedSwitch {
    context: Context,
    rebind: bool,
    replacement: Option<ThreadBinding>,
}
struct ActiveBinding {
    binding: ThreadBinding,
    staged: bool,
}
fn same_scope(a: &Context, b: &Context) -> bool {
    a.installation_id == b.installation_id && a.host_id == b.host_id && a.thread_id == b.thread_id
}
fn safe_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 256
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.:/".contains(&b))
}
fn random_identity(prefix: &str) -> Result<String, ErrorCode> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| ErrorCode::OperationIndeterminate)?;
    use std::fmt::Write;
    let mut value = String::with_capacity(prefix.len() + 64);
    value.push_str(prefix);
    for byte in bytes {
        write!(&mut value, "{byte:02x}").map_err(|_| ErrorCode::OperationIndeterminate)?;
    }
    Ok(value)
}
impl ThreadScopedResolver {
    fn validate_issue(
        binding: &ThreadBinding,
        transport: &DeveloperProbeTransport,
    ) -> Result<(), ErrorCode> {
        let bounded = |value: &str| !value.is_empty() && value.len() <= 256;
        if !transport.explicitly_authorized
            || !bounded(&transport.exact_build)
            || transport.request_max_retries != 0
            || transport.stream_max_retries != 0
            || transport.supports_websockets
            || binding
                .context
                .thread_id
                .as_ref()
                .is_none_or(|id| !bounded(&id.0))
            || !bounded(&binding.context.installation_id.0)
            || !bounded(&binding.context.host_id.0)
        {
            return Err(ErrorCode::UnsupportedBuild);
        }
        if !is_managed_credential(&binding.credential_ref) {
            let valid_provider = binding.provider_id.as_ref().is_some_and(|id| safe_id(id));
            let valid_model = binding.model_ref.as_ref().is_some_and(|m| {
                safe_id(&m.provider_id)
                    && if binding.managed.is_some() {
                        !m.model_id.is_empty()
                            && m.model_id.len() <= 256
                            && !m.model_id.chars().any(char::is_control)
                    } else {
                        safe_id(&m.model_id)
                    }
            });
            let valid_protocol = binding.protocol.is_some();
            if !valid_provider
                || !valid_model
                || !valid_protocol
                || binding
                    .endpoint_identity
                    .as_ref()
                    .is_none_or(|e| !safe_id(e))
            {
                return Err(ErrorCode::UnsupportedBuild);
            }
        }
        Ok(())
    }

    fn install(&self, binding: ThreadBinding, bearer: &str) -> Result<String, ErrorCode> {
        let mut staged = self
            .staged
            .lock()
            .map_err(|_| ErrorCode::OperationIndeterminate)?;
        let candidate = staged.iter().any(|old| old.context == binding.context);
        if !candidate
            && staged
                .iter()
                .any(|old| same_scope(&old.context, &binding.context))
        {
            return Err(ErrorCode::OperationIndeterminate);
        }
        let mut bindings = self
            .bindings
            .lock()
            .map_err(|_| ErrorCode::OperationIndeterminate)?;
        if let Some(transaction) = staged
            .iter_mut()
            .find(|old| old.context == binding.context && old.rebind)
        {
            let mut active = bindings.iter().filter(|(_, old)| {
                !old.staged && same_scope(&old.binding.context, &binding.context)
            });
            let (cached, _) = active.next().ok_or(ErrorCode::ContextChanged)?;
            if active.next().is_some() {
                return Err(ErrorCode::OperationIndeterminate);
            }
            transaction.replacement = Some(binding);
            return Ok(cached.clone());
        }
        bindings.retain(|_, old| !same_scope(&old.binding.context, &binding.context) || candidate);
        bindings.insert(
            bearer.to_owned(),
            ActiveBinding {
                binding,
                staged: candidate,
            },
        );
        Ok(bearer.to_owned())
    }

    /// The helper holds exact-thread admission paused throughout this transaction.
    /// Candidate issuance must not revoke a working source before native acknowledgment.
    pub fn stage_switch(&self, context: &Context) -> Result<(), ErrorCode> {
        self.stage(context, false)
    }
    pub fn stage_rebind(&self, context: &Context) -> Result<(), ErrorCode> {
        self.stage(context, true)
    }
    fn stage(&self, context: &Context, rebind: bool) -> Result<(), ErrorCode> {
        if context.thread_id.is_none() || context.session_id.is_none() {
            return Err(ErrorCode::InvalidRequest);
        }
        let mut staged = self
            .staged
            .lock()
            .map_err(|_| ErrorCode::OperationIndeterminate)?;
        if let Some(old) = staged.iter().find(|old| &old.context == context) {
            return if old.rebind == rebind {
                Ok(())
            } else {
                Err(ErrorCode::OperationIndeterminate)
            };
        }
        if staged.iter().any(|old| same_scope(&old.context, context)) {
            return Err(ErrorCode::OperationIndeterminate);
        }
        staged.push(StagedSwitch {
            context: context.clone(),
            rebind,
            replacement: None,
        });
        Ok(())
    }
    pub fn finish_switch(&self, context: &Context, commit: bool) -> Result<(), ErrorCode> {
        let mut staged = self
            .staged
            .lock()
            .map_err(|_| ErrorCode::OperationIndeterminate)?;
        // Finalization can be replayed after the durable route write. Never
        // revoke anything on an already finalized transaction.
        if !staged.iter().any(|old| &old.context == context) {
            return Ok(());
        }
        if commit
            && staged
                .iter()
                .any(|old| &old.context == context && old.rebind)
        {
            return Err(ErrorCode::OperationIndeterminate);
        }
        let mut bindings = self
            .bindings
            .lock()
            .map_err(|_| ErrorCode::OperationIndeterminate)?;
        bindings.retain(|_, old| {
            if !same_scope(&old.binding.context, context) {
                return true;
            }
            if commit {
                let keep = old.staged;
                if keep {
                    old.staged = false;
                }
                keep
            } else {
                !old.staged
            }
        });
        staged.retain(|old| &old.context != context);
        Ok(())
    }
    /// Rebind the existing engine credential. The candidate is never published
    /// as another bearer and already admitted requests own immutable bindings.
    pub fn finish_rebind(&self, context: &Context) -> Result<(), ErrorCode> {
        let mut staged = self
            .staged
            .lock()
            .map_err(|_| ErrorCode::OperationIndeterminate)?;
        let transaction = staged
            .iter()
            .find(|old| &old.context == context && old.rebind)
            .ok_or(ErrorCode::ContextChanged)?;
        let replacement = transaction
            .replacement
            .clone()
            .ok_or(ErrorCode::ContextChanged)?;
        let mut bindings = self
            .bindings
            .lock()
            .map_err(|_| ErrorCode::OperationIndeterminate)?;
        let mut matching = bindings
            .values_mut()
            .filter(|old| !old.staged && same_scope(&old.binding.context, context));
        let active = matching.next().ok_or(ErrorCode::ContextChanged)?;
        if matching.next().is_some() {
            return Err(ErrorCode::OperationIndeterminate);
        }
        active.binding = replacement;
        staged.retain(|old| &old.context != context);
        Ok(())
    }
    pub fn rebind_is_committed(&self, context: &Context) -> Result<bool, ErrorCode> {
        let bindings = self
            .bindings
            .lock()
            .map_err(|_| ErrorCode::OperationIndeterminate)?;
        Ok(bindings.values().any(|entry| {
            !entry.staged
                && same_scope(&entry.binding.context, context)
                && entry.binding.context.session_id == context.session_id
        }))
    }
    /// Refresh only future admissions. Resolved requests own immutable clones.
    /// A missing/restricted policy suspends the binding without issuing a key.
    pub fn refresh_managed(
        &self,
        catalog: Option<&bridge_core::hosted::HostedCatalog>,
    ) -> Result<(), ErrorCode> {
        let mut bindings = self
            .bindings
            .lock()
            .map_err(|_| ErrorCode::OperationIndeterminate)?;
        for active in bindings.values_mut() {
            let binding = &mut active.binding;
            let Some(managed) = binding.managed.as_mut() else {
                continue;
            };
            let destination = Destination {
                route: Route::Shtabium,
                model: None,
                policy: None,
                provider_id: None,
                model_ref: binding.model_ref.clone(),
                hosted_selection: Some(managed.selection.clone()),
                reasoning_effort: None,
                model_parameters: managed.parameters.clone(),
            };
            let refreshed = catalog
                .filter(|c| c.customer_id == managed.customer_id)
                .and_then(|c| {
                    bridge_services::managed::refresh_selection(c, &destination)
                        .ok()
                        .and_then(|d| bridge_services::managed::select(c, &d).ok())
                });
            if let Some(refreshed) = refreshed {
                *managed = refreshed;
            } else {
                managed.valid_until.clear();
            }
        }
        Ok(())
    }
    pub fn refresh_byok_model(
        &self,
        provider: &ByokProvider,
        model: &ByokModel,
    ) -> Result<(), ErrorCode> {
        let path = bridge_services::byok::endpoint_for_model(provider.protocol, &model.id)
            .map_err(|_| ErrorCode::ByokProtocolUnsupported)?;
        let mut bindings = self
            .bindings
            .lock()
            .map_err(|_| ErrorCode::OperationIndeterminate)?;
        for active in bindings.values_mut().filter(|b| {
            b.binding.managed.is_none()
                && b.binding.provider_id.as_deref() == Some(provider.id.as_str())
                && b.binding
                    .model_ref
                    .as_ref()
                    .is_some_and(|r| r.model_id == model.id)
        }) {
            active.binding.byok_model = Some(model.clone());
            active.binding.price_snapshot = model.pricing.clone();
            active.binding.protocol = Some(provider.protocol);
            active.binding.endpoint_identity = Some(format!(
                "{}{}",
                provider.base_url.trim_end_matches('/'),
                path
            ));
            active.binding.auth_style = Some(provider.auth_style);
            active.binding.response_headers_timeout_secs = provider
                .transport
                .response_headers_timeout_ms
                .div_ceil(1000);
        }
        Ok(())
    }
    /// Issue a BYOK binding after the manager has validated the provider
    /// definition and stored its credential reference. The model enum remains
    /// a compatibility field; the opaque model reference is authoritative.
    #[allow(clippy::too_many_arguments)]
    pub fn issue_byok(
        &self,
        context: Context,
        revision: u32,
        provider_id: String,
        model_ref: ModelRef,
        protocol: ProviderProtocol,
        endpoint_identity: String,
        auth_style: ProviderAuthStyle,
        credential_ref: CredentialRef,
        descriptor: ByokModel,
        response_headers_timeout_secs: u32,
    ) -> Result<IssuedThreadCredential, ErrorCode> {
        if context.thread_id.is_none()
            || !safe_id(&provider_id)
            || !safe_id(&model_ref.provider_id)
            || !safe_id(&model_ref.model_id)
            || !safe_id(&endpoint_identity)
            || credential_ref.0 != format!("byok.{provider_id}")
            || model_ref.provider_id != provider_id
        {
            return Err(ErrorCode::InvalidRequest);
        }
        self.issue(
            ThreadBinding {
                managed: None,
                context,
                revision,
                model: ModelId::Sol,
                reasoning_effort: None,
                model_parameters: Default::default(),
                credential_ref,
                price_snapshot: descriptor.pricing.clone(),
                byok_model: Some(descriptor),
                provider_id: Some(provider_id),
                model_ref: Some(model_ref),
                protocol: Some(protocol),
                endpoint_identity: Some(endpoint_identity),
                auth_style: Some(auth_style),
                response_headers_timeout_secs,
            },
            &DeveloperProbeTransport {
                exact_build: "byok-local-gateway".into(),
                explicitly_authorized: true,
                request_max_retries: 0,
                stream_max_retries: 0,
                supports_websockets: false,
            },
        )
    }
    /// Must be called only after an explicit developer choice, installed-build verification,
    /// owned provider preparation and private engine authentication setup. This function
    /// performs none of those native mutations and sends no coding turn.
    pub fn issue(
        &self,
        binding: ThreadBinding,
        transport: &DeveloperProbeTransport,
    ) -> Result<IssuedThreadCredential, ErrorCode> {
        validate_model_parameters(&binding.model, &binding.model_parameters)?;
        Self::validate_issue(&binding, transport)?;
        let bearer = random_identity("bridge-thread-")?;
        // Route revisions/generations are replaced only after privileged safe-boundary checks.
        // Explicit route changes still rotate their bearer. Restart restoration uses
        // `issue_existing` so the already-running Desktop renderer keeps working.
        let bearer = self.install(binding, &bearer)?;
        Ok(IssuedThreadCredential {
            bearer: Secret::new(bearer.into_bytes())
                .map_err(|_| ErrorCode::OperationIndeterminate)?,
        })
    }

    /// Rebind a previously issued thread bearer after helper restart. The token
    /// is validated and remains protected in the OS vault owned by the caller.
    pub fn issue_existing(
        &self,
        binding: ThreadBinding,
        transport: &DeveloperProbeTransport,
        bearer: Secret,
    ) -> Result<(), ErrorCode> {
        validate_model_parameters(&binding.model, &binding.model_parameters)?;
        Self::validate_issue(&binding, transport)?;
        let value = std::str::from_utf8(bearer.expose()).map_err(|_| ErrorCode::InvalidRequest)?;
        let Some(suffix) = value.strip_prefix("bridge-thread-") else {
            return Err(ErrorCode::InvalidRequest);
        };
        if suffix.len() != 64
            || !suffix
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        {
            return Err(ErrorCode::InvalidRequest);
        }
        self.install(binding, value).map(|_| ())
    }
    /// Updates exact-thread preferences for subsequent admissions. A request
    /// already admitted keeps its previous immutable snapshot, even while active.
    pub fn set_hosted_preferences(
        &self,
        context: &Context,
        model_id: &str,
        admission: bridge_services::managed::ManagedAdmission,
    ) -> Result<(), ErrorCode> {
        let mut bindings = self
            .bindings
            .lock()
            .map_err(|_| ErrorCode::OperationIndeterminate)?;
        let mut found = false;
        for active in bindings.values_mut() {
            let current = &active.binding.context;
            if current.installation_id == context.installation_id
                && current.host_id == context.host_id
                && current.thread_id == context.thread_id
                && current.process_generation == context.process_generation
            {
                let managed = active
                    .binding
                    .managed
                    .as_ref()
                    .ok_or(ErrorCode::ContextChanged)?;
                if active
                    .binding
                    .model_ref
                    .as_ref()
                    .is_none_or(|m| m.model_id != model_id)
                    || managed.customer_id != admission.customer_id
                    || managed.selection.access_id != admission.selection.access_id
                    || managed.selection.route_id != admission.selection.route_id
                {
                    return Err(ErrorCode::ContextChanged);
                }
                found = true;
            }
        }
        if !found {
            return Err(ErrorCode::ContextChanged);
        }
        for active in bindings.values_mut() {
            let current = &active.binding.context;
            if current.installation_id == context.installation_id
                && current.host_id == context.host_id
                && current.thread_id == context.thread_id
                && current.process_generation == context.process_generation
            {
                active.binding.managed = Some(admission.clone());
            }
        }
        Ok(())
    }
    pub fn set_reasoning(
        &self,
        context: &Context,
        model: &ModelId,
        effort: ReasoningEffort,
        parameters: Option<&std::collections::BTreeMap<String, String>>,
    ) -> Result<(), ErrorCode> {
        let mut bindings = self
            .bindings
            .lock()
            .map_err(|_| ErrorCode::OperationIndeterminate)?;
        let mut found = false;
        for active in bindings.values_mut() {
            let current = &active.binding.context;
            if current.installation_id == context.installation_id
                && current.host_id == context.host_id
                && current.thread_id == context.thread_id
                && current.process_generation == context.process_generation
            {
                if active.binding.model != *model {
                    return Err(ErrorCode::ContextChanged);
                }
                if let Some(parameters) = parameters {
                    validate_model_parameters(model, parameters)?;
                    active.binding.model_parameters = parameters.clone();
                }
                active.binding.reasoning_effort = Some(effort);
                found = true;
            }
        }
        if found {
            Ok(())
        } else {
            Err(ErrorCode::ContextChanged)
        }
    }
    /// Invalidates all pending requests for this exact context. Already resolved requests
    /// retain their frozen snapshot; the helper must stop/drain before revoking on restore.
    pub fn revoke(&self, context: &Context) -> Result<(), ErrorCode> {
        self.bindings
            .lock()
            .map_err(|_| ErrorCode::OperationIndeterminate)?
            .retain(|_, active| active.binding.context != *context);
        Ok(())
    }
    fn resolve_bearer(&self, handle: &str) -> Result<FrozenRequest, ErrorCode> {
        let binding = self
            .bindings
            .lock()
            .map_err(|_| ErrorCode::OperationIndeterminate)?
            .get(handle)
            .map(|active| active.binding.clone())
            .ok_or(ErrorCode::AuthRequired)?;
        let dynamic = binding.provider_id.is_some() && binding.model_ref.is_some();
        let managed = binding.managed.clone();
        let mut price_snapshot = binding.price_snapshot;
        if managed.is_none() {
            bridge_services::byok_pricing::freeze_time(&mut price_snapshot);
        }
        Ok(FrozenRequest {
            managed: managed.clone(),
            context: binding.context,
            request_id: RequestId(random_identity("request-")?),
            attempt_id: AttemptId(random_identity("attempt-")?),
            turn_id: None, // Unknown attribution stays unassigned.
            destination: Destination {
                hosted_selection: None,
                model_parameters: binding.model_parameters.clone(),
                reasoning_effort: binding.reasoning_effort,
                route: if managed.is_some() {
                    Route::Shtabium
                } else if dynamic {
                    Route::Byok
                } else {
                    Route::Development
                },
                model: if dynamic { None } else { Some(binding.model) },
                policy: None,
                provider_id: None,
                model_ref: None,
            },
            policy_id: None,
            revision: binding.revision,
            credential_ref: binding.credential_ref,
            price_snapshot,
            byok_model: binding.byok_model,
            provider_id: binding.provider_id,
            model_ref: binding.model_ref,
            protocol: binding.protocol,
            endpoint_identity: binding.endpoint_identity,
            auth_style: binding.auth_style,
            response_headers_timeout_secs: binding.response_headers_timeout_secs,
        })
    }
}
impl FrozenResolver for ThreadScopedResolver {
    fn resolve(&self, handle: &str, _: &str) -> Result<FrozenRequest, ErrorCode> {
        self.resolve_bearer(handle)
    }
    fn resolve_ingress(&self, handle: &str, _: Option<&str>) -> Result<FrozenRequest, ErrorCode> {
        // Caller headers do not assign request identity or change scope. Each admission
        // forwards once; stable client-retry deduplication is explicitly unavailable.
        self.resolve_bearer(handle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn binding() -> ThreadBinding {
        let context = serde_json::from_str::<MutationEnvelope>(include_str!(
            "../../../packages/bridge-contracts/src/request-fixture.json"
        ))
        .unwrap()
        .context;
        ThreadBinding {
            byok_model: None,
            managed: None,
            context,
            revision: 3,
            model: ModelId::Sol,
            model_parameters: Default::default(),
            reasoning_effort: None,
            credential_ref: CredentialRef("managed-development".into()),
            price_snapshot: None,
            provider_id: None,
            model_ref: None,
            protocol: None,
            endpoint_identity: None,
            auth_style: None,
            response_headers_timeout_secs: 180,
        }
    }
    fn probe() -> DeveloperProbeTransport {
        DeveloperProbeTransport {
            exact_build: "source-pinned-fixture".into(),
            explicitly_authorized: true,
            request_max_retries: 0,
            stream_max_retries: 0,
            supports_websockets: false,
        }
    }
    #[test]
    fn rebind_receipt_is_visible_only_after_the_new_session_commits() {
        let resolver = ThreadScopedResolver::default();
        let mut original = binding();
        original.context.session_id = Some(SessionId("original".into()));
        resolver.issue(original.clone(), &probe()).unwrap();
        let mut next = original.clone();
        next.context.session_id = Some(SessionId("new-route".into()));
        let context = next.context.clone();
        resolver.stage_rebind(&context).unwrap();
        resolver.issue(next, &probe()).unwrap();
        assert!(!resolver.rebind_is_committed(&context).unwrap());
        assert!(resolver.rebind_is_committed(&original.context).unwrap());
        resolver.finish_rebind(&context).unwrap();
        assert!(resolver.rebind_is_committed(&context).unwrap());
        assert!(!resolver.rebind_is_committed(&original.context).unwrap());
    }

    #[test]
    fn rebind_keeps_cached_engine_bearer_and_frozen_inflight_route() {
        let resolver = ThreadScopedResolver::default();
        let mut source = binding();
        source.context.session_id = Some(SessionId("rebind".into()));
        let old = resolver.issue(source.clone(), &probe()).unwrap();
        let bearer = std::str::from_utf8(old.bearer.expose()).unwrap();
        let inflight = resolver.resolve_ingress(bearer, None).unwrap();
        resolver.stage_rebind(&source.context).unwrap();
        let mut changed = source.clone();
        changed.model = ModelId::Astra;
        changed.revision += 1;
        let next = resolver.issue(changed, &probe()).unwrap();
        assert_eq!(next.bearer.expose(), old.bearer.expose());
        assert_eq!(resolver.bindings.lock().unwrap().len(), 1);
        assert_eq!(
            resolver.resolve_ingress(bearer, None).unwrap().model_ref,
            inflight.model_ref
        );
        assert_eq!(resolver.resolve_ingress(bearer, None).unwrap().revision, 3);
        resolver.finish_rebind(&source.context).unwrap();
        assert_eq!(inflight.destination.model, Some(ModelId::Sol));
        assert_eq!(
            resolver
                .resolve_ingress(bearer, None)
                .unwrap()
                .destination
                .model,
            Some(ModelId::Astra)
        );
        assert_eq!(
            resolver
                .resolve_ingress(std::str::from_utf8(next.bearer.expose()).unwrap(), None)
                .unwrap()
                .revision,
            4
        );
        for revision in 5..1005 {
            resolver.stage_rebind(&source.context).unwrap();
            let mut changed = source.clone();
            changed.model = ModelId::Astra;
            changed.revision = revision;
            let issued = resolver.issue(changed, &probe()).unwrap();
            assert_eq!(issued.bearer.expose(), old.bearer.expose());
            resolver.finish_rebind(&source.context).unwrap();
            assert_eq!(resolver.bindings.lock().unwrap().len(), 1);
        }
        // A failed subsequent choice leaves the committed route usable.
        resolver.stage_switch(&source.context).unwrap();
        resolver.issue(source.clone(), &probe()).unwrap();
        resolver.finish_switch(&source.context, false).unwrap();
        assert_eq!(
            resolver
                .resolve_ingress(bearer, None)
                .unwrap()
                .destination
                .model,
            Some(ModelId::Astra)
        );
    }
    #[test]
    fn hosted_policy_refresh_preserves_inflight_and_never_substitutes_or_crosses_accounts() {
        use bridge_core::hosted::*;
        let resolver = ThreadScopedResolver::default();
        let mut binding = binding();
        binding.provider_id = Some("shtabium".into());
        binding.model_ref = Some(ModelRef {
            provider_id: "shtabium".into(),
            model_id: "dynamic-model".into(),
        });
        binding.protocol = Some(ProviderProtocol::Responses);
        binding.endpoint_identity = Some("https://owned.example/v1/responses".into());
        binding.managed = Some(bridge_services::managed::ManagedAdmission {
            price: None,
            adapter: None,
            customer_id: "owner".into(),
            selection: HostedSelection {
                access_id: "access".into(),
                route_id: "group:owned".into(),
                catalog_revision: "old".into(),
            },
            valid_until: "2099-01-01T00:00:00Z".into(),
            parameters: Default::default(),
            overrides: vec![],
        });
        let issued = resolver.issue(binding, &probe()).unwrap();
        let bearer = std::str::from_utf8(issued.bearer.expose()).unwrap();
        let inflight = resolver.resolve_ingress(bearer, None).unwrap();
        let mut catalog: HostedCatalog = serde_json::from_value(serde_json::json!({
            "accessId":"access", "customerId":"owner", "revision":2, "usable":true,
            "restriction":null, "accessRevision":"policy", "catalogRevision":"new",
            "observedAt":"2026-10-23T00:00:00Z", "validUntil":"2099-01-01T00:00:00Z",
            "limitations":[],
            "routes":[{"id":"group:owned", "displayName":"Owned route", "description":"Dynamic route",
                 "models":[{"id":"dynamic-model", "protocols":["openai-response"],
                    "parameters":[], "contextLimit":null, "outputLimit":null, "limitations":[],
                    "price":{"state":"known", "currency":"USD", "unit":"per_million_tokens",
                        "billingModel":"dynamic-model", "components":{"input":"1"},
                        "groupMultiplier":"1", "conditions":[], "limitations":[]}}]}]
        }))
        .unwrap();
        catalog.routes[0].models[0]
            .parameters
            .push(HostedParameter {
                id: "reasoning_effort".into(),
                display_name: "Reasoning effort".into(),
                kind: "enum".into(),
                wire_paths: std::collections::BTreeMap::from([(
                    "openai-response".into(),
                    "reasoning.effort".into(),
                )]),
                values: vec!["low".into(), "high".into()],
                minimum: None,
                maximum: None,
                step: None,
                default_value: Some("low".into()),
            });
        resolver.refresh_managed(Some(&catalog)).unwrap();
        assert_eq!(inflight.managed.unwrap().selection.catalog_revision, "old");
        let admitted = resolver.resolve_ingress(bearer, None).unwrap();
        assert_eq!(
            admitted
                .managed
                .as_ref()
                .unwrap()
                .selection
                .catalog_revision,
            "new"
        );
        let mut changed = admitted.managed.clone().unwrap();
        changed
            .parameters
            .insert("reasoning_effort".into(), "high".into());
        changed.overrides = bridge_services::managed::parameter_overrides(
            &catalog.routes[0].models[0],
            &changed.parameters,
        )
        .unwrap();
        let mut other = admitted.context.clone();
        other.thread_id = Some(ThreadId("another-thread".into()));
        assert!(
            resolver
                .set_hosted_preferences(&other, "dynamic-model", changed.clone())
                .is_err()
        );
        resolver
            .set_hosted_preferences(&admitted.context, "dynamic-model", changed)
            .unwrap();
        assert!(admitted.managed.unwrap().overrides.is_empty());
        resolver.refresh_managed(Some(&catalog)).unwrap();
        let next = resolver.resolve_ingress(bearer, None).unwrap();
        let mut body = serde_json::json!({"input":[{"role":"user","content":"synthetic"}],"tools":[],"reasoning":{"effort":"low"}});
        bridge_services::managed::apply_parameters(&mut body, next.managed.as_ref().unwrap())
            .unwrap();
        assert_eq!(body["reasoning"]["effort"], "high");
        assert_eq!(body["input"][0]["content"], "synthetic");
        assert!(body["tools"].is_array());
        let allowed = || {
            !resolver
                .resolve_ingress(bearer, None)
                .unwrap()
                .managed
                .unwrap()
                .valid_until
                .is_empty()
        };
        assert!(allowed());
        resolver.refresh_managed(None).unwrap();
        assert!(!allowed());
        resolver.refresh_managed(Some(&catalog)).unwrap();
        assert!(allowed());
        catalog.customer_id = "other-customer".into();
        resolver.refresh_managed(Some(&catalog)).unwrap();
        assert!(!allowed());
        catalog.customer_id = "owner".into();
        catalog.routes[0].models[0].id = "replacement-model".into();
        resolver.refresh_managed(Some(&catalog)).unwrap();
        assert!(!allowed());
        catalog.routes[0].models[0].id = "dynamic-model".into();
        catalog.valid_until = "2000-01-01T00:00:00Z".into();
        resolver.refresh_managed(Some(&catalog)).unwrap();
        assert!(allowed(), "observation age is not an access revocation");
        catalog.usable = false;
        resolver.refresh_managed(Some(&catalog)).unwrap();
        assert!(!allowed());
    }
    #[test]
    fn scoped_issuer_freezes_context_rotates_and_does_not_claim_client_dedup() {
        let resolver = ThreadScopedResolver::default();
        let mut binding = binding();
        let issued = resolver.issue(binding.clone(), &probe()).unwrap();
        let handle = std::str::from_utf8(issued.bearer.expose()).unwrap();
        let first = resolver.resolve_ingress(handle, None).unwrap();
        let second = resolver
            .resolve_ingress(handle, Some("caller-selected-id"))
            .unwrap();
        assert_ne!(first.request_id, second.request_id);
        assert_ne!(first.attempt_id, second.attempt_id);
        assert_eq!(first.context, binding.context);
        assert_eq!(first.revision, 3);
        assert!(first.turn_id.is_none());
        assert!(
            resolver
                .resolve_ingress("native-oauth-fixture", None)
                .is_err()
        );
        binding.revision = 4;
        binding.context.process_generation += 1;
        let rotated = resolver.issue(binding.clone(), &probe()).unwrap();
        assert!(resolver.resolve_ingress(handle, None).is_err());
        let handle = std::str::from_utf8(rotated.bearer.expose()).unwrap();
        assert_eq!(resolver.resolve_ingress(handle, None).unwrap().revision, 4);
        assert_eq!(first.revision, 3); // In-flight immutable snapshot survives rotation.
        resolver.revoke(&binding.context).unwrap();
        assert!(resolver.resolve_ingress(handle, None).is_err());
    }
    #[test]
    fn staged_switch_keeps_source_until_commit_and_candidate_on_commit() {
        let resolver = ThreadScopedResolver::default();
        let mut source = binding().context;
        source.session_id = Some(SessionId("switch-session".into()));
        let mut initial = binding();
        initial.context = source.clone();
        let first = resolver.issue(initial, &probe()).unwrap();
        let first_handle = std::str::from_utf8(first.bearer.expose())
            .unwrap()
            .to_owned();
        resolver.stage_switch(&source).unwrap();
        let mut candidate = binding();
        candidate.context = source.clone();
        candidate.revision = 4;
        let second = resolver.issue(candidate, &probe()).unwrap();
        let second_handle = std::str::from_utf8(second.bearer.expose())
            .unwrap()
            .to_owned();
        assert!(resolver.resolve_ingress(&first_handle, None).is_ok());
        assert!(resolver.resolve_ingress(&second_handle, None).is_ok());
        resolver.finish_switch(&source, false).unwrap();
        assert!(resolver.resolve_ingress(&first_handle, None).is_ok());
        assert!(resolver.resolve_ingress(&second_handle, None).is_err());
        resolver.stage_switch(&source).unwrap();
        let mut candidate = binding();
        candidate.context = source.clone();
        candidate.revision = 5;
        let third = resolver.issue(candidate, &probe()).unwrap();
        let third_handle = std::str::from_utf8(third.bearer.expose())
            .unwrap()
            .to_owned();
        resolver.finish_switch(&source, true).unwrap();
        assert!(resolver.resolve_ingress(&first_handle, None).is_err());
        assert!(resolver.resolve_ingress(&third_handle, None).is_ok());
    }
    #[test]
    fn byok_provider_edits_apply_to_future_requests_and_leave_other_routes_frozen() {
        let resolver = ThreadScopedResolver::default();
        let presets: serde_json::Value = serde_json::from_str(include_str!(
            "../../../packages/bridge-contracts/src/byok-presets.json"
        ))
        .unwrap();
        let model: ByokModel =
            serde_json::from_value(presets[0]["modelDescriptors"][0].clone()).unwrap();
        let mut provider = ByokProvider {
            id: "configured".into(),
            name: "Configured".into(),
            base_url: "https://provider.test/v1".into(),
            protocol: model.protocol,
            auth_style: ProviderAuthStyle::Bearer,
            credential_ref: CredentialRef("byok.configured".into()),
            credential_status: CredentialStatus::Valid,
            enabled: true,
            models: vec![model.clone()],
            transport: ByokTransport::default(),
            test_on_startup: false,
            last_test: None,
            last_test_ms: None,
            available_models: None,
            allow_insecure_loopback: false,
        };
        let mut byok = binding();
        byok.provider_id = Some(provider.id.clone());
        byok.model_ref = Some(ModelRef {
            provider_id: provider.id.clone(),
            model_id: model.id.clone(),
        });
        byok.protocol = Some(model.protocol);
        byok.auth_style = Some(provider.auth_style);
        byok.credential_ref = provider.credential_ref.clone();
        byok.endpoint_identity = Some("https://provider.test/v1/responses".into());
        byok.byok_model = Some(model.clone());
        byok.price_snapshot = model.pricing.clone();
        let issued = resolver.issue(byok, &probe()).unwrap();
        let bearer = std::str::from_utf8(issued.bearer.expose()).unwrap();
        let admitted = resolver.resolve_ingress(bearer, None).unwrap();
        let mut other = binding();
        other.context.thread_id = Some(ThreadId("unrelated".into()));
        let other = resolver.issue(other, &probe()).unwrap();
        let other_bearer = std::str::from_utf8(other.bearer.expose()).unwrap();
        provider.transport.response_headers_timeout_ms = 300000;
        provider.base_url = "https://replacement.test/v2".into();
        provider.auth_style = ProviderAuthStyle::XApiKey;
        let mut updated = model.clone();
        updated.pricing.as_mut().unwrap().input.decimal = "0.2".into();
        resolver.refresh_byok_model(&provider, &updated).unwrap();
        let next = resolver.resolve_ingress(bearer, None).unwrap();
        assert_eq!(admitted.response_headers_timeout_secs, 180);
        assert_eq!(
            admitted.endpoint_identity.as_deref(),
            Some("https://provider.test/v1/responses")
        );
        assert_eq!(admitted.auth_style, Some(ProviderAuthStyle::Bearer));
        assert_ne!(admitted.price_snapshot, next.price_snapshot);
        assert_eq!(next.response_headers_timeout_secs, 300);
        assert_eq!(
            next.endpoint_identity.as_deref(),
            Some("https://replacement.test/v2/responses")
        );
        assert_eq!(next.auth_style, Some(ProviderAuthStyle::XApiKey));
        assert_eq!(
            resolver
                .resolve_ingress(other_bearer, None)
                .unwrap()
                .response_headers_timeout_secs,
            180
        );
        assert!(
            resolver
                .resolve_ingress(other_bearer, None)
                .unwrap()
                .endpoint_identity
                .is_none()
        );
    }
    #[test]
    fn reasoning_updates_only_the_exact_thread_and_keeps_admitted_requests_frozen() {
        let resolver = ThreadScopedResolver::default();
        let binding = binding();
        let issued = resolver.issue(binding.clone(), &probe()).unwrap();
        let bearer = std::str::from_utf8(issued.bearer.expose()).unwrap();
        let admitted = resolver.resolve_ingress(bearer, None).unwrap();
        let mut other = binding.context.clone();
        other.thread_id = Some(ThreadId("another-thread".into()));
        assert!(
            resolver
                .set_reasoning(&other, &ModelId::Sol, ReasoningEffort::Max, None)
                .is_err()
        );
        assert!(
            resolver
                .set_reasoning(
                    &binding.context,
                    &ModelId::Astra,
                    ReasoningEffort::Max,
                    None
                )
                .is_err()
        );
        resolver
            .set_reasoning(
                &binding.context,
                &ModelId::Sol,
                ReasoningEffort::Xhigh,
                Some(&std::collections::BTreeMap::from([(
                    "reasoning.mode".into(),
                    "pro".into(),
                )])),
            )
            .unwrap();
        assert_eq!(admitted.destination.reasoning_effort, None);
        assert!(admitted.destination.model_parameters.is_empty());
        assert_eq!(
            resolver
                .resolve_ingress(bearer, None)
                .unwrap()
                .destination
                .model_parameters["reasoning.mode"],
            "pro"
        );
        assert_eq!(
            resolver
                .resolve_ingress(bearer, None)
                .unwrap()
                .destination
                .reasoning_effort,
            Some(ReasoningEffort::Xhigh)
        );
    }
    #[test]
    fn issuer_rejects_retry_websocket_unscoped_and_unapproved_candidates() {
        let resolver = ThreadScopedResolver::default();
        let mut transport = probe();
        transport.request_max_retries = 1;
        assert!(resolver.issue(binding(), &transport).is_err());
        transport = probe();
        transport.stream_max_retries = 1;
        assert!(resolver.issue(binding(), &transport).is_err());
        transport = probe();
        transport.supports_websockets = true;
        assert!(resolver.issue(binding(), &transport).is_err());
        transport = probe();
        transport.explicitly_authorized = false;
        assert!(resolver.issue(binding(), &transport).is_err());
        let mut unscoped = binding();
        unscoped.context.thread_id = None;
        assert!(resolver.issue(unscoped, &probe()).is_err());
    }

    #[test]
    fn existing_bearer_can_be_restored_after_helper_restart() {
        let resolver = ThreadScopedResolver::default();
        let bearer = format!("bridge-thread-{}", "a".repeat(64));
        resolver
            .issue_existing(
                binding(),
                &probe(),
                Secret::new(bearer.as_bytes().to_vec()).unwrap(),
            )
            .unwrap();
        assert_eq!(
            resolver
                .resolve_ingress(&bearer, None)
                .unwrap()
                .destination
                .model,
            Some(ModelId::Sol)
        );
    }
}
