import artwork from "./provider-logos.json" with { type: "json" };

const aliases: Record<string, keyof typeof artwork> = {
  "google-gemini": "gemini",
  google: "gemini",
  moonshot: "kimi",
};

const modelProviders: Record<string, string> = {
  "gpt-6-astra": "openai",
  "gpt-6.1-sol": "openai",
  "gpt-6-luna": "openai",
  "claude-opus-5-5": "anthropic",
  "claude-sonnet-5-5": "anthropic",
  "claude-fable-5-1": "anthropic",
  "gemini-4-argon": "google-gemini",
  "gemini-3.8-flash": "google-gemini",
  "deepseek-v4-pro": "deepseek",
  "deepseek-flash": "deepseek",
  "kimi-k3.1-pro": "kimi",
  "kimi-k3.1-pro-highspeed": "kimi",
  "kimi-k3": "kimi",
  "kimi-k2.7-code": "kimi",
  "kimi-k2.7-code-highspeed": "kimi",
  "kimi-k2.6": "kimi",
  "grok-4.7": "xai",
};

export function providerForModel(modelId: string): string | undefined {
  const known = modelProviders[modelId];
  if (known) return known;
  // Catalog model versions can ship independently of the bundled presets.
  // These names choose presentation artwork only, never a routing provider.
  if (modelId.startsWith("gpt-")) return "openai";
  if (modelId.startsWith("claude-")) return "anthropic";
  if (modelId.startsWith("gemini-")) return "google-gemini";
  if (modelId.startsWith("deepseek-")) return "deepseek";
  if (modelId.startsWith("kimi-")) return "kimi";
  if (modelId.startsWith("grok-")) return "xai";
  return undefined;
}

/** Bundled artwork only: custom endpoints never supply executable SVG. */
export function providerLogo(
  document: Document,
  providerId: string,
  presentation: "tile" | "mark" = "tile",
): HTMLElement {
  const logo = document.createElement("span");
  logo.className = `byok-provider-logo is-${presentation}`;
  logo.setAttribute("aria-hidden", "true");
  const id = aliases[providerId] ?? providerId;
  const source = Object.hasOwn(artwork, id)
    ? artwork[id as keyof typeof artwork]
    : undefined;
  if (source) {
    logo.dataset.providerLogo = id;
    for (const variant of presentation === "tile"
      ? (["color"] as const)
      : (["white", "black"] as const)) {
      const image = document.createElement("img");
      image.className = `byok-logo-${variant}`;
      image.alt = "";
      image.draggable = false;
      image.width = image.height = presentation === "tile" ? 20 : 16;
      image.src = `data:image/svg+xml,${encodeURIComponent(source[variant])}`;
      logo.append(image);
    }
  } else if (providerId === "local-openai-compatible") {
    logo.innerHTML =
      '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="20" height="8" x="2" y="14" rx="2"/><path d="M6.01 18H6"/><path d="M10.01 18H10"/><path d="M15 10v4"/><path d="M17.84 7.17a4 4 0 0 0-5.66 0"/><path d="M20.66 4.34a8 8 0 0 0-11.31 0"/></svg>';
  } else {
    logo.innerHTML =
      '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="18" height="7" rx="2"/><rect x="3" y="14" width="18" height="7" rx="2"/><path d="M7 6.5h.01M7 17.5h.01"/></svg>';
  }
  return logo;
}
