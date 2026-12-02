import { bindAttribute, bindText, t } from "../../bridge-i18n/src/index.js";
import type { ReasoningEffort } from "../../bridge-contracts/src/index.js";

// Hosted descriptors may declare minimal even though native Codex's enum
// does not. Hosted mutations use descriptor IDs and string values.
export const effortLabels: Record<ReasoningEffort, string> & {
  minimal: string;
} = {
  get minimal() {
    return t("message.minimal");
  },
  get none() {
    return t("message.off");
  },
  get low() {
    return t("message.low");
  },
  get medium() {
    return t("message.medium");
  },
  get high() {
    return t("message.high");
  },
  get xhigh() {
    return t("message.extra.high");
  },
  get max() {
    return t("message.max");
  },
};

export function createThinkingSelector(
  document: Document,
  levels: readonly ReasoningEffort[],
  label: () => string,
  preview: (effort: ReasoningEffort) => void,
  commit: (effort: ReasoningEffort) => void,
) {
  const node = document.createElement("div");
  node.className = "thinking-selector";
  const labels = document.createElement("span");
  labels.className = "thinking-labels";
  labels.setAttribute("aria-hidden", "true");
  const rail = document.createElement("div");
  rail.className = "thinking-rail";
  const fill = document.createElement("span");
  fill.className = "thinking-fill";
  const stops = document.createElement("span");
  stops.className = "thinking-stops";
  const entries = levels.map((level, index) => {
    const copy = document.createElement("span");
    copy.dataset.effort = level;
    bindText(copy, () => effortLabels[level]);
    const dot = document.createElement("span");
    dot.className = "thinking-dot";
    dot.style.left = `${levels.length > 1 ? (index / (levels.length - 1)) * 100 : 0}%`;
    dot.dataset.effort = level;
    labels.append(copy);
    stops.append(dot);
    return { copy, dot };
  });
  // Reserve the same label width for every model in the current language.
  // These invisible cells participate in layout but never become slider stops.
  for (const level of Object.keys(
    effortLabels,
  ) as (keyof typeof effortLabels)[]) {
    if (levels.some((supported) => supported === level)) continue;
    const sizer = document.createElement("span");
    sizer.style.visibility = "hidden";
    bindText(sizer, () => effortLabels[level]);
    labels.append(sizer);
  }
  const thumb = document.createElement("span");
  thumb.className = "thinking-thumb";
  stops.append(thumb);
  const input = document.createElement("input");
  input.type = "range";
  input.min = "0";
  input.max = String(Math.max(0, levels.length - 1));
  input.step = "1";
  bindAttribute(input, "aria-label", label);
  const set = (effort: ReasoningEffort) => {
    const index = Math.max(0, levels.indexOf(effort));
    const fraction = levels.length > 1 ? index / (levels.length - 1) : 0;
    node.style.setProperty("--thinking-position", String(fraction));
    node.style.setProperty("--thinking-percent", `${fraction * 100}%`);
    node.style.setProperty(
      "--thinking-fill-width",
      `calc(${fraction * 100}% + ${12 - 24 * fraction}px)`,
    );
    node.classList.toggle("is-low", index === 0);
    entries.forEach(({ copy, dot }, i) => {
      copy.classList.toggle("is-selected", i === index);
      dot.classList.toggle("is-active", i <= index);
    });
    input.value = String(index);
    bindAttribute(input, "aria-valuetext", () => effortLabels[levels[index]]);
  };
  input.oninput = () => {
    const effort = levels[Number(input.value)];
    if (effort) {
      set(effort);
      preview(effort);
    }
  };
  input.onchange = () => {
    const effort = levels[Number(input.value)];
    if (effort) commit(effort);
  };
  const disable = (disabled: boolean) => {
    input.disabled = disabled || levels.length < 2;
    node.classList.toggle("is-disabled", input.disabled);
  };
  rail.append(fill, stops, input);
  node.append(labels, rail);
  disable(false);
  return { node, set, disable };
}
