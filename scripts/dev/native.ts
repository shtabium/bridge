import { mountLauncher } from "../../apps/bridge-manager/src/launcher.js";
import type { ManagerTransport } from "../../apps/bridge-manager/src/client.js";
import type {
  SupportMessage,
  SupportTicket,
} from "../../packages/bridge-contracts/src/index.js";

const params = new URLSearchParams(location.search);
const scenario = params.get("scenario") ?? "chooser";
const supportScenario = params.get("support") ?? "support-active";
const theme = params.get("theme") === "light" ? "light" : "dark";
localStorage.setItem("shtabium.theme", theme);
localStorage.removeItem("shtabium.bridge.profile");
localStorage.removeItem("bridge-auto-restart");
localStorage.removeItem("shtabium.auto-restart");
let signedIn = ["ready", "progress", "error", "restart"].includes(scenario);
let attached = scenario !== "hidden" && scenario !== "closed";
let phase = "runtime";
let busy = false;
const appearance = { preference: theme, resolved: theme };
const supportOwner = signedIn
  ? "22222222-2222-4222-8222-222222222222"
  : "11111111-1111-4111-8111-111111111111";
const supportTicketId = "44444444-4444-4444-8444-444444444444";
const supportSecondTicketId = "55555555-5555-4555-8555-555555555555";
const supportMessages = new Map<string, SupportMessage[]>();
const supportTransfers = new Map<string, Uint8Array>();
const supportLogBytes = new TextEncoder().encode(
  "Synthetic launcher diagnostic excerpt. No user or device data is included.\n"
    .repeat(30)
    .padEnd(1842, " "),
);
const supportPreferencesBytes = new TextEncoder().encode(
  '{\n  "auto_close": true,\n  "launch_mode": "debug"\n}\n',
);
const supportScreenshotBytes = (() => {
  const canvas = document.createElement("canvas");
  canvas.width = 640;
  canvas.height = 360;
  const context = canvas.getContext("2d");
  if (!context) throw Error("Synthetic support preview canvas is unavailable");
  context.fillStyle = "#202124";
  context.fillRect(0, 0, 640, 360);
  context.fillStyle = "#303236";
  context.fillRect(0, 0, 150, 360);
  context.fillStyle = "#f1f3f4";
  context.font = "600 20px sans-serif";
  context.fillText("Launcher settings", 182, 52);
  context.fillStyle = "#9da3ad";
  context.font = "14px sans-serif";
  context.fillText("Auto-close after launch", 182, 108);
  context.fillText("Keep the launcher open", 182, 170);
  context.fillStyle = "#a8d18d";
  context.beginPath();
  context.roundRect(550, 89, 38, 22, 11);
  context.fill();
  context.fillStyle = "#303236";
  context.beginPath();
  context.arc(577, 100, 8, 0, Math.PI * 2);
  context.fill();
  const encoded = atob(canvas.toDataURL("image/png").split(",")[1]!);
  return Uint8Array.from(encoded, (character) => character.charCodeAt(0));
})();
const supportMockFiles = new Map<string, Uint8Array>([
  ["99999999-9999-4999-8999-999999999999", supportLogBytes],
  ["acacacac-acac-4cac-8cac-acacacacacac", supportScreenshotBytes],
  ["adadadad-adad-4dad-8dad-adadadadadad", supportPreferencesBytes],
  ["aeaeaeae-aeae-4eae-8eae-aeaeaeaeaeae", supportScreenshotBytes],
]);
const supportTickets: SupportTicket[] = [];
if (
  supportScenario === "support-active" ||
  supportScenario === "support-multiple"
) {
  supportTickets.push({
    id: supportTicketId,
    state: "open",
    revision: 2,
    channel: "chat",
    createdAt: "2026-11-24T10:12:00.000Z",
    resolvedAt: null,
    readSequence: "3",
    unreadCount: "0",
  });
  supportMessages.set(supportTicketId, [
    {
      id: "66666666-6666-4666-8666-666666666666",
      sequence: "1",
      authorType: "customer",
      text: "The launcher stays open after Codex is ready. I expected it to close automatically.",
      createdAt: "2026-11-24T10:12:00.000Z",
      deliveryState: "sent",
      attachments: [],
    },
    {
      id: "77777777-7777-4777-8777-777777777777",
      sequence: "2",
      authorType: "operator",
      text: "Thanks for the clear report. Is Auto-close enabled in the launcher preferences? A screenshot and the diagnostic files will help me check the flow.",
      createdAt: "2026-11-24T10:16:00.000Z",
      deliveryState: "sent",
      attachments: [],
    },
    {
      id: "88888888-8888-4888-8888-888888888888",
      sequence: "3",
      authorType: "customer",
      text: "Yes. I’ve attached the settings screen, a short log excerpt, and the saved preferences from the same run.",
      createdAt: "2026-11-24T10:19:00.000Z",
      deliveryState: "sent",
      attachments: [
        {
          id: "99999999-9999-4999-8999-999999999999",
          contentType: "text/plain",
          expectedBytes: "1842",
          detectedType: "text/plain",
          rejectionCode: null,
          filename: "launcher-debug.log",
          state: "ready",
        },
        {
          id: "acacacac-acac-4cac-8cac-acacacacacac",
          contentType: "image/png",
          expectedBytes: String(supportScreenshotBytes.length),
          detectedType: "image/png",
          rejectionCode: null,
          filename: "launcher-settings.png",
          state: "ready",
        },
        {
          id: "adadadad-adad-4dad-8dad-adadadadadad",
          contentType: "application/json",
          expectedBytes: String(supportPreferencesBytes.length),
          detectedType: "application/json",
          rejectionCode: null,
          filename: "launcher-preferences.json",
          state: "ready",
        },
        {
          id: "aeaeaeae-aeae-4eae-8eae-aeaeaeaeaeae",
          contentType: "image/png",
          expectedBytes: String(supportScreenshotBytes.length),
          detectedType: "image/png",
          rejectionCode: null,
          filename: "auto-close-setting.png",
          state: "ready",
        },
      ],
    },
  ]);
}
if (supportScenario === "support-multiple") {
  supportTickets.push({
    id: supportSecondTicketId,
    state: "resolved",
    revision: 3,
    channel: "chat",
    createdAt: "2026-11-18T15:04:00.000Z",
    resolvedAt: "2026-11-19T09:20:00.000Z",
    readSequence: "2",
    unreadCount: "0",
  });
  supportMessages.set(supportSecondTicketId, [
    {
      id: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
      sequence: "1",
      authorType: "customer",
      text: "I cannot find the language setting in the launcher.",
      createdAt: "2026-11-18T15:04:00.000Z",
      deliveryState: "sent",
      attachments: [],
    },
    {
      id: "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb",
      sequence: "2",
      authorType: "operator",
      text: "Open the settings menu in the top-right corner, then choose Language.",
      createdAt: "2026-11-18T15:08:00.000Z",
      deliveryState: "sent",
      attachments: [],
    },
  ]);
}
const decision = {
  decision: "restart_required",
  instances: 1,
  restart_inventory: "preview-only",
  total_windows: 3,
  close_windows: 2,
  keep_windows: 1,
  open_windows: 0,
};
const wait = (ms: number) =>
  new Promise<void>((resolve) => setTimeout(resolve, ms));
