import { mountBridgeUI } from "./index.js";
import {
  DevelopmentClient,
  MOCK_CONTEXT,
  previewScenarios,
} from "./development.js";
const target = document.querySelector("#bridge")!;
const picker = document.querySelector<HTMLSelectElement>("#scenario")!;
for (const name of previewScenarios) {
  const o = document.createElement("option");
  o.textContent = name;
  o.value = name;
  picker.append(o);
}
let client = new DevelopmentClient();
let mounted = mountBridgeUI(target, client, MOCK_CONTEXT);
picker.onchange = () => {
  mounted.dispose();
  client.dispose();
  client = new DevelopmentClient(picker.value);
  mounted = mountBridgeUI(target, client, MOCK_CONTEXT);
};

if (new URLSearchParams(location.search).has("open")) {
  target
    .querySelector("[data-shtabium-bridge]")
    ?.shadowRoot?.querySelector<HTMLButtonElement>(".launcher")
    ?.click();
}
