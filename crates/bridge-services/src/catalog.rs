//! Local model capabilities and owner-confirmed developer prices.
//! Levels verified 2026-10-17 against the official OpenAI model pages:
//! https://developers.openai.com/api/docs/models/gpt-6.1-sol
//! https://developers.openai.com/api/docs/models/gpt-6-astra
//! Medium is Bridge's configured starting value for both models.
//! A future hosted catalog can supply the same typed ReasoningConfig.
use bridge_core::*;
pub fn usd(decimal: &str) -> Money {
    Money {
        decimal: decimal.into(),
        currency: "USD".into(),
        scale: 6,
        rounding: Rounding::HalfEven,
    }
}
pub fn developer_rates(model: &ModelId) -> Rates {
    let (input, output, cache) = match model {
        ModelId::Sol => ("0.30", "1.50", "0.015"),
        ModelId::Astra => ("1.50", "7.50", "0.15"),
        ModelId::DeepseekFlash => ("0.045", "0.18", "0.0009"),
    };
    Rates {
        byok_policy: None,
        input: usd(input),
        output: usd(output),
        cached_input: Some(usd(cache)),
        token_unit: 1_000_000,
        version: "owner-reference-2026-10-11-input-output-savings-85".into(),
        effective_at: "2026-10-11T00:00:00Z".into(),
    }
}
pub fn official_rates(model: &ModelId) -> Rates {
    let (input, output, cache) = match model {
        ModelId::Sol => ("2.00", "10.00", "0.10"),
        ModelId::Astra => ("10.00", "50.00", "1.00"),
        ModelId::DeepseekFlash => ("0.30", "1.20", "0.006"),
    };
    Rates {
        byok_policy: None,
        input: usd(input),
        output: usd(output),
        cached_input: Some(usd(cache)),
        token_unit: 1_000_000,
        version: "frontend-testing-official-2026-10-17".into(),
        effective_at: "2026-10-17T00:00:00Z".into(),
    }
}
pub fn reasoning(model: &ModelId) -> ReasoningConfig {
    model_reasoning_config(model)
}
pub fn entries(development_preview: bool) -> Vec<CatalogEntry> {
    [ModelId::Astra, ModelId::Sol, ModelId::DeepseekFlash]
        .into_iter()
        .flat_map(|model| {
            [Channel::Cheaper, Channel::Balanced, Channel::Reliable]
                .into_iter()
                .map(move |channel| CatalogEntry {
                    provider_id: Some(
                        match model {
                            ModelId::DeepseekFlash => "deepseek",
                            _ => "openai",
                        }
                        .into(),
                    ),
                    provider_name: Some(
                        match model {
                            ModelId::DeepseekFlash => "DeepSeek",
                            _ => "OpenAI",
                        }
                        .into(),
                    ),
                    reasoning: Some(reasoning(&model)),
                    rates: Some(match channel {
                        Channel::Cheaper => developer_rates(&model),
                        Channel::Balanced => {
                            let mut rates = official_rates(&model);
                            for money in [
                                &mut rates.input,
                                rates.cached_input.as_mut().unwrap(),
                                &mut rates.output,
                            ] {
                                let value: f64 = money.decimal.parse().unwrap();
                                money.decimal = format!("{:.6}", value / 2.0);
                            }
                            rates.version = "frontend-testing-balanced-2026-10-17".into();
                            rates
                        }
                        Channel::Reliable => official_rates(&model),
                    }),
                    model: model.clone(),
                    channel,
                    live_available: false,
                    synthetic: development_preview,
                })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::{Counters, estimate};
    #[test]
    fn owner_rates_are_final_and_cached_tokens_are_not_double_charged() {
        let rates = developer_rates(&ModelId::Sol);
        assert_eq!(rates.input.decimal, "0.30");
        let cost = estimate(
            &Counters {
                cache_creation: None,
                cache_creation_5m: None,
                cache_creation_1h: None,
                service_tier: None,
                input: Some(1000),
                cached_input: Some(400),
                output: Some(1000),
                reasoning: Some(0),
            },
            &rates,
        )
        .unwrap();
        assert_eq!(cost.decimal, "0.001686");
        assert!(
            entries(false)
                .iter()
                .filter(|e| e.channel == Channel::Reliable)
                .all(|e| e
                    .rates
                    .as_ref()
                    .is_some_and(|r| r.version.starts_with("frontend-testing-official-"))
                    && !e.live_available)
        );
    }
}
