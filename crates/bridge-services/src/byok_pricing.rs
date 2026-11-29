//! Exact BYOK token estimates against the immutable tariff admitted for a request.
use crate::usage::Counters;
use bridge_core::*;
use chrono::{DateTime, Datelike, Timelike, Utc};
use rust_decimal::Decimal;
use std::str::FromStr;

pub fn repair_recorded_discount(usage: &Usage, rates: &mut Rates) -> Option<Money> {
    // Never reinterpret a recorded charge that does not match the old estimator.
    if let Some(cost) = usage.cost.as_ref() {
        let expected = crate::usage::estimate_recorded(usage, rates)?;
        if cost.currency != expected.currency
            || Decimal::from_str(&cost.decimal).ok()?
                != Decimal::from_str(&expected.decimal).ok()?
        {
            return None;
        }
    }
    let mut corrected = rates.clone();
    if !repair_legacy_discount(&mut corrected) {
        return None;
    }
    let cost = crate::usage::estimate_recorded(usage, &corrected)?;
    *rates = corrected;
    Some(cost)
}

/// Recognize only the exact mixed-price shape produced by the former editor.
/// Custom tariffs and already-consistent snapshots are left untouched.
pub fn repair_legacy_discount(rates: &mut Rates) -> bool {
    let Some(policy) = rates.byok_policy.as_ref() else {
        return false;
    };
    if !matches!(rates.version.as_str(), "jsonc" | "user-configured") {
        return false;
    }
    static REFERENCES: std::sync::OnceLock<Vec<Rates>> = std::sync::OnceLock::new();
    let references = REFERENCES.get_or_init(|| {
        let value: serde_json::Value = serde_json::from_str(include_str!(
            "../../../packages/bridge-contracts/src/byok-official-prices.json"
        ))
        .unwrap();
        value
            .as_object()
            .unwrap()
            .values()
            .flat_map(|models| models.as_object().unwrap().values())
            .filter_map(|v| serde_json::from_value(v.clone()).ok())
            .collect()
    });
    fn canonical(mut value: serde_json::Value) -> serde_json::Value {
        match &mut value {
            serde_json::Value::Object(fields) => {
                if let Some(decimal) = fields
                    .get("decimal")
                    .and_then(|v| v.as_str())
                    .and_then(|v| Decimal::from_str(v).ok())
                {
                    fields.insert(
                        "decimal".into(),
                        serde_json::json!(decimal.normalize().to_string()),
                    );
                    fields.remove("scale");
                    fields.remove("rounding");
                } else {
                    for v in fields.values_mut() {
                        *v = canonical(v.take());
                    }
                }
            }
            serde_json::Value::Array(values) => {
                for v in values {
                    *v = canonical(v.take());
                }
            }
            _ => {}
        }
        value
    }
    let money_keys = [
        "input",
        "output",
        "cache_read",
        "cache_write",
        "cache_write_5m",
        "cache_write_1h",
        "cache_write_30m",
        "cache_write_12h",
        "cache_storage_per_million_hour",
    ];
    for reference in references {
        let Some(original) = reference.byok_policy.as_ref() else {
            continue;
        };
        if policy.source_url != original.source_url
            || policy.checked_at != original.checked_at
            || rates.token_unit != reference.token_unit
        {
            continue;
        }
        let Some(coefficient) = Decimal::from_str(&rates.input.decimal)
            .ok()
            .zip(Decimal::from_str(&reference.input.decimal).ok())
            .and_then(|(a, b)| a.checked_div(b))
        else {
            continue;
        };
        if coefficient == Decimal::ONE
            || coefficient < Decimal::new(1, 4)
            || coefficient > Decimal::TEN
        {
            continue;
        }
        let pairs = [
            (Some(&rates.input), Some(&reference.input)),
            (Some(&rates.output), Some(&reference.output)),
            (rates.cached_input.as_ref(), reference.cached_input.as_ref()),
        ];
        if !pairs.into_iter().all(|(a, b)| match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) if a.currency == b.currency => Decimal::from_str(&a.decimal)
                .ok()
                .zip(Decimal::from_str(&b.decimal).ok())
                .and_then(|(a, b)| {
                    b.checked_mul(coefficient)
                        .map(|expected| (a - expected).abs() <= Decimal::new(1, 12))
                })
                .unwrap_or(false),
            _ => false,
        }) {
            continue;
        }
        let mut legacy = serde_json::to_value(&original.variants).unwrap();
        let mut corrected = legacy.clone();
        for variant in legacy.as_array_mut().unwrap() {
            for (key, before, after) in [
                ("input", Some(&reference.input), Some(&rates.input)),
                ("output", Some(&reference.output), Some(&rates.output)),
                (
                    "cache_read",
                    reference.cached_input.as_ref(),
                    rates.cached_input.as_ref(),
                ),
            ] {
                if let (Some(before), Some(after)) = (before, after)
                    && variant[key]["decimal"] == before.decimal
                {
                    variant[key] = serde_json::to_value(after).unwrap();
                }
            }
        }
        if canonical(serde_json::to_value(&policy.variants).unwrap()) != canonical(legacy) {
            continue;
        }
        for variant in corrected.as_array_mut().unwrap() {
            for key in money_keys {
                if let Some(decimal) = variant[key]["decimal"]
                    .as_str()
                    .and_then(|v| Decimal::from_str(v).ok())
                    .and_then(|v| v.checked_mul(coefficient))
                {
                    variant[key]["decimal"] =
                        serde_json::json!(decimal.round_dp(12).normalize().to_string());
                    variant[key]["scale"] = serde_json::json!(12);
                }
            }
        }
        let Ok(variants) = serde_json::from_value(corrected) else {
            continue;
        };
        rates.byok_policy.as_mut().unwrap().variants = variants;
        rates.version = "byok-discount-repaired-v1".into();
        return true;
    }
    false
}

