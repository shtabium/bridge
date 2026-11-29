//! Request-local BYOK compaction; never changes the conversation's model binding.
use bridge_core::*;
use rust_decimal::Decimal;
use serde_json::Value;
use std::str::FromStr;

pub const OUTPUT_BUDGET: u32 = 8192;

/// Preserve every history item while using only the selected summary model's
/// controls. Native completion/compaction persistence remains owned by Codex.
pub fn build(
    provider: &str,
    model: &ByokModel,
    body: &Value,
    cache_key: &str,
) -> Result<Value, ErrorCode> {
    let mut input = body.clone();
    let object = input.as_object_mut().ok_or(ErrorCode::InvalidRequest)?;
    object.insert("model".into(), Value::String(model.id.clone()));
    for field in [
        "reasoning",
        "temperature",
        "top_p",
        "max_output_tokens",
        "text",
        "service_tier",
    ] {
        object.remove(field);
    }
    let mut output = crate::byok_request::build(provider, model, &input, cache_key)
        .map_err(|_| ErrorCode::ByokProtocolUnsupported)?;
    let budget = model.limits.max_output_tokens.min(OUTPUT_BUDGET);
    match model.protocol {
        ProviderProtocol::ChatCompletions => {
            output["max_tokens"] = budget.into();
        }
        ProviderProtocol::AnthropicMessages => output["max_tokens"] = budget.into(),
        ProviderProtocol::GeminiGenerateContent => {
            output["generationConfig"]["maxOutputTokens"] = budget.into()
        }
        _ => output["max_output_tokens"] = budget.into(),
    }
    Ok(output)
}

