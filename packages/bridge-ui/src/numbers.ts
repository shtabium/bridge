import { currentLocale } from "../../bridge-i18n/src/index.js";
import {
  t,
  bindText,
  withText,
  bindAttribute,
  bindProperty,
  bindMarkup,
} from "../../bridge-i18n/src/index.js";
/** Display-only currency precision: cents normally; two significant digits below one. */
export function formatMoneyAmount(value: number, compact = false): string {
  if (!Number.isFinite(value)) return t("message.unavailable");
  if (compact && Math.abs(value) >= 1000)
    return new Intl.NumberFormat(currentLocale(), {
      notation: "compact",
      maximumFractionDigits: 2,
    }).format(value);
  const absolute = Math.abs(value);
  const digits =
    absolute > 0 && absolute < 1
      ? Math.min(100, Math.max(2, 1 - Math.floor(Math.log10(absolute))))
      : 2;
  return value.toLocaleString(currentLocale(), {
    maximumFractionDigits: digits,
  });
}

/** Shared token/money magnitude formatting, including carries at unit boundaries. */
export function compactNumber(value: number, spacing = ""): string {
  if (!Number.isFinite(value)) return t("message.unavailable");
  // Intl owns suffixes and grouping (including Chinese 万/亿).
  return new Intl.NumberFormat(currentLocale(), {
    notation: "compact",
    maximumFractionDigits: 1,
  }).format(value);
}
export const numberStyles = `
.animated-number{position:relative;display:inline-block;font-variant-numeric:tabular-nums;white-space:nowrap;isolation:isolate}.animated-number>span{display:inline-block;will-change:transform,opacity}.animated-number.is-changing::before{content:attr(data-previous-number);position:absolute;inset:0 auto auto 0;white-space:nowrap;pointer-events:none;animation:number-leave 440ms cubic-bezier(.22,1,.36,1) both}.animated-number.is-changing>span{animation:number-enter 440ms cubic-bezier(.22,1,.36,1) both}@keyframes number-enter{from{opacity:0;transform:translateY(36%) scale(.97);filter:blur(2px)}to{opacity:1;transform:translateY(0) scale(1);filter:blur(0)}}@keyframes number-leave{from{opacity:1;transform:translateY(0);filter:blur(0)}to{opacity:0;transform:translateY(-36%) scale(.97);filter:blur(2px)}}@media(prefers-reduced-motion:reduce){.animated-number.is-changing::before{display:none}.animated-number.is-changing>span{animation:none}}
`;
const cleanups = new WeakMap<HTMLElement, ReturnType<typeof setTimeout>>();
export function animateNumber(node: HTMLElement, text: string): void {
  if (node.dataset.numberValue === text) return;
  const previous = node.dataset.numberValue;
  const cleanup = cleanups.get(node);
  if (cleanup) clearTimeout(cleanup);
  node.classList.add("animated-number");
  node.classList.remove("is-changing");
  node.dataset.numberValue = text;
  const next = node.ownerDocument.createElement("span");
  bindText(next, () => text);
  node.replaceChildren(next);
  if (
    previous === undefined ||
    node.ownerDocument.defaultView?.matchMedia?.(
      "(prefers-reduced-motion: reduce)",
    ).matches
  )
    return;
  node.dataset.previousNumber = previous;
  // Restart only when the value changed, including when a unit rolls over.
  void node.offsetWidth;
  node.classList.add("is-changing");
  cleanups.set(
    node,
    setTimeout(() => {
      node.classList.remove("is-changing");
      delete node.dataset.previousNumber;
      cleanups.delete(node);
    }, 460),
  );
}