fn scheduled(
    policy: &ByokPricePolicy,
    variant: &ByokPriceVariant,
    at: DateTime<Utc>,
) -> Option<bool> {
    if variant.schedule == "always" {
        return Some(true);
    }
    if !matches!(
        variant.schedule.as_str(),
        "deepseek_peak" | "deepseek_off_peak"
    ) {
        return None;
    }
    let china = at.with_timezone(&chrono::FixedOffset::east_opt(8 * 3600)?);
    let date = china.format("%Y-%m-%d").to_string();
    if policy
        .holiday_calendar_through
        .as_ref()
        .is_none_or(|until| date > *until)
    {
        return None;
    }
    let weekday = at.weekday().num_days_from_monday() < 5;
    let minute = at.hour() * 60 + at.minute();
    let peak = weekday
        && !policy.holidays.contains(&date)
        && ((60..240).contains(&minute) || (360..600).contains(&minute));
    Some(if variant.schedule == "deepseek_peak" {
        peak
    } else {
        !peak
    })
}

pub fn variant<'a>(c: &Counters, policy: &'a ByokPricePolicy) -> Option<&'a ByokPriceVariant> {
    if !policy.complete {
        return None;
    }
    let input = c.input?;
    let at = policy
        .admitted_at
        .as_ref()
        .and_then(|v| DateTime::parse_from_rfc3339(v).ok())
        .map(|v| v.with_timezone(&Utc))?;
    let tier = c.service_tier.as_deref().unwrap_or(&policy.service_tier);
    let tier = if matches!(tier, "default" | "auto") {
        "standard"
    } else {
        tier
    };
    let mut selected = None;
    for v in &policy.variants {
        if v.service_tier != tier
            || v.min_input_tokens.is_some_and(|min| input < min)
            || v.max_input_tokens.is_some_and(|max| input > max)
        {
            continue;
        }
        let start = v
            .starts_at
            .as_ref()
            .map(|t| DateTime::parse_from_rfc3339(t))
            .transpose()
            .ok()?;
        let end = v
            .ends_at
            .as_ref()
            .map(|t| DateTime::parse_from_rfc3339(t))
            .transpose()
            .ok()?;
        if start.is_some_and(|t| at < t)
            || end.is_some_and(|t| at >= t)
            || !scheduled(policy, v, at)?
        {
            continue;
        }
        if selected.is_some() {
            return None;
        } // Ambiguous rules cannot produce a price.
        selected = Some(v);
    }
    selected
}

