use crate::control::Control;
use bridge_core::*;
use bridge_gateway::{scoped::DeveloperProbeTransport, scoped::ThreadBinding};
use bridge_platform::vault::{CredentialVault, PlatformVault};
fn failure(message: String) -> SafeError {
    SafeError {
        code: ErrorCode::AuthRequired,
        message,
        retryable: true,
        recovery: vec![Recovery::RefreshContext],
    }
}
impl Control {
    pub(crate) fn hosted_preferences_command(
        &mut self,
        request: &MutationEnvelope,
    ) -> Result<(), SafeError> {
        let Command::HostedPreferencesSet {
            model_id,
            parameters,
            thread_id,
            composer_id,
        } = &request.command
        else {
            return Err(failure("Invalid hosted settings".into()));
        };
        let mut session = crate::routes::session(self)?;
        let result = (|| {
            let (visible, provider, _) = session
                .visible_conversation()
                .map_err(|_| failure("Conversation unavailable".into()))?;
            if visible.thread_id != *thread_id
                || visible.composer_id != *composer_id
                || thread_id.is_none()
                || !provider.starts_with("shtabium_bridge_thread_")
            {
                return Err(failure("Conversation changed".into()));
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
                .ok_or_else(|| failure("Saved route unavailable".into()))?;
            let bridge_storage::MetadataRecord::RouteBinding {
                mut destination,
                native_model,
                provider_id,
                developer_credential_ref,
                ..
            } = serde_json::from_value(record)
                .map_err(|_| failure("Saved route unavailable".into()))?
            else {
                return Err(failure("Saved route unavailable".into()));
            };
            if destination.route != Route::Shtabium
                || destination
                    .model_ref
                    .as_ref()
                    .is_none_or(|m| m.model_id != *model_id)
            {
                return Err(failure("Model changed".into()));
            }
            destination.model_parameters = parameters.clone();
            let admission = self.validate_hosted(&destination)?;
            self.persist_route(
                &context,
                &destination,
                native_model,
                provider_id,
                developer_credential_ref,
            )?;
            self.scoped_resolver
                .set_hosted_preferences(&context, model_id, admission)
                .map_err(|_| {
                    failure("Settings saved; reconnect this route before sending".into())
                })?;
            self.routes
                .children
                .insert(thread_id.clone().unwrap(), destination.clone());
            self.snapshot.selected = destination.clone();
            self.snapshot.desired = destination;
            Ok(())
        })();
        self.routes.session = Some(session);
        result
    }
    pub(crate) fn validate_hosted(
        &self,
        destination: &Destination,
    ) -> Result<bridge_services::managed::ManagedAdmission, SafeError> {
        if self.backend_mode != bridge_services::hosted::BackendMode::Hosted {
            return Err(failure("Hosted access is unavailable in demo mode".into()));
        }
        let catalog = self
            .snapshot
            .hosted_catalog
            .as_ref()
            .ok_or_else(|| failure("Refresh Shtabium models before connecting".into()))?;
        bridge_services::managed::select(catalog, destination).map_err(failure)
    }
    pub(crate) fn issue_hosted(
        &self,
        context: Context,
        destination: &Destination,
        reference: &str,
    ) -> Result<(), SafeError> {
        let managed = self.validate_hosted(destination)?;
        let catalog = self.snapshot.hosted_catalog.as_ref().unwrap();
        let (endpoint, credential_ref) =
            crate::account::inference_endpoint(catalog).map_err(failure)?;
        let binding = ThreadBinding {
            byok_model: None,
            managed: Some(managed),
            context,
            revision: self.snapshot.revision,
            model: ModelId::Sol,
            reasoning_effort: None,
            model_parameters: Default::default(),
            credential_ref: CredentialRef(credential_ref),
            price_snapshot: None,
            provider_id: Some("shtabium".into()),
            model_ref: destination.model_ref.clone(),
            protocol: Some(ProviderProtocol::Responses),
            endpoint_identity: Some(endpoint),
            auth_style: Some(ProviderAuthStyle::Bearer),
            response_headers_timeout_secs: 180,
        };
        let transport = DeveloperProbeTransport {
            exact_build: "attested-desktop-hosted-responses".into(),
            explicitly_authorized: true,
            request_max_retries: 0,
            stream_max_retries: 0,
            supports_websockets: false,
        };
        if let Ok(existing) = PlatformVault::default().get(reference) {
            self.scoped_resolver
                .issue_existing(binding, &transport, existing)
                .map_err(|_| {
                    failure("Application route could not be restored to this chat".into())
                })?;
            return Ok(());
        }
        let credential = self
            .scoped_resolver
            .issue(binding, &transport)
            .map_err(|_| failure("Application route could not be bound to this chat".into()))?;
        PlatformVault::default()
            .put(reference, credential.bearer)
            .map_err(|_| failure("Secure chat credential storage unavailable".into()))
    }
}
