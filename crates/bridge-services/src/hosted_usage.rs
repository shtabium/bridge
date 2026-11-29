//! Display estimates from the admission's catalog, never wallet debits or receipts.
use crate::usage::Counters;
use bridge_core::{Money, Rounding, hosted::HostedPrice};
use rust_decimal::{Decimal, RoundingStrategy};
use std::{collections::BTreeMap, str::FromStr};

/// Deliberately bounded pricing grammar. Unknown terms/conditions need a receipt.
fn expression(source: &str, input: u32, depth: u8) -> Option<BTreeMap<String, Decimal>> {
    if depth > 32 || source.len() > 16000 {
        return None;
    }
    let mut text = source.trim();
    // Find punctuation outside parentheses and JSON strings.
    let positions = |value: &str| -> Option<Vec<(usize, char)>> {
        let (mut level, mut quoted, mut escaped) = (0i32, false, false);
        let mut output = Vec::new();
        for (i, ch) in value.char_indices() {
            if quoted {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    quoted = false;
                }
            } else {
                match ch {
                    '"' => quoted = true,
                    '(' => level += 1,
                    ')' => {
                        level -= 1;
                        if level < 0 {
                            return None;
                        }
                        if level == 0 {
                            output.push((i, ch));
                        }
                    }
                    '?' | ':' | ',' if level == 0 => output.push((i, ch)),
                    _ => {}
                }
            }
        }
        (level == 0 && !quoted).then_some(output)
    };
    while text.starts_with('(')
        && text.ends_with(')')
        && positions(text)?
            .iter()
            .all(|(i, ch)| *ch != ')' || *i == text.len() - 1)
    {
        text = text[1..text.len() - 1].trim();
    }
    let punctuation = positions(text)?;
    if let Some((q, _)) = punctuation.iter().find(|(_, ch)| *ch == '?') {
        let mut nested = 0;
        let colon = punctuation
            .iter()
            .filter(|(i, _)| i > q)
            .find_map(|(i, ch)| {
                if *ch == '?' {
                    nested += 1;
                }
                if *ch == ':' {
                    if nested == 0 {
                        return Some(*i);
                    }
                    nested -= 1;
                }
                None
            })?;
        let condition = text[..*q].trim().strip_prefix("len")?.trim();
        let (op, bound) = ["<=", ">=", "==", "<", ">"].into_iter().find_map(|op| {
            condition
                .strip_prefix(op)
                .map(|n| (op, n.trim().parse::<u32>()))
        })?;
        let bound = bound.ok()?;
        let yes = match op {
            "<=" => input <= bound,
            ">=" => input >= bound,
            "==" => input == bound,
            "<" => input < bound,
            _ => input > bound,
        };
        // NewAPI excludes cache subcategories referenced anywhere in the
        // expression, including an inactive branch. Preserve those zero rates.
        let left = expression(&text[*q + 1..colon], input, depth + 1)?;
        let right = expression(&text[colon + 1..], input, depth + 1)?;
        let (mut chosen, other) = if yes { (left, right) } else { (right, left) };
        for name in other.into_keys() {
            chosen.entry(name).or_insert(Decimal::ZERO);
        }
        return Some(chosen);
    }
    if let Some(args) = text.strip_prefix("tier(").and_then(|s| s.strip_suffix(')')) {
        let commas = positions(args)?
            .into_iter()
            .filter(|(_, ch)| *ch == ',')
            .collect::<Vec<_>>();
        if commas.len() != 1 {
            return None;
        }
        serde_json::from_str::<String>(&args[..commas[0].0]).ok()?;
        return expression(&args[commas[0].0 + 1..], input, depth + 1);
    }
    let mut components = BTreeMap::new();
    for term in text.split('+') {
        let (name, number) = term.split_once('*')?;
        let name = name.trim();
        if !matches!(name, "p" | "c" | "cr" | "cc" | "cc1h") {
            return None;
        }
        let rate = Decimal::from_str(number.trim()).ok()?;
        if rate.is_sign_negative() {
            return None;
        }
        let value = components.entry(name.to_owned()).or_insert(Decimal::ZERO);
        *value = value.checked_add(rate)?;
    }
    (!components.is_empty()).then_some(components)
}