pub fn estimate(c: &Counters, rates: &Rates) -> Option<Money> {
    let policy = rates.byok_policy.as_ref()?;
    let v = variant(c, policy)?;
    let input = c.input?;
    let output = c.output?;
    // Cache telemetry is optional. Unreported cache activity uses ordinary input
    // pricing for this local estimate; the original counters remain unknown.
    let read = c.cached_input.unwrap_or(0);
    let five = c.cache_creation_5m.unwrap_or(0);
    let hour = c.cache_creation_1h.unwrap_or(0);
    let split = five.checked_add(hour)?;
    let writes = c.cache_creation.unwrap_or(split);
    if split > writes || read.checked_add(writes)? > input {
        return None;
    }
    let ordinary = input.checked_sub(read)?.checked_sub(writes)?;
    let currency = &v.input.currency;
    let component = |count: u32, price: Option<&Money>| -> Option<Decimal> {
        if count == 0 {
            return Some(Decimal::ZERO);
        }
        let price = price?;
        if validate_money(price).is_err() || &price.currency != currency {
            return None;
        }
        Decimal::from(count).checked_mul(Decimal::from_str(&price.decimal).ok()?)
    };
    let write_rate = match policy.cache_mode.trim_start_matches("explicit_") {
        "30m" => v.cache_write_30m.as_ref(),
        "12h" => v.cache_write_12h.as_ref(),
        "5m" => v.cache_write_5m.as_ref().or(v.cache_write.as_ref()),
        "1h" => v.cache_write_1h.as_ref(),
        "mixed" => None,
        _ => v.cache_write.as_ref(),
    };
    let write_cost = component(five, v.cache_write_5m.as_ref().or(Some(&v.input)))?
        .checked_add(component(
            hour,
            v.cache_write_1h.as_ref().or(Some(&v.input)),
        )?)?
        .checked_add(component(
            writes.checked_sub(split)?,
            write_rate.or(Some(&v.input)),
        )?)?;
    let value = component(ordinary, Some(&v.input))?
        .checked_add(component(output, Some(&v.output))?)?
        .checked_add(component(read, v.cache_read.as_ref().or(Some(&v.input)))?)?
        .checked_add(write_cost)?
        .checked_div(Decimal::from(1_000_000))?;
    Some(Money {
        decimal: value.round_dp(12).normalize().to_string(),
        currency: currency.clone(),
        scale: 12,
        rounding: Rounding::HalfEven,
    })
}

pub fn details(c: &Counters, rates: &Rates) -> Option<ByokCostDetails> {
    let policy = rates.byok_policy.as_ref()?;
    Some(ByokCostDetails {
        pricing_variant: variant(c, policy).map(|v| v.id.clone()),
        pricing_source: policy.source_url.clone(),
        cache_creation_input_tokens: c.cache_creation,
        cache_creation_5m_input_tokens: c.cache_creation_5m,
        cache_creation_1h_input_tokens: c.cache_creation_1h,
    })
}

/// Normalize once. Anthropic excludes cache reads/writes from input_tokens; OpenAI includes them.
pub fn counters(usage: &serde_json::Value, protocol: ProviderProtocol) -> Counters {
    let n = |v: &serde_json::Value| v.as_u64().and_then(|v| u32::try_from(v).ok());
    let first = |values: &[&serde_json::Value]| values.iter().find_map(|v| n(v));
    let read = first(&[
        &usage["input_tokens_details"]["cached_tokens"],
        &usage["prompt_tokens_details"]["cached_tokens"],
        &usage["prompt_cache_hit_tokens"],
        &usage["cache_read_input_tokens"],
        &usage["cachedContentTokenCount"],
        &usage["total_cached_tokens"],
    ]);
    let write = first(&[
        &usage["cache_creation_input_tokens"],
        &usage["input_tokens_details"]["cache_write_tokens"],
    ]);
    let five = n(&usage["cache_creation"]["ephemeral_5m_input_tokens"]);
    let hour = n(&usage["cache_creation"]["ephemeral_1h_input_tokens"]);
    let raw_input = first(&[
        &usage["input_tokens"],
        &usage["prompt_tokens"],
        &usage["promptTokenCount"],
        &usage["total_input_tokens"],
    ]);
    let input = if protocol == ProviderProtocol::AnthropicMessages {
        let writes = write.or_else(|| five.unwrap_or(0).checked_add(hour.unwrap_or(0)));
        raw_input.and_then(|i| {
            i.checked_add(read.unwrap_or(0))?
                .checked_add(writes.unwrap_or(0))
        })
    } else {
        raw_input
    };
    let mut output = first(&[
        &usage["output_tokens"],
        &usage["completion_tokens"],
        &usage["candidatesTokenCount"],
        &usage["total_output_tokens"],
    ]);
    let reasoning = first(&[
        &usage["output_tokens_details"]["reasoning_tokens"],
        &usage["completion_tokens_details"]["reasoning_tokens"],
        &usage["thoughtsTokenCount"],
    ]);
    if protocol == ProviderProtocol::GeminiGenerateContent {
        output = output.and_then(|o| o.checked_add(reasoning.unwrap_or(0)));
    }
    Counters {
        input,
        output,
        cached_input: read,
        reasoning,
        cache_creation: write,
        cache_creation_5m: five,
        cache_creation_1h: hour,
        service_tier: None,
    }
}

