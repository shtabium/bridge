//! Provider catalog and credential admission. Keys never enter a snapshot or config.
use crate::control::{Control, default_byok_budget};
use bridge_core::seams::{OperationRepository, RequestMetadataRepository};
use bridge_core::*;
use bridge_platform::vault::{CredentialVault, PlatformVault};
use bridge_storage::MetadataRecord;

fn error(code: ErrorCode, message: &str) -> SafeError {
    SafeError {
        code,
        message: message.into(),
        retryable: false,
        recovery: vec![Recovery::ReviewConflict],
    }
}

pub(crate) fn bundled_providers() -> Vec<ByokProvider> {
    let presets: serde_json::Value = serde_json::from_str(include_str!(
        "../../../packages/bridge-contracts/src/byok-presets.json"
    ))
    .expect("bundled BYOK catalog");
    presets
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let base_url = p["baseUrl"].as_str()?;
            let protocol: ProviderProtocol =
                serde_json::from_value(p["protocols"][0].clone()).ok()?;
            Some(ByokProvider {
                test_on_startup: false,
                last_test: None,
                last_test_ms: None,
                available_models: None,
                allow_insecure_loopback: false,
                transport: ByokTransport::default(),
                id: p["id"].as_str()?.into(),
                name: p["name"].as_str()?.into(),
                base_url: base_url.into(),
                protocol,
                auth_style: match protocol {
                    ProviderProtocol::AnthropicMessages => ProviderAuthStyle::XApiKey,
                    ProviderProtocol::GeminiGenerateContent => ProviderAuthStyle::GoogleApiKey,
                    _ => ProviderAuthStyle::Bearer,
                },
                credential_ref: CredentialRef(format!("byok.{}", p["id"].as_str()?)),
                credential_status: CredentialStatus::Missing,
                enabled: true,
                models: serde_json::from_value(p["modelDescriptors"].clone()).ok()?,
            })
        })
        .collect()
}

pub(crate) fn profile() -> ByokProfile {
    ByokProfile {
        profile: "byok".into(),
        revision: 1,
        display_currency: "USD".into(),
        token_unit: 1_000_000,
        providers: bundled_providers(),
        default_model: None,
        budget: default_byok_budget(),
    }
}

pub(crate) const BUNDLED_CATALOG_REVISION: u64 = 2;

pub(crate) fn merge_bundled(providers: &mut Vec<ByokProvider>, saved_revision: u64) {
    let presets = bundled_providers();
    for preset in &presets {
        match providers.iter_mut().find(|p| p.id == preset.id) {
            None => providers.push(preset.clone()),
            Some(configured)
                if connection_config_hash(configured) == connection_config_hash(preset) =>
            {
                // Only add models introduced by this update. Older edits and
                // deletions in saved providers still take precedence.
                for model in &preset.models {
                    if saved_revision == 0
                        && model.catalog_revision == "2026-11-30"
                        && !configured.models.iter().any(|saved| saved.id == model.id)
                    {
                        configured.models.push(model.clone());
                    }
                }
                if saved_revision < 2 {
                    for saved in &mut configured.models {
                        // Older provider editors cleared these three fields even
                        // when the selected protocol was unchanged. Repair only
                        // that empty descriptor on the original preset identity.
                        if saved.reasoning.is_some()
                            || saved.request_options.is_some()
                            || !saved.parameters.is_empty()
                        {
                            continue;
                        }
                        if let Some(model) = preset.models.iter().find(|model| {
                            model.id == saved.id
                                && model.protocol == saved.protocol
                                && model.catalog_revision == saved.catalog_revision
                                && model.source_url.is_some()
                                && model.source_url == saved.source_url
                        }) {
                            saved.reasoning = model.reasoning.clone();
                            if let Some(reasoning) = saved.reasoning.as_mut() {
                                reasoning.limits = Some(saved.limits.clone());
                            }
                            saved.request_options = model.request_options.clone();
                        }
                    }
                }
            }
            Some(_) => {}
        }
    }
    // The bundled order is stable: OpenAI comes first; custom providers retain relative order.
    providers.sort_by_key(|p| {
        presets
            .iter()
            .position(|preset| preset.id == p.id)
            .unwrap_or(presets.len())
    });
}

fn model_test_key(provider_id: &str, model_id: &str) -> String {
    format!(
        "byok-model-test.{}",
        bridge_storage::securefs::hash(
            &serde_json::to_vec(&(provider_id, model_id)).unwrap_or_default()
        )
    )
}

fn connection_config_hash(provider: &ByokProvider) -> String {
    bridge_storage::securefs::hash(
        &serde_json::to_vec(&(
            provider.base_url.as_str(),
            provider.protocol,
            provider.auth_style,
            provider.credential_ref.0.as_str(),
            provider.allow_insecure_loopback,
        ))
        .unwrap_or_default(),
    )
}

// A connection probe attests endpoint/auth/protocol/model identity. Editable
// preferences, prices and limits are validated independently on each request.
fn model_config_hash(provider: &ByokProvider, model: &ByokModel) -> String {
    bridge_storage::securefs::hash(
        &serde_json::to_vec(&(connection_config_hash(provider), &model.id, model.protocol))
            .unwrap_or_default(),
    )
}

fn same_connection(a: &ByokProvider, b: &ByokProvider) -> bool {
    connection_config_hash(a) == connection_config_hash(b)
        && a.models.len() == b.models.len()
        && a.models.iter().all(|m| {
            b.models.iter().any(|other| {
                m.id == other.id && model_config_hash(a, m) == model_config_hash(b, other)
            })
        })
}

