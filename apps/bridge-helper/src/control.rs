use crate::{LocalAction, LocalResponse, codex_config};
use bridge_codex::{
    adapter::DesktopUiSession,
    config::{ConfigEditor, CrashPoint},
};
use bridge_core::{seams::OperationRepository, *};
use bridge_platform::vault::{CredentialVault, PlatformVault, Secret};
use bridge_services::hosted::BackendMode;
use bridge_services::responses::{MANAGED_CREDENTIAL, endpoint_for};
use bridge_services::{catalog, commerce::CommercePreview};
use bridge_storage::{Store, securefs};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
pub(crate) fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
fn byok_error(code: ErrorCode, message: &str) -> SafeError {
    SafeError {
        code,
        message: message.into(),
        retryable: false,
        recovery: vec![Recovery::ReviewConflict],
    }
}
fn read_app_update(base: &std::path::Path) -> Option<AppUpdate> {
    let bytes = std::fs::read(base.join("update-state.json")).ok()?;
    if bytes.len() > 128 * 1024 {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}
fn default_auth_style(protocol: ProviderProtocol) -> ProviderAuthStyle {
    match protocol {
        ProviderProtocol::AnthropicMessages => ProviderAuthStyle::XApiKey,
        ProviderProtocol::GeminiGenerateContent => ProviderAuthStyle::GoogleApiKey,
        _ => ProviderAuthStyle::Bearer,
    }
}
fn parse_jsonc_document(raw: &str) -> Option<serde_json::Value> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let (mut quoted, mut escaped, mut line, mut block) = (false, false, false, false);
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        let next = bytes.get(i + 1).copied();
        if line {
            if c == b'\n' {
                line = false;
                out.push(c);
            }
            i += 1;
            continue;
        }
        if block {
            if c == b'*' && next == Some(b'/') {
                block = false;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if !quoted && c == b'/' && next == Some(b'/') {
            line = true;
            out.push(b' ');
            i += 2;
            continue;
        }
        if !quoted && c == b'/' && next == Some(b'*') {
            block = true;
            out.push(b' ');
            i += 2;
            continue;
        }
        out.push(c);
        if c == b'\\' && quoted && !escaped {
            escaped = true;
        } else {
            if c == b'"' && !escaped {
                quoted = !quoted;
            }
            escaped = false;
        }
        i += 1;
    }
    if quoted || block {
        return None;
    }
    let mut cleaned = Vec::with_capacity(out.len());
    quoted = false;
    escaped = false;
    for (index, c) in out.iter().copied().enumerate() {
        if !quoted
            && c == b','
            && out[index + 1..]
                .iter()
                .find(|c| !c.is_ascii_whitespace())
                .is_some_and(|c| matches!(*c, b'}' | b']'))
        {
            continue;
        }
        cleaned.push(c);
        if c == b'\\' && quoted && !escaped {
            escaped = true;
        } else {
            if c == b'"' && !escaped {
                quoted = !quoted;
            }
            escaped = false;
        }
    }
    serde_json::from_slice(&cleaned).ok()
}

fn byok_document(profile: &ByokProfile) -> String {
    let providers: Vec<serde_json::Value> = profile
        .providers
        .iter()
        .map(|provider| {
            let models: Vec<serde_json::Value> = provider
                .models
                .iter()
                .map(|model| {
                    let pricing = model.pricing.as_ref().map(|rates| {
                        serde_json::json!({
                            "currency": rates.input.currency,
                            "inputPer1M": rates.input.decimal,
                            "outputPer1M": rates.output.decimal,
                            "cachedInputPer1M": rates.cached_input.as_ref().map(|v| v.decimal.clone()),
                            "effectiveAt": rates.effective_at,
                            "source": rates.version,
                            "policy": rates.byok_policy,
                        })
                    });
                    serde_json::json!({
                        "requestOptions": model.request_options,
                        "modelParameters": model.parameters,
                        "id": model.id,
                        "label": model.label,
                        "enabled": model.enabled,
                        "lifecycle": model.lifecycle,
                        "sourceUrl": model.source_url,
                        "catalogRevision": model.catalog_revision,
                        "protocol": model.protocol,
                        "capabilities": {
                            "streaming": model.capabilities.streaming,
                            "tools": model.capabilities.tools,
                            "functionCalling": model.capabilities.function_calling,
                            "structuredOutputs": model.capabilities.structured_outputs,
                            "vision": model.capabilities.vision,
                            "previousResponseId": model.capabilities.previous_response_id,
                        },
                        "reasoning": model.reasoning,
                        "limits": {
                            "contextTokens": model.limits.context_tokens,
                            "maxOutputTokens": model.limits.max_output_tokens,
                            "requestBodyBytes": model.limits.request_body_bytes,
                            "maxImages": model.limits.max_images,
                            "maxInlineImageBytes": model.limits.max_inline_image_bytes,
                            "maxFileBytes": model.limits.max_file_bytes,
                            "maxTotalFileBytes": model.limits.max_total_file_bytes,
                            "fileInputs": model.limits.file_inputs,
                        },
                        "pricing": pricing,
                    })
                })
                .collect();
            serde_json::json!({
                "id": provider.id,
                "name": provider.name,
                "baseUrl": provider.base_url,
                "protocol": provider.protocol,
                "authStyle": provider.auth_style,
                "credentialRef": provider.credential_ref,
                "enabled": provider.enabled,
                "transport": {
                    "allowInsecureLoopback": provider.allow_insecure_loopback,
                    "connectTimeoutMs": provider.transport.connect_timeout_ms,
                    "responseHeadersTimeoutMs": provider.transport.response_headers_timeout_ms,
                    "streamIdleTimeoutMs": provider.transport.stream_idle_timeout_ms,
                    "totalTimeoutMs": provider.transport.total_timeout_ms
                },
                "testOnStartup": provider.test_on_startup,
                "models": models,
            })
        })
        .collect();
    serde_json::to_string_pretty(&serde_json::json!({
        "$schema": "./byok-config.schema.json",
        "version": 1,
        "bundledCatalogRevision": crate::byok::BUNDLED_CATALOG_REVISION,
        "revision": profile.revision,
        "profile": profile.profile,
        "display": { "currency": profile.display_currency, "tokenUnit": profile.token_unit },
        "defaultModel": profile.default_model,
        "budget": profile.budget,
        "providers": providers,
    }))
    .unwrap_or_else(|_| "{}".into())
}
fn jsonc_value_span(text: &str, key: &str) -> Option<(usize, usize)> {
    let needle = format!("\"{key}\"");
    let mut index = 0;
    let bytes = text.as_bytes();
    while index + needle.len() <= bytes.len() {
        if bytes[index..].starts_with(needle.as_bytes()) {
            let mut cursor = index + needle.len();
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            if bytes.get(cursor) != Some(&b':') {
                index += 1;
                continue;
            }
            cursor += 1;
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            let start = cursor;
            let mut depth = 0i32;
            let mut quoted = false;
            let mut escaped = false;
            let mut line_comment = false;
            let mut block_comment = false;
            while cursor < bytes.len() {
                let c = bytes[cursor];
                let next = bytes.get(cursor + 1).copied();
                if line_comment {
                    if c == b'\n' {
                        line_comment = false;
                    }
                    cursor += 1;
                    continue;
                }
                if block_comment {
                    if c == b'*' && next == Some(b'/') {
                        block_comment = false;
                        cursor += 2;
                    } else {
                        cursor += 1;
                    }
                    continue;
                }
                if !quoted && c == b'/' && next == Some(b'/') {
                    line_comment = true;
                    cursor += 2;
                    continue;
                }
                if !quoted && c == b'/' && next == Some(b'*') {
                    block_comment = true;
                    cursor += 2;
                    continue;
                }
                if c == b'\\' && quoted && !escaped {
                    escaped = true;
                    cursor += 1;
                    continue;
                }
                if c == b'"' && !escaped {
                    quoted = !quoted;
                }
                escaped = false;
                if !quoted {
                    if matches!(c, b'{' | b'[') {
                        depth += 1;
                    } else if c == b'}' && depth == 0 {
                        return Some((start, cursor));
                    } else if matches!(c, b'}' | b']') {
                        depth -= 1;
                        if depth == 0 {
                            return Some((start, cursor + 1));
                        }
                    } else if c == b',' && depth == 0 {
                        return Some((start, cursor));
                    }
                }
                cursor += 1;
            }
            return Some((start, cursor));
        }
        index += 1;
    }
    None
}
fn merge_byok_jsonc(existing: &str, profile: &ByokProfile) -> String {
    let document = byok_document(profile);
    let parsed: serde_json::Value = serde_json::from_str(&document).unwrap_or_default();
    let mut result = existing.to_owned();
    // Skip leading JSONC comments before inserting the marker in an old file.
    // The legacy profile already has required fields, so the comma is valid.
    let mut root = existing.trim_start();
    while let Some(rest) = root
        .strip_prefix("//")
        .and_then(|s| s.split_once('\n').map(|(_, rest)| rest))
        .or_else(|| {
            root.strip_prefix("/*")
                .and_then(|s| s.split_once("*/").map(|(_, rest)| rest))
        })
    {
        root = rest.trim_start();
    }
    if root.starts_with('{')
        && parse_jsonc_document(existing)
            .is_some_and(|doc| doc.get("bundledCatalogRevision").is_none())
    {
        result.insert_str(
            existing.len() - root.len() + 1,
            &format!(
                "\n  \"bundledCatalogRevision\": {},",
                crate::byok::BUNDLED_CATALOG_REVISION
            ),
        );
    }
    for key in [
        "profile",
        "revision",
        "display",
        "defaultModel",
        "budget",
        "providers",
        "bundledCatalogRevision",
    ] {
        let Some(value) = parsed.get(key) else {
            continue;
        };
        let encoded = serde_json::to_string_pretty(value).unwrap_or_else(|_| "null".into());
        if let Some((start, end)) = jsonc_value_span(&result, key) {
            result.replace_range(start..end, &encoded);
        }
    }
    result
}
pub(crate) fn persist_byok_profile(
    base: &std::path::Path,
    profile: &ByokProfile,
) -> Result<(), SafeError> {
    let path = base.join("byok-config.jsonc");
    let content = match std::fs::read_to_string(&path) {
        Ok(existing) => merge_byok_jsonc(&existing, profile),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => format!(
            "// Shtabium Bridge BYOK configuration\n{}\n",
            byok_document(profile)
        ),
        Err(_) => {
            return Err(byok_error(
                ErrorCode::ByokConfigInvalid,
                "BYOK configuration could not be read for an ownership-aware update",
            ));
        }
    };
    write_byok_document(base, &content)
}
fn write_byok_document(base: &std::path::Path, content: &str) -> Result<(), SafeError> {
    let path = base.join("byok-config.jsonc");
    let temporary = path.with_extension("jsonc.pending");
    bridge_storage::securefs::create_protected(&temporary, content.as_bytes()).map_err(|_| {
        byok_error(
            ErrorCode::OperationIndeterminate,
            "BYOK configuration write is indeterminate; reconcile before retrying",
        )
    })?;
    std::fs::rename(&temporary, &path).map_err(|_| {
        byok_error(
            ErrorCode::OperationIndeterminate,
            "BYOK configuration replacement is indeterminate; current fields were preserved",
        )
    })
}
fn is_byok_mutation(command: &Command) -> bool {
    matches!(
        command,
        Command::ProfileSet { .. }
            | Command::ByokProviderCreate { .. }
            | Command::ByokProviderUpdate { .. }
            | Command::ByokProviderRemove { .. }
            | Command::ByokProviderValidate { .. }
            | Command::ByokProviderDiscover { .. }
            | Command::ByokConfigReset
            | Command::ByokConfigReload
            | Command::ByokCredentialPut { .. }
            | Command::ByokCredentialRotate { .. }
            | Command::ByokCredentialRemove { .. }
            | Command::ByokModelCreate { .. }
            | Command::ByokModelUpdate { .. }
            | Command::ByokModelRemove { .. }
            | Command::ByokPolicySet { .. }
            | Command::ByokBudgetSet { .. }
    )
}
pub(crate) fn default_byok_budget() -> ByokBudget {
    ByokBudget {
        max_request_cost: None,
        max_conversation_cost: None,
        daily_limit: None,
        monthly_limit: None,
        max_input_tokens: None,
        max_output_tokens: None,
        max_images: Some(16),
        max_request_bytes: Some(48 * 1024 * 1024),
        concurrency: 4,
        retry_budget: 0,
        confirmation_threshold: None,
    }
}
fn load_byok_profile(base: &std::path::Path) -> Option<ByokProfile> {
    let raw = std::fs::read_to_string(base.join("byok-config.jsonc")).ok()?;
    let value = parse_jsonc_document(&raw)?;
    let display = value.get("display")?;
    let currency = display.get("currency")?.as_str()?.to_owned();
    let token_unit = display.get("tokenUnit")?.as_u64()? as u32;
    if !matches!(token_unit, 1000 | 1_000_000) {
        return None;
    }
    let mut providers = Vec::new();
    for item in value.get("providers")?.as_array()? {
        let id = item.get("id")?.as_str()?.to_owned();
        let protocol = serde_json::from_value(item.get("protocol")?.clone()).ok()?;
        let allow_insecure_loopback = item
            .pointer("/transport/allowInsecureLoopback")
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        let defaults = ByokTransport::default();
        let transport_value = item.get("transport");
        let transport = ByokTransport {
            connect_timeout_ms: transport_value
                .and_then(|v| v.get("connectTimeoutMs"))
                .and_then(Value::as_u64)
                .map(|v| v.clamp(1_000, 120_000) as u32)
                .unwrap_or(defaults.connect_timeout_ms),
            response_headers_timeout_ms: transport_value
                .and_then(|v| v.get("responseHeadersTimeoutMs"))
                .and_then(Value::as_u64)
                .map(|v| v.clamp(15_000, 900_000) as u32)
                .unwrap_or(defaults.response_headers_timeout_ms),
            stream_idle_timeout_ms: transport_value
                .and_then(|v| v.get("streamIdleTimeoutMs"))
                .and_then(Value::as_u64)
                .map(|v| v.clamp(1_000, 900_000) as u32)
                .unwrap_or(defaults.stream_idle_timeout_ms),
            total_timeout_ms: transport_value
                .and_then(|v| v.get("totalTimeoutMs"))
                .and_then(Value::as_u64)
                .map(|v| v.clamp(1_000, 7_200_000) as u32)
                .unwrap_or(defaults.total_timeout_ms),
        };
        let base_url = item.get("baseUrl")?.as_str()?;
        let base_url = bridge_services::byok::validate_endpoint(
            base_url,
            allow_insecure_loopback || bridge_services::byok::is_loopback(base_url),
        )
        .ok()?;
        let credential_ref = CredentialRef(item.get("credentialRef")?.as_str()?.to_owned());
        let status = if PlatformVault::default().get(&credential_ref.0).is_ok() {
            CredentialStatus::Present
        } else {
            CredentialStatus::Missing
        };
        let mut models = Vec::new();
        for raw_model in item.get("models")?.as_array()? {
            let mut pricing = raw_model.get("pricing").and_then(|p| {
                let money = |key: &str| {
                    Some(Money {
                        decimal: p.get(key)?.as_str()?.to_owned(),
                        currency: p.get("currency")?.as_str()?.to_owned(),
                        scale: 6,
                        rounding: Rounding::HalfEven,
                    })
                };
                Some(Rates {
                    byok_policy: p
                        .get("policy")
                        .filter(|v| !v.is_null())
                        .cloned()
                        .map(serde_json::from_value)
                        .transpose()
                        .ok()?,
                    input: money("inputPer1M")?,
                    cached_input: p
                        .get("cachedInputPer1M")
                        .and_then(|_| money("cachedInputPer1M")),
                    output: money("outputPer1M")?,
                    token_unit: 1_000_000,
                    version: "jsonc".into(),
                    effective_at: p.get("effectiveAt")?.as_str()?.into(),
                })
            });
            if let Some(rates) = pricing.as_mut() {
                bridge_services::byok_pricing::repair_legacy_discount(rates);
            }
            if raw_model.get("pricing").is_some_and(|p| !p.is_null()) && pricing.is_none() {
                return None;
            }
            let model_id = raw_model.get("id")?.as_str()?.to_owned();
            models.push(ByokModel {
                parameters: raw_model
                    .get("modelParameters")
                    .cloned()
                    .map(serde_json::from_value)
                    .transpose()
                    .ok()?
                    .unwrap_or_default(),
                request_options: raw_model
                    .get("requestOptions")
                    .filter(|v| !v.is_null())
                    .cloned()
                    .map(serde_json::from_value)
                    .transpose()
                    .ok()?,
                label: raw_model
                    .get("label")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&model_id)
                    .into(),
                id: model_id,
                enabled: raw_model
                    .get("enabled")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                lifecycle: raw_model
                    .get("lifecycle")
                    .cloned()
                    .and_then(|value| serde_json::from_value(value).ok())
                    .unwrap_or(ModelLifecycle::Unverified),
                source_url: raw_model
                    .get("sourceUrl")
                    .and_then(|v| v.as_str())
                    .map(str::to_owned),
                catalog_revision: raw_model
                    .get("catalogRevision")
                    .and_then(|v| v.as_str())
                    .unwrap_or("jsonc")
                    .into(),
                protocol: raw_model
                    .get("protocol")
                    .cloned()
                    .and_then(|value| serde_json::from_value(value).ok())
                    .unwrap_or(protocol),
                capabilities: ProviderCapabilities {
                    streaming: raw_model
                        .pointer("/capabilities/streaming")
                        .and_then(|value| value.as_bool())
                        .unwrap_or(true),
                    tools: raw_model
                        .pointer("/capabilities/tools")
                        .and_then(|value| value.as_bool())
                        .unwrap_or(false),
                    function_calling: raw_model
                        .pointer("/capabilities/functionCalling")
                        .and_then(|value| value.as_bool())
                        .unwrap_or(false),
                    structured_outputs: raw_model
                        .pointer("/capabilities/structuredOutputs")
                        .and_then(|value| value.as_bool())
                        .unwrap_or(false),
                    vision: raw_model
                        .pointer("/capabilities/vision")
                        .and_then(|value| value.as_bool())
                        .unwrap_or(false),
                    previous_response_id: raw_model
                        .pointer("/capabilities/previousResponseId")
                        .and_then(|value| value.as_bool())
                        .unwrap_or(false),
                },
                limits: ModelLimits {
                    context_tokens: raw_model
                        .pointer("/limits/contextTokens")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(128_000) as u32,
                    max_output_tokens: raw_model
                        .pointer("/limits/maxOutputTokens")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(16_384) as u32,
                    request_body_bytes: raw_model
                        .pointer("/limits/requestBodyBytes")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(48 * 1024 * 1024)
                        as usize,
                    max_images: raw_model
                        .pointer("/limits/maxImages")
                        .and_then(|value| value.as_u64())
                        .unwrap_or(0) as u32,
                    max_inline_image_bytes: raw_model
                        .pointer("/limits/maxInlineImageBytes")
                        .and_then(|value| value.as_u64())
                        .map(|value| value as usize),
                    max_file_bytes: raw_model
                        .pointer("/limits/maxFileBytes")
                        .and_then(|value| value.as_u64())
                        .map(|value| value as usize),
                    max_total_file_bytes: raw_model
                        .pointer("/limits/maxTotalFileBytes")
                        .and_then(|value| value.as_u64())
                        .map(|value| value as usize),
                    file_inputs: raw_model
                        .pointer("/limits/fileInputs")
                        .and_then(|value| value.as_bool())
                        .unwrap_or(false),
                },
                reasoning: raw_model
                    .get("reasoning")
                    .filter(|v| !v.is_null())
                    .cloned()
                    .map(serde_json::from_value)
                    .transpose()
                    .ok()?,
                pricing,
            });
        }
        for model in &models {
            bridge_services::byok::validate_model(model).ok()?;
        }
        providers.push(ByokProvider {
            test_on_startup: item
                .get("testOnStartup")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            last_test: None,
            last_test_ms: None,
            available_models: None,
            allow_insecure_loopback,
            transport,
            id,
            name: item.get("name")?.as_str()?.into(),
            base_url,
            protocol,
            auth_style: item
                .get("authStyle")
                .and_then(|value| serde_json::from_value(value.clone()).ok())
                .unwrap_or_else(|| default_auth_style(protocol)),
            credential_ref,
            credential_status: status,
            enabled: item
                .get("enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            models,
        });
    }
    let saved_catalog_revision = value
        .get("bundledCatalogRevision")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    crate::byok::merge_bundled(&mut providers, saved_catalog_revision);
    Some(ByokProfile {
        profile: value.get("profile")?.as_str()?.into(),
        revision: value
            .get("revision")
            .and_then(|value| value.as_u64())
            .unwrap_or(1) as u32,
        display_currency: currency,
        token_unit,
        providers,
        default_model: value
            .get("defaultModel")
            .cloned()
            .and_then(|value| serde_json::from_value(value).ok()),
        budget: value
            .get("budget")
            .cloned()
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_else(default_byok_budget),
    })
}
// Retain a handle to the exact process lifetime, so a dead window cannot leave
// cleanup permanently pending and a reused PID cannot release another session.
pub(crate) struct DesktopLifetime {
    #[cfg(windows)]
    handle: usize,
    #[cfg(target_os = "macos")]
    process: bridge_platform::MacProcessLifetime,
}
impl DesktopLifetime {
    #[cfg(windows)]
    pub(crate) fn track(pid: u32) -> Result<Self, String> {
        let handle =
            unsafe { windows_sys::Win32::System::Threading::OpenProcess(0x00100000, 0, pid) };
        if handle.is_null() {
            return Err("Desktop lifetime handle unavailable".into());
        }
        Ok(Self {
            handle: handle as usize,
        })
    }
    #[cfg(target_os = "macos")]
    pub(crate) fn track(pid: u32) -> Result<Self, String> {
        Ok(Self {
            process: bridge_platform::MacProcessLifetime::track(pid)?,
        })
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    pub(crate) fn track(_: u32) -> Result<Self, String> {
        Err("Desktop lifetime requires Windows".into())
    }
    pub(crate) fn stopped(&self) -> bool {
        #[cfg(windows)]
        {
            unsafe {
                windows_sys::Win32::System::Threading::WaitForSingleObject(self.handle as _, 0)
                    == windows_sys::Win32::Foundation::WAIT_OBJECT_0
            }
        }
        #[cfg(target_os = "macos")]
        {
            self.process.stopped()
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            false
        }
    }
}
impl Drop for DesktopLifetime {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.handle as _);
        }
    }
}