pub fn freeze_time(rates: &mut Option<Rates>) {
    if let Some(policy) = rates.as_mut().and_then(|rates| rates.byok_policy.as_mut()) {
        policy.admitted_at = Some(Utc::now().to_rfc3339());
    }
}

#[cfg(test)]
mod tariff_tests {
    use super::*;
    fn rates(provider: &str, model: &str, at: &str) -> Rates {
        let catalog: serde_json::Value = serde_json::from_str(include_str!(
            "../../../packages/bridge-contracts/src/byok-presets.json"
        ))
        .unwrap();
        let entry = catalog
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == provider)
            .unwrap()["modelDescriptors"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == model)
            .unwrap()
            .clone();
        let mut rates: Rates = serde_json::from_value(entry["pricing"].clone()).unwrap();
        rates.byok_policy.as_mut().unwrap().admitted_at = Some(at.into());
        rates
    }
    #[test]
    fn anthropic_mixed_cache_lifetimes_use_available_breakdown() {
        let mut rates = rates("anthropic", "claude-opus-5-5", "2026-10-25T00:00:00Z");
        rates.byok_policy.as_mut().unwrap().cache_mode = "mixed".into();
        let mut c = Counters {
            input: Some(1000),
            output: Some(20),
            cached_input: Some(100),
            cache_creation: Some(300),
            cache_creation_5m: Some(200),
            cache_creation_1h: Some(100),
            ..Default::default()
        };
        assert_eq!(estimate(&c, &rates).unwrap().decimal, "0.00462");
        c.cache_creation_1h = None;
        assert_eq!(estimate(&c, &rates).unwrap().decimal, "0.00422");
    }
    #[test]
    fn optional_cache_counters_do_not_hide_input_output_estimates() {
        let rates = rates("openai", "gpt-6-astra", "2026-10-25T00:00:00Z");
        let mut c = counters(
            &serde_json::json!({"input_tokens":1000,"output_tokens":20}),
            ProviderProtocol::Responses,
        );
        assert_eq!(estimate(&c, &rates).unwrap().decimal, "0.011");
        assert!(c.cached_input.is_none());
        assert!(c.cache_creation.is_none());
        c.cached_input = Some(100);
        assert_eq!(estimate(&c, &rates).unwrap().decimal, "0.0101");
        c.cache_creation = Some(100);
        assert_eq!(estimate(&c, &rates).unwrap().decimal, "0.01035");
        c.cached_input = Some(1001);
        assert!(estimate(&c, &rates).is_none());
        c.cached_input = None;
        c.input = None;
        assert!(estimate(&c, &rates).is_none());
        c.input = Some(1000);
        c.output = None;
        assert!(estimate(&c, &rates).is_none());

        let rates = self::rates("anthropic", "claude-opus-5-5", "2026-10-25T00:00:00Z");
        let c = counters(
            &serde_json::json!({"input_tokens":1000,"output_tokens":20}),
            ProviderProtocol::AnthropicMessages,
        );
        assert_eq!(c.input, Some(1000));
        assert!(estimate(&c, &rates).is_some());
        assert!(c.cached_input.is_none());
        assert!(c.cache_creation.is_none());
    }
    #[test]
    fn legacy_discount_repair_scales_cache_context_and_tiers_only_for_exact_bug_shape() {
        let official = rates("openai", "gpt-6.1-sol", "2026-10-25T00:00:00Z");
        let mut broken = official.clone();
        broken.version = "jsonc".into();
        let scale = |money: &mut Money| {
            money.decimal = (Decimal::from_str(&money.decimal).unwrap() * Decimal::new(2, 2))
                .normalize()
                .to_string()
        };
        scale(&mut broken.input);
        scale(&mut broken.output);
        scale(broken.cached_input.as_mut().unwrap());
        for rule in &mut broken.byok_policy.as_mut().unwrap().variants {
            for (price, reference, after) in [
                (&mut rule.input, &official.input, &broken.input),
                (&mut rule.output, &official.output, &broken.output),
            ] {
                if price.decimal == reference.decimal {
                    *price = after.clone();
                }
            }
            if rule.cache_read.as_ref().unwrap().decimal
                == official.cached_input.as_ref().unwrap().decimal
            {
                rule.cache_read = broken.cached_input.clone();
            }
        }
        let mut custom = broken.clone();
        custom.byok_policy.as_mut().unwrap().variants[0]
            .cache_write_30m
            .as_mut()
            .unwrap()
            .decimal = "0.12345".into();
        let saved = custom.clone();
        assert!(!repair_legacy_discount(&mut custom));
        assert_eq!(custom, saved);
        assert!(repair_legacy_discount(&mut broken));
        for (actual, reference) in broken
            .byok_policy
            .as_ref()
            .unwrap()
            .variants
            .iter()
            .zip(&official.byok_policy.as_ref().unwrap().variants)
        {
            let a = serde_json::to_value(actual).unwrap();
            let r = serde_json::to_value(reference).unwrap();
            for key in [
                "input",
                "output",
                "cache_read",
                "cache_write_30m",
                "cache_write_12h",
            ] {
                assert_eq!(
                    Decimal::from_str(a[key]["decimal"].as_str().unwrap()).unwrap(),
                    Decimal::from_str(r[key]["decimal"].as_str().unwrap()).unwrap()
                        * Decimal::new(2, 2)
                );
            }
        }
        let c = Counters {
            input: Some(247430),
            cached_input: Some(247025),
            cache_creation: Some(402),
            output: Some(249),
            ..Default::default()
        };
        assert_eq!(estimate(&c, &broken).unwrap().decimal, "0.00056407");
        assert!(!repair_legacy_discount(&mut broken));
        assert!(!repair_legacy_discount(&mut official.clone()));
    }
    #[test]
    fn gemini_non_thinking_output_and_openai_reasoning_are_not_lost_or_double_counted() {
        let c = counters(
            &serde_json::json!({"promptTokenCount":1000,"candidatesTokenCount":20,"cachedContentTokenCount":600}),
            ProviderProtocol::GeminiGenerateContent,
        );
        assert_eq!(c.input, Some(1000));
        assert_eq!(c.output, Some(20));
        assert_eq!(c.cached_input, Some(600));
        let c = counters(
            &serde_json::json!({"promptTokenCount":1000,"candidatesTokenCount":20,"thoughtsTokenCount":30}),
            ProviderProtocol::GeminiGenerateContent,
        );
        assert_eq!(c.output, Some(50));
        let c = counters(
            &serde_json::json!({"input_tokens":1000,"output_tokens":20,"output_tokens_details":{"reasoning_tokens":15}}),
            ProviderProtocol::Responses,
        );
        assert_eq!(c.output, Some(20));
    }
    #[test]
    fn inclusive_context_threshold_and_effective_date_use_frozen_tariff() {
        let rates = rates("openai", "gpt-6-astra", "2026-10-25T00:00:00Z");
        let mut c = Counters {
            input: Some(272000),
            output: Some(100),
            cached_input: Some(0),
            cache_creation: Some(0),
            ..Default::default()
        };
        let short = variant(&c, rates.byok_policy.as_ref().unwrap())
            .unwrap()
            .input
            .decimal
            .clone();
        c.input = Some(272001);
        let long = variant(&c, rates.byok_policy.as_ref().unwrap())
            .unwrap()
            .input
            .decimal
            .clone();
        assert_eq!(
            Decimal::from_str(&long).unwrap(),
            Decimal::from_str(&short).unwrap() * Decimal::from(2)
        );
        let mut unknown = rates.clone();
        unknown.byok_policy.as_mut().unwrap().admitted_at = None;
        assert!(estimate(&c, &unknown).is_none());
    }
}