const transport: ManagerTransport = {
  async invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
    let value: unknown;
    switch (command) {
      case "fit_window":
      case "start_dragging":
      case "dismiss_launcher":
        break;
      case "backend_mode":
        value = "demo";
        break;
      case "session_status":
        value = signedIn;
        break;
      case "support_contact":
        return { demo: true, receipt_id: null } as T;
      case "launcher_support_session":
        return supportOwner as T;
      case "launcher_support": {
        const request = args?.request;
        if (!request || typeof request !== "object")
          throw Error("Invalid synthetic support request");
        const typed = request as {
          customer_id: string;
          request_id: string;
          action: Record<string, unknown>;
        };
        if (typed.customer_id !== supportOwner)
          throw Error("Synthetic support session changed");
        const action = typed.action;
        let result: Record<string, unknown>;
        if (action.action === "feed") {
          result = {
            kind: "feed",
            value: { kind: "session", scope: "synthetic-support-session" },
          };
        } else if (action.action === "tickets") {
          if (supportScenario === "support-error")
            throw Error(
              "Synthetic support is temporarily unavailable. Try again.",
            );
          result = {
            kind: "tickets",
            items: structuredClone(supportTickets),
            next_cursor: null,
          };
        } else if (action.action === "messages") {
          const ticketId = String(action.ticket_id);
          const rows = supportMessages.get(ticketId) ?? [];
          result = {
            kind: "messages",
            ticket_id: ticketId,
            items: structuredClone(rows),
            next_cursor: null,
          };
        } else if (action.action === "send") {
          const ticketId =
            typeof action.ticket_id === "string"
              ? action.ticket_id
              : supportTicketId;
          let ticket = supportTickets.find((item) => item.id === ticketId);
          if (!ticket) {
            ticket = {
              id: ticketId,
              state: "open",
              revision: 1,
              channel: "chat",
              createdAt: new Date().toISOString(),
              resolvedAt: null,
              readSequence: "0",
              unreadCount: "0",
            };
            supportTickets.unshift(ticket);
            supportMessages.set(ticketId, []);
          }
          const rows = supportMessages.get(ticketId) ?? [];
          const messageId = crypto.randomUUID();
          const sequence = String(rows.length + 1);
          rows.push({
            id: messageId,
            sequence,
            authorType: "customer",
            text: String(action.text ?? ""),
            createdAt: new Date().toISOString(),
            deliveryState: "sent",
            attachments: [],
          });
          supportMessages.set(ticketId, rows);
          result = {
            kind: "sent",
            operation_id: crypto.randomUUID(),
            ticket_id: ticketId,
            message_id: messageId,
            sequence,
          };
        } else if (action.action === "read") {
          result = { kind: "accepted", operation_id: crypto.randomUUID() };
        } else if (action.action === "files") {
          const fileRequest = action.request as Record<string, unknown>;
          let fileResult: Record<string, unknown>;
          if (fileRequest.action === "policy") {
            fileResult = {
              kind: "policy",
              limits: {
                text_characters: 20000,
                files_per_message: 10,
                file_bytes: 157286400,
                total_file_bytes: 157286400,
              },
              allowed_extensions: [
                "png",
                "jpg",
                "jpeg",
                "webp",
                "gif",
                "txt",
                "log",
                "json",
                "md",
                "pdf",
                "zip",
              ],
              expected_response_hours: 36,
            };
          } else if (
            fileRequest.action === "download" &&
            typeof fileRequest.file_id === "string" &&
            supportMockFiles.has(fileRequest.file_id)
          ) {
            const transferId = crypto.randomUUID();
            const bytes = supportMockFiles.get(String(fileRequest.file_id))!;
            supportTransfers.set(transferId, bytes);
            fileResult = {
              kind: "download",
              transfer_id: transferId,
              bytes: bytes.length,
            };
          } else if (fileRequest.action === "download_chunk") {
            const transferId = String(fileRequest.transfer_id);
            const offset = Number(fileRequest.offset);
            const bytes = supportTransfers.get(transferId);
            if (
              !bytes ||
              !Number.isInteger(offset) ||
              offset < 0 ||
              offset >= bytes.length
            )
              throw Error("Synthetic support file transfer is unavailable");
            const chunk = bytes.subarray(
              offset,
              Math.min(offset + 24 * 1024, bytes.length),
            );
            const hex = Array.from(chunk, (byte) =>
              byte.toString(16).padStart(2, "0"),
            ).join("");
            fileResult = {
              kind: "chunk",
              transfer_id: transferId,
              offset,
              hex,
            };
          } else if (fileRequest.action === "release") {
            supportTransfers.delete(String(fileRequest.transfer_id));
            fileResult = { kind: "released" };
          } else {
            throw Error("This synthetic file action is not available");
          }
          result = { kind: "files", value: fileResult };
        } else {
          throw Error(
            "This action is not available in the synthetic support preview",
          );
        }
        return {
          customer_id: typed.customer_id,
          request_id: typed.request_id,
          result,
        } as T;
      }
      case "session_login":
        if (args?.login !== "login" || args?.password !== "password")
          throw Error("Use the preview account: login / password.");
        signedIn = true;
        break;
      case "session_logout":
        signedIn = false;
        break;
      case "managed_startup":
      case "reconcile_startup":
        if (scenario === "error")
          throw Error(
            "Preview connection error. No Desktop connection was attempted.",
          );
        if (
          scenario === "restart" &&
          !(args?.options as Record<string, unknown> | undefined)
            ?.auto_restart &&
          !(args?.options as Record<string, unknown> | undefined)
            ?.restart_inventory
        ) {
          value = decision;
          phase = "decision";
          break;
        }
        busy = true;
        for (phase of [
          "runtime",
          "detecting",
          ...(scenario === "restart" ? ["restarting"] : []),
          "waiting",
          "injecting",
        ])
          await wait(220);
        if (scenario === "progress") await new Promise<void>(() => {});
        busy = false;
        phase = "ready";
        value = {};
        break;
      case "launch_snapshot":
        value = {
          signed_in: signedIn,
          shtabium_signed_in: signedIn,
          phase,
          busy,
          appearance,
        };
        break;
      case "go_to_shtabium":
        console.info(
          "[preview] Foreground handoff simulated. No native window was opened.",
        );
        value = {};
        break;
      case "appearance_get":
        value = appearance;
        break;
      case "tray_snapshot":
        if (scenario === "unavailable")
          throw Error("Preview runtime unavailable");
        value = {
          busy: false,
          desktop_open: scenario !== "closed",
          attached,
          detach_pending: false,
          can_show: true,
          balance: {
            amount: { decimal: "5.00", currency: "USD" },
            stale: false,
          },
          lifetime_tokens: scenario === "unknown" ? null : 128400,
        };
        break;
      case "tray_command":
        await wait(250);
        if (args?.action === "show") attached = true;
        if (args?.action === "hide") attached = false;
        console.info("[preview] Tray action simulated:", args?.action);
        break;
      default:
        throw Error("Unsupported preview command: " + command);
    }
    return value as T;
  },
};

if (location.pathname.startsWith("/tray/")) {
  (window as Window & { __TAURI__?: { core: ManagerTransport } }).__TAURI__ = {
    core: transport,
  };
  await import("../../apps/bridge-manager/src/tray.js");
} else {
  mountLauncher(document, transport);
}

window.addEventListener("message", (event) => {
  if (
    event.origin === location.origin &&
    event.source === parent &&
    event.data?.type === "bridge-preview-signin"
  )
    window.dispatchEvent(new Event("bridge-request-sign-in"));
});