pub fn select_model(
    provider: &ByokProvider,
    input_tokens: Option<u32>,
    body: &Value,
) -> Result<ByokModel, ErrorCode> {
    if !provider.enabled || !provider.credential_available() {
        return Err(ErrorCode::ByokCredentialMissing);
    }
    let mut compatible = false;
    let mut priced = false;
    let mut candidates = Vec::new();
    for model in &provider.models {
        if !model.enabled
            || model.protocol != provider.protocol
            || matches!(
                model.lifecycle,
                ModelLifecycle::Retired | ModelLifecycle::Deprecated
            )
        {
            continue;
        }
        match crate::byok::validate_model(model) {
            Ok(()) => (),
            Err(crate::byok::ByokError::UnpricedModel) => {
                compatible = true;
                continue;
            }
            Err(_) => continue,
        }
        let Ok(shaped) = build(&provider.id, model, body, "bridge:compaction-selection") else {
            continue;
        };
        compatible = true;
        let Some(mut rates) = model.pricing.clone() else {
            continue;
        };
        if let Some(policy) = rates.byok_policy.as_mut() {
            policy.admitted_at = Some(chrono::Utc::now().to_rfc3339());
            policy.service_tier = model
                .parameters
                .get("service_tier")
                .cloned()
                .or_else(|| {
                    shaped
                        .get("service_tier")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                })
                .unwrap_or_else(|| "standard".into());
            // Ranking must not require renderer context telemetry. With unknown
            // input, compare the upper input/output rates across applicable
            // context bands. This never becomes measured usage or a charge.
            let max_input = model
                .limits
                .context_tokens
                .saturating_sub(model.limits.max_output_tokens.min(OUTPUT_BUDGET));
            let boundaries = if let Some(input) = input_tokens {
                vec![input]
            } else {
                let mut boundaries = vec![0];
                for variant in &policy.variants {
                    if let Some(min) = variant.min_input_tokens {
                        boundaries.push(min);
                    }
                    if let Some(max) = variant.max_input_tokens.and_then(|v| v.checked_add(1)) {
                        boundaries.push(max);
                    }
                }
                boundaries.sort_unstable();
                boundaries.dedup();
                boundaries.into_iter().filter(|v| *v <= max_input).collect()
            };
            let variants: Option<Vec<_>> = boundaries
                .into_iter()
                .map(|input| {
                    crate::byok_pricing::variant(
                        &crate::usage::Counters {
                            input: Some(input),
                            ..Default::default()
                        },
                        policy,
                    )
                })
                .collect();
            let Some(variants) = variants.filter(|v| !v.is_empty()) else {
                continue;
            };
            let Some(input) = variants
                .iter()
                .map(|v| Decimal::from_str(&v.input.decimal).ok())
                .collect::<Option<Vec<_>>>()
                .and_then(|v| v.into_iter().max())
            else {
                continue;
            };
            let Some(output) = variants
                .iter()
                .map(|v| Decimal::from_str(&v.output.decimal).ok())
                .collect::<Option<Vec<_>>>()
                .and_then(|v| v.into_iter().max())
            else {
                continue;
            };
            rates.input.decimal = input.to_string();
            rates.output.decimal = output.to_string();
        }
        let Ok(input) = Decimal::from_str(&rates.input.decimal) else {
            continue;
        };
        let Ok(output) = Decimal::from_str(&rates.output.decimal) else {
            continue;
        };
        if rates.input.currency != "USD" || rates.output.currency != "USD" || rates.token_unit == 0
        {
            continue;
        }
        priced = true;
        let output_budget = model.limits.max_output_tokens.min(OUTPUT_BUDGET);
        if input_tokens.is_some_and(|tokens| {
            tokens.saturating_add(output_budget) > model.limits.context_tokens
        }) || serde_json::to_vec(&shaped)
            .map_or(true, |v| v.len() > model.limits.request_body_bytes)
        {
            continue;
        }
        // Compare the same 8K output allowance for all models, so a smaller
        // output cap cannot make an expensive tariff appear cheaper. With no
        // telemetry use equal input/output weights; this is a rate estimate.
        let score = input
            .checked_mul(Decimal::from(input_tokens.unwrap_or(OUTPUT_BUDGET)))
            .and_then(|v| {
                output
                    .checked_mul(Decimal::from(OUTPUT_BUDGET))
                    .and_then(|o| v.checked_add(o))
            })
            .and_then(|v| v.checked_div(Decimal::from(rates.token_unit)));
        if let Some(score) = score {
            candidates.push((score, model));
        }
    }
    candidates.sort_by(|(a, am), (b, bm)| a.cmp(b).then_with(|| am.id.cmp(&bm.id)));
    candidates
        .first()
        .map(|(_, model)| (*model).clone())
        .ok_or(if !compatible {
            ErrorCode::ByokProtocolUnsupported
        } else if !priced {
            ErrorCode::ByokModelUnpriced
        } else {
            ErrorCode::PayloadTooLarge
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn provider() -> ByokProvider {
        let presets: Value = serde_json::from_str(include_str!(
            "../../../packages/bridge-contracts/src/byok-presets.json"
        ))
        .unwrap();
        let mut model: ByokModel =
            serde_json::from_value(presets[0]["modelDescriptors"][0].clone()).unwrap();
        model.protocol = ProviderProtocol::Responses;
        model.enabled = true;
        model.parameters.clear();
        model.reasoning = None;
        model.request_options = None;
        model.limits.context_tokens = 128000;
        model.limits.max_output_tokens = 16384;
        model.limits.request_body_bytes = 1024 * 1024;
        model.pricing.as_mut().unwrap().byok_policy = None;
        model.pricing.as_mut().unwrap().input.decimal = "10".into();
        model.pricing.as_mut().unwrap().output.decimal = "10".into();
        model.id = "main".into();
        let mut cheap = model.clone();
        cheap.id = "cheap".into();
        cheap.pricing.as_mut().unwrap().input.decimal = "1".into();
        cheap.pricing.as_mut().unwrap().output.decimal = "1".into();
        let mut untested = cheap.clone();
        untested.id = "untested-free".into();
        untested.pricing.as_mut().unwrap().input.decimal = "0".into();
        untested.pricing.as_mut().unwrap().output.decimal = "0".into();
        let last_test = Some(ByokConnectionTest {
            full_test: None,
            models: ["main", "cheap"]
                .map(|id| ByokModelTest {
                    model_id: id.into(),
                    success: true,
                    tested_at: "test".into(),
                    elapsed_ms: 1,
                    error_code: None,
                })
                .into(),
            tested_at: "test".into(),
            success: true,
            elapsed_ms: 2,
            error_code: None,
        });
        ByokProvider {
            last_test,
            test_on_startup: false,
            last_test_ms: None,
            available_models: None,
            allow_insecure_loopback: false,
            transport: ByokTransport::default(),
            id: "scoped-provider".into(),
            name: "Scoped".into(),
            base_url: "https://example.test/v1".into(),
            protocol: ProviderProtocol::Responses,
            auth_style: ProviderAuthStyle::Bearer,
            credential_ref: CredentialRef("byok.scoped-provider".into()),
            credential_status: CredentialStatus::Valid,
            enabled: true,
            models: vec![model, cheap, untested],
        }
    }
    fn body() -> Value {
        json!({"model":"main","reasoning":{"effort":"xhigh"},"input":[{"role":"user","content":"synthetic history"}]})
    }
    #[test]
    fn responses_replay_clears_provider_reasoning_content_arrays() {
        let p = provider();
        let model = &p.models[0];
        let input = json!({
            "model": model.id,
            "input": [
                {"type":"reasoning", "summary":[], "content":[{"type":"reasoning_text","text":"provider thinking"}], "encrypted_content":null},
                {"type":"message", "role":"user", "content":"Continue"}
            ]
        });
        let shaped = crate::byok_request::build(&p.id, model, &input, "synthetic-cache").unwrap();
        assert!(shaped["input"][0].get("content").is_none());
        assert_eq!(shaped["input"][0]["summary"], json!([]));
        assert_eq!(shaped["input"][0]["encrypted_content"], Value::Null);
        assert_eq!(shaped["input"][1], input["input"][1]);
    }
    #[test]
    fn compaction_selects_configured_scoped_models_without_mutating_binding() {
        let mut p = provider();
        let original = p.clone();
        let chosen = select_model(&p, Some(50000), &body()).unwrap();
        assert_eq!(chosen.id, "untested-free");
        assert_eq!(p, original);
        let shaped = build(&p.id, &chosen, &body(), "synthetic-scoped-cache-key").unwrap();
        assert_eq!(shaped["model"], "untested-free");
        assert_eq!(shaped["input"], body()["input"]);
        assert!(shaped.get("reasoning").is_none());
        assert_eq!(shaped["max_output_tokens"], OUTPUT_BUDGET);
        p.available_models = Some(vec!["main".into()]);
        // A stale catalog snapshot must not hide a configured model. Probe
        // results are telemetry and never routing permission.
        assert_eq!(
            select_model(&p, Some(50000), &body()).unwrap().id,
            "untested-free"
        );
        p.last_test
            .as_mut()
            .unwrap()
            .models
            .iter_mut()
            .for_each(|m| m.success = false);
        assert_eq!(select_model(&p, None, &body()).unwrap().id, "untested-free");
        p.models[2].enabled = false;
        assert_eq!(select_model(&p, None, &body()).unwrap().id, "cheap");
    }
    #[test]
    fn compaction_checks_context_prices_and_bytes_without_truncating_history() {
        let mut p = provider();
        p.models.truncate(2);
        p.models[1].limits.context_tokens = 1000;
        assert_eq!(select_model(&p, Some(50000), &body()).unwrap().id, "main");
        p.models[0].pricing = None;
        assert_eq!(
            select_model(&p, Some(50000), &body()),
            Err(ErrorCode::PayloadTooLarge)
        );
        p.models[1].pricing = None;
        assert_eq!(
            select_model(&p, None, &body()),
            Err(ErrorCode::ByokModelUnpriced)
        );
        p = provider();
        p.models.truncate(2);
        p.models[1].limits.request_body_bytes = 1;
        assert_eq!(select_model(&p, Some(50000), &body()).unwrap().id, "main");
        p.credential_status = CredentialStatus::Invalid;
        assert_eq!(
            select_model(&p, None, &body()),
            Err(ErrorCode::ByokCredentialMissing)
        );
    }
    #[test]
    fn unknown_context_keeps_tiered_models_and_skips_unpriced_models() {
        let mut p = provider();
        p.models.truncate(2);
        let presets: Value = serde_json::from_str(include_str!(
            "../../../packages/bridge-contracts/src/byok-presets.json"
        ))
        .unwrap();
        for model in &mut p.models[..2] {
            model.pricing =
                serde_json::from_value(presets[0]["modelDescriptors"][0]["pricing"].clone())
                    .unwrap();
        }
        let cheapest = &mut p.models[1];
        let rates = cheapest.pricing.as_mut().unwrap();
        for variant in &mut rates.byok_policy.as_mut().unwrap().variants {
            variant.input.decimal = "0.1".into();
            variant.output.decimal = "0.2".into();
        }
        let original = p.clone();
        assert_eq!(select_model(&p, None, &body()).unwrap().id, "cheap");
        assert_eq!(p, original, "ranking must not mutate configured tariffs");
        p.models[1].pricing = None;
        assert_eq!(select_model(&p, None, &body()).unwrap().id, "main");
        p.models[1] = original.models[1].clone();
        p.last_test
            .as_mut()
            .unwrap()
            .models
            .iter_mut()
            .find(|v| v.model_id == "cheap")
            .unwrap()
            .success = false;
        assert_eq!(select_model(&p, None, &body()).unwrap().id, "cheap");
        p.models[0].pricing = None;
        p.models[1].pricing = None;
        assert_eq!(
            select_model(&p, None, &body()),
            Err(ErrorCode::ByokModelUnpriced)
        );
    }
}
