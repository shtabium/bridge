import { t, bindText, currentLocale } from "../../bridge-i18n/src/index.js";
import type { Rates } from "../../bridge-contracts/src/index.js";
import type { HostedDisplayRates } from "./hosted-prices.js";

export function priceTooltip(
  document: Document,
  rates: HostedDisplayRates,
  unit: number,
  format: (value: Rates["input"]) => string,
): HTMLElement {
  const element = (tag: string, className: string, text?: () => string) => {
    const node = document.createElement(tag);
    node.className = className;
    if (text) bindText(node, text);
    return node;
  };
  const card = element("div", "price-tooltip");
  const header = element("div", "price-tooltip-header");
  header.append(
    element("strong", "", () => t("pricing.title")),
    element("small", "price-tooltip-unit", () =>
      t("pricing.unit", { unit: unit === 1000 ? "1K" : "1M" }),
    ),
  );
  const contextOnly = !!rates.tiers?.every((tier) => tier.context);
  card.append(
    header,
    element("p", "price-tooltip-intro", () =>
      t(contextOnly ? "pricing.contextNote" : "pricing.otherNote"),
    ),
  );
  const table = element("div", "price-tooltip-tiers");
  const number = (v: number) => v.toLocaleString(currentLocale());
  for (const [index, tier] of (rates.tiers ?? []).entries()) {
    const section = element("section", "price-tooltip-tier");
    const heading = element("div", "price-tooltip-tier-heading");
    heading.append(
      element("span", "price-tooltip-index", () => String(index + 1)),
      element("strong", "", () => {
        const range = tier.context;
        if (!range) return t("pricing.tier", { index: index + 1 });
        if (range.maximum === null)
          return t("pricing.from", { minimum: number(range.minimum) });
        if (range.minimum === 0)
          return t("pricing.through", { maximum: number(range.maximum) });
        return t("pricing.range", {
          minimum: number(range.minimum),
          maximum: number(range.maximum),
        });
      }),
    );
    section.append(heading);
    const prices = element("dl", "price-tooltip-rates");
    for (const [label, value] of [
      ["message.input", tier.rates.input],
      ["message.output", tier.rates.output],
      ["message.cache", tier.rates.cached_input],
    ] as const) {
      const cell = element("div", "");
      cell.append(
        element("dt", "", () => t(label)),
        element("dd", "", () => (value ? format(value) : "—")),
      );
      prices.append(cell);
    }
    section.append(prices);
    table.append(section);
  }
  card.append(
    table,
    element("p", "price-tooltip-footer", () => t("pricing.additional")),
  );
  return card;
}
