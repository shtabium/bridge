//! Admission facts captured from Core, never selected by inference headers.
use bridge_core::{
    Destination, Route,
    hosted::{HostedCatalog, HostedSelection},
};
#[derive(Clone)]
pub struct ManagedAdmission {
    pub price: Option<bridge_core::hosted::HostedPrice>,
    pub adapter: Option<bridge_core::hosted::HostedAdapter>,
    pub customer_id: String,
    pub selection: HostedSelection,
    /// Catalog observation freshness. Empty means a positively invalidated
    /// binding; elapsed time alone cannot revoke server-authorized access.
    pub valid_until: String,
    pub parameters: std::collections::BTreeMap<String, String>,
    pub overrides: Vec<(String, serde_json::Value)>,
}
pub fn unexpired(value: &str) -> bool {
    chrono::DateTime::parse_from_rfc3339(value)
        .is_ok_and(|v| v.timestamp() > chrono::Utc::now().timestamp())
}
/// Revalidate the user's existing route/model against a fresh token policy.
/// This never selects a replacement route or model.
pub fn refresh_selection(
    catalog: &HostedCatalog,
    destination: &Destination,
) -> Result<Destination, String> {
    let mut refreshed = destination.clone();
    let selection = refreshed
        .hosted_selection
        .as_mut()
        .ok_or("Choose an account route")?;
    if selection.access_id != catalog.access_id {
        return Err("This chat belongs to a different application access".into());
    }
    selection.catalog_revision = catalog.catalog_revision.clone();
    select(catalog, &refreshed)?;
    Ok(refreshed)
}
pub fn select(
    catalog: &HostedCatalog,
    destination: &Destination,
) -> Result<ManagedAdmission, String> {
    let selection = destination
        .hosted_selection
        .as_ref()
        .ok_or("Choose an account route")?;
    let model = destination.model_ref.as_ref().ok_or("Choose a model")?;
    if destination.route != Route::Shtabium
        || model.provider_id != "shtabium"
        || !catalog.usable
        || catalog.restriction.is_some()
        || selection.access_id != catalog.access_id
        || destination.reasoning_effort.is_some()
        || destination.policy.is_some()
    {
        return Err("This Shtabium access is unavailable for the selected chat.".into());
    }
    let model = catalog
        .routes
        .iter()
        .find(|r| r.id == selection.route_id)
        .and_then(|r| r.models.iter().find(|m| m.id == model.model_id))
        .ok_or("This model is not available on the selected route")?;
    let protocol = if let Some(adapter) = &model.adapter {
        adapter.wire_protocol()?;
        adapter.protocol.as_str()
    } else {
        "openai-response"
    };
    if !model.protocols.iter().any(|p| p == protocol) || model.price.state == "unknown" {
        return Err("This model has no qualified Responses route and price".into());
    }
    if model
        .limitations
        .iter()
        .any(|v| v == "parameter_metadata_not_configured")
    {
        return Err("Model settings are not configured by the service for this model and route. Choose another route or contact support.".into());
    }
    let overrides = parameter_overrides(model, &destination.model_parameters)?;
    for key in destination.model_parameters.keys() {
        if !model
            .parameters
            .iter()
            .any(|p| p.id == *key && p.wire_paths.contains_key(protocol))
        {
            return Err("Setting is unavailable on the qualified provider protocol".into());
        }
    }
    // A renderer revision is an observation, not authority. Validate the exact
    // access/route/model/settings against current policy and freeze that policy
    // for this admission. Unrelated catalog updates must not interrupt a switch.
    let mut selection = selection.clone();
    selection.catalog_revision = catalog.catalog_revision.clone();
    Ok(ManagedAdmission {
        price: Some(model.price.clone()),
        adapter: model.adapter.clone(),
        customer_id: catalog.customer_id.clone(),
        selection,
        valid_until: catalog.valid_until.clone(),
        parameters: destination.model_parameters.clone(),
        overrides,
    })
}

