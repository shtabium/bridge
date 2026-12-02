import type {
  ByokPriceVariant,
  Money,
  Rates,
} from "../../bridge-contracts/src/index.js";

export const tariffMoneyKeys = [
  "input",
  "output",
  "cache_read",
  "cache_write",
  "cache_write_5m",
  "cache_write_1h",
  "cache_write_30m",
  "cache_write_12h",
  "cache_storage_per_million_hour",
] as const;

export function scaledPrice(value: Money, coefficient: number): Money {
  return {
    ...value,
    decimal: (Number(value.decimal) * coefficient)
      .toFixed(12)
      .replace(/0+$/, "")
      .replace(/\.$/, ""),
    scale: 12,
  };
}

export function officialVariant(rates: Rates, rule: ByokPriceVariant) {
  return rates.byok_policy?.variants.find(
    (reference) =>
      reference.id === rule.id &&
      reference.service_tier === rule.service_tier &&
      reference.min_input_tokens === rule.min_input_tokens &&
      reference.max_input_tokens === rule.max_input_tokens &&
      reference.schedule === rule.schedule &&
      reference.starts_at === rule.starts_at &&
      reference.ends_at === rule.ends_at,
  );
}

/** A discount is common only when every configured tariff component agrees. */
export function commonPriceCoefficient(
  current: Rates,
  official: Rates,
): number | null {
  const pairs: [Money | null | undefined, Money | null | undefined][] = [
    [current.input, official.input],
    [current.output, official.output],
    [current.cached_input, official.cached_input],
  ];
  if (!!current.byok_policy !== !!official.byok_policy) return null;
  if (current.byok_policy) {
    if (
      current.byok_policy.variants.length !==
      official.byok_policy!.variants.length
    )
      return null;
    for (const rule of current.byok_policy.variants) {
      const reference = officialVariant(official, rule);
      if (!reference) return null;
      for (const key of tariffMoneyKeys)
        pairs.push([rule[key], reference[key]]);
    }
  }
  let coefficient: number | null = null;
  for (const [value, reference] of pairs) {
    if (!value && !reference) continue;
    if (!value || !reference || value.currency !== reference.currency)
      return null;
    const a = Number(value.decimal),
      b = Number(reference.decimal);
    if (!Number.isFinite(a) || !Number.isFinite(b) || a < 0 || b < 0)
      return null;
    if (b === 0) {
      if (a !== 0) return null;
      continue;
    }
    const ratio = a / b;
    if (coefficient == null) coefficient = ratio;
    if (Math.abs(a - b * coefficient) > Math.max(1e-12, Math.abs(a) * 1e-9))
      return null;
  }
  return coefficient != null && coefficient >= 0.0001 && coefficient <= 10
    ? coefficient
    : null;
}
