//! Exact local estimates. Server settlements are never inferred from balances or direct provider counters.
use bridge_core::*;
use rust_decimal::{Decimal, RoundingStrategy, prelude::FromPrimitive};
use std::{
    collections::{HashMap, HashSet},
    str::FromStr,
};
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counters {
    pub cache_creation: Option<u32>,
    pub cache_creation_5m: Option<u32>,
    pub cache_creation_1h: Option<u32>,
    pub service_tier: Option<String>,
    pub input: Option<u32>,
    pub cached_input: Option<u32>,
    pub output: Option<u32>,
    pub reasoning: Option<u32>,
}
#[derive(Debug, Clone, Copy)]
pub struct CounterSemantics {
    pub cached_is_input_subset: bool,
    pub reasoning_is_output_subset: bool,
}
#[derive(Debug, Clone)]
pub struct UsageFrame {
    pub event_id: String,
    pub counters: Counters,
    pub complete: bool,
}
#[derive(Debug, Clone)]
struct RequestUsage {
    context: Context,
    turn: Option<TurnId>,
    rates: Option<Rates>,
    semantics: CounterSemantics,
    events: HashSet<String>,
    counters: Counters,
    reset: bool,
    complete: bool,
}
#[derive(Default)]
pub struct UsageBook {
    requests: HashMap<RequestId, RequestUsage>,
}
impl UsageBook {
    pub fn begin(
        &mut self,
        request: RequestId,
        context: Context,
        turn: Option<TurnId>,
        rates: Option<Rates>,
        semantics: CounterSemantics,
    ) -> Result<(), ErrorCode> {
        if self.requests.len() >= 1024 {
            return Err(ErrorCode::PayloadTooLarge);
        }
        if self.requests.contains_key(&request) {
            return Err(ErrorCode::OperationConflict);
        }
        self.requests.insert(
            request,
            RequestUsage {
                context,
                turn,
                rates,
                semantics,
                events: HashSet::new(),
                counters: Counters::default(),
                reset: false,
                complete: false,
            },
        );
        Ok(())
    }
    pub fn observe(&mut self, request: &RequestId, frame: UsageFrame) -> Result<Usage, ErrorCode> {
        let record = self
            .requests
            .get_mut(request)
            .ok_or(ErrorCode::InvalidRequest)?;
        if frame.event_id.len() > 128 || record.events.len() >= 256 {
            return Err(ErrorCode::PayloadTooLarge);
        }
        if record.events.insert(frame.event_id) {
            let previous = &record.counters;
            let incoming = &frame.counters;
            record.reset |= [
                (previous.input, incoming.input),
                (previous.cached_input, incoming.cached_input),
                (previous.output, incoming.output),
                (previous.reasoning, incoming.reasoning),
            ]
            .iter()
            .any(|(a, b)| matches!((a,b),(Some(a),Some(b)) if b<a));
            record.counters = frame.counters;
            record.complete = frame.complete;
        }
        Ok(project(record))
    }
    pub fn request(&self, request: &RequestId) -> Option<Usage> {
        self.requests.get(request).map(project)
    }
    /// Count each logical request once. Unknown fields propagate, never become zero.
    pub fn aggregate(&self, context: &Context, turn: Option<&TurnId>) -> Usage {
        let values: Vec<Usage> = self
            .requests
            .values()
            .filter(|r| {
                same_thread(&r.context, context)
                    && turn.is_none_or(|turn| r.turn.as_ref() == Some(turn))
            })
            .map(project)
            .collect();
        let sum = |field: fn(&Usage) -> Option<u32>| -> Option<u32> {
            if values.is_empty() {
                return None;
            }
            values
                .iter()
                .try_fold(0u32, |total, value| total.checked_add(field(value)?))
        };
        let cost = aggregate_money(&values);
        Usage {
            byok_details: None,
            input_tokens: sum(|v| v.input_tokens),
            cached_input_tokens: sum(|v| v.cached_input_tokens),
            output_tokens: sum(|v| v.output_tokens),
            reasoning_tokens: sum(|v| v.reasoning_tokens),
            state: if cost.is_some() {
                CostState::Estimated
            } else {
                CostState::Unavailable
            },
            cost,
            authority: Authority::DirectEstimate,
        }
    }
}
fn same_thread(a: &Context, b: &Context) -> bool {
    a.installation_id == b.installation_id && a.host_id == b.host_id && a.thread_id == b.thread_id
}
fn project(record: &RequestUsage) -> Usage {
    let mut counters = record.counters.clone();
    if record.reset {
        counters = Counters::default();
    }
    if !record.semantics.cached_is_input_subset {
        counters.input = counters
            .input
            .and_then(|input| input.checked_add(counters.cached_input.unwrap_or(0)));
    }
    if !record.semantics.reasoning_is_output_subset {
        counters.output = counters
            .output
            .and_then(|output| output.checked_add(counters.reasoning?));
    }
    let invalid_subset = counters
        .cached_input
        .zip(counters.input)
        .is_some_and(|(cached, input)| cached > input)
        || counters
            .reasoning
            .zip(counters.output)
            .is_some_and(|(reasoning, output)| reasoning > output);
    if invalid_subset {
        counters = Counters::default();
    }
    let cost = if record.complete {
        record
            .rates
            .as_ref()
            .and_then(|rates| estimate(&counters, rates))
    } else {
        None
    };
    Usage {
        byok_details: None,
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
    }
}
pub fn estimate(counters: &Counters, rates: &Rates) -> Option<Money> {
    if rates.byok_policy.is_some() {
        return crate::byok_pricing::estimate(counters, rates);
    }
    for money in [&rates.input, &rates.output]
        .into_iter()
        .chain(rates.cached_input.iter())
    {
        if validate_money(money).is_err() || money.currency != rates.input.currency {
            return None;
        }
    }
    if rates.token_unit != 1000 && rates.token_unit != 1_000_000 {
        return None;
    }
    let input = counters.input?;
    let output = counters.output?;
    let cached = match (&rates.cached_input, counters.cached_input) {
        (_, Some(cached)) if cached > input => return None,
        (_, cached) => cached.unwrap_or(0),
    };
    let rate = |value: &Money| Decimal::from_str(&value.decimal).ok();
    let unit = Decimal::from_u32(rates.token_unit)?;
    let ordinary = if rates.cached_input.is_some() {
        input.checked_sub(cached)?
    } else {
        input
    };
    let regular = Decimal::from_u32(ordinary)?.checked_mul(rate(&rates.input)?)?;
    let output_cost = Decimal::from_u32(output)?.checked_mul(rate(&rates.output)?)?;
    let cached_cost = if let Some(cached_rate) = &rates.cached_input {
        Decimal::from_u32(cached)?.checked_mul(rate(cached_rate)?)?
    } else {
        Decimal::ZERO
    };
    let value = regular
        .checked_add(output_cost)?
        .checked_add(cached_cost)?
        .checked_div(unit)?;
    let scale = rates
        .input
        .scale
        .max(rates.output.scale)
        .max(rates.cached_input.as_ref().map_or(0, |r| r.scale))
        .saturating_add(if rates.token_unit == 1000 { 3 } else { 6 })
        .min(12);
    let rounding = match rates.input.rounding {
        Rounding::HalfEven => RoundingStrategy::MidpointNearestEven,
        Rounding::Ceiling => RoundingStrategy::ToPositiveInfinity,
    };
    Some(Money {
        decimal: value
            .round_dp_with_strategy(u32::from(scale), rounding)
            .to_string(),
        currency: rates.input.currency.clone(),
        scale,
        rounding: rates.input.rounding.clone(),
    })
}