/// Only catalog-authorized Responses controls may affect the request body.
pub fn parameter_overrides(
    model: &bridge_core::hosted::HostedModel,
    values: &std::collections::BTreeMap<String, String>,
) -> Result<Vec<(String, serde_json::Value)>, String> {
    use rust_decimal::Decimal;
    use std::str::FromStr;
    if values.len() > 64 {
        return Err("Too many model settings".into());
    }
    values
        .iter()
        .map(|(key, value)| {
            let p = model
                .parameters
                .iter()
                .find(|p| p.id == *key)
                .ok_or("Unsupported model setting")?;
            if value.len() > 128 {
                return Err("Model setting is too long".into());
            }
            let path = p
                .wire_paths
                .get("openai-response")
                .ok_or("Setting is unavailable for Responses")?;
            if !matches!(
                path.as_str(),
                "reasoning.effort"
                    | "reasoning.mode"
                    | "reasoning.summary"
                    | "text.verbosity"
                    | "temperature"
                    | "top_p"
                    | "max_output_tokens"
                    | "parallel_tool_calls"
                    | "service_tier"
                    | "truncation"
            ) {
                return Err("Unsupported model setting path".into());
            }
            let typed = match p.kind.as_str() {
                "enum" if p.values.contains(value) => serde_json::Value::String(value.clone()),
                "boolean" if value == "true" || value == "false" => {
                    serde_json::Value::Bool(value == "true")
                }
                "number" | "integer" => {
                    let number = Decimal::from_str(value).map_err(|_| "Invalid numeric setting")?;
                    let bound = |v: &Option<String>| -> Result<Option<Decimal>, String> {
                        v.as_ref()
                            .map(|v| {
                                Decimal::from_str(v).map_err(|_| "Invalid catalog bound".into())
                            })
                            .transpose()
                    };
                    let minimum = bound(&p.minimum)?;
                    if (p.kind == "integer" && number.fract() != Decimal::ZERO)
                        || minimum.is_some_and(|v| number < v)
                        || bound(&p.maximum)?.is_some_and(|v| number > v)
                    {
                        return Err("Model setting is out of range".into());
                    }
                    if let Some(step) = bound(&p.step)?
                        && (step <= Decimal::ZERO
                            || (number - minimum.unwrap_or(Decimal::ZERO)) % step != Decimal::ZERO)
                    {
                        return Err("Model setting has an invalid step".into());
                    }
                    let parsed: serde_json::Value =
                        serde_json::from_str(value).map_err(|_| "Invalid numeric setting")?;
                    if !parsed.is_number() {
                        return Err("Invalid numeric setting".into());
                    }
                    parsed
                }
                _ => return Err("Unsupported model setting value".into()),
            };
            Ok((path.clone(), typed))
        })
        .collect()
}
pub fn apply_parameters(
    value: &mut serde_json::Value,
    admission: &ManagedAdmission,
) -> Result<(), String> {
    // Desktop's native model options do not describe the hosted model. Only
    // explicit settings validated and frozen for this route may override the
    // provider defaults. Preserve formats, tools, history and opaque items.
    for key in [
        "reasoning_effort",
        "temperature",
        "top_p",
        "top_logprobs",
        "max_tokens",
        "max_completion_tokens",
        "max_output_tokens",
        "service_tier",
        "verbosity",
    ] {
        if let Some(object) = value.as_object_mut() {
            object.remove(key);
        }
    }
    for (container, keys) in [
        ("reasoning", &["effort", "mode", "summary", "context"][..]),
        ("text", &["verbosity"][..]),
    ] {
        if let Some(object) = value.get_mut(container).and_then(|v| v.as_object_mut()) {
            for key in keys {
                object.remove(*key);
            }
            if object.is_empty() {
                value.as_object_mut().unwrap().remove(container);
            }
        }
    }
    for (path, setting) in &admission.overrides {
        let mut target = &mut *value;
        let parts: Vec<_> = path.split('.').collect();
        for part in &parts[..parts.len() - 1] {
            if target.get(*part).is_none_or(|v| v.is_null()) {
                target[*part] = serde_json::json!({});
            }
            target = target
                .get_mut(*part)
                .filter(|v| v.is_object())
                .ok_or("Invalid model parameter container")?;
        }
        target
            .as_object_mut()
            .ok_or("Invalid Responses body")?
            .insert(parts[parts.len() - 1].to_string(), setting.clone());
    }
    Ok(())
}

