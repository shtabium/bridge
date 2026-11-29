import type {
  HostedModel,
  HostedRoute,
} from "../../bridge-contracts/src/index.js";

export const firstHostedModel = "gpt-6.2-sol";
export const firstHostedRoute = "group:R1BUIMK3IENvZGV4"; // GPT · Codex

// Families within one provider are not comparable by version number alone.
// These preferences only order models the account's catalog actually offers.
const preferredModels: Record<string, readonly string[]> = {
  openai: [
    firstHostedModel,
    "gpt-6-astra",
    "gpt-6.1-sol",
    "gpt-6.1-terra",
    "gpt-6-sol",
  ],
  anthropic: [
    "claude-fable-5-2",
    "claude-fable-5-1",
    "claude-fable-5",
    "claude-opus-5-5",
    "claude-opus-5",
  ],
  "google-gemini": [
    "gemini-4-carbon",
    "gemini-4-argon",
    "gemini-3.8-flash",
    "gemini-3.1-pro-preview",
  ],
  deepseek: ["deepseek-v4-pro", "deepseek-v4.1-flash", "deepseek-v4-flash"],
  kimi: [
    "kimi-k3.1-pro",
    "kimi-k3.1-pro-highspeed",
    "kimi-k3",
    "kimi-k2.7-code",
  ],
  xai: ["grok-4.7", "grok-4.6", "grok-4.5", "grok-4.3"],
};
const modelOrder = new Intl.Collator("en", { numeric: true });

export function defaultHostedModel(
  provider: string,
  models: ReadonlyMap<string, HostedModel>,
) {
  return (
    preferredModels[provider]?.find((id) => models.has(id)) ??
    [...models.keys()].sort((a, b) => modelOrder.compare(b, a))[0]
  );
}

export function hostedRouteMultiplier(
  route: HostedRoute,
  modelId: string | undefined,
) {
  const price = route.models.find(
    (model) =>
      model.id === modelId && model.protocols.includes("openai-response"),
  )?.price;
  if (!price || price.state === "unknown" || !price.groupMultiplier.trim())
    return Infinity;
  const value = Number(price.groupMultiplier);
  return Number.isFinite(value) && value >= 0 ? value : Infinity;
}