struct Attachment {
    target_id: String,
    context: Context,
    port: u16,
    active: Arc<AtomicBool>,
    cleaned: Arc<AtomicBool>,
    owner: Option<Arc<DesktopLifetime>>,
}
struct RendererState {
    snapshot: Snapshot,
    routes: crate::routes::Routes,
    port: Option<u16>,
}
impl Attachment {
    fn owns_ui(&self) -> bool {
        if self.owner.as_deref().is_some_and(DesktopLifetime::stopped) {
            self.active.store(false, Ordering::SeqCst);
            self.cleaned.store(true, Ordering::SeqCst);
        }
        !self.cleaned.load(Ordering::SeqCst)
    }
}
pub struct Control {
    pub store: Store,
    pub(crate) routes: crate::routes::Routes,
    pub snapshot: Snapshot,
    pub(crate) base: PathBuf,
    commerce: CommercePreview,
    attachments: Vec<Attachment>,
    provider_selection_owner: Arc<Mutex<bool>>,
    renderers: Vec<RendererState>,
    pub gateway: Option<(std::net::SocketAddr, bridge_gateway::GatewayState)>,
    pub(crate) switch_pauses: std::collections::HashMap<OperationId, bridge_gateway::ThreadPause>,
    pub(crate) switch_credentials: std::collections::HashSet<OperationId>,
    pub(crate) scoped_resolver: std::sync::Arc<bridge_gateway::scoped::ThreadScopedResolver>,
    manual: Option<crate::manual::PreparedManual>,
    pub shutdown: bool,
    quit_deadline: Option<std::time::Instant>,
    pub(crate) managed_port: Option<u16>,
    pub(crate) desktop_installation: Option<bridge_platform::DesktopInstallation>,
    pub(crate) auto_attach: bool,
    pub(crate) ui_epoch: u64,
    // Desktop setup authorization is separate from hosted account access.
    byok_session: bool,
    pub(crate) connection_busy: Arc<AtomicBool>,
    pub(crate) usage_dirty: Arc<AtomicU64>,
    pub(crate) account_dirty: Arc<AtomicU64>,
    pub(crate) feed_refresh: Arc<AtomicBool>,
    pub(crate) byok_tests: Option<std::sync::mpsc::Sender<crate::byok::TestJob>>,
    pub(crate) byok_active_tests: std::collections::HashMap<String, OperationId>,
    pub(crate) backend_mode: BackendMode,
    pub(crate) hosted_refresh: Arc<AtomicBool>,
    pending_logout: Option<crate::account::PendingLogout>,
    pub(crate) hosted_restored: bool,
    pub(crate) developer_credential_ref: CredentialRef,
}
fn developer_reference(provider: &str) -> Result<CredentialRef, String> {
    match provider {
        "managed" => Ok(CredentialRef(MANAGED_CREDENTIAL.into())),
        _ => Err("Unknown developer provider".into()),
    }
}
fn developer_name(reference: &CredentialRef) -> &'static str {
    let _ = reference;
    "managed"
}
fn credential_present(reference: &CredentialRef) -> bool {
    #[cfg(test)]
    {
        // Unit tests verify control state without reading the user's actual file vault.
        let _ = reference;
        false
    }
    #[cfg(not(test))]
    {
        PlatformVault::default().get(&reference.0).is_ok()
    }
}
impl Control {
    fn release_provider_selection(&mut self) {
        let Ok(mut enabled) = self.provider_selection_owner.lock() else {
            return;
        };
        *enabled = false;
        if self.snapshot.development_mode {
            return;
        }
        let result = crate::codex_config().and_then(|config| {
            bridge_codex::config::ConfigEditor::new(config, self.base.join("recovery"), true)
                .map_err(|_| "Provider selection journal unavailable".to_string())?
                .recover_provider_selection()
                .map_err(|_| "Provider selection recovery unconfirmed".to_string())
        });
        if result.is_err() {
            let _ = self
                .store
                .diagnostic("provider-selection", "RECOVERY_UNCONFIRMED", unix_now());
        }
    }
    pub(crate) fn should_shutdown(&mut self) -> bool {
        if self.quit_deadline.is_some_and(|deadline| {
            !self.attachments.iter().any(Attachment::owns_ui)
                || std::time::Instant::now() >= deadline
        }) {
            self.shutdown = true;
        }
        self.shutdown
    }
    pub(crate) fn attached_targets(&self) -> Vec<(u16, String)> {
        self.attachments
            .iter()
            .filter(|attachment| attachment.active.load(Ordering::SeqCst) && attachment.owns_ui())
            .map(|attachment| (attachment.port, attachment.target_id.clone()))
            .collect()
    }
    pub(crate) fn owns_target(&self, port: u16, target: &str) -> bool {
        self.attachments
            .iter()
            .any(|a| a.port == port && a.target_id == target && a.owns_ui())
    }
    fn select_renderer(&mut self, attested: &Context) -> Result<(), String> {
        if !self
            .attachments
            .iter()
            .any(|a| a.context == *attested && a.active.load(Ordering::SeqCst) && a.owns_ui())
        {
            return Err("Desktop renderer lifetime ended".into());
        }
        if self.snapshot.context == *attested {
            return Ok(());
        }
        let index = self
            .renderers
            .iter()
            .position(|r| r.snapshot.context == *attested)
            .ok_or("Desktop renderer state unavailable")?;
        let mut next = self.renderers.swap_remove(index);
        // Account/catalog/balance are installation-wide; routing and preparations are
        // owned by the exact attested renderer and never copied across windows.
        next.snapshot.byok = self.snapshot.byok.clone();
        next.snapshot.metrics.byok_total_spent = self.snapshot.metrics.byok_total_spent.clone();
        next.snapshot.metrics.byok_unknown_cost_requests =
            self.snapshot.metrics.byok_unknown_cost_requests;
        next.snapshot.account = self.snapshot.account.clone();
        next.snapshot.catalog = self.snapshot.catalog.clone();
        next.snapshot.hosted_catalog = self.snapshot.hosted_catalog.clone();
        next.snapshot.hosted_feed = self.snapshot.hosted_feed.clone();
        next.snapshot.hosted_referral = self.snapshot.hosted_referral.clone();
        next.snapshot.balance = self.snapshot.balance.clone();
        self.activate_renderer(next);
        Ok(())
    }
    fn activate_renderer(&mut self, next: RendererState) {
        let previous = RendererState {
            snapshot: std::mem::replace(&mut self.snapshot, next.snapshot),
            routes: std::mem::replace(&mut self.routes, next.routes),
            port: std::mem::replace(&mut self.managed_port, next.port),
        };
        self.renderers.retain(|r| {
            self.attachments
                .iter()
                .any(|a| a.context == r.snapshot.context && a.owns_ui())
        });
        if self
            .attachments
            .iter()
            .any(|a| a.context == previous.snapshot.context && a.owns_ui())
        {
            self.renderers.push(previous);
        }
    }
    /// A new UI attachment discovers its own document generation. Route and
    /// probe sessions continue to require the already bound identity instead.
    pub(crate) fn attachment_context(&self) -> Context {
        let mut context = self.snapshot.context.clone();
        context.thread_id = None;
        context.session_id = None;
        context.renderer_generation = None;
        context.target_id = None;
        context
    }
    pub(crate) fn desktop_access_allowed(&self) -> bool {
        self.byok_session || crate::account::signed_in(&self.base)
    }
    pub(crate) fn select_launch_profile(&mut self, profile: Option<&str>) -> Result<(), String> {
        if self.shutdown || self.quit_deadline.is_some() {
            return Err("Bridge is shutting down; start it again before connecting".into());
        }
        if !matches!(profile, None | Some("byok" | "shtabium")) {
            return Err("Unknown connection profile".into());
        }
        let byok = match profile {
            Some("byok") => true,
            Some("shtabium") => false,
            _ => self.byok_session,
        };
        if !byok && !crate::account::signed_in(&self.base) {
            return Err("Sign in before launching Shtabium".into());
        }
        self.byok_session = byok;
        self.snapshot.connection_profile = if byok {
            ConnectionProfile::Byok
        } else {
            ConnectionProfile::Shtabium
        };
        if byok {
            let selected = self.snapshot.byok.get_or_insert_with(|| ByokProfile {
                profile: "byok".into(),
                revision: 0,
                display_currency: "USD".into(),
                token_unit: 1_000_000,
                providers: crate::byok::bundled_providers(),
                default_model: None,
                budget: default_byok_budget(),
            });
            selected.profile = "byok".into();
        } else if let Some(selected) = self.snapshot.byok.as_mut() {
            selected.profile = "shtabium".into();
        }
        // Sign-out suspends the shared gateway. BYOK does not pass through
        // PreviewSessionSync, so a new authorized launch must resume it here.
        if let Some((_, gateway)) = &self.gateway {
            gateway.resume_admission();
        }
        Ok(())
    }
    pub(crate) fn validate_desktop_intent(
        &self,
        expected_epoch: u64,
        automatic: bool,
    ) -> Result<(), String> {
        if self.ui_epoch != expected_epoch || self.shutdown || (automatic && !self.auto_attach) {
            return Err("Desktop connection was cancelled by a newer UI action".into());
        }
        if !self.desktop_access_allowed() {
            return Err("Choose BYOK or sign in to Shtabium before connecting Codex".into());
        }
        Ok(())
    }
    fn validate_attach_intent(&self, expected_epoch: u64, automatic: bool) -> Result<(), String> {
        self.validate_desktop_intent(expected_epoch, automatic)?;
        if self.attachments.iter().any(Attachment::owns_ui) {
            return Err("UI attached or cleanup pending".into());
        }
        Ok(())
    }
    pub fn open(base: PathBuf, development: bool) -> Result<Self, String> {
        Self::open_mode(base, development, BackendMode::configured()?)
    }
    pub(crate) fn open_mode(
        base: PathBuf,
        development: bool,
        backend_mode: BackendMode,
    ) -> Result<Self, String> {
        let development = development && backend_mode == BackendMode::Demo;
        let mut store = Store::open(&base.join("bridge.db"))
            .map_err(|_| "Helper already running or metadata unavailable")?;
        let mut generation_bytes = [0u8; 4];
        getrandom::fill(&mut generation_bytes).map_err(|_| "Secure generation unavailable")?;
        let generation = u32::from_le_bytes(generation_bytes).max(1);
        let context = Context {
            installation_id: InstallationId("desktop-local".into()),
            host_id: HostId("local".into()),
            thread_id: None,
            session_id: None,
            process_generation: generation,
            target_id: None,
            renderer_generation: None,
        };
        store
            .mark_restarted(&context.installation_id, generation)
            .map_err(|_| "Generation persistence failed")?;
        store
            .repair_byok_tariffs(
                &context,
                bridge_services::byok_pricing::repair_recorded_discount,
            )
            .map_err(|_| "BYOK tariff repair failed")?;
        store
            .reconcile_byok_estimates(&context, bridge_services::usage::estimate_recorded)
            .map_err(|_| "BYOK estimate reconciliation failed")?;
        let commerce = if development {
            CommercePreview::isolated_development()
        } else {
            CommercePreview::default()
        };
        let destination = Destination {
            hosted_selection: None,
            model_parameters: Default::default(),
            reasoning_effort: None,
            route: Route::Native,
            model: None,
            policy: None,
            provider_id: None,
            model_ref: None,
        };
        let mut snapshot = Snapshot {
            language: None,
            app_update: None,
            hosted_customer_id: None,
            hosted_feed: None,
            hosted_referral: None,
            hosted_catalog: None,
            demo_mode: Some(backend_mode == BackendMode::Demo),
            visible: VisibleConversation::default(),
            metrics: UsageMetrics::default(),
            context,
            revision: 0,
            development_mode: development,
            capabilities: Capabilities {
                verified_build: !cfg!(target_os = "macos"),
                ..Capabilities::default()
            },
            boundary: Boundary::default(),
            desired: destination.clone(),
            selected: destination,
            engine_acknowledged: false,
            observed_route: None,
            actual_channel: None,
            account: if crate::account::signed_in(&base) {
                AccountState::AccessPending
            } else {
                commerce.account()
            },
            connection_profile: ConnectionProfile::Shtabium,
            balance: if backend_mode == BackendMode::Demo {
                store
                    .developer_balance()
                    .map_err(|_| "Developer balance unavailable")?
            } else {
                bridge_services::observations::unavailable_balance()
            },
            usage: Usage {
                byok_details: None,
                input_tokens: None,
                cached_input_tokens: None,
                output_tokens: None,
                reasoning_tokens: None,
                cost: None,
                state: CostState::Unavailable,
                authority: if development {
                    Authority::DevelopmentMock
                } else {
                    Authority::DirectEstimate
                },
            },
            catalog: catalog::entries(development),
            byok: None,
        };
        if backend_mode == BackendMode::Hosted {
            snapshot.catalog.clear();
            snapshot.balance = bridge_services::observations::unavailable_balance();
            snapshot.usage.authority = Authority::ServerAuthoritative;
        }
        if !development {
            snapshot.byok = load_byok_profile(&base);
            if let Some(profile) = snapshot.byok.as_mut() {
                crate::byok::restore_test_history(&store, profile);
            }
        }
        let byok_session = snapshot
            .byok
            .as_ref()
            .is_some_and(|profile| profile.profile == "byok");
        snapshot.connection_profile = if byok_session {
            ConnectionProfile::Byok
        } else {
            ConnectionProfile::Shtabium
        };
        let developer_credential_ref = store
            .metadata("provider_reference", "selected-direct-upstream")
            .map_err(|_| "Developer provider selection unavailable")?
            .and_then(|value| value["reference"].as_str().map(str::to_owned))
            .map(CredentialRef)
            .filter(|reference| endpoint_for(reference).is_some())
            .unwrap_or_else(|| CredentialRef(MANAGED_CREDENTIAL.into()));
        Ok(Self {
            store,
            routes: crate::routes::Routes::default(),
            snapshot,
            base,
            commerce,
            attachments: Vec::new(),
            provider_selection_owner: Arc::new(Mutex::new(false)),
            renderers: Vec::new(),
            gateway: None,
            switch_pauses: Default::default(),
            switch_credentials: Default::default(),
            scoped_resolver: std::sync::Arc::new(
                bridge_gateway::scoped::ThreadScopedResolver::default(),
            ),
            manual: None,
            shutdown: false,
            quit_deadline: None,
            managed_port: None,
            desktop_installation: None,
            auto_attach: false,
            ui_epoch: 0,
            byok_session,
            connection_busy: Arc::new(AtomicBool::new(false)),
            usage_dirty: Arc::new(AtomicU64::new(0)),
            account_dirty: Arc::new(AtomicU64::new(0)),
            feed_refresh: Arc::new(AtomicBool::new(false)),
            byok_tests: None,
            byok_active_tests: Default::default(),
            backend_mode,
            hosted_refresh: Arc::new(AtomicBool::new(true)),
            pending_logout: None,
            hosted_restored: false,
            developer_credential_ref,
        })
    }
    /// Called only after the validated official Desktop has stopped for restart.
    pub(crate) fn release_stopped_desktop_ui(&mut self) {
        for attachment in self.attachments.drain(..) {
            attachment.active.store(false, Ordering::SeqCst);
        }
        self.managed_port = None;
        self.renderers.clear();
        self.routes.invalidate_renderer();
        self.snapshot.context.target_id = None;
        self.snapshot.context.renderer_generation = None;
        self.auto_attach = false;
        self.ui_epoch = self.ui_epoch.wrapping_add(1);
    }
    fn logout_preview(&mut self) -> Result<(), String> {
        let result = crate::account::begin_logout(&self.base).map(|pending| {
            self.pending_logout = pending;
        });
        self.finish_logout(result)
    }
    pub(crate) fn take_pending_logout(&mut self) -> Option<crate::account::PendingLogout> {
        self.pending_logout.take()
    }
    fn finish_logout(&mut self, result: Result<(), String>) -> Result<(), String> {
        // Browser launch can fail after secure credentials were cleared. Finish
        // admission/UI cleanup in that case before reporting the browser error.
        if result.is_err() && crate::account::signed_in(&self.base) {
            return result;
        }
        self.byok_session = false;
        self.snapshot.account = AccountState::SignedOut;
        if self.backend_mode == BackendMode::Hosted {
            self.snapshot.hosted_customer_id = None;
            self.snapshot.hosted_catalog = None;
            self.snapshot.hosted_feed = None;
            self.snapshot.hosted_referral = None;
            self.snapshot.balance = bridge_services::observations::unavailable_balance();
            self.hosted_restored = false;
        }
        self.auto_attach = false;
        self.managed_port = None;
        self.ui_epoch = self.ui_epoch.wrapping_add(1);
        if let Some((_, gateway)) = &self.gateway {
            gateway.stop_admission();
        }
        for attachment in &self.attachments {
            attachment.active.store(false, Ordering::SeqCst);
        }
        if let Some(identity) = crate::startup::current_runtime_identity() {
            let _ = std::fs::write(self.base.join("launcher-sign-out"), identity);
        }
        result
    }
    pub fn respond(&mut self, id: String, action: LocalAction) -> LocalResponse {
        match self.handle(action) {
            Ok(data) => LocalResponse {
                request_id: id,
                ok: true,
                data,
                error: None,
            },
            Err(error) => LocalResponse {
                request_id: id,
                ok: false,
                data: Value::Null,
                error: Some(error),
            },
        }
    }
    pub fn handle(&mut self, action: LocalAction) -> Result<Value, String> {
        self.snapshot.language = Some(crate::language::read(&self.base));
        self.snapshot.app_update = read_app_update(&self.base);
        match action{
LocalAction::ManualContinuationPreview{port,thread_id,summary_id,operation_id,provider,model}=>{if self.snapshot.development_mode{return Err("Live manual probe cannot use commerce mock state".into());}let (prepared,preview)=crate::manual::prepare(&self.base,&self.snapshot.context,port,&thread_id,&summary_id,&operation_id,&provider,model)?;self.manual=Some(prepared);Ok(preview)},
LocalAction::ManualContinuationCommit{operation_id,expected_preview_hash}=>{let gateway_drained=if let Some((_,gateway))=&self.gateway{gateway.stop_admission();gateway.in_flight()==0}else{true};let manual=self.manual.as_mut().filter(|m|m.operation()==operation_id).ok_or("Manual operation unavailable; do not recreate a child")?;manual.commit(&self.base,&expected_preview_hash,gateway_drained)},
LocalAction::ManualContinuationReconcile{operation_id}=>{let manual=self.manual.as_mut().filter(|m|m.operation()==operation_id).ok_or("Manual operation context lost; retained journal must be inspected before another child")?;manual.reconcile()},
LocalAction::ProbeRead{port,thread_id}=>crate::summaries::read(&self.snapshot.context,port,&thread_id),
LocalAction::SummaryPrepare{port,thread_id,summary_id}=>crate::summaries::prepare(&self.base,&self.snapshot.context,port,&thread_id,&summary_id),
LocalAction::SummaryGet{thread_id,summary_id}=>crate::summaries::get(&self.base,&self.snapshot.context,&thread_id,&summary_id),
LocalAction::SummaryEdit{thread_id,summary_id,expected_version,text}=>crate::summaries::edit(&self.base,&self.snapshot.context,&thread_id,&summary_id,expected_version,&text),
LocalAction::SummaryDiscard{thread_id,summary_id}=>crate::summaries::discard(&self.base,&self.snapshot.context,&thread_id,&summary_id),
        LocalAction::PreviewSessionSync=>{if !crate::account::signed_in(&self.base){return Err("Sign in before connecting Shtabium".into());}
if self.attachments.iter().any(|a|!a.active.load(Ordering::SeqCst)&&a.owns_ui()){return Err("Signing out is finishing; wait before connecting again".into());}self.hosted_refresh.store(true,Ordering::SeqCst);self.snapshot.account=AccountState::AccessPending;if let Some((_,gateway))=&self.gateway{gateway.resume_admission();}Ok(json!({"local_preview_account":true,"hosted_access":false}))},
        LocalAction::PreviewLogout=>{self.logout_preview()?;Ok(json!({"signed_out":true}))},
        LocalAction::RuntimeReady|LocalAction::StartDesktop|LocalAction::ReconnectDesktop{..}|LocalAction::ConnectDesktop{..}|LocalAction::Quit=>Err("Action must be dispatched through the IPC owner".into()),
        LocalAction::Shutdown=>{if self.attachments.iter().any(Attachment::owns_ui){return Err("Detach UI before quitting".into());}self.shutdown=true;Ok(json!({"shutdown":true}))},
        LocalAction::Health=>Ok(json!({"helper_pid":std::process::id(),"ipc_protocol_revision":5,"attached":self.attachments.iter().any(|a|a.active.load(Ordering::SeqCst)&&a.owns_ui()),"detach_pending":self.attachments.iter().any(|a|!a.active.load(Ordering::SeqCst)&&a.owns_ui()),"shutdown":self.shutdown})),
        LocalAction::Status=>{if self.backend_mode==BackendMode::Demo{self.snapshot.balance=self.store.developer_balance().map_err(|_|"Balance unavailable")?;}let totals=self.store.usage_totals(&self.snapshot.context).map_err(|_|"Usage totals unavailable")?.1;self.snapshot.metrics.byok_total_spent=totals.byok_total_spent;self.snapshot.metrics.byok_unknown_cost_requests=totals.byok_unknown_cost_requests;self.snapshot.metrics.lifetime_tokens=totals.lifetime_tokens;self.snapshot.metrics.lifetime_known_tokens=totals.lifetime_known_tokens;self.snapshot.metrics.lifetime_unknown_requests=totals.lifetime_unknown_requests;Ok(json!({"snapshot":self.snapshot,"helper_pid":std::process::id(),"ipc_protocol_revision":5,"runtime_identity":crate::startup::current_runtime_identity(),"auto_attach":self.auto_attach,"debug_port":self.managed_port,"attached":self.attachments.iter().any(|a| a.active.load(Ordering::SeqCst) && a.owns_ui()),"detach_pending":self.attachments.iter().any(|a| !a.active.load(Ordering::SeqCst) && a.owns_ui()),"pending_operations":self.store.reconcile_pending().map_err(|_|"Operation reconciliation unavailable")?.len(),"hosted_commerce":"inactive","developer_provider":developer_name(&self.developer_credential_ref),"credential_present":credential_present(&self.developer_credential_ref),"desktop_verified":false,"gateway":self.gateway.as_ref().map(|(address,state)|json!({"address":address,"in_flight":state.in_flight(),"admitting":state.is_admitting(),"correlation_issuance":"disabled"}))}))},
        LocalAction::Snapshot{context}=>{if context!=self.snapshot.context{return Err("CONTEXT_CHANGED".into());}Ok(json!(self.snapshot))},
        LocalAction::Discover=>Ok(json!(bridge_platform::discover()?)),
        LocalAction::Launch{port}=>{if port==0{return Err("Invalid port".into());}let installations=bridge_platform::discover()?;if installations.len()!=1{return Err("Expected one official Desktop installation".into());}let pid=bridge_platform::launch(&installations[0],port)?;Ok(json!({"launch_pid":pid,"listener_verified":false,"coding_turn_sent":false}))},
        LocalAction::Attach{..}=>Err("Attach must be dispatched through the helper session owner".into()),
        LocalAction::Detach=>{self.auto_attach=false;self.managed_port=None;self.ui_epoch=self.ui_epoch.wrapping_add(1);for a in &self.attachments {a.active.store(false,Ordering::SeqCst);}Ok(json!({"detach_requested":true,"native_history_preserved":true}))},
        LocalAction::StoreDeveloperCredential{secret,provider}=>{let reference=provider.as_deref().map(developer_reference).transpose()?.unwrap_or_else(||CredentialRef(MANAGED_CREDENTIAL.into()));PlatformVault::default().put(&reference.0,Secret::new(secret.into_bytes()).map_err(|_|"Invalid credential length")?).map_err(|_|"Protected credential storage unavailable")?;Ok(json!({"credential_present":true,"masked":true,"developer_provider":developer_name(&reference)}))},
        LocalAction::SelectDeveloperProvider{provider}=>{let reference=developer_reference(&provider)?;self.store.put_record("selected-direct-upstream",&bridge_storage::MetadataRecord::ProviderReference{reference:reference.clone()}).map_err(|_|"Developer provider selection could not be saved")?;self.developer_credential_ref=reference;Ok(json!({"developer_provider":provider,"credential_present":credential_present(&self.developer_credential_ref)}))},
        LocalAction::StoreByokCredential{provider_id,secret}=>{self.invalidate_byok_connection(&provider_id).map_err(|_|"Connection validation reset failed")?;let reference=format!("byok.{}",provider_id); PlatformVault::default().put(&reference,Secret::new(secret.into_bytes()).map_err(|_|"Invalid credential length")?).map_err(|_|"Protected credential storage unavailable")?; Ok(json!({"provider_id":provider_id,"credential_present":true,"masked":true}))},
        LocalAction::RemoveByokCredential{provider_id}=>{self.invalidate_byok_connection(&provider_id).map_err(|_|"Connection validation reset failed")?;let reference=format!("byok.{}",provider_id); PlatformVault::default().remove(&reference).map_err(|_|"Protected credential storage unavailable")?; Ok(json!({"provider_id":provider_id,"credential_present":false}))},
        LocalAction::WriteByokConfig{contents}=>{ if contents.len()>2_000_000 { return Err("BYOK configuration is too large".into()); } let path=self.base.join("byok-config.jsonc"); if let Ok(existing)=std::fs::read_to_string(&path) { if existing != contents { return Err("BYOK configuration already exists; reload it before editing".into()); } return Ok(json!({"written":false,"path":path})); } let temp=path.with_extension("jsonc.tmp"); bridge_storage::securefs::create_protected(&temp,contents.as_bytes()).map_err(|_|"Protected BYOK configuration write failed")?; std::fs::rename(&temp,&path).map_err(|_|"BYOK configuration commit failed")?; Ok(json!({"written":true,"path":path,"revision":bridge_storage::securefs::hash(contents.as_bytes())}))},
        LocalAction::RemoveDeveloperCredential=>{PlatformVault::default().remove(&self.developer_credential_ref.0).map_err(|_|"Protected credential storage unavailable")?;Ok(json!({"credential_present":false}))},
        LocalAction::RestorePreview{journal_id}=>self.restore(&journal_id,None),
        LocalAction::RestoreCommit{journal_id,expected_preview_hash}=>self.restore(&journal_id,Some(expected_preview_hash)),
        LocalAction::DiagnosticsPreview=>self.store.diagnostics_preview().map_err(|_|"Diagnostics unavailable".into()).map(|v|json!({"preview_hash":securefs::hash(v.to_string().as_bytes()),"redacted_preview":v})),
        LocalAction::DiagnosticsExport{expected_preview_hash}=>{let preview=self.store.diagnostics_preview().map_err(|_|"Diagnostics unavailable")?;let bytes=serde_json::to_vec_pretty(&preview).map_err(|_|"Export serialization unavailable")?;if securefs::hash(preview.to_string().as_bytes())!=expected_preview_hash{return Err("Diagnostics preview changed; review again".into());}let export=self.base.join(format!("support-{}.json",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|_|"Clock unavailable")?.as_nanos()));securefs::create_protected(&export,&bytes).map_err(|_|"Protected export failed")?;Ok(json!({"export_path":export,"redacted":true}))},
        LocalAction::Invoke{envelope}=>self.invoke(&envelope).map(|v|json!(v)),
    }
    }
    fn restore(&mut self, id: &str, expected: Option<String>) -> Result<Value, String> {
        if !self.snapshot.boundary.is_idle() {
            return Err("Active work must reach a safe boundary before restore".into());
        }
        if self.attachments.iter().any(Attachment::owns_ui) && expected.is_some() {
            return Err("Detach the injected UI and verify cleanup before restoring config".into());
        }
        let editor = ConfigEditor::new(codex_config()?, self.base.join("recovery"), false)
            .map_err(|_| "Restore configuration unavailable")?;
        let preview = editor
            .restore_preview(id)
            .map_err(|_| "Protected ownership journal unavailable")?;
        let current_config_hash =
            securefs::hash(&std::fs::read(codex_config()?).map_err(|_| "Config unavailable")?);
        let value = json!({"journal_id":id,"current_config_hash":current_config_hash,"owned_fields":preview.owned_fields,"conflicts":preview.conflicts,"completed":preview.completed,"native_login_preserved":true});
        let hash = securefs::hash(value.to_string().as_bytes());
        if let Some(expected) = expected {
            if let Some((_, gateway)) = &self.gateway {
                gateway.stop_admission();
                if gateway.in_flight() != 0 {
                    return Err("External work remains active; reconcile before restore".into());
                }
            }
            if expected != hash {
                return Err("Restore preview changed; review again".into());
            }
            let result = editor.restore(id, CrashPoint::None).map_err(
                |_| "Restore conflict or interrupted operation; current settings preserved",
            )?;
            return Ok(
                json!({"completed":result.completed,"owned_fields":result.owned_fields,"conflicts":result.conflicts,"native_network_verified":false}),
            );
        }
        Ok(json!({"preview_hash":hash,"preview":value}))
    }
    pub fn invoke(&mut self, request: &MutationEnvelope) -> Result<OperationResult, String> {
        self.snapshot.language = Some(crate::language::read(&self.base));
        self.snapshot.app_update = read_app_update(&self.base);
        if matches!(request.command, Command::ContextGet) && self.managed_port.is_some() {
            self.refresh_route_selection();
        }
        let mut validated = request.clone();
        if matches!(
            request.command,
            Command::AuthManageSessions
                | Command::LanguageSet { .. }
                | Command::BridgeHide
                | Command::BridgeQuit
                | Command::AuthSignOut
                | Command::ContextGet
                | Command::OperationGet { .. }
        ) {
            // Window-bound global actions must survive a concurrently completed
            // route operation. Schema and renderer ownership still apply.
            validated.expected_revision = self.snapshot.revision;
        }
        if let Err(code) = validate_request(
            &serde_json::to_vec(&validated).map_err(|_| "Invalid request encoding")?,
            &self.snapshot.context,
            self.snapshot.revision,
        ) {
            if code != ErrorCode::RevisionConflict {
                return Err("Invalid, stale or oversized management request".into());
            }
            // A rejected revision never entered the native mutation path.
            // Journal the terminal rejection so even a lost error reply can be
            // reconciled by the original operation ID instead of waiting forever.
            let mut result = self
                .store
                .accept(request)
                .map_err(|_| "Operation identity conflict")?;
            if result.state == OperationState::Preparing {
                result.state = OperationState::Failed;
                result.error = Some(SafeError { code, message: "This chat changed before the operation started. Its current state has been refreshed.".into(), retryable: true, recovery: vec![Recovery::RefreshContext] });
                result.snapshot = Some(self.snapshot.clone());
                self.store
                    .store(&result)
                    .map_err(|_| "Operation rejection persistence failed")?;
            }
            return Ok(result);
        }
        // Context/catalog/status reads are projections, not mutations. Do not
        // create durable preparing/committed journal rows or serialize a full
        // snapshot through SQLite on every refresh.
        if request.command.is_snapshot_read() {
            return Ok(OperationResult {
                api_version: 1,
                operation_id: request.operation_id.clone(),
                context: self.snapshot.context.clone(),
                revision: self.snapshot.revision,
                state: OperationState::Committed,
                error: None,
                snapshot: Some(self.snapshot.clone()),
                preview: None,
                checkout_id: None,
                payment: None,
            });
        }
        if let Command::OperationGet {
            operation_id,
            abandon_if_missing_before,
        } = &request.command
        {
            if let Some(result) = self.reconcile_thread_switch(operation_id)? {
                return Ok(result);
            }
            if let Some(result) = self.reconcile_summary(operation_id)? {
                return Ok(result);
            }
            if let Ok(Some(result)) = self.reconcile_fresh_route(operation_id) {
                return Ok(result);
            }
            if let Ok(Some(result)) = self.reconcile_draft_native_return(operation_id) {
                return Ok(result);
            }
            if let Some(result) = self.reconcile_fork_creation(operation_id)? {
                return Ok(result);
            }
            if let Ok(Some(result)) = self.reconcile_fork_cleanup(operation_id) {
                return Ok(result);
            }
            if let Some(result) = self
                .reconcile_unjournaled_saved_switch(operation_id)
                .map_err(|_| "Checking the saved provider switch")?
            {
                return Ok(result);
            }
            let stored = self
                .store
                .get(operation_id)
                .map_err(|_| "Operation read failed")?;
            let Some(mut stored) = stored else {
                let now = unix_now();
                if !abandon_if_missing_before
                    .is_some_and(|deadline| (now..=now + 3600).contains(&i64::from(deadline)))
                {
                    return Err("Operation unknown; do not blindly retry".into());
                }
                let result = OperationResult {
                    api_version: 1,
                    operation_id: operation_id.clone(),
                    context: self.snapshot.context.clone(),
                    revision: self.snapshot.revision,
                    state: OperationState::Failed,
                    error: Some(SafeError {
                        code: ErrorCode::OperationNotAccepted,
                        message: "Bridge did not start the switch. The original request is closed."
                            .into(),
                        retryable: true,
                        recovery: vec![Recovery::RefreshContext],
                    }),
                    snapshot: Some(self.snapshot.clone()),
                    preview: None,
                    checkout_id: None,
                    payment: None,
                };
                if !self
                    .store
                    .record_unaccepted(request, &result)
                    .map_err(|_| "Could not close the unaccepted operation")?
                {
                    return Err("Operation admission changed; check again".into());
                }
                return Ok(result);
            };
            if self
                .store
                .request(operation_id)
                .ok()
                .flatten()
                .is_some_and(|request| {
                    matches!(request.command, Command::ByokProviderValidate { .. })
                })
            {
                stored.snapshot = Some(self.snapshot.clone());
            }
            return Ok(stored);
        }
        let accepted = self
            .store
            .accept(request)
            .map_err(|_| "Operation identity conflict")?;
        if accepted.state != OperationState::Preparing {
            return Ok(accepted);
        }
        let mut result = accepted;
        if let Command::ByokProviderValidate {
            provider_id,
            model_id,
        } = &request.command
        {
            if let Err(error) =
                self.queue_byok_test(request, &mut result, provider_id, model_id.as_deref())
            {
                result.state = OperationState::Failed;
                result.error = Some(error);
                result.snapshot = Some(self.snapshot.clone());
                self.store
                    .store(&result)
                    .map_err(|_| "Test admission persistence failed")?;
            }
            return Ok(result);
        }
        let mut response:Result<(),SafeError>=match &request.command{
            Command::LanguageSet { preference, expected_language_revision } => crate::language::write(&self.base, preference, *expected_language_revision).map(|language| { self.snapshot.language = Some(language); }).map_err(|message| SafeError { code: ErrorCode::InvalidRequest, message, retryable: false, recovery: vec![] }),
            Command::AppearanceSet { preference, resolved } => crate::appearance::write(&self.base, &crate::appearance::Appearance { preference: preference.clone(), resolved: resolved.clone() }).map_err(|message| SafeError { code: ErrorCode::InvalidRequest, message, retryable: false, recovery: vec![] }),
            Command::ProfileSet { profile } => (|| -> Result<(), SafeError> {
                if !matches!(profile.as_str(), "shtabium" | "byok") { return Err(byok_error(ErrorCode::ByokConfigInvalid, "Choose Shtabium or BYOK")); }
                if profile == "shtabium" && !crate::account::signed_in(&self.base) {
                    if let Some(identity) = crate::startup::current_runtime_identity() {
                        bridge_storage::securefs::create_protected(&self.base.join("launcher-sign-in"), identity.as_bytes())
                            .or_else(|_| std::fs::write(self.base.join("launcher-sign-in"), identity.as_bytes())).map_err(|_| byok_error(ErrorCode::UpstreamUnavailable, "Could not open the launcher"))?;
                    }
                    return Err(byok_error(ErrorCode::AuthRequired, "Sign in in the launcher to use Shtabium"));
                }
                self.select_launch_profile(Some(profile)).map_err(|_| byok_error(ErrorCode::AuthRequired, "Sign in before switching to Shtabium"))?;
                if let Some(byok) = self.snapshot.byok.as_mut() { byok.revision = byok.revision.saturating_add(1); }
                if profile == "shtabium" { self.hosted_refresh.store(true, Ordering::SeqCst); }
                if let Some(identity) = crate::startup::current_runtime_identity() {
                    let receipt = serde_json::json!({ "runtime": identity, "profile": profile }).to_string();
                    std::fs::write(self.base.join("launcher-profile"), receipt).map_err(|_| byok_error(ErrorCode::UpstreamUnavailable, "Could not remember the connection profile"))?;
                }
                Ok(())
            })(),
            Command::ByokProviderCreate { provider } => self.create_byok_provider(provider),

            Command::ByokProviderRemove { provider_id } => { self.invalidate_byok_connection(provider_id).map_err(|_| "Could not clear provider tests")?; if let Some(profile) = &mut self.snapshot.byok { profile.providers.retain(|p| p.id != *provider_id); profile.revision = profile.revision.saturating_add(1); } Ok(()) }
            Command::ByokConfigValidate => { if load_byok_profile(&self.base).is_some() || self.snapshot.byok.is_some() { Ok(()) } else { Err(SafeError { code: ErrorCode::ByokConfigInvalid, message: "BYOK configuration is missing or invalid".into(), retryable: false, recovery: vec![Recovery::ReviewConflict] }) } }
            Command::ByokConfigReset => (|| -> Result<(), SafeError> {
                let mut restored = crate::byok::profile();
                restored.revision = self.snapshot.byok.as_ref().map(|p|p.revision.saturating_add(1)).unwrap_or(1);
                for provider in &mut restored.providers {
                    if PlatformVault::default().get(&provider.credential_ref.0).is_ok() { provider.credential_status = CredentialStatus::Present; }
                }
                let path = self.base.join("byok-config.jsonc");
                if let Ok(contents) = std::fs::read(&path) {
                    let backup = self.base.join(format!("byok-config.before-reset-{}.jsonc", bridge_storage::securefs::hash(request.operation_id.0.as_bytes())));
                    bridge_storage::securefs::create_protected(&backup, &contents).map_err(|_|byok_error(ErrorCode::ByokConfigInvalid,"Could not back up configuration; defaults were not restored"))?;
                }
                write_byok_document(&self.base, &format!("// Restored Shtabium Bridge BYOK preset\n{}\n", byok_document(&restored)))?;
                self.snapshot.byok = Some(restored);
                Ok(())
            })(),
            Command::ByokConfigReload => { if let Some(mut profile) = load_byok_profile(&self.base) { crate::byok::restore_test_history(&self.store, &mut profile); self.snapshot.byok = Some(profile); Ok(()) } else { Err(SafeError { code: ErrorCode::ByokConfigInvalid, message: "BYOK configuration could not be reloaded".into(), retryable: false, recovery: vec![Recovery::ReviewConflict] }) } }
            Command::ByokProviderUpdate { provider } => self.update_byok_provider(provider),
            Command::ByokProviderDiscover { provider_id } => self.fetch_byok_models(provider_id, true),
            Command::ByokCredentialStatus { provider_id } => (|| -> Result<(), SafeError> { let Some(profile) = &mut self.snapshot.byok else { return Err(byok_error(ErrorCode::ByokProviderUnavailable, "BYOK profile is not configured")); }; let Some(provider) = profile.providers.iter_mut().find(|entry| entry.id == *provider_id) else { return Err(byok_error(ErrorCode::ByokProviderUnavailable, "BYOK provider is not configured")); }; provider.credential_status = if PlatformVault::default().get(&provider.credential_ref.0).is_ok() { CredentialStatus::Present } else { CredentialStatus::Missing }; Ok(()) })(),
            Command::ByokCredentialPut { provider_id, credential_ref } | Command::ByokCredentialRotate { provider_id, credential_ref } => (|| -> Result<(), SafeError> { let Some(profile) = &mut self.snapshot.byok else { return Err(byok_error(ErrorCode::ByokProviderUnavailable, "BYOK profile is not configured")); }; let Some(provider) = profile.providers.iter_mut().find(|entry| entry.id == *provider_id) else { return Err(byok_error(ErrorCode::ByokProviderUnavailable, "BYOK provider is not configured")); }; if credential_ref.0 != provider.credential_ref.0 { return Err(byok_error(ErrorCode::ByokCredentialRejected, "Credential reference does not match the provider")); } provider.credential_status = if PlatformVault::default().get(&credential_ref.0).is_ok() { CredentialStatus::Present } else { CredentialStatus::Missing }; Ok(()) })(),
            Command::ByokCredentialRemove { provider_id } => (|| -> Result<(), SafeError> { self.invalidate_byok_connection(provider_id)?; let Some(profile) = &mut self.snapshot.byok else { return Err(byok_error(ErrorCode::ByokProviderUnavailable, "BYOK profile is not configured")); }; let Some(provider) = profile.providers.iter_mut().find(|entry| entry.id == *provider_id) else { return Err(byok_error(ErrorCode::ByokProviderUnavailable, "BYOK provider is not configured")); }; PlatformVault::default().remove(&provider.credential_ref.0).map_err(|_| SafeError { code: ErrorCode::OperationIndeterminate, message: "Secure credential removal requires reconciliation".into(), retryable: false, recovery: vec![Recovery::ReconcileOperation] })?; provider.credential_status = CredentialStatus::Missing; Ok(()) })(),
            Command::ByokModelCreate { provider_id, model } | Command::ByokModelUpdate { provider_id, model } => self.update_byok_model(provider_id, model),
            Command::ByokModelRemove { provider_id, model_id } => (|| -> Result<(), SafeError> { self.remove_byok_model_test(provider_id, model_id)?; let Some(profile) = &mut self.snapshot.byok else { return Err(byok_error(ErrorCode::ByokProviderUnavailable, "BYOK profile is not configured")); }; let Some(provider) = profile.providers.iter_mut().find(|entry| entry.id == *provider_id) else { return Err(byok_error(ErrorCode::ByokProviderUnavailable, "BYOK provider is not configured")); }; provider.models.retain(|entry| entry.id != *model_id); if profile.default_model.as_ref().is_some_and(|m| m.provider_id == *provider_id && m.model_id == *model_id) { profile.default_model = None; } profile.revision = profile.revision.saturating_add(1); Ok(()) })(),
            Command::ByokModelValidate { provider_id, model_id } => (|| -> Result<(), SafeError> { let Some(profile) = &self.snapshot.byok else { return Err(byok_error(ErrorCode::ByokProviderUnavailable, "BYOK profile is not configured")); }; let Some(provider) = profile.providers.iter().find(|entry| entry.id == *provider_id) else { return Err(byok_error(ErrorCode::ByokProviderUnavailable, "BYOK provider is not configured")); }; let Some(model) = provider.models.iter().find(|entry| entry.id == *model_id) else { return Err(byok_error(ErrorCode::ByokModelUnpriced, "BYOK model is not configured")); }; bridge_services::byok::validate_model(model).map_err(|_| SafeError { code: ErrorCode::ByokModelUnpriced, message: "Check model limits, settings and any configured prices".into(), retryable: false, recovery: vec![Recovery::ReviewConflict] }) })(),
            Command::ByokPolicySet { budget } | Command::ByokBudgetSet { budget } => (|| -> Result<(), SafeError> { let profile = self.snapshot.byok.get_or_insert_with(|| ByokProfile { profile: "byok".into(), revision: 0, display_currency: "USD".into(), token_unit: 1_000_000, providers: vec![], default_model: None, budget: default_byok_budget() }); if budget.concurrency == 0 || budget.concurrency > 128 || budget.retry_budget > 2 { return Err(SafeError { code: ErrorCode::ByokConfigInvalid, message: "BYOK budget limits are outside the supported local bounds".into(), retryable: false, recovery: vec![Recovery::ReviewConflict] }); } profile.budget = budget.clone(); profile.revision = profile.revision.saturating_add(1); Ok(()) })(),
            Command::BridgeHide => { self.release_provider_selection(); self.auto_attach = false; self.managed_port = None; self.ui_epoch = self.ui_epoch.wrapping_add(1); for attachment in &self.attachments { attachment.active.store(false, Ordering::SeqCst); } Ok(()) },
            Command::BridgeQuit => { self.release_provider_selection(); self.auto_attach = false; self.managed_port = None; self.ui_epoch = self.ui_epoch.wrapping_add(1); for attachment in &self.attachments { attachment.active.store(false, Ordering::SeqCst); } if let Some((_,gateway))=&self.gateway { gateway.stop_admission(); } self.quit_deadline = Some(std::time::Instant::now()+std::time::Duration::from_secs(2)); if let Some(identity)=crate::startup::current_runtime_identity() { let _ = std::fs::write(self.base.join("launcher-quit"),identity); } Ok(()) },
            Command::UpdateInstall { version } => (|| -> Result<(), SafeError> {
                let available = self
                    .snapshot
                    .app_update
                    .as_ref()
                    .is_some_and(|update| update.version == *version);
                if !available {
                    return Err(byok_error(
                        ErrorCode::InvalidRequest,
                        "The selected update is no longer available",
                    ));
                }
                if version.is_empty() || version.len() > 64 {
                    return Err(byok_error(ErrorCode::InvalidRequest, "Invalid update version"));
                }
                let identity = crate::startup::current_runtime_identity()
                    .ok_or_else(|| byok_error(ErrorCode::UpstreamUnavailable, "Bridge runtime identity is unavailable"))?;
                let request = json!({"version": version, "runtime": identity});
                let path = self.base.join("update-request.json");
                if path.exists() {
                    return Err(byok_error(
                        ErrorCode::OperationConflict,
                        "An update is already waiting to be installed",
                    ));
                }
                securefs::create_protected(&path, request.to_string().as_bytes())
                    .map_err(|_| byok_error(ErrorCode::UpstreamUnavailable, "Could not prepare the update"))?;
                Ok(())
            })(),
            Command::AuthManageSessions=>crate::account::manage_sessions(&self.base).map_err(|message|SafeError{code:ErrorCode::UpstreamUnavailable,message,retryable:true,recovery:vec![]}),
            Command::AuthBegin=>self.commerce.auth_begin().map(|a|self.snapshot.account=a),
            Command::AuthSignOut=>{self.release_provider_selection();self.logout_preview()}.map_err(|message|SafeError{code:ErrorCode::UpstreamUnavailable,message,retryable:false,recovery:vec![Recovery::ReturnNative]}),
            Command::CheckoutCreate{amount,..}=>self.commerce.checkout(&request.operation_id,amount).and_then(|id|{result.payment=Some(self.commerce.order(&id)?);result.checkout_id=Some(id);Ok(())}),
            Command::CheckoutGet{checkout_id}=>{let payment=self.commerce.order(checkout_id).or_else(|error|{if !self.commerce.enabled(){return Err(error);}let previous_id=checkout_id.0.strip_prefix("preview-").ok_or(error.clone())?;let previous=self.store.get(&OperationId(previous_id.into())).map_err(|_|error.clone())?.ok_or(error.clone())?;if previous.checkout_id.as_ref()!=Some(checkout_id)||!previous.snapshot.as_ref().is_some_and(|s|s.development_mode){return Err(error);}previous.payment.ok_or(error)});payment.map(|payment|{result.checkout_id=Some(checkout_id.clone());result.payment=Some(payment);})},
            Command::SummaryPrepare|Command::NewChatCommit{..}=>self.summary_command(request,&mut result),
            Command::ReasoningSet{..}=>self.reasoning_command(request),
            Command::HostedPreferencesSet{..}=>self.hosted_preferences_command(request),
            Command::RoutePrepare{..}|Command::RouteCommit{..}|Command::ContextReviewCancel{..}|Command::ForkPrepare{..}|Command::ForkCommit{..}|Command::ReturnNative=>self.route_command(request,&mut result),
            _=>Err(SafeError{code:ErrorCode::UnsupportedBuild,message:"Desktop engine mutations are not verified for this installation. Use safe diagnostics or local ownership-journal recovery.".into(),retryable:false,recovery:vec![Recovery::ReturnNative]}),
        };
        if response.is_ok()
            && is_byok_mutation(&request.command)
            && let Some(profile) = self.snapshot.byok.as_ref()
        {
            for provider in &profile.providers {
                for model in &provider.models {
                    if let Err(code) = self.scoped_resolver.refresh_byok_model(provider, model) {
                        response =
                            Err(byok_error(code, "Model preferences require reconciliation"));
                        break;
                    }
                }
            }
        }
        if response.is_ok()
            && is_byok_mutation(&request.command)
            && let Some(profile) = self.snapshot.byok.as_ref()
            && let Err(error) = persist_byok_profile(&self.base, profile)
        {
            response = Err(error);
        }
        match response {
            Ok(()) => {
                result.state = OperationState::Committed;
                result.snapshot = Some(self.snapshot.clone());
            }
            Err(error) => {
                result.state = if result.state == OperationState::Applying
                    || error.code == ErrorCode::OperationIndeterminate
                {
                    OperationState::Indeterminate
                } else {
                    OperationState::Failed
                };
                result.error = Some(error);
                result.snapshot = Some(self.snapshot.clone());
            }
        }
        self.store
            .store(&result)
            .map_err(|_| "Operation persistence requires reconciliation")?;
        if request.expected_visible_composer.is_some()
            && matches!(request.command, Command::ReturnNative)
            && result.state == OperationState::Committed
            && let Some(session) = self.routes.session.as_mut()
        {
            session.retire_native_return(&result.operation_id);
        }
        if request.expected_visible_thread.is_some()
            && matches!(
                request.command,
                Command::RoutePrepare { .. } | Command::RouteCommit { .. } | Command::ReturnNative
            )
            && self
                .store
                .metadata("thread_switch", &request.operation_id.0)
                .is_ok_and(|record| record.is_some())
        {
            self.retire_switch_receipt(&result);
        }
        Ok(result)
    }
}
fn support_content(
    control: &Arc<Mutex<Control>>,
    attested: &Context,
    request: &bridge_core::support::SupportRequest,
) -> Result<bridge_core::support::SupportReply, String> {
    use bridge_core::support::{SupportAction, SupportReply, SupportResult};
    static CHECKOUT_GATE: std::sync::OnceLock<Mutex<()>> = std::sync::OnceLock::new();
    let _checkout_guard = if matches!(
        request.action,
        bridge_core::support::SupportAction::TopupRecovery { .. }
            | bridge_core::support::SupportAction::TopupSelect { .. }
            | bridge_core::support::SupportAction::TopupLeave { .. }
            | bridge_core::support::SupportAction::TopupForget
            | bridge_core::support::SupportAction::TopupQuote { .. }
            | bridge_core::support::SupportAction::TopupOrder { .. }
            | bridge_core::support::SupportAction::TopupAttempt { .. }
            | bridge_core::support::SupportAction::TopupOpen { .. }
    ) {
        Some(
            CHECKOUT_GATE
                .get_or_init(|| Mutex::new(()))
                .lock()
                .map_err(|_| "Checkout session unavailable")?,
        )
    } else {
        None
    };
    let (base, epoch, identity) = {
        let mut locked = control.lock().map_err(|_| "Helper state unavailable")?;
        locked.select_renderer(attested)?;
        if locked.backend_mode != BackendMode::Hosted || locked.shutdown {
            return Err("Hosted support is unavailable".into());
        }
        bridge_core::support::validate_request(request, attested)?;
        let identity = if !matches!(request.action, SupportAction::ReferralCopy)
            && crate::account::signed_in(&locked.base)
        {
            let identity = crate::account::identity_key()?;
            if identity.1 != request.customer_id {
                return Err("Support account changed".into());
            }
            Some(identity)
        } else {
            None
        };
        (locked.base.clone(), locked.ui_epoch, identity)
    };
    // Never hold the helper mutex while refreshing credentials or waiting on Core.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "Support runtime unavailable")?;
    if matches!(request.action, SupportAction::ReferralCopy) {
        let value = runtime.block_on(async {
            let core = bridge_services::hosted::CoreClient::configured()?;
            bridge_services::referrals::fetch_copy(&core).await
        })?;
        let locked = control.lock().map_err(|_| "Helper state unavailable")?;
        if locked.shutdown || locked.ui_epoch != epoch {
            return Err("Bridge context changed during policy read".into());
        }
        return Ok(SupportReply {
            customer_id: request.customer_id.clone(),
            request_id: request.request_id.clone(),
            result: SupportResult::ReferralCopy { value },
        });
    }
    let Some(identity) = identity else {
        let reply = runtime.block_on(crate::account::widget_command(&base, request, true))?;
        let locked = control.lock().map_err(|_| "Helper state unavailable")?;
        if locked.shutdown || locked.ui_epoch != epoch || crate::account::signed_in(&base) {
            return Err("Support account changed".into());
        }
        return Ok(reply);
    };
    let checkout_reply = |result| SupportReply {
        customer_id: request.customer_id.clone(),
        request_id: request.request_id.clone(),
        result,
    };
    if let SupportAction::TopupRecovery {
        currency: _,
        legacy,
    } = &request.action
    {
        let existing = {
            let mut locked = control.lock().map_err(|_| "Helper state unavailable")?;
            if let Some(legacy) = legacy {
                crate::checkout_recovery::import(
                    &mut locked.store,
                    &request.context,
                    &request.customer_id,
                    legacy,
                )?
            } else {
                crate::checkout_recovery::load(
                    &locked.store,
                    &request.context,
                    &request.customer_id,
                )?
            }
        };
        if let Some(journal) = existing {
            let order_id = crate::checkout_recovery::view(&journal).order_id;
            if let Some(order_id) = order_id {
                let mut read = request.clone();
                read.action = SupportAction::TopupRead {
                    order_id: order_id.clone(),
                };
                let detail = runtime.block_on(crate::account::support_command(&base, &read))?;
                let SupportResult::TopupAttempt {
                    order_id: observed_id,
                    state,
                    ..
                } = detail.result
                else {
                    return Err("Core order detail unavailable".into());
                };
                if observed_id != order_id
                    || !crate::checkout_recovery::terminal_order_state(&state)
                {
                    return Ok(checkout_reply(SupportResult::TopupRecovery {
                        journal: Some(crate::checkout_recovery::view(&journal)),
                        candidates: vec![],
                    }));
                }
                let mut locked = control.lock().map_err(|_| "Helper state unavailable")?;
                if locked.shutdown
                    || locked.ui_epoch != epoch
                    || crate::account::identity_key()? != identity
                {
                    return Err("Support account changed".into());
                }
                crate::checkout_recovery::forget(
                    &mut locked.store,
                    &request.context,
                    &request.customer_id,
                )?;
            } else {
                return Ok(checkout_reply(SupportResult::TopupRecovery {
                    journal: Some(crate::checkout_recovery::view(&journal)),
                    candidates: vec![],
                }));
            }
        }
        return Ok(checkout_reply(SupportResult::TopupRecovery {
            journal: None,
            candidates: vec![],
        }));
    }
    if let SupportAction::TopupSelect { order_id } = &request.action {
        let mut read = request.clone();
        read.action = SupportAction::TopupRead {
            order_id: order_id.clone(),
        };
        let detail = runtime.block_on(crate::account::support_command(&base, &read))?;
        let SupportResult::TopupAttempt {
            order_id: observed_id,
            payment_currency,
            payment_amount,
            state,
            ..
        } = detail.result
        else {
            return Err("Core order detail unavailable".into());
        };
        if &observed_id != order_id || crate::checkout_recovery::terminal_order_state(&state) {
            return Err("This payment is already closed".into());
        }
        let mut locked = control.lock().map_err(|_| "Helper state unavailable")?;
        if locked.shutdown
            || locked.ui_epoch != epoch
            || crate::account::identity_key()? != identity
        {
            return Err("Support account changed".into());
        }
        let journal = crate::checkout_recovery::adopt(
            &mut locked.store,
            &request.context,
            &request.customer_id,
            &payment_currency,
            &payment_amount,
            order_id,
        )?;
        return Ok(checkout_reply(SupportResult::TopupRecovery {
            journal: Some(crate::checkout_recovery::view(&journal)),
            candidates: vec![],
        }));
    }
    if let SupportAction::TopupLeave { order_id } = &request.action {
        let mut locked = control.lock().map_err(|_| "Helper state unavailable")?;
        if locked.shutdown
            || locked.ui_epoch != epoch
            || crate::account::identity_key()? != identity
        {
            return Err("Support account changed".into());
        }
        crate::checkout_recovery::leave(
            &mut locked.store,
            &request.context,
            &request.customer_id,
            order_id,
        )?;
        return Ok(checkout_reply(SupportResult::TopupRecovery {
            journal: None,
            candidates: vec![],
        }));
    }
    if let SupportAction::TopupForget = &request.action {
        let existing = {
            let locked = control.lock().map_err(|_| "Helper state unavailable")?;
            crate::checkout_recovery::load(&locked.store, &request.context, &request.customer_id)?
        };
        if let Some((request_id, quote_id, tos_revision)) = existing
            .as_ref()
            .and_then(crate::checkout_recovery::pending_order)
        {
            let mut replay = request.clone();
            replay.request_id = request_id;
            replay.action = SupportAction::TopupOrder {
                quote_id,
                tos_revision,
            };
            match runtime.block_on(crate::account::support_command(&base, &replay)) {
                Ok(reply) => {
                    if !matches!(&reply.result, SupportResult::TopupOrder { .. }) {
                        return Err("Original checkout order requires review".into());
                    }
                    let mut locked = control.lock().map_err(|_| "Helper state unavailable")?;
                    if locked.shutdown
                        || locked.ui_epoch != epoch
                        || crate::account::identity_key()? != identity
                    {
                        return Err("Support account changed".into());
                    }
                    crate::checkout_recovery::complete(
                        &mut locked.store,
                        &request.context,
                        &request.customer_id,
                        &reply.result,
                    )?;
                    return Err("Resume the original accepted order before starting another".into());
                }
                Err(error) if crate::checkout_recovery::quote_expired(&error) => {}
                Err(error) => return Err(error),
            }
        }
        if let Some(order_id) =
            existing.and_then(|journal| crate::checkout_recovery::view(&journal).order_id)
        {
            let mut read = request.clone();
            read.action = SupportAction::TopupRead {
                order_id: order_id.clone(),
            };
            let detail = runtime.block_on(crate::account::support_command(&base, &read))?;
            if !matches!(
                detail.result,
                SupportResult::TopupAttempt {
                    order_id: ref observed_id,
                    ref state,
                    ..
                }
                    if observed_id == &order_id
                        && crate::checkout_recovery::terminal_order_state(state)
            ) {
                return Err("Resolve the current payment before starting another".into());
            }
        }
        let mut locked = control.lock().map_err(|_| "Helper state unavailable")?;
        if locked.shutdown
            || locked.ui_epoch != epoch
            || crate::account::identity_key()? != identity
        {
            return Err("Support account changed".into());
        }
        crate::checkout_recovery::forget(
            &mut locked.store,
            &request.context,
            &request.customer_id,
        )?;
        return Ok(checkout_reply(SupportResult::TopupRecovery {
            journal: None,
            candidates: vec![],
        }));
    }
    let checkout_mutation = matches!(
        &request.action,
        SupportAction::TopupQuote { .. }
            | SupportAction::TopupOrder { .. }
            | SupportAction::TopupAttempt { .. }
    );
    let mut outbound = request.clone();
    if checkout_mutation {
        let mut locked = control.lock().map_err(|_| "Helper state unavailable")?;
        if locked.shutdown
            || locked.ui_epoch != epoch
            || crate::account::identity_key()? != identity
        {
            return Err("Support account changed".into());
        }
        outbound.request_id = crate::checkout_recovery::prepare(
            &mut locked.store,
            &request.context,
            &request.customer_id,
            &request.action,
        )?;
    }
    let mut reply = runtime.block_on(crate::account::support_command(&base, &outbound))?;
    if checkout_mutation {
        let mut locked = control.lock().map_err(|_| "Helper state unavailable")?;
        if locked.shutdown
            || locked.ui_epoch != epoch
            || crate::account::identity_key()? != identity
        {
            return Err("Support account changed".into());
        }
        crate::checkout_recovery::complete(
            &mut locked.store,
            &request.context,
            &request.customer_id,
            &reply.result,
        )?;
        reply.request_id = request.request_id.clone();
    }
    let mut locked = control.lock().map_err(|_| "Helper state unavailable")?;
    if locked.shutdown || locked.ui_epoch != epoch || crate::account::identity_key()? != identity {
        return Err("Support account changed".into());
    }
    if let bridge_core::support::SupportResult::Feed { value } = &reply.result {
        if let Some(feed) = locked
            .snapshot
            .hosted_feed
            .as_mut()
            .filter(|feed| feed.customer_id == request.customer_id)
        {
            crate::hosted_session::apply_feed_reply(feed, value.as_ref());
        }
        locked.usage_dirty.fetch_add(1, Ordering::SeqCst);
        if matches!(
            value.as_ref(),
            bridge_core::feed::FeedResult::Acknowledged { .. }
        ) {
            locked.hosted_refresh.store(true, Ordering::SeqCst);
        }
    }
    if let bridge_core::support::SupportResult::Referral { value } = &reply.result
        && match value.as_ref() {
            bridge_core::referrals::ReferralResult::Recovered {
                transfer: Some(value),
                ..
            } => value.state == "transferred",
            bridge_core::referrals::ReferralResult::Transfers { items, .. } => {
                items.iter().any(|value| value.state == "transferred")
            }
            _ => false,
        }
    {
        // Wake the existing coalesced observer; never increment a local wallet.
        locked.hosted_refresh.store(true, Ordering::SeqCst);
    }
    Ok(reply)
}
pub fn attach(control: &Arc<Mutex<Control>>, port: u16) -> Result<Value, String> {
    attach_inner(control, port, false, None, false)
}
fn attach_inner(
    control: &Arc<Mutex<Control>>,
    port: u16,
    require_auto_attach: bool,
    target_id: Option<String>,
    allow_parallel: bool,
) -> Result<Value, String> {
    let _connection = ConnectionGuard::claim(control)?;
    let (context, epoch) = {
        let locked = control.lock().map_err(|_| "Helper state unavailable")?;
        if locked.snapshot.development_mode {
            return Err("Live injection cannot use development commerce state".into());
        }
        if !allow_parallel && locked.attachments.iter().any(Attachment::owns_ui) {
            return Err(
                "UI attached or cleanup pending; verify detached status before another attach"
                    .into(),
            );
        }
        if require_auto_attach && (!locked.auto_attach || locked.shutdown) {
            return Err("Automatic UI reconnect was cancelled".into());
        }
        (locked.attachment_context(), locked.ui_epoch)
    };
    let installations = bridge_platform::discover()?;
    if installations.len() != 1 {
        return Err("Expected one official Desktop installation".into());
    }
    let installation = installations[0].clone();
    let authority = if require_auto_attach {
        bridge_platform::verify_listener(&installation, port).or_else(|_| {
            bridge_platform::find_existing_listener(&installation)?
                .ok_or_else(|| "Waiting for an official Desktop debug session".to_string())
        })?
    } else {
        bridge_platform::verify_listener(&installation, port)?
    };
    let port = authority.address.port();
    let mut context = context;
    if let Some(target_id) = target_id {
        context.target_id = Some(target_id);
    }
    // Automatic recovery can encounter several official Desktop windows after
    // a renderer replacement. Pick the newest eligible main target instead of
    // failing with an ambiguous-target error; explicit user selection remains
    // authoritative for manual reconnects.
    if require_auto_attach && context.target_id.is_none() {
        let mut targets: Vec<_> = bridge_codex::cdp::list_targets(&authority)?
            .into_iter()
            .filter(|target| {
                bridge_codex::cdp::scoped_main_target(
                    std::slice::from_ref(target),
                    &authority,
                    Some(&target.id),
                )
                .is_ok()
            })
            .collect();
        targets.sort_by(|a, b| a.id.cmp(&b.id));
        if let Some(target) = targets.pop() {
            context.target_id = Some(target.id);
        }
    }
    let mut session = DesktopUiSession::attach(installation, authority.clone(), context)?;
    if require_auto_attach && !session.ui_ready()? {
        return Err("Waiting for the Desktop document".into());
    }
    attach_prepared(
        control,
        session,
        authority.owner_pid,
        port,
        epoch,
        require_auto_attach,
        allow_parallel,
    )
}
/// Serialize readiness/injection without holding the control mutex while CDP
/// waits. Detach and sign-out remain responsive and invalidate pending work.
pub(crate) struct ConnectionGuard(Arc<AtomicBool>);
impl ConnectionGuard {
    pub(crate) fn claim(control: &Arc<Mutex<Control>>) -> Result<Self, String> {
        let busy = control
            .lock()
            .map_err(|_| "Helper state unavailable")?
            .connection_busy
            .clone();
        busy.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .map_err(|_| "A Desktop connection is already being prepared")?;
        Ok(Self(busy))
    }
}
impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}
/// The launcher supplies its already-qualified ready session, avoiding duplicate discovery/CDP work.
pub(crate) fn attach_prepared(
    control: &Arc<Mutex<Control>>,
    mut session: DesktopUiSession,
    pid: u32,
    port: u16,
    expected_epoch: u64,
    require_auto_attach: bool,
    allow_parallel: bool,
) -> Result<Value, String> {
    let (owner, source, attested, mut snapshot) = {
        let locked = control.lock().map_err(|_| "Helper state unavailable")?;
        if allow_parallel {
            locked.validate_desktop_intent(expected_epoch, require_auto_attach)?;
        } else {
            locked.validate_attach_intent(expected_epoch, require_auto_attach)?;
        }
        let owner = Arc::new(DesktopLifetime::track(pid)?);
        let bundle = crate::injection_bundle()?;
        let source = bridge_codex::bundle::read(&bundle)?;
        session.bind_runtime_identity();
        let attested = session.context().clone();
        if locked.owns_target(port, session.target().id.as_str()) {
            return Err("Desktop renderer already attached".into());
        }
        (owner, source, attested, locked.snapshot.clone())
    };
    snapshot.context = attested.clone();
    snapshot.revision = 0;
    snapshot.visible = VisibleConversation::default();
    snapshot.metrics = UsageMetrics {
        byok_total_spent: snapshot.metrics.byok_total_spent,
        byok_unknown_cost_requests: snapshot.metrics.byok_unknown_cost_requests,
        lifetime_tokens: snapshot.metrics.lifetime_tokens,
        lifetime_known_tokens: snapshot.metrics.lifetime_known_tokens,
        lifetime_unknown_requests: snapshot.metrics.lifetime_unknown_requests,
        ..Default::default()
    };
    snapshot.usage.input_tokens = None;
    snapshot.usage.cached_input_tokens = None;
    snapshot.usage.output_tokens = None;
    snapshot.usage.reasoning_tokens = None;
    snapshot.usage.cost = None;
    snapshot.usage.state = CostState::Unavailable;
    snapshot.boundary = Boundary::default();
    snapshot.selected = Destination {
        hosted_selection: None,
        route: Route::Native,
        model: None,
        policy: None,
        provider_id: None,
        model_ref: None,
        reasoning_effort: None,
        model_parameters: Default::default(),
    };
    snapshot.desired = snapshot.selected.clone();
    snapshot.engine_acknowledged = false;
    snapshot.observed_route = None;
    snapshot.actual_channel = None;
    let native_route_supported = session.native_route_supported();
    snapshot.capabilities.verified_build = native_route_supported;
    snapshot.capabilities.fork = native_route_supported;
    snapshot.capabilities.history = native_route_supported;
    snapshot.capabilities.new_chat = native_route_supported;
    snapshot.capabilities.draft_insert = native_route_supported;

    let target_id = session
        .context()
        .target_id
        .clone()
        .ok_or("Desktop target identity unavailable")?;
    let active = Arc::new(AtomicBool::new(false));
    let cleaned = Arc::new(AtomicBool::new(false));
    let locked = control.lock().map_err(|_| "Helper state unavailable")?;
    let selection_owner = locked.provider_selection_owner.clone();
    let selection_enabled = !locked.snapshot.development_mode;
    let selection_config = crate::codex_config()?;
    let selection_recovery = locked.base.join("recovery");
    drop(locked);
    let language_base = control
        .lock()
        .map_err(|_| "Helper state unavailable")?
        .base
        .clone();
    session.start_language_service(move |request| match request {
        bridge_codex::adapter::LanguageRequest::Get => Ok(crate::language::read(&language_base)),
        bridge_codex::adapter::LanguageRequest::Set {
            preference,
            expected_revision,
            ..
        } => crate::language::write(&language_base, preference, *expected_revision),
    })?;
    let selection_active = active.clone();
    session.start_provider_selection_service(move |request| {
        // Native admission may be awaited by a Control operation.
        // Do not reacquire Control's mutex from its callback.
        if !selection_enabled {
            return Err("Provider selection is unavailable in demo mode".into());
        }
        let enabled = selection_owner
            .lock()
            .map_err(|_| "Provider selection ownership unavailable")?;
        if (!*enabled || !selection_active.load(Ordering::SeqCst)) && !request.read_only {
            return Err("Bridge is detached; provider selection was not changed".into());
        }
        let editor = bridge_codex::config::ConfigEditor::new(
            selection_config.clone(),
            selection_recovery.clone(),
            true,
        )
        .map_err(|_| "Provider selection journal unavailable")?;
        let result = editor.provider_selection(request).map_err(
            |_| "Provider selection changed or could not be confirmed; no request was replayed",
        )?;
        serde_json::to_value(result).map_err(|_| "Provider selection reply unavailable".into())
    })?;
    let mut locked = control.lock().map_err(|_| "Helper state unavailable")?;
    if allow_parallel {
        locked.validate_desktop_intent(expected_epoch, require_auto_attach)?;
    } else {
        locked.validate_attach_intent(expected_epoch, require_auto_attach)?;
    }
    if locked.owns_target(port, &target_id) {
        return Err("Desktop renderer already attached".into());
    }
    // Own the target until cleanup is confirmed, including when mounting
    // commits in the renderer but its CDP reply is lost.
    locked.attachments.retain(Attachment::owns_ui);
    locked.attachments.push(Attachment {
        target_id,
        context: attested.clone(),
        port,
        active: active.clone(),
        cleaned: cleaned.clone(),
        owner: Some(owner.clone()),
    });
    drop(locked);
    let installed = session.install(&source, &snapshot);
    let mut locked = control.lock().map_err(|_| "Helper state unavailable")?;
    let activated = installed
        .and_then(|()| locked.validate_desktop_intent(expected_epoch, require_auto_attach))
        .and_then(|()| {
            *locked
                .provider_selection_owner
                .lock()
                .map_err(|_| "Provider selection ownership unavailable")? = true;
            Ok(())
        });
    if let Err(error) = activated {
        drop(locked);
        std::thread::spawn(move || recover_ui_cleanup(session, &owner, &cleaned));
        return Err(error);
    }
    active.store(true, Ordering::SeqCst);
    locked.activate_renderer(RendererState {
        snapshot,
        routes: Default::default(),
        port: Some(port),
    });
    if session
        .route_diagnostic()
        .and_then(|diagnostic| diagnostic["route"]["state"].as_str())
        == Some("unavailable")
    {
        let fingerprint = session.runtime_fingerprint();
        let correlation_id = format!(
            "route-discovery-{}",
            locked.snapshot.context.process_generation
        );
        let incident = json!({
            "os_arch": format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
            "desktop_identity": "app://-/index.html",
            "bridge_version": env!("CARGO_PKG_VERSION"),
            "runtime_fingerprint": fingerprint,
            "renderer_generation": session
                .route_diagnostic()
                .and_then(|diagnostic| diagnostic["renderer_generation"].as_str())
                .unwrap_or("unknown"),
            "capability_stage": "route_discovery",
            "error_class": "route_capability_unavailable",
            "resource_count": session
                .route_diagnostic()
                .and_then(|diagnostic| diagnostic["resources"]["module_preload_count"].as_u64())
                .unwrap_or(0),
            "observed_at": crate::control::unix_now(),
        });
        let _ = locked
            .store
            .put_compatibility_incident(&correlation_id, &incident);
    }
    locked.managed_port = Some(port);
    locked.auto_attach = true;
    drop(locked);
    let control = control.clone();
    let usage_dirty = control
        .lock()
        .map_err(|_| "Helper state unavailable")?
        .usage_dirty
        .clone();
    let account_dirty = control
        .lock()
        .map_err(|_| "Helper state unavailable")?
        .account_dirty
        .clone();
    std::thread::spawn(move || {
        let mut account_seen = account_dirty.load(Ordering::SeqCst);
        let mut usage_seen = usage_dirty.load(Ordering::SeqCst);
        let mut next_notice = std::time::Instant::now();
        while active.load(Ordering::SeqCst) && !owner.stopped() && !session.needs_reconnect() {
            let account_epoch = account_dirty.load(Ordering::SeqCst);
            let usage_epoch = usage_dirty.load(Ordering::SeqCst);
            if std::time::Instant::now() >= next_notice {
                if account_epoch != account_seen && session.notify_account_changed().is_ok() {
                    account_seen = account_epoch;
                }
                if usage_epoch != usage_seen
                    && !session.needs_reconnect()
                    && session.notify_usage_changed().is_ok()
                {
                    usage_seen = usage_epoch;
                }
                if account_epoch != account_seen || usage_epoch != usage_seen {
                    next_notice = std::time::Instant::now() + std::time::Duration::from_secs(1);
                }
            }
            if session.needs_reconnect() || !active.load(Ordering::SeqCst) {
                break;
            }
            let support_control = control.clone();
            let support_attested = attested.clone();
            let result = session.handle_next(
                |request| {
                    let (result, logout) = {
                        let mut locked = control
                            .lock()
                            .map_err(|_| "Helper state unavailable".to_string())?;
                        locked.select_renderer(&attested)?;
                        let result = locked.invoke(request);
                        (result, locked.take_pending_logout())
                    };
                    if let Some(logout) = logout {
                        logout.finish()?;
                    }
                    result
                },
                |request| {
                    let mut locked = control
                        .lock()
                        .map_err(|_| "Helper state unavailable".to_string())?;
                    locked.select_renderer(&attested)?;
                    locked.summary_content(request)
                },
                move |request| support_content(&support_control, &support_attested, request),
                |provider_id, secret| {
                    let reference = {
                        let mut locked = control.lock().map_err(|_| "Helper state unavailable")?;
                        locked.select_renderer(&attested)?;
                        locked
                            .invalidate_byok_connection(provider_id)
                            .map_err(|_| "Could not invalidate previous connection test")?;
                        let provider = locked
                            .snapshot
                            .byok
                            .as_ref()
                            .and_then(|profile| {
                                profile.providers.iter().find(|p| p.id == provider_id)
                            })
                            .ok_or("Provider is unavailable")?;
                        provider.credential_ref.0.clone()
                    };
                    PlatformVault::default()
                        .put(
                            &reference,
                            Secret::new(secret.as_bytes().to_vec())
                                .map_err(|_| "Invalid credential length")?,
                        )
                        .map_err(|_| "Protected credential storage unavailable")?;
                    {
                        let mut locked = control.lock().map_err(|_| "Helper state unavailable")?;
                        if let Some(provider) = locked
                            .snapshot
                            .byok
                            .as_mut()
                            .and_then(|p| p.providers.iter_mut().find(|p| p.id == provider_id))
                        {
                            provider.credential_status = CredentialStatus::Present;
                            provider.last_test_ms = None;
                            provider.available_models = None;
                        }
                    }
                    Ok(json!({
                        "provider_id": provider_id,
                        "credential_present": true,
                        "masked": true
                    }))
                },
            );
            // A delayed reply or endpoint check does not end UI ownership.
            // An uncertain operation is reconciled by its caller, never replayed here.
            let _ = result;
        }
        active.store(false, Ordering::SeqCst);
        recover_ui_cleanup(session, &owner, &cleaned);
    });
    Ok(json!({"ui_probe_installed":true,"desktop_verified":false,"engine_mutations_enabled":false}))
}