// Read the previous on-disk format without discarding the owner's valid tests.
fn legacy_model_config_hash(provider: &ByokProvider, model: &ByokModel) -> String {
    // The JSONC persistence format intentionally omits runtime-only descriptor
    // fields. Bind test history only to the model identity and probe contract
    // that survive a config reload.
    bridge_storage::securefs::hash(
        &serde_json::to_vec(&(
            connection_config_hash(provider),
            model.id.as_str(),
            model.protocol,
            model.enabled,
            &model.limits,
            &model.capabilities,
            &model.reasoning,
            &model.parameters,
            &model.request_options,
        ))
        .unwrap_or_default(),
    )
}

fn normalize_test(test: &mut ByokConnectionTest) {
    test.success = test.models.iter().any(|m| m.success);
    test.error_code = if test.success {
        None
    } else if !test.models.is_empty()
        && test
            .models
            .iter()
            .all(|m| m.error_code == Some(ErrorCode::ByokCredentialRejected))
    {
        Some(ErrorCode::ByokCredentialRejected)
    } else {
        Some(ErrorCode::UpstreamUnavailable)
    };
}

fn apply_test(provider: &mut ByokProvider, test: Option<ByokConnectionTest>) {
    let test = test.filter(|t| !t.models.is_empty());
    provider.last_test_ms = test.as_ref().map(|t| t.elapsed_ms);
    if provider.credential_status != CredentialStatus::Missing
        || provider.allow_insecure_loopback
            && bridge_services::byok::is_loopback(&provider.base_url)
    {
        provider.credential_status = match test.as_ref() {
            Some(t) if t.success => CredentialStatus::Valid,
            Some(t) if t.error_code == Some(ErrorCode::ByokCredentialRejected) => {
                CredentialStatus::Invalid
            }
            Some(_) => CredentialStatus::Unknown,
            None => CredentialStatus::Present,
        };
    }
    provider.last_test = test;
}

pub(crate) fn restore_test_history(store: &bridge_storage::Store, profile: &mut ByokProfile) {
    for provider in &mut profile.providers {
        if let Ok(Some(value)) = store.metadata(
            "byok_connection_status",
            &format!("byok-test.{}", provider.id),
        ) && let Ok(bridge_storage::MetadataRecord::ByokConnectionStatus {
            config_hash,
            credential_current,
            test,
            ..
        }) = serde_json::from_value(value)
        {
            if !credential_current || config_hash != connection_config_hash(provider) {
                continue;
            }
            let mut current = Vec::new();
            for model_test in test.models.iter() {
                if provider
                    .models
                    .iter()
                    .any(|model| model.id == model_test.model_id)
                {
                    let key = model_test_key(&provider.id, &model_test.model_id);
                    if let Ok(Some(value)) = store.metadata("byok_model_connection_status", &key)
                        && let Ok(MetadataRecord::ByokModelConnectionStatus {
                            config_hash: saved,
                            test: saved_test,
                            ..
                        }) = serde_json::from_value(value)
                        && provider
                            .models
                            .iter()
                            .find(|m| m.id == model_test.model_id)
                            .is_some_and(|m| {
                                model_config_hash(provider, m) == saved
                                    || legacy_model_config_hash(provider, m) == saved
                            })
                        && saved_test == *model_test
                    {
                        current.push(model_test.clone());
                    }
                }
            }
            let mut test = test;
            if test.models != current {
                test.full_test = None;
            }
            test.models = current;
            normalize_test(&mut test);
            apply_test(provider, Some(test));
        }
    }
}

impl Control {
    pub(crate) fn update_byok_provider(
        &mut self,
        provider: &ByokProvider,
    ) -> Result<(), SafeError> {
        if provider.id.is_empty()
            || provider.id.len() > 128
            || !provider
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
            || provider.credential_ref.0 != format!("byok.{}", provider.id)
        {
            return Err(error(
                ErrorCode::ByokConfigInvalid,
                "Invalid provider identity",
            ));
        }
        bridge_services::byok::validate_endpoint(
            &provider.base_url,
            provider.allow_insecure_loopback,
        )
        .map_err(|_| {
            error(
                ErrorCode::ByokEndpointInvalid,
                "Use a valid HTTPS provider endpoint",
            )
        })?;
        for model in &provider.models {
            if model.protocol != provider.protocol {
                return Err(error(
                    ErrorCode::ByokProtocolUnsupported,
                    "Model protocol must match the provider",
                ));
            }
            bridge_services::byok::validate_model(model).map_err(|_| {
                error(
                    ErrorCode::ByokConfigInvalid,
                    "Model configuration is incomplete",
                )
            })?;
        }
        let previous = self
            .snapshot
            .byok
            .as_ref()
            .and_then(|p| p.providers.iter().find(|p| p.id == provider.id))
            .cloned();
        let mut value = provider.clone();
        // Renderer validation fields never grant admission.
        value.last_test = None;
        value.last_test_ms = None;
        value.available_models = None;
        value.credential_status = if PlatformVault::default()
            .get(&provider.credential_ref.0)
            .is_ok()
        {
            CredentialStatus::Present
        } else {
            CredentialStatus::Missing
        };
        if let Some(existing) = previous {
            let stable = connection_config_hash(&existing) == connection_config_hash(&value);
            if !stable || !same_connection(&existing, &value) {
                self.byok_active_tests.remove(&provider.id);
            }
            for old in &existing.models {
                if !stable
                    || !value.models.iter().any(|m| {
                        m.id == old.id
                            && model_config_hash(&value, m) == model_config_hash(&existing, old)
                    })
                {
                    self.store.remove_metadata(
                        "byok_model_connection_status",
                        &model_test_key(&provider.id, &old.id),
                    )?;
                }
            }
            if stable {
                value.credential_status = existing.credential_status;
                value.available_models = existing.available_models.clone();
                let mut test = existing.last_test.clone();
                if let Some(test) = test.as_mut() {
                    let before = test.models.len();
                    test.models.retain(|t| {
                        value.models.iter().any(|m| {
                            m.id == t.model_id
                                && existing.models.iter().any(|old| {
                                    old.id == m.id
                                        && model_config_hash(&existing, old)
                                            == model_config_hash(&value, m)
                                })
                        })
                    });
                    if before != test.models.len() || !same_connection(&existing, &value) {
                        test.full_test = None;
                    }
                    normalize_test(test);
                }
                apply_test(&mut value, test);
                if existing.credential_status == CredentialStatus::Checking {
                    value.credential_status = CredentialStatus::Checking;
                }
            }
        }
        // Upgrade retained attestations to the identity-only format before
        // preference changes are persisted to JSONC.
        if let Some(test) = &value.last_test {
            for entry in &test.models {
                if let Some(model) = value.models.iter().find(|m| m.id == entry.model_id) {
                    self.store.put_record(
                        &model_test_key(&value.id, &model.id),
                        &MetadataRecord::ByokModelConnectionStatus {
                            provider_id: value.id.clone(),
                            model_id: model.id.clone(),
                            config_hash: model_config_hash(&value, model),
                            test: entry.clone(),
                        },
                    )?;
                }
            }
        }
        let key = format!("byok-test.{}", value.id);
        if let Some(test) = value.last_test.as_ref() {
            self.store.put_record(
                &key,
                &MetadataRecord::ByokConnectionStatus {
                    provider_id: value.id.clone(),
                    config_hash: connection_config_hash(&value),
                    credential_current: true,
                    test: test.clone(),
                },
            )?;
        } else {
            self.store.remove_metadata("byok_connection_status", &key)?;
        }
        let profile = self.snapshot.byok.get_or_insert_with(profile);
        if let Some(existing) = profile.providers.iter_mut().find(|p| p.id == value.id) {
            *existing = value;
        } else {
            profile.providers.push(value);
        }
        profile.revision = profile.revision.saturating_add(1);
        Ok(())
    }