/// Reconcile only against the tariff and numeric telemetry saved for that request.
pub fn estimate_recorded(usage: &Usage, rates: &Rates) -> Option<Money> {
    let details = usage.byok_details.as_ref();
    let service_tier = details.and_then(|details| {
        let id = details.pricing_variant.as_ref()?;
        rates
            .byok_policy
            .as_ref()?
            .variants
            .iter()
            .find(|variant| &variant.id == id)
            .map(|variant| variant.service_tier.clone())
    });
    estimate(
        &Counters {
            input: usage.input_tokens,
            output: usage.output_tokens,
            cached_input: usage.cached_input_tokens,
            reasoning: usage.reasoning_tokens,
            cache_creation: details.and_then(|d| d.cache_creation_input_tokens),
            cache_creation_5m: details.and_then(|d| d.cache_creation_5m_input_tokens),
            cache_creation_1h: details.and_then(|d| d.cache_creation_1h_input_tokens),
            service_tier,
        },
        rates,
    )
}
pub fn aggregate_money(values: &[Usage]) -> Option<Money> {
    let first = values.first()?.cost.as_ref()?;
    let mut total = Decimal::ZERO;
    for value in values {
        let money = value.cost.as_ref()?;
        if money.currency != first.currency {
            return None;
        }
        total = total.checked_add(Decimal::from_str(&money.decimal).ok()?)?;
    }
    let scale = values
        .iter()
        .filter_map(|v| v.cost.as_ref())
        .map(|v| v.scale)
        .max()?;
    Some(Money {
        decimal: total.to_string(),
        scale,
        ..first.clone()
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    fn context() -> Context {
        serde_json::from_str::<MutationEnvelope>(include_str!(
            "../../../packages/bridge-contracts/src/request-fixture.json"
        ))
        .unwrap()
        .context
    }
    fn money(value: &str) -> Money {
        Money {
            decimal: value.into(),
            currency: "RUB".into(),
            scale: 6,
            rounding: Rounding::HalfEven,
        }
    }
    fn rates() -> Rates {
        Rates {
            byok_policy: None,
            input: money("1.000000"),
            cached_input: Some(money("0.500000")),
            output: money("2.000000"),
            token_unit: 1000,
            version: "synthetic-v1".into(),
            effective_at: "2026-10-10T00:00:00Z".into(),
        }
    }
    #[test]
    fn exact_subset_estimate_avoids_double_count() {
        let counters = Counters {
            cache_creation: None,
            cache_creation_5m: None,
            cache_creation_1h: None,
            service_tier: None,
            input: Some(1000),
            cached_input: Some(400),
            output: Some(1000),
            reasoning: Some(600),
        };
        assert_eq!(estimate(&counters, &rates()).unwrap().decimal, "2.800000");
        assert_eq!(
            estimate(
                &Counters {
                    cached_input: None,
                    ..counters
                },
                &rates()
            )
            .unwrap()
            .decimal,
            "3.000000"
        );
    }
    #[test]
    fn cache_exclusive_usage_without_cache_telemetry_keeps_reported_input_output() {
        let mut book = UsageBook::default();
        let request = RequestId("optional-cache".into());
        book.begin(
            request.clone(),
            context(),
            None,
            Some(rates()),
            CounterSemantics {
                cached_is_input_subset: false,
                reasoning_is_output_subset: true,
            },
        )
        .unwrap();
        let usage = book
            .observe(
                &request,
                UsageFrame {
                    event_id: "completed".into(),
                    counters: Counters {
                        input: Some(1000),
                        output: Some(1000),
                        ..Default::default()
                    },
                    complete: true,
                },
            )
            .unwrap();
        assert_eq!(usage.input_tokens, Some(1000));
        assert_eq!(usage.output_tokens, Some(1000));
        assert_eq!(usage.cached_input_tokens, None);
        assert_eq!(usage.cost.unwrap().decimal, "3.000000");
    }
    #[test]
    fn cumulative_duplicates_reset_and_missing_remain_unknown() {
        let mut book = UsageBook::default();
        let request = RequestId("request".into());
        book.begin(
            request.clone(),
            context(),
            Some(TurnId("turn".into())),
            Some(rates()),
            CounterSemantics {
                cached_is_input_subset: true,
                reasoning_is_output_subset: true,
            },
        )
        .unwrap();
        let frame = UsageFrame {
            event_id: "event".into(),
            counters: Counters {
                cache_creation: None,
                cache_creation_5m: None,
                cache_creation_1h: None,
                service_tier: None,
                input: Some(1000),
                cached_input: Some(0),
                output: Some(500),
                reasoning: Some(100),
            },
            complete: true,
        };
        let first = book.observe(&request, frame.clone()).unwrap();
        assert_eq!(book.observe(&request, frame).unwrap(), first);
        assert_eq!(book.aggregate(&context(), None).cost, first.cost);
        let reset = book
            .observe(
                &request,
                UsageFrame {
                    event_id: "reset".into(),
                    counters: Counters {
                        cache_creation: None,
                        cache_creation_5m: None,
                        cache_creation_1h: None,
                        service_tier: None,
                        input: Some(1),
                        ..Counters::default()
                    },
                    complete: true,
                },
            )
            .unwrap();
        assert_eq!(reset.input_tokens, None);
        assert_eq!(reset.cost, None);
        assert_eq!(reset.authority, Authority::DirectEstimate);
    }
    #[test]
    fn reasoning_added_only_when_declared_separate() {
        let mut book = UsageBook::default();
        let id = RequestId("request".into());
        book.begin(
            id.clone(),
            context(),
            None,
            None,
            CounterSemantics {
                cached_is_input_subset: true,
                reasoning_is_output_subset: false,
            },
        )
        .unwrap();
        let usage = book
            .observe(
                &id,
                UsageFrame {
                    event_id: "event".into(),
                    counters: Counters {
                        cache_creation: None,
                        cache_creation_5m: None,
                        cache_creation_1h: None,
                        service_tier: None,
                        input: Some(10),
                        cached_input: Some(0),
                        output: Some(10),
                        reasoning: Some(5),
                    },
                    complete: true,
                },
            )
            .unwrap();
        assert_eq!(usage.output_tokens, Some(15));
        assert_eq!(usage.cost, None);
    }
    #[test]
    fn token_fraction_precision_and_decimal_overflow_are_explicit() {
        let mut rates = rates();
        rates.token_unit = 1_000_000;
        rates.input = money("0.000001");
        let counters = Counters {
            cache_creation: None,
            cache_creation_5m: None,
            cache_creation_1h: None,
            service_tier: None,
            input: Some(1),
            cached_input: Some(0),
            output: Some(0),
            reasoning: Some(0),
        };
        assert_eq!(
            estimate(&counters, &rates).unwrap().decimal,
            "0.000000000001"
        );
        rates.input = money("99999999999999999999999999");
        assert!(
            estimate(
                &Counters {
                    cache_creation: None,
                    cache_creation_5m: None,
                    cache_creation_1h: None,
                    service_tier: None,
                    input: Some(u32::MAX),
                    ..counters
                },
                &rates
            )
            .is_none()
        );
    }
}