fn recover_ui_cleanup(
    mut session: DesktopUiSession,
    owner: &DesktopLifetime,
    cleaned: &AtomicBool,
) {
    let mut delay = std::time::Duration::from_millis(250);
    for _ in 0..8 {
        if owner.stopped() || session.dispose().is_ok() {
            cleaned.store(true, Ordering::SeqCst);
            return;
        }
        std::thread::sleep(delay);
        delay = (delay * 2).min(std::time::Duration::from_secs(4));
    }
    // Dropping the failed session releases transports. Attachment retains its
    // ownership fence until process exit, rather than claiming UI was removed.
}

#[cfg(test)]
mod attachment_tests {
    use super::*;
    #[test]
    fn byok_reset_backs_up_even_invalid_file_and_restores_separate_bundled_preset() {
        let root = tempfile::tempdir().unwrap();
        let mut control = Control::open_mode(root.path().into(), false, BackendMode::Demo).unwrap();
        let original = b"// Owner configuration\n{ broken JSON";
        std::fs::write(root.path().join("byok-config.jsonc"), original).unwrap();
        let request = MutationEnvelope {
            api_version: 1,
            operation_id: OperationId("restore-default-preset".into()),
            context: control.snapshot.context.clone(),
            expected_visible_thread: None,
            expected_visible_composer: None,
            expected_revision: control.snapshot.revision,
            command: Command::ByokConfigReset,
        };
        let result = control.invoke(&request).unwrap();
        assert_eq!(result.state, OperationState::Committed);
        let restored = load_byok_profile(root.path()).expect("restored file must parse");
        assert_eq!(restored.providers[0].id, "openai");
        assert_eq!(
            restored.providers[0].models[0]
                .pricing
                .as_ref()
                .unwrap()
                .byok_policy,
            crate::byok::profile().providers[0].models[0]
                .pricing
                .as_ref()
                .unwrap()
                .byok_policy
        );
        assert_eq!(
            parse_jsonc_document(r#"{"label":"Модель ,} // literal",}"#).unwrap()["label"],
            "Модель ,} // literal"
        );
        assert!(!restored.providers[0].test_on_startup);
        let backup = std::fs::read_dir(root.path())
            .unwrap()
            .filter_map(Result::ok)
            .find(|p| {
                p.file_name()
                    .to_string_lossy()
                    .starts_with("byok-config.before-reset-")
            })
            .unwrap();
        assert_eq!(std::fs::read(backup.path()).unwrap(), original);
        assert_eq!(
            control.invoke(&request).unwrap().state,
            OperationState::Committed
        );
    }
    fn test_context() -> Context {
        Context {
            installation_id: InstallationId("test-desktop".into()),
            host_id: HostId("local".into()),
            thread_id: None,
            session_id: None,
            process_generation: 1,
            target_id: None,
            renderer_generation: None,
        }
    }
    #[test]
    fn composer_quit_waits_for_ui_disposal_but_has_a_bounded_exit() {
        for cleaned_before_exit in [true, false] {
            let root = tempfile::tempdir().unwrap();
            let mut control = Control::open(root.path().into(), false).unwrap();
            let cleaned = Arc::new(AtomicBool::new(false));
            let active = Arc::new(AtomicBool::new(true));
            control.attachments.push(Attachment {
                target_id: "window".into(),
                context: control.snapshot.context.clone(),
                port: 9222,
                active: active.clone(),
                cleaned: cleaned.clone(),
                owner: None,
            });
            let result = control
                .invoke(&MutationEnvelope {
                    api_version: 1,
                    operation_id: OperationId("composer-quit".into()),
                    context: control.snapshot.context.clone(),
                    expected_visible_thread: None,
                    expected_visible_composer: None,
                    expected_revision: control.snapshot.revision,
                    command: Command::BridgeQuit,
                })
                .unwrap();
            assert_eq!(result.state, OperationState::Committed);
            assert!(!active.load(Ordering::SeqCst));
            assert!(
                !control.should_shutdown(),
                "reply/disposal must precede exit"
            );
            if cleaned_before_exit {
                cleaned.store(true, Ordering::SeqCst);
            } else {
                control.quit_deadline = Some(std::time::Instant::now());
            }
            assert!(control.should_shutdown());
        }
    }
    #[test]
    fn renderer_projections_preserve_independent_routes_and_reject_replaced_generations() {
        let root = tempfile::tempdir().unwrap();
        let mut control = Control::open(root.path().into(), false).unwrap();
        let mut contexts = Vec::new();
        for (port, target, generation, thread) in [
            (9222, "window-a", "a:1", "chat-a"),
            (9333, "window-b", "b:1", "chat-b"),
        ] {
            let mut snapshot = control.snapshot.clone();
            snapshot.context.target_id = Some(target.into());
            snapshot.context.renderer_generation = Some(generation.into());
            snapshot.visible.thread_id = Some(ThreadId(thread.into()));
            snapshot.revision = port as u32;
            let mut routes = crate::routes::Routes::default();
            routes
                .children
                .insert(ThreadId(thread.into()), snapshot.selected.clone());
            contexts.push(snapshot.context.clone());
            control.attachments.push(Attachment {
                target_id: target.into(),
                context: snapshot.context.clone(),
                port,
                active: Arc::new(AtomicBool::new(true)),
                cleaned: Arc::new(AtomicBool::new(false)),
                owner: None,
            });
            control.activate_renderer(RendererState {
                snapshot,
                routes,
                port: Some(port),
            });
        }
        for _ in 0..3 {
            for (index, thread, port) in [(0, "chat-a", 9222), (1, "chat-b", 9333)] {
                // A gateway completion in one window must not resurrect the
                // parked window's old account balance on its next refresh.
                control.snapshot.balance.observed_at = Some(format!("{thread}:{port}"));
                let latest_balance = control.snapshot.balance.clone();
                control.select_renderer(&contexts[index]).unwrap();
                assert_eq!(control.snapshot.balance, latest_balance);
                assert_eq!(
                    control.snapshot.visible.thread_id,
                    Some(ThreadId(thread.into()))
                );
                assert_eq!(control.snapshot.revision, port as u32);
                assert_eq!(control.managed_port, Some(port));
                assert_eq!(control.routes.children.len(), 1);
                assert!(
                    control
                        .routes
                        .children
                        .contains_key(&ThreadId(thread.into()))
                );
            }
        }
        let mut stale = contexts[0].clone();
        stale.renderer_generation = Some("a:old".into());
        assert!(control.select_renderer(&stale).is_err());
        assert!(control.attachment_context().target_id.is_none());
        control.attachments[0].active.store(false, Ordering::SeqCst);
        assert!(control.select_renderer(&contexts[0]).is_err());
    }
    #[test]
    fn byok_onboarding_restart_and_all_windows_share_desktop_authorization() {
        let root = tempfile::tempdir().unwrap();
        let mut control = Control::open(root.path().into(), false).unwrap();
        assert!(!crate::account::signed_in(root.path()));
        assert!(!control.desktop_access_allowed());
        control.select_launch_profile(Some("byok")).unwrap();
        assert_eq!(control.snapshot.connection_profile, ConnectionProfile::Byok);
        assert!(!crate::byok_configured(root.path()));
        let initial = control.ui_epoch;
        assert!(control.validate_attach_intent(initial, false).is_ok());
        // Restart owns the next epoch after its own detach and process disposal.
        control.handle(LocalAction::Detach).unwrap();
        assert!(control.validate_desktop_intent(initial, false).is_err());
        control.release_stopped_desktop_ui();
        let restarted = control.ui_epoch;
        assert!(control.validate_attach_intent(restarted, false).is_ok());
        control.auto_attach = true;
        assert!(control.validate_desktop_intent(restarted, true).is_ok());
        assert!(control.validate_attach_intent(restarted, true).is_ok());
        // Hosted selection must still require an actual account, and an invalid
        // selection cannot revoke or accidentally grant the existing session.
        assert!(control.select_launch_profile(Some("shtabium")).is_err());
        assert!(control.select_launch_profile(Some("unknown")).is_err());
        assert!(control.desktop_access_allowed());
        control.logout_preview().unwrap();
        assert!(!control.desktop_access_allowed());
        assert!(control.validate_desktop_intent(restarted, false).is_err());
        assert!(
            control
                .validate_attach_intent(control.ui_epoch, false)
                .is_err()
        );
        assert!(control.select_launch_profile(None).is_err());
        control.select_launch_profile(Some("byok")).unwrap();
        assert_eq!(control.snapshot.connection_profile, ConnectionProfile::Byok);
        assert!(
            control
                .validate_attach_intent(control.ui_epoch, false)
                .is_ok()
        );
        control.shutdown = true;
        assert!(
            control
                .validate_desktop_intent(control.ui_epoch, false)
                .is_err()
        );
    }
    #[test]
    fn hosted_launch_replaces_the_active_profile_explicitly() {
        let root = tempfile::tempdir().unwrap();
        let mut control = Control::open(root.path().into(), false).unwrap();
        crate::preview_account::login(root.path(), "login", "password").unwrap();
        control.select_launch_profile(Some("byok")).unwrap();
        assert_eq!(control.snapshot.connection_profile, ConnectionProfile::Byok);
        assert_eq!(control.snapshot.byok.as_ref().unwrap().profile, "byok");
        control.select_launch_profile(Some("shtabium")).unwrap();
        assert_eq!(
            control.snapshot.connection_profile,
            ConnectionProfile::Shtabium
        );
        assert_eq!(control.snapshot.byok.as_ref().unwrap().profile, "shtabium");
    }
    #[test]
    fn connection_ownership_is_serial_and_released_on_every_exit() {
        let root = tempfile::tempdir().unwrap();
        let control = Arc::new(Mutex::new(
            Control::open(root.path().into(), false).unwrap(),
        ));
        let first = ConnectionGuard::claim(&control).unwrap();
        assert!(ConnectionGuard::claim(&control).is_err());
        // Long readiness work does not own the mutex: hide/logout can win.
        control.lock().unwrap().handle(LocalAction::Detach).unwrap();
        drop(first);
        assert!(ConnectionGuard::claim(&control).is_ok());
    }
    #[test]
    fn browser_failure_after_local_logout_still_disables_runtime_admission() {
        let root = tempfile::tempdir().unwrap();
        let mut control = Control::open(root.path().into(), false).unwrap();
        crate::preview_account::login(root.path(), "login", "password").unwrap();
        control.auto_attach = true;
        control.byok_session = true;
        control.managed_port = Some(9222);
        let epoch = control.ui_epoch;
        crate::preview_account::logout(root.path()).unwrap();
        assert!(
            control
                .finish_logout(Err("browser unavailable".into()))
                .is_err()
        );
        assert!(!control.auto_attach);
        assert!(!control.byok_session);
        assert_eq!(control.managed_port, None);
        assert_eq!(control.snapshot.account, AccountState::SignedOut);
        assert!(control.validate_desktop_intent(epoch, false).is_err());
    }

    #[test]
    fn detach_logout_restart_and_shutdown_reject_stale_attachment_intent() {
        let root = tempfile::tempdir().unwrap();
        let mut control = Control::open(root.path().into(), false).unwrap();
        crate::preview_account::login(root.path(), "login", "password").unwrap();
        let initial = control.ui_epoch;
        assert!(control.validate_attach_intent(initial, false).is_ok());
        assert!(control.validate_attach_intent(initial, true).is_err());
        control.auto_attach = true;
        control.managed_port = Some(9222);
        assert!(control.validate_attach_intent(initial, true).is_ok());
        control.handle(LocalAction::Detach).unwrap();
        assert!(control.validate_attach_intent(initial, false).is_err());
        assert!(control.validate_attach_intent(initial, true).is_err());
        assert_eq!(control.managed_port, None);
        let next = control.ui_epoch;
        assert!(control.validate_attach_intent(next, false).is_ok());
        control.auto_attach = true;
        control.managed_port = Some(9222);
        control.logout_preview().unwrap();
        crate::preview_account::login(root.path(), "login", "password").unwrap();
        assert!(control.validate_attach_intent(next, false).is_err());
        assert_eq!(control.managed_port, None);
        control.managed_port = Some(9222);
        control.auto_attach = true;
        control.release_stopped_desktop_ui();
        assert_eq!(control.managed_port, None);
        assert!(!control.auto_attach);
        control.shutdown = true;
        assert!(
            control
                .validate_attach_intent(control.ui_epoch, false)
                .is_err()
        );
    }
    #[test]
    fn unresolved_cleanup_keeps_single_ui_owner_until_disposal_is_acknowledged() {
        let root = tempfile::tempdir().unwrap();
        let mut control = Control::open(root.path().into(), false).unwrap();
        crate::preview_account::login(root.path(), "login", "password").unwrap();
        let cleaned = Arc::new(AtomicBool::new(false));
        control.attachments = vec![Attachment {
            target_id: "test-target".into(),
            context: control.snapshot.context.clone(),
            port: 9222,
            active: Arc::new(AtomicBool::new(false)),
            cleaned: cleaned.clone(),
            owner: None,
        }];
        assert!(
            control
                .validate_attach_intent(control.ui_epoch, false)
                .is_err()
        );
        let status = control.handle(LocalAction::Status).unwrap();
        assert_eq!(status["attached"], false);
        assert_eq!(status["detach_pending"], true);
        cleaned.store(true, Ordering::SeqCst);
        let status = control.handle(LocalAction::Status).unwrap();
        assert_eq!(status["attached"], false);
        assert_eq!(status["detach_pending"], false);
        assert!(
            control
                .validate_attach_intent(control.ui_epoch, false)
                .is_ok()
        );
    }
    #[test]
    fn preview_session_does_not_grant_access_and_logout_disables_reconnection() {
        let root = tempfile::tempdir().unwrap();
        let mut control = Control::open(root.path().into(), false).unwrap();
        assert!(control.handle(LocalAction::PreviewSessionSync).is_err());
        crate::preview_account::login(root.path(), "login", "password").unwrap();
        assert_eq!(
            control.handle(LocalAction::PreviewSessionSync).unwrap()["hosted_access"],
            false
        );
        assert_eq!(control.snapshot.account, AccountState::AccessPending);
        control.auto_attach = true;
        control.managed_port = Some(9222);
        let envelope = MutationEnvelope {
            api_version: 1,
            operation_id: OperationId("preview-logout".into()),
            context: control.snapshot.context.clone(),
            expected_visible_thread: None,
            expected_visible_composer: None,
            expected_revision: control.snapshot.revision,
            command: Command::AuthSignOut,
        };
        let result = control.invoke(&envelope).unwrap();
        assert_eq!(result.state, OperationState::Committed);
        assert_eq!(control.snapshot.account, AccountState::SignedOut);
        assert!(!control.auto_attach);
        assert_eq!(control.managed_port, None);
        assert!(!crate::account::signed_in(root.path()));
        assert!(control.handle(LocalAction::PreviewSessionSync).is_err());
        // Signing in again reconciles the local fixture without creating entitlements.
        crate::preview_account::login(root.path(), "login", "password").unwrap();
        control.handle(LocalAction::PreviewSessionSync).unwrap();
        assert_eq!(control.snapshot.account, AccountState::AccessPending);
        assert!(crate::account::signed_in(root.path()));
    }
    #[test]
    fn stale_revision_is_terminal_and_readable_by_the_original_operation_id() {
        let root = tempfile::tempdir().unwrap();
        let mut control = Control::open(root.path().into(), false).unwrap();
        control.snapshot.revision = 2;
        let request = MutationEnvelope {
            api_version: 1,
            operation_id: OperationId("stale-switch".into()),
            context: control.snapshot.context.clone(),
            expected_visible_thread: None,
            expected_visible_composer: None,
            expected_revision: 0,
            command: Command::ReturnNative,
        };
        let result = control.invoke(&request).unwrap();
        assert_eq!(result.state, OperationState::Failed);
        assert_eq!(result.error.unwrap().code, ErrorCode::RevisionConflict);
        let lookup = MutationEnvelope {
            operation_id: OperationId("read-stale-switch".into()),
            command: Command::OperationGet {
                operation_id: request.operation_id,
                abandon_if_missing_before: None,
            },
            ..request
        };
        let result = control.invoke(&lookup).unwrap();
        assert_eq!(result.state, OperationState::Failed);
        assert_eq!(result.operation_id.0, "stale-switch");
        assert!(control.routes.session.is_none());
    }
    #[test]
    fn switch_lookup_closes_only_recent_unaccepted_ids() {
        let root = tempfile::tempdir().unwrap();
        let mut control = Control::open(root.path().into(), false).unwrap();
        let original = MutationEnvelope {
            api_version: 1,
            operation_id: OperationId("never-admitted".into()),
            context: control.snapshot.context.clone(),
            expected_visible_thread: None,
            expected_visible_composer: Some("draft".into()),
            expected_revision: control.snapshot.revision,
            command: Command::ReturnNative,
        };
        let lookup = |operation_id, deadline| MutationEnvelope {
            operation_id: OperationId("lookup-switch".into()),
            command: Command::OperationGet {
                operation_id,
                abandon_if_missing_before: deadline,
            },
            ..original.clone()
        };
        let id = original.operation_id.clone();
        for deadline in [None, Some((unix_now() - 1) as u32)] {
            assert!(control.invoke(&lookup(id.clone(), deadline)).is_err());
            assert!(control.store.get(&id).unwrap().is_none());
        }
        let recent = Some((unix_now() + 300) as u32);
        let refused = control.invoke(&lookup(id.clone(), recent)).unwrap();
        assert_eq!(refused.state, OperationState::Failed);
        assert_eq!(
            refused.error.as_ref().unwrap().code,
            ErrorCode::OperationNotAccepted
        );
        assert_eq!(refused.operation_id, id);
        let admitted = MutationEnvelope {
            operation_id: OperationId("already-admitted".into()),
            ..original.clone()
        };
        let admitted_result = control.store.accept(&admitted).unwrap();
        assert_eq!(
            control
                .invoke(&lookup(admitted.operation_id, recent))
                .unwrap(),
            admitted_result
        );
        assert_eq!(control.invoke(&lookup(id.clone(), None)).unwrap(), refused);
        drop(control);
        let mut control = Control::open(root.path().into(), false).unwrap();
        assert_eq!(control.store.get(&id).unwrap(), Some(refused));
        let late = MutationEnvelope {
            context: control.snapshot.context.clone(),
            expected_revision: control.snapshot.revision,
            ..original
        };
        assert_eq!(
            control.store.accept(&late).unwrap_err().code,
            ErrorCode::OperationConflict,
            "a late original request must never be admitted"
        );
    }
    #[test]
    fn sign_out_without_a_marker_still_detaches_and_allows_login_again() {
        let root = tempfile::tempdir().unwrap();
        let mut control = Control::open(root.path().into(), false).unwrap();
        control.auto_attach = true;
        control.managed_port = Some(9222);
        let request = MutationEnvelope {
            api_version: 1,
            operation_id: OperationId("logout-no-marker".into()),
            context: control.snapshot.context.clone(),
            expected_visible_thread: None,
            expected_visible_composer: None,
            expected_revision: 99,
            command: Command::AuthSignOut,
        };
        assert_eq!(
            control.invoke(&request).unwrap().state,
            OperationState::Committed
        );
        assert_eq!(control.snapshot.account, AccountState::SignedOut);
        assert!(!control.auto_attach);
        assert_eq!(control.managed_port, None);
        crate::preview_account::login(root.path(), "login", "password").unwrap();
        control.handle(LocalAction::PreviewSessionSync).unwrap();
        assert_eq!(control.snapshot.account, AccountState::AccessPending);
    }
    #[test]
    fn status_loads_lifetime_totals_without_a_visible_chat() {
        use bridge_core::seams::RequestMetadataRepository;
        let root = tempfile::tempdir().unwrap();
        let mut control =
            Control::open_mode(root.path().to_path_buf(), false, BackendMode::Demo).unwrap();
        let mut context = control.snapshot.context.clone();
        context.thread_id = Some(bridge_core::ThreadId("saved-chat".into()));
        let mut usage = control.snapshot.usage.clone();
        usage.state = bridge_core::CostState::Estimated;
        usage.input_tokens = Some(100);
        usage.output_tokens = Some(50);
        usage.cost = Some(bridge_core::Money {
            decimal: "0.01".into(),
            currency: "USD".into(),
            scale: 2,
            rounding: bridge_core::Rounding::HalfEven,
        });
        control
            .store
            .record(
                &bridge_core::RequestId("tray-request".into()),
                &context,
                &usage,
            )
            .unwrap();
        control
            .store
            .record_developer_expense(
                &bridge_core::RequestId("tray-request".into()),
                &context,
                &usage,
            )
            .unwrap();
        let status = control.handle(LocalAction::Status).unwrap();
        assert_eq!(status["snapshot"]["metrics"]["lifetime_tokens"], 150);
        assert_eq!(status["snapshot"]["balance"]["amount"]["decimal"], "4.99");
        assert!(control.snapshot.context.thread_id.is_none());
        drop(control);
        let mut control =
            Control::open_mode(root.path().to_path_buf(), false, BackendMode::Demo).unwrap();
        assert_eq!(
            control.handle(LocalAction::Status).unwrap()["snapshot"]["metrics"]["lifetime_tokens"],
            150
        );
        usage.input_tokens = None;
        control
            .store
            .record(
                &bridge_core::RequestId("unknown-tokens".into()),
                &context,
                &usage,
            )
            .unwrap();
        control
            .store
            .record_developer_expense(
                &bridge_core::RequestId("unknown-tokens".into()),
                &context,
                &usage,
            )
            .unwrap();
        assert!(
            control.handle(LocalAction::Status).unwrap()["snapshot"]["metrics"]["lifetime_tokens"]
                .is_null()
        );
    }
    #[cfg(windows)]
    #[test]
    fn desktop_lifetime_releases_only_after_the_tracked_process_exits() {
        use std::{
            io::Write,
            os::windows::process::CommandExt,
            process::{Command, Stdio},
        };
        let mut child = Command::new("cmd.exe")
            .args(["/C", "set /p bridge_wait="])
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let attachment = Attachment {
            target_id: "test-target".into(),
            context: test_context(),
            port: 9222,
            active: Arc::new(AtomicBool::new(true)),
            cleaned: Arc::new(AtomicBool::new(false)),
            owner: Some(Arc::new(DesktopLifetime::track(child.id()).unwrap())),
        };
        assert!(attachment.owns_ui());
        child.stdin.take().unwrap().write_all(b"done\r\n").unwrap();
        child.wait().unwrap();
        assert!(!attachment.owns_ui());
        assert!(!attachment.active.load(Ordering::SeqCst));
    }

    #[test]
    fn stopping_does_not_release_ui_ownership_before_cleanup() {
        let attachment = Attachment {
            target_id: "test-target".into(),
            context: test_context(),
            port: 9222,
            active: Arc::new(AtomicBool::new(true)),
            cleaned: Arc::new(AtomicBool::new(false)),
            owner: None,
        };
        assert!(attachment.owns_ui());
        attachment.active.store(false, Ordering::SeqCst);
        assert!(attachment.owns_ui());
        attachment.cleaned.store(true, Ordering::SeqCst);
        assert!(!attachment.owns_ui());
    }

    #[test]
    fn new_byok_presets_reach_saved_default_connections_without_overwriting_edits() {
        let mut profile = crate::byok::profile();
        let openai = &mut profile.providers[0];
        openai
            .models
            .retain(|model| !matches!(model.id.as_str(), "gpt-6.2-sol" | "gpt-6-luna"));
        openai
            .models
            .iter_mut()
            .find(|model| model.id == "gpt-6.2-astra")
            .unwrap()
            .label = "Owner label".into();
        let google = profile
            .providers
            .iter_mut()
            .find(|provider| provider.id == "google-gemini")
            .unwrap();
        google.base_url = "https://custom.example/v1".into();
        google.models.retain(|model| model.id == "gemini-4-argon");
        let mut document: Value = serde_json::from_str(&byok_document(&profile)).unwrap();
        document
            .as_object_mut()
            .unwrap()
            .remove("bundledCatalogRevision");
        let directory = tempfile::tempdir().unwrap();
        write_byok_document(
            directory.path(),
            &format!("/* Keep {{ braces }} */\n// Keep this line\n{document}"),
        )
        .unwrap();
        let mut restored = load_byok_profile(directory.path()).unwrap();
        let openai = &mut restored.providers[0];
        assert!(openai.models.iter().any(|model| model.id == "gpt-6.2-sol"));
        assert!(
            openai
                .models
                .iter()
                .any(|model| model.id == "gpt-6.2-astra" && model.label == "Owner label")
        );
        assert!(!openai.models.iter().any(|model| model.id == "gpt-6-luna"));
        openai.models.retain(|model| model.id != "gpt-6.2-sol");
        assert_eq!(
            restored
                .providers
                .iter()
                .find(|provider| provider.id == "google-gemini")
                .unwrap()
                .models
                .len(),
            1
        );
        persist_byok_profile(directory.path(), &restored).unwrap();
        let saved = std::fs::read_to_string(directory.path().join("byok-config.jsonc")).unwrap();
        assert!(saved.starts_with("/* Keep { braces } */\n// Keep this line\n"));
        assert_eq!(
            parse_jsonc_document(&saved).unwrap()["bundledCatalogRevision"],
            crate::byok::BUNDLED_CATALOG_REVISION
        );
        let reloaded = load_byok_profile(directory.path()).unwrap();
        assert!(
            !reloaded.providers[0]
                .models
                .iter()
                .any(|model| model.id == "gpt-6.2-sol")
        );
    }

    #[test]
    fn byok_catalog_repairs_empty_official_descriptors_and_keeps_custom_settings() {
        let mut profile = crate::byok::profile();
        let provider = profile
            .providers
            .iter_mut()
            .find(|p| p.id == "deepseek")
            .unwrap();
        let model = &mut provider.models[0];
        model.reasoning = None;
        model.request_options = None;
        model.label = "Owner label".into();
        model.limits.max_output_tokens = 32_768;
        provider.models[1].reasoning.as_mut().unwrap().default = ReasoningEffort::Max;
        let mut custom = provider.clone();
        custom.id = "custom-deepseek".into();
        custom.credential_ref = CredentialRef("byok.custom-deepseek".into());
        profile.providers.push(custom);

        let directory = tempfile::tempdir().unwrap();
        let mut legacy: Value = serde_json::from_str(&byok_document(&profile)).unwrap();
        legacy["bundledCatalogRevision"] = json!(1);
        write_byok_document(directory.path(), &legacy.to_string()).unwrap();
        let mut restored = load_byok_profile(directory.path()).unwrap();
        let provider = restored
            .providers
            .iter_mut()
            .find(|p| p.id == "deepseek")
            .unwrap();
        let model = &mut provider.models[0];
        let reasoning = model.reasoning.as_mut().unwrap();
        assert_eq!(reasoning.limits.as_ref().unwrap().max_output_tokens, 32_768);
        assert_eq!(model.label, "Owner label");
        assert_eq!(reasoning.default, ReasoningEffort::High);
        reasoning.default = ReasoningEffort::None;
        model.request_options.as_mut().unwrap().reasoning_effort = Some("none".into());
        model.parameters.insert("temperature".into(), "0.4".into());
        assert_eq!(
            provider.models[1].reasoning.as_ref().unwrap().default,
            ReasoningEffort::Max
        );
        assert!(
            restored
                .providers
                .iter()
                .find(|p| p.id == "custom-deepseek")
                .unwrap()
                .models[0]
                .reasoning
                .is_none()
        );
        persist_byok_profile(directory.path(), &restored).unwrap();
        let saved = load_byok_profile(directory.path()).unwrap();
        let model = &saved
            .providers
            .iter()
            .find(|p| p.id == "deepseek")
            .unwrap()
            .models[0];
        assert_eq!(
            model.reasoning.as_ref().unwrap().default,
            ReasoningEffort::None
        );
        let wire = bridge_services::provider_request::build(
            "deepseek",
            model,
            &json!({"model": model.id, "input": "test"}),
            "test-cache",
        )
        .unwrap();
        assert_eq!(wire["temperature"], json!(0.4));
        let doc = std::fs::read_to_string(directory.path().join("byok-config.jsonc")).unwrap();
        assert_eq!(
            parse_jsonc_document(&doc).unwrap()["bundledCatalogRevision"],
            crate::byok::BUNDLED_CATALOG_REVISION
        );
    }

    #[test]
    fn byok_jsonc_merge_preserves_comments_and_unrelated_fields() {
        let profile = ByokProfile {
            profile: "byok".into(),
            revision: 1,
            display_currency: "USD".into(),
            token_unit: 1_000_000,
            providers: vec![],
            default_model: None,
            budget: default_byok_budget(),
        };
        let existing = r#"// keep this comment
{
  "version": 1,
  "profile": "shtabium",
  "display": { "currency": "RUB", "tokenUnit": 1000 },
  "providers": [],
  "unrelated": { "keep": true }
}
"#;
        let merged = merge_byok_jsonc(existing, &profile);
        assert!(merged.contains("// keep this comment"));
        assert!(merged.contains("\"unrelated\": { \"keep\": true }"));
        assert!(merged.contains("\"profile\": \"byok\""));
        assert!(merged.contains("\"currency\": \"USD\""));
    }
}