    pub(crate) fn update_byok_model(
        &mut self,
        provider_id: &str,
        model: &ByokModel,
    ) -> Result<(), SafeError> {
        bridge_services::byok::validate_model(model).map_err(|_| {
            error(
                ErrorCode::ByokModelUnpriced,
                "Models require valid limits and settings; configured prices must be valid USD rates",
            )
        })?;
        let mut provider = self
            .snapshot
            .byok
            .as_ref()
            .and_then(|p| p.providers.iter().find(|p| p.id == provider_id))
            .cloned()
            .ok_or_else(|| {
                error(
                    ErrorCode::ByokProviderUnavailable,
                    "Provider is not configured",
                )
            })?;
        if model.protocol != provider.protocol {
            return Err(error(
                ErrorCode::ByokProtocolUnsupported,
                "Model protocol must match the provider",
            ));
        }
        if let Some(existing) = provider.models.iter_mut().find(|m| m.id == model.id) {
            *existing = model.clone();
        } else {
            provider.models.push(model.clone());
        }
        self.update_byok_provider(&provider)
    }

    pub(crate) fn fetch_byok_models(
        &mut self,
        provider_id: &str,
        discover: bool,
    ) -> Result<(), SafeError> {
        let provider = self
            .snapshot
            .byok
            .as_mut()
            .and_then(|p| p.providers.iter_mut().find(|p| p.id == provider_id))
            .ok_or_else(|| {
                error(
                    ErrorCode::ByokProviderUnavailable,
                    "Provider is unavailable",
                )
            })?;
        if provider.credential_status == CredentialStatus::Checking {
            return Err(error(
                ErrorCode::ConfigConflict,
                "A test is already running for this provider",
            ));
        }
        let local = provider.allow_insecure_loopback
            && bridge_services::byok::is_loopback(&provider.base_url);
        let secret = if local {
            None
        } else {
            Some(
                PlatformVault::default()
                    .get(&provider.credential_ref.0)
                    .map_err(|_| {
                        provider.credential_status = CredentialStatus::Missing;
                        error(ErrorCode::ByokCredentialMissing, "Add an API key first")
                    })?,
            )
        };
        let previous_status = provider.credential_status;
        let frozen = provider.clone();
        // Control is synchronous; isolate the bounded HTTP lookup from any caller runtime.
        let fetched = std::thread::spawn(move || {
            tokio::runtime::Runtime::new()
                .map_err(|_| ErrorCode::UpstreamUnavailable)?
                .block_on(bridge_services::byok::fetch_models(
                    &frozen,
                    secret.as_ref(),
                ))
        })
        .join()
        .unwrap_or(Err(ErrorCode::UpstreamUnavailable));
        match fetched {
            Err(code) => {
                provider.credential_status = if code == ErrorCode::ByokCredentialRejected {
                    CredentialStatus::Invalid
                } else {
                    CredentialStatus::Unknown
                };
                Err(error(
                    code.clone(),
                    if code == ErrorCode::ByokCredentialRejected {
                        "The provider rejected this API key. Replace it and try again."
                    } else {
                        "Could not verify the provider catalog. Check the endpoint or retry later."
                    },
                ))
            }
            Ok(models) => {
                provider.credential_status = if previous_status == CredentialStatus::Valid {
                    CredentialStatus::Valid
                } else {
                    CredentialStatus::Present
                };
                provider.available_models = Some(models.iter().map(|(id, _)| id.clone()).collect());
                if discover {
                    // Catalog discovery cannot invent prices, limits or capabilities.
                    for (id, label) in models {
                        if provider.models.iter().any(|m| m.id == id) {
                            continue;
                        }
                        provider.models.push(ByokModel {
                            parameters: Default::default(),
                            request_options: None,
                            id,
                            label,
                            enabled: false,
                            lifecycle: ModelLifecycle::Unverified,
                            source_url: None,
                            catalog_revision: "autofetch".into(),
                            protocol: provider.protocol,
                            capabilities: ProviderCapabilities {
                                streaming: false,
                                tools: false,
                                function_calling: false,
                                structured_outputs: false,
                                vision: false,
                                previous_response_id: false,
                            },
                            limits: ModelLimits {
                                context_tokens: 0,
                                max_output_tokens: 0,
                                request_body_bytes: 0,
                                max_images: 0,
                                max_inline_image_bytes: None,
                                max_file_bytes: None,
                                max_total_file_bytes: None,
                                file_inputs: false,
                            },
                            reasoning: None,
                            pricing: None,
                        });
                    }
                }
                if let Some(profile) = &mut self.snapshot.byok {
                    profile.revision = profile.revision.saturating_add(1);
                }
                Ok(())
            }
        }
    }
}

