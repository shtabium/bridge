import { mountBridgeUI } from "../../packages/bridge-ui/src/index.js";
import { applyLanguage, t } from "../../packages/bridge-i18n/src/index.js";
import {
  DevelopmentClient,
  MOCK_CONTEXT,
  previewScenarios,
} from "../../packages/bridge-ui/src/development.js";
import { checkoutPreview } from "./checkout-preview.js";
const byokSurface = location.pathname.startsWith("/byok/");
const scenarioKey = `bridge-dev-${byokSurface ? "byok" : "injected"}-scenario`;
const availableScenarios = previewScenarios.filter((s) =>
  byokSurface ? s.startsWith("byok") : !s.startsWith("byok"),
);
const params = new URLSearchParams(location.search);
const view = params.get("view");
const topup = !byokSurface && (view === "topup" || view === "topup-history");
const theme = params.get("theme") === "light" ? "light" : "dark";
document.documentElement.dataset.theme = theme;
document.documentElement.style.colorScheme = theme;
// Keep studio controls outside the product surface and preserve actual component layout.
document.querySelector(".preview-bar")?.remove();
const style = document.createElement("style");
style.textContent = "main{padding-top:24px}";
if (theme === "light")
  style.textContent +=
    "body{background:#f5f4ef;color:#282824}.conversation{color:#62625b}.composer{background:#e8e7e1}textarea,.toolbar button{color:#282824}";
document.head.append(style);
const requested =
  params.get("scenario") ??
  sessionStorage.getItem(scenarioKey) ??
  (byokSurface ? "byok" : "ready");
const scenario = availableScenarios.includes(requested)
  ? requested
  : byokSurface
    ? "byok"
    : "ready";
sessionStorage.setItem(scenarioKey, scenario);
const client = new DevelopmentClient(scenario);
let catalogSource = "Bundled catalog · simulated key checks";
if (byokSurface) {
  try {
    const response = await fetch("/__byok-catalog");
    const catalog = await response.json();
    client.configureByokCatalog(catalog);
    catalogSource =
      catalog.source === "local"
        ? "Local JSONC catalog · simulated key checks"
        : catalog.source === "invalid"
          ? catalog.error
          : catalogSource;
  } catch {
    catalogSource = "Catalog unavailable · using bundled presets";
  }
}
const previewCheckout =
  !byokSurface &&
  view !== "topup-terms" &&
  (topup || client.state.account === "ready")
    ? checkoutPreview(
        location.origin,
        params.get("policy"),
        params.get("orders"),
        params.get("orderState"),
      )
    : undefined;
const mounted = mountBridgeUI(
  document.querySelector("#bridge")!,
  client,
  MOCK_CONTEXT,
  undefined,
  { developmentLabels: false, previewCheckout },
);
parent.postMessage(
  {
    type: "bridge-preview-scenarios",
    scenarios: availableScenarios,
    selected: scenario,
    catalogSource: byokSurface ? catalogSource : undefined,
  },
  location.origin,
);
document
  .querySelector("#bridge")
  ?.querySelector("[data-shtabium-bridge]")
  ?.shadowRoot?.querySelector<HTMLButtonElement>(".launcher")
  ?.click();
if (topup) {
  const previewNotice = document.querySelector(".conversation p");
  if (previewNotice)
    previewNotice.textContent =
      "Checkout preview · Sample data and simulated payments";
  await mounted.refresh();
  if (params.has("lang"))
    applyLanguage({
      preference: params.get("lang")!,
      system_languages: [...navigator.languages],
    });
  const root = document.querySelector(
    "[data-shtabium-bridge-panel]",
  )?.shadowRoot;
  Array.from(root?.querySelectorAll<HTMLButtonElement>(".morph-button") ?? [])
    .find((button) => button.getAttribute("aria-label") === t("message.top.up"))
    ?.click();
  if (view === "topup-history")
    root
      ?.querySelector<HTMLButtonElement>('[aria-controls="topup-history"]')
      ?.click();
} else if (!byokSurface && view === "topup-payment") {
  const notice = document.createElement("h1");
  notice.textContent = "Sample payment page · No real payment";
  const amount = document.createElement("p");
  amount.textContent = `${params.get("amount") ?? ""} USD`;
  const order = document.createElement("code");
  order.textContent = params.get("order") ?? "";
  document.querySelector("main")?.replaceChildren(notice, amount, order);
} else if (!byokSurface && view === "topup-terms") {
  const terms = document.createElement("h1");
  terms.textContent = "Sample terms for the local checkout preview";
  document.querySelector("main")?.replaceChildren(terms);
}
window.addEventListener("pagehide", () => {
  mounted.dispose();
  client.dispose();
});
