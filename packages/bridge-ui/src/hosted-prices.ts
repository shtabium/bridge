import type { HostedModel, Rates } from "../../bridge-contracts/src/index.js";

export type HostedPriceTier = {
  rates: Rates;
  label: string | null;
  context: { minimum: number; maximum: number | null } | null;
};
export type HostedDisplayRates = Rates & {
  maximum?: Rates;
  tiers?: HostedPriceTier[];
};
type Components = Record<string, number>;
type ParsedTier = {
  components: Components;
  label: string | null;
  conditions: { expression: string; matches: boolean }[];
};
function contextRange(
  conditions: ParsedTier["conditions"],
): HostedPriceTier["context"] {
  if (!conditions.length) return null;
  let minimum = 0,
    maximum = Infinity;
  for (const condition of conditions) {
    const match = /^\s*len\s*(<=|>=|<|>|==)\s*(\d+)\s*$/.exec(
      condition.expression,
    );
    if (!match || !Number.isSafeInteger(Number(match[2]))) return null;
    const n = Number(match[2]);
    let op = match[1];
    if (!condition.matches)
      op = { "<=": ">", "<": ">=", ">=": "<", ">": "<=", "==": "!=" }[op]!;
    if (op === "!=") return null;
    if (op === "<") maximum = Math.min(maximum, n - 1);
    if (op === "<=") maximum = Math.min(maximum, n);
    if (op === ">") minimum = Math.max(minimum, n + 1);
    if (op === ">=") minimum = Math.max(minimum, n);
    if (op === "==") {
      minimum = Math.max(minimum, n);
      maximum = Math.min(maximum, n);
    }
  }
  return minimum <= maximum
    ? { minimum, maximum: maximum === Infinity ? null : maximum }
    : null;
}

// Read a bounded pricing description, never execute server-supplied expressions.
// Unsupported syntax stays unknown instead of silently using bundled prices.
function tokenTiers(expression: string): ParsedTier[] | null {
  if (expression.length > 16000) return null;
  const parse = (source: string, depth: number): ParsedTier[] | null => {
    if (depth > 32) return null;
    let text = source.trim();
    // Match punctuation outside strings/parentheses, including nested ternaries.
    const positions = (s: string) => {
      const found: { index: number; char: string }[] = [];
      let level = 0,
        quoted = false,
        escape = false;
      for (let i = 0; i < s.length; i++) {
        const char = s[i];
        if (quoted) {
          if (escape) escape = false;
          else if (char === "\\") escape = true;
          else if (char === '"') quoted = false;
          continue;
        }
        if (char === '"') quoted = true;
        else if (char === "(") level++;
        else if (char === ")") {
          level--;
          if (level < 0) return null;
        } else if (level === 0 && "?:,".includes(char))
          found.push({ index: i, char });
        if (level === 0 && char === ")" && i < s.length - 1)
          found.push({ index: i, char });
      }
      return level === 0 && !quoted ? found : null;
    };
    while (text.startsWith("(") && text.endsWith(")")) {
      const p = positions(text);
      if (!p || p.some((x) => x.char === ")")) break;
      text = text.slice(1, -1).trim();
    }
    const p = positions(text);
    if (!p) return null;
    const question = p.findIndex((x) => x.char === "?");
    if (question >= 0) {
      let nested = 0;
      const q = p[question].index;
      for (const part of p.slice(question + 1)) {
        if (part.char === "?") nested++;
        if (part.char !== ":") continue;
        if (nested-- > 0) continue;
        if (!text.slice(0, q).trim()) return null;
        const yes = parse(text.slice(q + 1, part.index), depth + 1);
        const no = parse(text.slice(part.index + 1), depth + 1);
        const expression = text.slice(0, q).trim();
        return yes && no
          ? [
              ...yes.map((t) => ({
                ...t,
                conditions: [{ expression, matches: true }, ...t.conditions],
              })),
              ...no.map((t) => ({
                ...t,
                conditions: [{ expression, matches: false }, ...t.conditions],
              })),
            ]
          : null;
      }
      return null;
    }
    let label: string | null = null;
    if (text.startsWith("tier(") && text.endsWith(")")) {
      const args = text.slice(5, -1);
      const commas = positions(args)?.filter((x) => x.char === ",");
      if (!commas || commas.length !== 1) return null;
      try {
        if (
          typeof (label = JSON.parse(args.slice(0, commas[0].index))) !==
          "string"
        )
          return null;
      } catch {
        return null;
      }
      text = args.slice(commas[0].index + 1).trim();
    }
    const components: Components = {};
    const number = "(?:\\d+(?:\\.\\d*)?|\\.\\d+)(?:[eE][+-]?\\d+)?";
    const term = new RegExp(
      "^\\s*(p|c|cr|cc|cc1h|cc12h|ai|ao|img|img_cr|img_c)\\s*\\*\\s*(" +
        number +
        ")\\s*",
    );
    let remaining = text;
    while (remaining) {
      const match = term.exec(remaining);
      if (!match) return null;
      const value = Number(match[2]);
      if (!Number.isFinite(value) || value < 0) return null;
      components[match[1]] = (components[match[1]] ?? 0) + value;
      remaining = remaining.slice(match[0].length);
      if (!remaining) break;
      if (!remaining.startsWith("+")) return null;
      remaining = remaining.slice(1).trim();
      if (!remaining) return null;
    }
    return "p" in components || "c" in components
      ? [{ components, label, conditions: [] }]
      : null;
  };
  return parse(expression.replace(/^v1:/, ""), 0);
}