impl Control {
    pub(crate) fn create_byok_provider(
        &mut self,
        value: &ByokProviderCreate,
    ) -> Result<(), SafeError> {
        if self
            .snapshot
            .byok
            .as_ref()
            .is_some_and(|p| p.providers.iter().any(|p| p.id == value.provider_id))
        {
            return Err(error(
                ErrorCode::ConfigConflict,
                "Provider already exists. Update its API key in Models.",
            ));
        }
        let money = |decimal: &str| Money {
            decimal: decimal.into(),
            currency: "USD".into(),
            scale: 6,
            rounding: Rounding::HalfEven,
        };
        let pricing = if value.input_price.is_empty() && value.output_price.is_empty() {
            None
        } else {
            let input = money(&value.input_price);
            let output = money(&value.output_price);
            validate_money(&input).map_err(|_| {
                error(
                    ErrorCode::ByokConfigInvalid,
                    "Enter valid non-negative input and output prices, or leave both blank.",
                )
            })?;
            validate_money(&output).map_err(|_| {
                error(
                    ErrorCode::ByokConfigInvalid,
                    "Enter valid non-negative input and output prices, or leave both blank.",
                )
            })?;
            Some(Rates {
                byok_policy: None,
                input,
                output,
                cached_input: None,
                token_unit: 1_000_000,
                version: "user-entered-estimate".into(),
                effective_at: "user-entered".into(),
            })
        };
        let protocol = value.protocol;
        let provider = ByokProvider {
            test_on_startup: false,
            last_test: None,
            last_test_ms: None,
            available_models: None,
            allow_insecure_loopback: false,
            transport: ByokTransport::default(),
            id: value.provider_id.clone(),
            name: value.name.clone(),
            base_url: value.base_url.clone(),
            protocol,
            auth_style: match protocol {
                ProviderProtocol::AnthropicMessages => ProviderAuthStyle::XApiKey,
                ProviderProtocol::GeminiGenerateContent => ProviderAuthStyle::GoogleApiKey,
                _ => ProviderAuthStyle::Bearer,
            },
            credential_ref: CredentialRef(format!("byok.{}", value.provider_id)),
            credential_status: CredentialStatus::Missing,
            enabled: true,
            models: vec![ByokModel {
                parameters: Default::default(),
                request_options: None,
                id: value.model_id.clone(),
                label: value.model_id.clone(),
                enabled: true,
                lifecycle: ModelLifecycle::Unverified,
                source_url: None,
                catalog_revision: "user-configured".into(),
                protocol,
                capabilities: ProviderCapabilities {
                    streaming: true,
                    tools: false,
                    function_calling: false,
                    structured_outputs: false,
                    vision: false,
                    previous_response_id: false,
                },
                limits: ModelLimits {
                    context_tokens: 128_000,
                    max_output_tokens: 16_384,
                    request_body_bytes: 48 * 1024 * 1024,
                    max_images: 0,
                    max_inline_image_bytes: None,
                    max_file_bytes: None,
                    max_total_file_bytes: None,
                    file_inputs: false,
                },
                reasoning: None,
                pricing,
            }],
        };
        self.update_byok_provider(&provider)
    }
}

