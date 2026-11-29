import { mountLauncher } from "./launcher.js";
import type { ManagerTransport } from "./client.js";
declare global {
  interface Window {
    __TAURI__?: { core: ManagerTransport };
  }
}
mountLauncher(document, window.__TAURI__?.core);