export function hostedDisplayRates(
  model: HostedModel,
  version: string,
  observedAt: string,
): HostedDisplayRates | null {
  const price = model.price;
  const multiplier = Number(price.groupMultiplier);
  if (!Number.isFinite(multiplier) || multiplier < 0) return null;
  const money = (value: number): Rates["input"] => ({
    decimal: String(value),
    currency: "USD",
    scale: 18,
    rounding: "half_even",
  });
  const rates = (
    input: number,
    output: number,
    cache: number | null,
  ): Rates => ({
    input: money(input),
    output: money(output),
    cached_input: cache === null ? null : money(cache),
    token_unit: 1000000,
    version,
    effective_at: observedAt,
  });
  if (price.state === "known" && price.unit === "per_million_tokens") {
    const component = (key: string) =>
      price.baseComponents?.[key] !== undefined
        ? Number(price.baseComponents[key]) * multiplier
        : price.components[key] !== undefined
          ? Number(price.components[key])
          : null;
    const input = component("input"),
      output = component("output");
    const cache =
      component("cachedInput") ??
      component("cached_input") ??
      component("cache_read");
    if (
      input === null ||
      output === null ||
      [input, output, ...(cache === null ? [] : [cache])].some(
        (x) => !Number.isFinite(x) || x < 0,
      )
    )
      return null;
    return rates(input, output, cache);
  }
  if (
    price.state !== "conditional" ||
    price.unit !== "expression" ||
    price.expressionSemantics !== "newapi_token_expression_v1" ||
    !price.expression
  )
    return null;
  const tiers = tokenTiers(price.expression);
  if (!tiers?.length) return null;
  const values = tiers.map(({ components: t }) => [
    (t.p ?? 0) * multiplier,
    (t.c ?? 0) * multiplier,
    (t.cr ?? 0) * multiplier,
  ]);
  if (values.flat().some((x) => !Number.isFinite(x) || x < 0)) return null;
  const min = [0, 1, 2].map((i) => Math.min(...values.map((v) => v[i])));
  const max = [0, 1, 2].map((i) => Math.max(...values.map((v) => v[i])));
  const result: HostedDisplayRates = rates(min[0], min[1], min[2]);
  if (tiers.length > 1)
    result.tiers = tiers.map((tier, i) => ({
      rates: rates(values[i][0], values[i][1], values[i][2]),
      label: tier.label,
      context: contextRange(tier.conditions),
    }));
  if (min.some((v, i) => v !== max[i]))
    result.maximum = rates(max[0], max[1], max[2]);
  return result;
}