impl Control {
    pub(crate) fn invalidate_byok_connection(
        &mut self,
        provider_id: &str,
    ) -> Result<(), SafeError> {
        self.byok_active_tests.remove(provider_id);
        let id = format!("byok-test.{provider_id}");
        if let Some(provider) = self
            .snapshot
            .byok
            .as_ref()
            .and_then(|p| p.providers.iter().find(|p| p.id == provider_id))
        {
            for model in &provider.models {
                self.store.remove_metadata(
                    "byok_model_connection_status",
                    &model_test_key(provider_id, &model.id),
                )?;
            }
        }
        if let Some(value) = self.store.metadata("byok_connection_status", &id)?
            && let Ok(mut record) = serde_json::from_value::<bridge_storage::MetadataRecord>(value)
            && let bridge_storage::MetadataRecord::ByokConnectionStatus {
                credential_current, ..
            } = &mut record
        {
            *credential_current = false;
            self.store.put_record(&id, &record)?;
        }
        if let Some(provider) = self
            .snapshot
            .byok
            .as_mut()
            .and_then(|p| p.providers.iter_mut().find(|p| p.id == provider_id))
        {
            provider.last_test = None;
            provider.last_test_ms = None;
            if provider.credential_status != CredentialStatus::Missing {
                provider.credential_status = CredentialStatus::Present;
            }
        }
        Ok(())
    }
    pub(crate) fn remove_byok_model_test(
        &mut self,
        provider_id: &str,
        model_id: &str,
    ) -> Result<(), SafeError> {
        self.byok_active_tests.remove(provider_id);
        self.store.remove_metadata(
            "byok_model_connection_status",
            &model_test_key(provider_id, model_id),
        )?;
        if let Some(mut provider) = self
            .snapshot
            .byok
            .as_ref()
            .and_then(|p| p.providers.iter().find(|p| p.id == provider_id))
            .cloned()
        {
            if let Some(test) = provider.last_test.as_mut() {
                test.models.retain(|entry| entry.model_id != model_id);
                test.full_test = None;
                normalize_test(test);
            }
            let test = provider.last_test.take();
            apply_test(&mut provider, test);
            if let Some(ids) = provider.available_models.as_mut() {
                ids.retain(|id| id != model_id);
            }
            if let Some(test) = &provider.last_test {
                self.store.put_record(
                    &format!("byok-test.{provider_id}"),
                    &MetadataRecord::ByokConnectionStatus {
                        provider_id: provider_id.into(),
                        config_hash: connection_config_hash(&provider),
                        credential_current: true,
                        test: test.clone(),
                    },
                )?;
            } else {
                self.store.remove_metadata(
                    "byok_connection_status",
                    &format!("byok-test.{provider_id}"),
                )?;
            }
            if let Some(current) = self
                .snapshot
                .byok
                .as_mut()
                .and_then(|p| p.providers.iter_mut().find(|p| p.id == provider_id))
            {
                *current = provider;
            }
        }
        Ok(())
    }
    fn prepare_byok_test(
        &mut self,
        provider_id: &str,
    ) -> Result<(ByokProvider, Option<bridge_platform::vault::Secret>), SafeError> {
        let provider = self
            .snapshot
            .byok
            .as_mut()
            .and_then(|p| p.providers.iter_mut().find(|p| p.id == provider_id))
            .ok_or_else(|| {
                error(
                    ErrorCode::ByokProviderUnavailable,
                    "Provider is unavailable",
                )
            })?;
        if provider.credential_status == CredentialStatus::Checking {
            return Err(error(
                ErrorCode::ConfigConflict,
                "A test is already running for this provider",
            ));
        }
        let local = provider.allow_insecure_loopback
            && bridge_services::byok::is_loopback(&provider.base_url);
        let secret = if local {
            None
        } else {
            Some(
                PlatformVault::default()
                    .get(&provider.credential_ref.0)
                    .map_err(|_| {
                        error(ErrorCode::ByokCredentialMissing, "Save an API key first")
                    })?,
            )
        };
        provider.credential_status = CredentialStatus::Checking;
        provider.last_test_ms = None;
        Ok((provider.clone(), secret))
    }
    pub(crate) fn queue_byok_test(
        &mut self,
        request: &MutationEnvelope,
        operation: &mut OperationResult,
        provider_id: &str,
        model_id: Option<&str>,
    ) -> Result<(), SafeError> {
        let sender = self.byok_tests.clone().ok_or_else(|| {
            error(
                ErrorCode::UpstreamUnavailable,
                "Connection test worker is unavailable",
            )
        })?;
        let provider = self
            .snapshot
            .byok
            .as_ref()
            .and_then(|p| p.providers.iter().find(|p| p.id == provider_id))
            .ok_or_else(|| {
                error(
                    ErrorCode::ByokProviderUnavailable,
                    "Provider is unavailable",
                )
            })?;
        if provider.models.is_empty()
            || model_id.is_some_and(|id| !provider.models.iter().any(|m| m.id == id))
        {
            return Err(error(
                ErrorCode::ByokProviderUnavailable,
                "Choose a configured model to test",
            ));
        }
        let prior = provider.clone();
        let (frozen, secret) = self.prepare_byok_test(provider_id)?;
        self.byok_active_tests
            .insert(provider_id.into(), request.operation_id.clone());
        operation.state = OperationState::Applying;
        operation.snapshot = Some(self.snapshot.clone());
        // Persist admission before the worker can send a billable request.
        if let Err(failure) = self.store.store(operation) {
            self.byok_active_tests.remove(provider_id);
            *self
                .snapshot
                .byok
                .as_mut()
                .unwrap()
                .providers
                .iter_mut()
                .find(|p| p.id == provider_id)
                .unwrap() = prior;
            return Err(failure);
        }
        if sender
            .send(TestJob {
                frozen,
                secret,
                model_id: model_id.map(str::to_owned),
                operation: operation.operation_id.clone(),
                context: request.context.clone(),
            })
            .is_err()
        {
            self.byok_active_tests.remove(provider_id);
            *self
                .snapshot
                .byok
                .as_mut()
                .unwrap()
                .providers
                .iter_mut()
                .find(|p| p.id == provider_id)
                .unwrap() = prior;
            return Err(error(
                ErrorCode::UpstreamUnavailable,
                "Test worker stopped before sending the request",
            ));
        }
        Ok(())
    }
    fn finish_byok_test(
        &mut self,
        frozen: &ByokProvider,
        operation: &OperationId,
        elapsed: std::time::Duration,
        results: Vec<bridge_services::byok::ModelProbe>,
        single_model: bool,
    ) -> Result<(), SafeError> {
        let provider = self
            .snapshot
            .byok
            .as_mut()
            .and_then(|p| p.providers.iter_mut().find(|p| p.id == frozen.id))
            .ok_or_else(|| {
                error(
                    ErrorCode::ByokProviderUnavailable,
                    "Provider was removed during the test",
                )
            })?;
        if !same_connection(provider, frozen)
            || provider.credential_status != CredentialStatus::Checking
        {
            if provider.credential_status == CredentialStatus::Checking {
                provider.credential_status = CredentialStatus::Unknown;
            }
            return Err(error(
                ErrorCode::ConfigConflict,
                "Provider changed during the test. Test the current connection again.",
            ));
        }
        let elapsed_ms = u32::try_from(elapsed.as_millis()).unwrap_or(u32::MAX);
        let mut models = frozen
            .last_test
            .as_ref()
            .map(|t| t.models.clone())
            .unwrap_or_default();
        for probe in &results {
            models.retain(|m| m.model_id != probe.model_id);
            let model_test = ByokModelTest {
                model_id: probe.model_id.clone(),
                success: probe.result.is_ok(),
                tested_at: bridge_services::byok::test_timestamp(),
                elapsed_ms: probe.elapsed_ms,
                error_code: probe.result.as_ref().err().cloned(),
            };
            models.push(model_test);
        }
        models.retain(|m| {
            frozen
                .models
                .iter()
                .any(|configured| configured.id == m.model_id)
        });
        let operation_success = results.iter().any(|p| p.result.is_ok());
        let operation_rejected = !results.is_empty()
            && results
                .iter()
                .all(|p| p.result.as_ref().err() == Some(&ErrorCode::ByokCredentialRejected));
        let success = models.iter().any(|m| m.success);
        let error_code = if success {
            None
        } else {
            Some(
                if !models.is_empty()
                    && models
                        .iter()
                        .all(|m| m.error_code == Some(ErrorCode::ByokCredentialRejected))
                {
                    ErrorCode::ByokCredentialRejected
                } else {
                    ErrorCode::UpstreamUnavailable
                },
            )
        };
        let full_test = if single_model {
            frozen
                .last_test
                .as_ref()
                .and_then(|test| test.full_test.clone())
        } else {
            Some(ByokTestSummary {
                tested_at: bridge_services::byok::test_timestamp(),
                success,
                elapsed_ms,
                available: models.iter().filter(|model| model.success).count() as u32,
                total: frozen.models.len() as u32,
            })
        };
        let test = ByokConnectionTest {
            full_test,
            models,
            tested_at: bridge_services::byok::test_timestamp(),
            success,
            elapsed_ms,
            error_code: error_code.clone(),
        };
        let mut records = Vec::new();
        for model in &test.models {
            records.push((
                model_test_key(&frozen.id, &model.model_id),
                MetadataRecord::ByokModelConnectionStatus {
                    provider_id: frozen.id.clone(),
                    model_id: model.model_id.clone(),
                    config_hash: model_config_hash(
                        frozen,
                        frozen
                            .models
                            .iter()
                            .find(|m| m.id == model.model_id)
                            .unwrap(),
                    ),
                    test: model.clone(),
                },
            ));
        }
        records.push((
            format!("byok-test.{}", frozen.id),
            MetadataRecord::ByokConnectionStatus {
                provider_id: frozen.id.clone(),
                config_hash: connection_config_hash(frozen),
                credential_current: true,
                test: test.clone(),
            },
        ));
        self.store.put_byok_tests(&records)?;
        provider.credential_status = if success {
            CredentialStatus::Valid
        } else if error_code == Some(ErrorCode::ByokCredentialRejected) {
            CredentialStatus::Invalid
        } else {
            CredentialStatus::Unknown
        };
        provider.last_test_ms = Some(elapsed_ms);
        provider.last_test = Some(test.clone());
        for (index, outcome) in results.into_iter().enumerate() {
            if let Ok(probe) = outcome.result {
                let mut context = self.snapshot.context.clone();
                context.thread_id = None;
                context.session_id = None;
                let request = RequestId(format!("byok-test-{}-{index}", operation.0));
                let cost = probe
                    .rates
                    .as_ref()
                    .and_then(|rates| bridge_services::usage::estimate(&probe.counters, rates));
                let usage = Usage {
                    byok_details: probe.rates.as_ref().and_then(|rates| {
                        bridge_services::byok_pricing::details(&probe.counters, rates)
                    }),
                    input_tokens: probe.counters.input,
                    cached_input_tokens: probe.counters.cached_input,
                    output_tokens: probe.counters.output,
                    reasoning_tokens: probe.counters.reasoning,
                    state: if cost.is_some() {
                        CostState::Estimated
                    } else {
                        CostState::Unavailable
                    },
                    cost,
                    authority: Authority::DirectEstimate,
                };
                self.store.put_record(
                    &request.0,
                    &bridge_storage::MetadataRecord::Attempt {
                        request: request.clone(),
                        attempt: AttemptId(format!("test-{}-{index}", operation.0)),
                        context: context.clone(),
                        turn: None,
                        model: None,
                        route: Route::Byok,
                        route_revision: self.snapshot.revision,
                        policy: None,
                        rates: probe.rates,
                        lifecycle: "connection_test_success".into(),
                        upstream: None,
                        counters: Some(usage.clone()),
                    },
                )?;
                self.store.record(&request, &context, &usage)?;
                let totals = self.store.usage_totals(&self.snapshot.context)?.1;
                self.snapshot.metrics.byok_total_spent = totals.byok_total_spent;
                self.snapshot.metrics.byok_unknown_cost_requests =
                    totals.byok_unknown_cost_requests;
                self.snapshot.metrics.lifetime_tokens = totals.lifetime_tokens;
                self.usage_dirty
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        }
        if !operation_success {
            let code = if operation_rejected {
                ErrorCode::ByokCredentialRejected
            } else {
                ErrorCode::UpstreamUnavailable
            };
            Err(error(
                code.clone(),
                if code == ErrorCode::ByokCredentialRejected {
                    "API key rejected by every tested model. Check the key and endpoint."
                } else {
                    "No model passed the test. Check model access, endpoint and connection."
                },
            ))
        } else {
            Ok(())
        }
    }
}

/// Secrets and frozen admission live only in the helper worker, never in journals.
pub(crate) struct TestJob {
    frozen: ByokProvider,
    secret: Option<bridge_platform::vault::Secret>,
    model_id: Option<String>,
    operation: OperationId,
    context: Context,
}

/// One serial worker; at most three isolated model probes in flight.
/// Network I/O never holds the global control mutex. Jobs are not replayed on restart.
pub(crate) fn start_connection_tests(control: &std::sync::Arc<std::sync::Mutex<Control>>) {
    let Ok(runtime) = tokio::runtime::Runtime::new() else {
        return;
    };
    let (sender, receiver) = std::sync::mpsc::channel::<TestJob>();
    if let Ok(mut locked) = control.lock() {
        if locked.byok_tests.is_some() {
            return;
        }
        locked.byok_tests = Some(sender);
        let ids = locked
            .snapshot
            .byok
            .as_ref()
            .map(|p| {
                p.providers
                    .iter()
                    .filter(|p| p.test_on_startup && p.enabled)
                    .map(|p| p.id.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        for id in ids {
            if let Ok((frozen, secret)) = locked.prepare_byok_test(&id) {
                let job = TestJob {
                    frozen,
                    secret,
                    model_id: None,
                    operation: OperationId(format!(
                        "startup-test-{}-{}",
                        id, locked.snapshot.context.process_generation
                    )),
                    context: locked.snapshot.context.clone(),
                };
                locked.byok_active_tests.insert(id, job.operation.clone());
                let _ = locked.byok_tests.as_ref().unwrap().send(job);
            }
        }
    }
    let owner = std::sync::Arc::downgrade(control);
    std::thread::spawn(move || {
        while let Ok(job) = receiver.recv() {
            let Some(control) = owner.upgrade() else {
                return;
            };
            // Before sending, reconcile removal/replacement/shutdown, including queued jobs.
            let current = control.lock().ok().is_some_and(|locked| {
                !locked.shutdown
                    && locked.byok_active_tests.get(&job.frozen.id) == Some(&job.operation)
                    && locked.snapshot.byok.as_ref().is_some_and(|p| {
                        p.providers.iter().any(|p| same_connection(p, &job.frozen))
                    })
            });
            let started = std::time::Instant::now();
            let results = if current {
                runtime.block_on(bridge_services::byok::test_connection(
                    &job.frozen,
                    job.secret.as_ref(),
                    job.model_id.as_deref(),
                ))
            } else {
                Vec::new()
            };
            if let Ok(mut locked) = control.lock() {
                let completion = if current
                    && locked.byok_active_tests.get(&job.frozen.id) == Some(&job.operation)
                {
                    locked.finish_byok_test(
                        &job.frozen,
                        &job.operation,
                        started.elapsed(),
                        results,
                        job.model_id.is_some(),
                    )
                } else {
                    Err(error(
                        ErrorCode::ConfigConflict,
                        "Provider changed before the test; no request was sent",
                    ))
                };
                if locked.byok_active_tests.get(&job.frozen.id) == Some(&job.operation) {
                    locked.byok_active_tests.remove(&job.frozen.id);
                    if let Some(provider) = locked
                        .snapshot
                        .byok
                        .as_mut()
                        .and_then(|p| p.providers.iter_mut().find(|p| p.id == job.frozen.id))
                        && provider.credential_status == CredentialStatus::Checking
                    {
                        provider.credential_status = CredentialStatus::Unknown;
                    }
                }
                // Preserve the operation's renderer context even if another window is selected.
                if let Ok(Some(mut operation)) = locked.store.get(&job.operation) {
                    operation.state = if completion.is_ok() {
                        OperationState::Committed
                    } else {
                        OperationState::Failed
                    };
                    operation.error = completion.err();
                    operation.snapshot = if locked.snapshot.context == job.context {
                        Some(locked.snapshot.clone())
                    } else {
                        None
                    };
                    let _ = locked.store.store(&operation);
                }
                locked
                    .usage_dirty
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        }
    });
}

#[cfg(test)]
mod connection_accounting_tests {
    use super::*;
    use bridge_services::hosted::BackendMode;

    fn result(model: &str, success: bool) -> bridge_services::byok::ModelProbe {
        bridge_services::byok::ModelProbe {
            model_id: model.into(),
            elapsed_ms: 42,
            result: if success {
                Ok(bridge_services::byok::ConnectionProbe {
                    counters: Default::default(),
                    rates: None,
                    elapsed_ms: 42,
                })
            } else {
                Err(ErrorCode::UpstreamUnavailable)
            },
        }
    }
    #[test]
    fn partial_results_and_dates_survive_reopen_and_deleted_models_cannot_resurrect() {
        let root = tempfile::tempdir().unwrap();
        let mut control = Control::open_mode(root.path().into(), false, BackendMode::Demo).unwrap();
        let mut saved = profile();
        saved.profile = "byok".into();
        saved.providers.truncate(1);
        let provider = &mut saved.providers[0];
        provider.base_url = "http://127.0.0.1:31337/custom/v1".into();
        provider.allow_insecure_loopback = true;
        provider.credential_status = CredentialStatus::Checking;
        let ids: Vec<_> = provider.models.iter().map(|m| m.id.clone()).collect();
        control.snapshot.byok = Some(saved);
        let frozen = control.snapshot.byok.as_ref().unwrap().providers[0].clone();
        let results = ids
            .iter()
            .enumerate()
            .map(|(i, id)| result(id, i == 0))
            .collect();
        control
            .finish_byok_test(
                &frozen,
                &OperationId("partial".into()),
                std::time::Duration::from_millis(90),
                results,
                false,
            )
            .unwrap();
        let expected = control.snapshot.byok.as_ref().unwrap().providers[0]
            .last_test
            .clone()
            .unwrap();
        assert_eq!(expected.full_test.as_ref().unwrap().available, 1);
        crate::control::persist_byok_profile(root.path(), control.snapshot.byok.as_ref().unwrap())
            .unwrap();
        drop(control);
        let mut control = Control::open_mode(root.path().into(), false, BackendMode::Demo).unwrap();
        assert_eq!(
            control.snapshot.byok.as_ref().unwrap().providers[0]
                .last_test
                .as_ref(),
            Some(&expected)
        );
        assert_eq!(
            control.snapshot.byok.as_ref().unwrap().providers[0].credential_status,
            CredentialStatus::Valid
        );
        // A failed individual retest leaves full-test feedback/history unchanged.
        control.snapshot.byok.as_mut().unwrap().providers[0].credential_status =
            CredentialStatus::Checking;
        let frozen = control.snapshot.byok.as_ref().unwrap().providers[0].clone();
        assert!(
            control
                .finish_byok_test(
                    &frozen,
                    &OperationId("single-fail".into()),
                    std::time::Duration::from_millis(42),
                    vec![result(&ids[0], false)],
                    true
                )
                .is_err()
        );
        let provider = &control.snapshot.byok.as_ref().unwrap().providers[0];
        assert!(!provider.last_test.as_ref().unwrap().success);
        assert_eq!(
            provider.last_test.as_ref().unwrap().full_test,
            expected.full_test
        );
        control.remove_byok_model_test(&frozen.id, &ids[0]).unwrap();
        assert!(
            control
                .store
                .metadata(
                    "byok_model_connection_status",
                    &model_test_key(&frozen.id, &ids[0])
                )
                .unwrap()
                .is_none()
        );
        control.snapshot.byok.as_mut().unwrap().providers[0]
            .models
            .retain(|m| m.id != ids[0]);
        crate::control::persist_byok_profile(root.path(), control.snapshot.byok.as_ref().unwrap())
            .unwrap();
        drop(control);
        let mut control = Control::open_mode(root.path().into(), false, BackendMode::Demo).unwrap();
        let provider = &control.snapshot.byok.as_ref().unwrap().providers[0];
        assert!(!provider.models.iter().any(|m| m.id == ids[0]));
        assert!(
            !provider
                .last_test
                .as_ref()
                .unwrap()
                .models
                .iter()
                .any(|m| m.model_id == ids[0])
        );
        assert!(provider.last_test.as_ref().unwrap().full_test.is_none());
        // Re-adding the same ID cannot recover an old attestation/date.
        control.snapshot.byok.as_mut().unwrap().providers[0]
            .models
            .push(frozen.models[0].clone());
        let mut restored = control.snapshot.byok.clone().unwrap();
        restore_test_history(&control.store, &mut restored);
        assert!(
            !restored.providers[0]
                .last_test
                .as_ref()
                .unwrap()
                .models
                .iter()
                .any(|m| m.model_id == ids[0])
        );
        control.invalidate_byok_connection(&frozen.id).unwrap();
        let mut restored = control.snapshot.byok.clone().unwrap();
        restore_test_history(&control.store, &mut restored);
        assert!(restored.providers[0].last_test.is_none());
    }
    #[test]
    fn failed_and_stale_connection_tests_never_create_usage_or_unlock_provider() {
        let root = tempfile::tempdir().unwrap();
        let mut control = Control::open_mode(root.path().into(), false, BackendMode::Demo).unwrap();
        control.snapshot.byok = Some(profile());
        control.snapshot.byok.as_mut().unwrap().providers[0].credential_status =
            CredentialStatus::Checking;
        let frozen = control.snapshot.byok.as_ref().unwrap().providers[0].clone();
        let before = control
            .store
            .usage_totals(&control.snapshot.context)
            .unwrap();
        assert!(
            control
                .finish_byok_test(
                    &frozen,
                    &OperationId("failed-probe".into()),
                    std::time::Duration::from_secs(1),
                    vec![bridge_services::byok::ModelProbe {
                        model_id: frozen.models[0].id.clone(),
                        elapsed_ms: 1000,
                        result: Err(ErrorCode::UpstreamUnavailable)
                    }],
                    false
                )
                .is_err()
        );
        assert_eq!(
            control.snapshot.byok.as_ref().unwrap().providers[0].credential_status,
            CredentialStatus::Unknown
        );
        assert_eq!(
            control
                .store
                .usage_totals(&control.snapshot.context)
                .unwrap(),
            before
        );
        // A delayed successful response cannot validate a changed/replaced key.
        let probe = bridge_services::byok::ConnectionProbe {
            counters: Default::default(),
            rates: None,
            elapsed_ms: 100,
        };
        assert!(
            control
                .finish_byok_test(
                    &frozen,
                    &OperationId("stale-probe".into()),
                    std::time::Duration::from_millis(100),
                    vec![bridge_services::byok::ModelProbe {
                        model_id: frozen.models[0].id.clone(),
                        elapsed_ms: 100,
                        result: Ok(probe)
                    }],
                    false
                )
                .is_err()
        );
        assert_eq!(
            control
                .store
                .usage_totals(&control.snapshot.context)
                .unwrap(),
            before
        );
    }
}