pub fn estimate_price(counters: &Counters, price: &HostedPrice) -> Option<Money> {
    let input = counters.input?;
    counters.output?;
    if price.currency != "USD"
        || !price.limitations.is_empty()
        || price
            .request_multipliers
            .as_ref()
            .is_some_and(|v| !v.is_empty())
    {
        return None;
    }
    let multiplier = Decimal::from_str(&price.group_multiplier).ok()?;
    if multiplier.is_sign_negative() {
        return None;
    }
    let components = if price.state == "known" && price.unit == "per_million_tokens" {
        let component = |names: &[&str]| -> Option<Decimal> {
            for name in names {
                if let Some(v) = price.base_components.as_ref().and_then(|b| b.get(*name)) {
                    return Decimal::from_str(v).ok()?.checked_mul(multiplier);
                }
                if let Some(v) = price.components.get(*name) {
                    return Decimal::from_str(v).ok();
                }
            }
            None
        };
        BTreeMap::from([
            ("p".into(), component(&["input"])?),
            ("c".into(), component(&["output"])?),
        ])
        .into_iter()
        .chain(component(&["cachedInput", "cached_input", "cache_read"]).map(|v| ("cr".into(), v)))
        .chain(component(&["cacheWrite"]).map(|v| ("cc".into(), v)))
        .chain(component(&["cacheWrite1h"]).map(|v| ("cc1h".into(), v)))
        .collect()
    } else if price.state == "conditional"
        && price.unit == "expression"
        && price.expression_semantics.as_deref() == Some("newapi_token_expression_v1")
    {
        expression(
            price
                .expression
                .as_deref()?
                .strip_prefix("v1:")
                .unwrap_or(price.expression.as_deref()?),
            input,
            0,
        )?
        .into_iter()
        .map(|(k, v)| Some((k, v.checked_mul(multiplier)?)))
        .collect::<Option<BTreeMap<_, _>>>()?
    } else {
        return None;
    };
    // Match NewAPI's input-subcategory exclusion. Missing optional cache
    // counters use ordinary pricing for this estimate, never a receipt.
    let read = counters.cached_input.unwrap_or(0);
    let hour = counters.cache_creation_1h.unwrap_or(0);
    let split = counters.cache_creation_5m.unwrap_or(0).checked_add(hour)?;
    let writes = counters.cache_creation.unwrap_or(split);
    if split > writes || read.checked_add(writes)? > input {
        return None;
    }
    // Provider-specific TTL normalization is not inferred from an absent rate.
    if hour > 0 && !components.contains_key("cc1h") {
        return None;
    }
    let mut ordinary = input;
    if components.contains_key("cr") {
        ordinary = ordinary.checked_sub(read)?;
    }
    if components.contains_key("cc") {
        ordinary = ordinary.checked_sub(writes.checked_sub(hour)?)?;
    }
    if components.contains_key("cc1h") {
        ordinary = ordinary.checked_sub(hour)?;
    }
    let counts = [
        ("p", ordinary),
        ("c", counters.output?),
        ("cr", read),
        ("cc", writes.checked_sub(hour)?),
        ("cc1h", hour),
    ];
    let mut total = Decimal::ZERO;
    for (name, count) in counts {
        if let Some(rate) = components.get(name) {
            if rate.is_sign_negative() {
                return None;
            }
            total = total.checked_add(rate.checked_mul(Decimal::from(count))?)?;
        }
    }
    // A configured server-tool schedule is not evidence of a tool call. This
    // token estimate stays approximate until the owned final receipt arrives.
    let total = total
        .checked_div(Decimal::from(1_000_000))?
        .round_dp_with_strategy(12, RoundingStrategy::MidpointNearestEven)
        .normalize();
    Some(Money {
        decimal: total.to_string(),
        currency: "USD".into(),
        scale: total.scale() as u8,
        rounding: Rounding::HalfEven,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hosted_estimate_uses_full_input_for_tiers_and_counts_cached_subset_once() {
        let price: HostedPrice = serde_json::from_value(serde_json::json!({"state":"conditional","unit":"expression","currency":"USD","billingModel":"token","groupMultiplier":"0.15","components":{},"conditions":[],"limitations":[],"expressionSemantics":"newapi_token_expression_v1","expression":"v1:len <= 100 ? tier(\"short\",p*2+c*10+cr*0.1) : tier(\"long\",p*4+c*15+cr*0.2)"})).unwrap();
        let mut price = price;
        price.expression = Some("len <= 100 ? tier(\"short\",p*2+c*10+cr*0.1+cc*2.5) : tier(\"long\",p*4+c*15+cr*0.2+cc*5)".into());
        price.tool_charges = Some(BTreeMap::from([("web_search".into(), "1.5".into())]));
        let counters = Counters {
            input: Some(101),
            cached_input: Some(100),
            output: Some(2),
            ..Default::default()
        };
        assert_eq!(
            estimate_price(&counters, &price).unwrap().decimal,
            "0.0000081"
        );
        let mut cache_write = counters.clone();
        cache_write.input = Some(121);
        cache_write.cache_creation = Some(20);
        assert_eq!(
            estimate_price(&cache_write, &price).unwrap().decimal,
            "0.0000231"
        );
        let mut unknown = price.clone();
        unknown.expression = Some("v1:header(\"x\") * p".into());
        assert!(estimate_price(&counters, &unknown).is_none());
        assert!(estimate_price(&Counters::default(), &price).is_none());
        // NewAPI detects cache variables across both branches.
        let mut branch = price.clone();
        branch.expression = Some("len <= 200 ? p*2+c*10 : p*4+c*15+cr*0.2".into());
        assert_eq!(
            estimate_price(&counters, &branch).unwrap().decimal,
            "0.0000033"
        );
        let mut invalid = counters.clone();
        invalid.cached_input = Some(102);
        assert!(estimate_price(&invalid, &price).is_none());
    }
}