/// Derive a fixed public ingress path under the already trusted inference origin.
/// Model IDs cannot alter authority, path structure, query or fragment.
pub fn inference_endpoint(
    responses: &str,
    protocol: bridge_core::ProviderProtocol,
    model: &str,
) -> Result<String, String> {
    use bridge_core::ProviderProtocol::*;
    let origin = responses
        .strip_suffix("/v1/responses")
        .ok_or("Invalid managed inference endpoint")?;
    let path = match protocol {
        Responses => "/v1/responses".to_owned(),
        ChatCompletions => "/v1/chat/completions".to_owned(),
        AnthropicMessages => "/v1/messages".to_owned(),
        GeminiGenerateContent => {
            if model.is_empty()
                || model.len() > 256
                || !model
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            {
                return Err("Model ID is unavailable on native Gemini ingress".into());
            }
            format!("/v1beta/models/{model}:streamGenerateContent")
        }
        LocalNative => return Err("Local protocol is unavailable for hosted access".into()),
    };
    Ok(format!("{origin}{path}"))
}
/// Credential egress allowlist. This grants no route/model entitlement.
pub fn trusted_inference_endpoint(responses: &str, endpoint: &str) -> bool {
    let Some(origin) = responses.strip_suffix("/v1/responses") else {
        return false;
    };
    let Some(path) = endpoint.strip_prefix(origin) else {
        return false;
    };
    if matches!(
        path,
        "/v1/responses" | "/v1/chat/completions" | "/v1/messages"
    ) {
        return true;
    }
    let Some(model) = path
        .strip_prefix("/v1beta/models/")
        .and_then(|p| p.strip_suffix(":streamGenerateContent"))
    else {
        return false;
    };
    inference_endpoint(
        responses,
        bridge_core::ProviderProtocol::GeminiGenerateContent,
        model,
    )
    .is_ok_and(|expected| expected == endpoint)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn managed_options_replace_native_hints_without_changing_tools_history_or_format() {
        let admission = ManagedAdmission {
            price: None,
            adapter: None,
            customer_id: "owner".into(),
            selection: HostedSelection {
                access_id: "access".into(),
                route_id: "route".into(),
                catalog_revision: "revision".into(),
            },
            valid_until: "2099-01-01T00:00:00Z".into(),
            parameters: Default::default(),
            overrides: vec![("reasoning.effort".into(), serde_json::json!("low"))],
        };
        let mut body = serde_json::json!({
            "reasoning":{"effort":"xhigh","summary":"auto"},
            "text":{"verbosity":"high","format":{"type":"json_schema","name":"answer","schema":{"type":"object"}}},
            "temperature":0.5,"max_output_tokens":900000,"service_tier":"priority",
            "input":[{"type":"function_call_output","call_id":"call","output":"kept"}],
            "tools":[{"type":"function","name":"run","parameters":{"type":"object"}}],
            "tool_choice":"auto","parallel_tool_calls":false,"truncation":"disabled","previous_response_id":"response","store":false
        });
        let original = body.clone();
        apply_parameters(&mut body, &admission).unwrap();
        assert_eq!(body["reasoning"], serde_json::json!({"effort":"low"}));
        for key in ["temperature", "max_output_tokens", "service_tier"] {
            assert!(body.get(key).is_none());
        }
        for key in [
            "input",
            "tools",
            "tool_choice",
            "parallel_tool_calls",
            "truncation",
            "previous_response_id",
            "store",
        ] {
            assert_eq!(body[key], original[key]);
        }
        assert_eq!(body["text"]["format"], original["text"]["format"]);
        assert!(body["text"].get("verbosity").is_none());
        let default_admission = ManagedAdmission {
            overrides: vec![],
            ..admission
        };
        apply_parameters(&mut body, &default_admission).unwrap();
        assert!(body.get("reasoning").is_none());
    }
    fn catalog_selection() -> (HostedCatalog, Destination) {
        let catalog: HostedCatalog = serde_json::from_value(serde_json::json!({
            "accessId":"access", "customerId":"owner", "revision":1,"usable":true,"restriction":null,
            "accessRevision":"a", "catalogRevision":"revision", "observedAt":"2026-11-03T00:00:00Z",
            "validUntil":"2099-01-01T00:00:00Z", "limitations":[],
            "routes":[{"id":"route","displayName":"Route","description":"", "models":[{
                "id":"gpt-6.1-sol","protocols":["openai-response"],"parameters":[],"limitations":[],
                "price":{"state":"known","currency":"USD","unit":"per_million_tokens","billingModel":"gpt-6.1-sol","components":{},"groupMultiplier":"1","conditions":[],"limitations":[]}
            }]}]
        })).unwrap();
        let destination = Destination {
            route: Route::Shtabium,
            model: None,
            policy: None,
            provider_id: None,
            model_ref: Some(bridge_core::ModelRef {
                provider_id: "shtabium".into(),
                model_id: "gpt-6.1-sol".into(),
            }),
            hosted_selection: Some(HostedSelection {
                access_id: "access".into(),
                route_id: "route".into(),
                catalog_revision: "revision".into(),
            }),
            reasoning_effort: None,
            model_parameters: Default::default(),
        };
        (catalog, destination)
    }
    #[test]
    fn hosted_dialect_requires_an_explicit_compatible_admitted_protocol() {
        let (mut catalog, destination) = catalog_selection();
        catalog.routes[0].models[0].adapter = Some(bridge_core::hosted::HostedAdapter {
            provider: "gemini".into(),
            protocol: "gemini".into(),
        });
        assert!(select(&catalog, &destination).is_err());
        catalog.routes[0].models[0].protocols.push("gemini".into());
        assert_eq!(
            select(&catalog, &destination)
                .ok()
                .unwrap()
                .adapter
                .unwrap()
                .provider,
            "gemini"
        );
        catalog.routes[0].models[0]
            .adapter
            .as_mut()
            .unwrap()
            .provider = "unknown".into();
        assert!(select(&catalog, &destination).is_err());
    }
    #[test]
    fn managed_credential_paths_cannot_change_origin_or_escape_native_model_segment() {
        use bridge_core::ProviderProtocol::*;
        let base = "https://owned.example/v1/responses";
        for protocol in [
            Responses,
            ChatCompletions,
            AnthropicMessages,
            GeminiGenerateContent,
        ] {
            let endpoint = inference_endpoint(base, protocol, "opaque-model").unwrap();
            assert!(trusted_inference_endpoint(base, &endpoint));
        }
        for endpoint in [
            "https://owned.example.evil/v1/messages",
            "https://foreign.example/v1/messages",
            "https://owned.example/v1/messages?redirect=evil",
            "https://owned.example/v1/messages/../admin",
            "https://owned.example/v1beta/models/../../admin:streamGenerateContent",
        ] {
            assert!(!trusted_inference_endpoint(base, endpoint), "{endpoint}");
        }
        for model in [
            "",
            "../evil",
            "model?key=value",
            "model#fragment",
            "a/b",
            "%2fadmin",
        ] {
            assert!(inference_endpoint(base, GeminiGenerateContent, model).is_err());
        }
    }
    #[test]
    fn policy_observation_updates_do_not_require_reselection_but_real_changes_are_enforced() {
        let (mut catalog, mut destination) = catalog_selection();
        let initial = select(&catalog, &destination).unwrap();
        catalog.catalog_revision = "updated".into();
        catalog.valid_until = "2000-01-01T00:00:00Z".into();
        let admitted = select(&catalog, &destination).unwrap();
        assert_eq!(admitted.selection.catalog_revision, "updated");
        assert_eq!(initial.selection.catalog_revision, "revision");
        assert_eq!(admitted.selection.route_id, "route");
        for access in ["another-access", "access"] {
            destination.hosted_selection.as_mut().unwrap().access_id = access.into();
            assert_eq!(select(&catalog, &destination).is_ok(), access == "access");
        }
        destination
            .model_parameters
            .insert("unknown".into(), "true".into());
        assert!(select(&catalog, &destination).is_err());
        destination.model_parameters.clear();
        catalog.routes[0].models[0].id = "another-model".into();
        assert!(select(&catalog, &destination).is_err());
        catalog.routes[0].models[0].id = "gpt-6.1-sol".into();
        catalog.usable = false;
        assert!(select(&catalog, &destination).is_err());
        catalog.usable = true;
        catalog.restriction = Some("revoked".into());
        assert!(select(&catalog, &destination).is_err());
    }
    #[test]
    fn missing_service_configuration_is_explicit_and_does_not_choose_another_route() {
        let (mut catalog, destination) = catalog_selection();
        assert!(select(&catalog, &destination).is_ok());
        catalog.routes[0].models[0]
            .limitations
            .push("parameter_metadata_not_configured".into());
        assert!(
            select(&catalog, &destination)
                .err()
                .unwrap()
                .contains("Model settings are not configured by the service")
        );
        assert_eq!(destination.hosted_selection.unwrap().route_id, "route");
    }
    #[test]
    fn catalog_parameters_reject_unowned_paths_values_and_steps() {
        let mut model: bridge_core::hosted::HostedModel = serde_json::from_value(serde_json::json!({
            "id":"dynamic", "protocols":["openai-response"], "contextLimit":null,"outputLimit":null,"limitations":[],
            "price":{"state":"known","currency":"USD","unit":"per_million_tokens","billingModel":"dynamic","components":{},"groupMultiplier":"1","conditions":[],"limitations":[]},
            "parameters":[{"id":"temperature","displayName":"Temperature","kind":"number","wirePaths":{"openai-response":"temperature"},"values":[],"minimum":"0","maximum":"2","step":"0.1","defaultValue":"1"}]
        })).unwrap();
        let value =
            |key: &str, value: &str| std::collections::BTreeMap::from([(key.into(), value.into())]);
        assert!(parameter_overrides(&model, &value("temperature", "0.5")).is_ok());
        for invalid in ["-1", "2.1", "0.15", "NaN", "null"] {
            assert!(parameter_overrides(&model, &value("temperature", invalid)).is_err());
        }
        assert!(parameter_overrides(&model, &value("unknown", "1")).is_err());
        model.parameters[0]
            .wire_paths
            .insert("openai-response".into(), "input".into());
        assert!(parameter_overrides(&model, &value("temperature", "1")).is_err());
    }
}
