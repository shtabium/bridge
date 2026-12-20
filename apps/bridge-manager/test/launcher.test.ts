import test from "node:test";
import assert from "node:assert/strict";
import { Window } from "happy-dom";
import { build } from "esbuild";
import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
import { fileURLToPath } from "node:url";
import type { SupportRequest } from "../../../packages/bridge-contracts/src/index.js";
import { mountLauncher } from "../src/launcher.js";
import type { ManagerTransport } from "../src/client.js";
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
const guestId = "11111111-1111-4111-8111-111111111111";
const customerId = "22222222-2222-4222-8222-222222222222";
const receiptId = "33333333-3333-4333-8333-333333333333";

test("the bundled launcher exits the startup screen with dynamic code generation disabled", async () => {
  const result = await build({
    entryPoints: [fileURLToPath(new URL("../src/main.ts", import.meta.url))],
    format: "iife",
    platform: "browser",
    bundle: true,
    write: false,
  });
  const window = new Window();
  window.document.body.innerHTML =
    '<main id="app"><p>Checking your account…</p></main>';
  try {
    runInNewContext(
      result.outputFiles[0]!.text,
      {
        window,
        document: window.document,
        TextEncoder,
        TextDecoder,
        URL,
        crypto,
        console: { error() {}, warn() {} },
      },
      { contextCodeGeneration: { strings: false, wasm: false } },
    );
    await tick();
    assert.ok(window.document.querySelector("#profile-shtabium"));
  } finally {
    await window.happyDOM.close();
  }
});
function fixture(
  signed = false,
  handoff?: () => Promise<void>,
  theme?: "dark" | "light" | "auto",
  savedProfile?: "shtabium" | "byok",
  backendMode: "hosted" | "demo" = "demo",
  access?: (expireSession: () => void) => {
    state: string;
    credential_stored: boolean;
  },
  navigation?: { kind: "account" | "payment"; revision: number },
) {
  const window = new Window();
  if (theme) window.localStorage.setItem("shtabium.theme", theme);
  if (savedProfile)
    window.localStorage.setItem("shtabium.bridge.profile", savedProfile);
  window.document.body.innerHTML =
    '<div class="drag-strip"></div><div class="shell"><div class="brand-bar"><button id="auto-close" aria-checked="false"></button><button id="support" type="button">?</button><button id="close-launcher" type="button">×</button></div><section id="app"></section></div>';
  const document = window.document as unknown as Document;
  let signedIn = signed,
    phase = "runtime",
    pending = false,
    finish!: () => void;
  const calls: string[] = [];
  let snapshotOverride: Record<string, unknown> | null = null;
  let languageState = {
    preference: "system",
    revision: 0,
    system_languages: ["en"],
  };
  const transport: ManagerTransport = {
    async invoke<T>(name: string, args?: Record<string, unknown>): Promise<T> {
      calls.push(name);
      if (name === "language_get") return structuredClone(languageState) as T;
      if (name === "language_set") {
        assert.equal(args?.expectedRevision, languageState.revision);
        languageState = {
          ...languageState,
          preference: String(args?.preference),
          revision: languageState.revision + 1,
        };
        return structuredClone(languageState) as T;
      }
      if (name === "go_to_shtabium") {
        await handoff?.();
        return undefined as T;
      }
      if (name === "launcher_support_session") {
        if (backendMode === "demo")
          throw Error("Support is unavailable in demo mode");
        return (signedIn ? customerId : guestId) as T;
      }
      if (name === "launcher_support") {
        const request = args?.request as SupportRequest;
        assert.equal(request.customer_id, signedIn ? customerId : guestId);
        const result =
          request.action.action === "feed"
            ? {
                kind: "feed",
                value: { kind: "session", scope: "core-" + "a".repeat(32) },
              }
            : request.action.action === "tickets"
              ? { kind: "tickets", items: [], next_cursor: null }
              : {
                  kind: "sent",
                  operation_id: receiptId,
                  ticket_id: receiptId,
                  message_id: receiptId,
                  sequence: "1",
                };
        if (request.action.action === "send") {
          calls.push("widget_send");
          assert.equal(request.action.text, "Please help");
        }
        return {
          customer_id: request.customer_id,
          request_id: request.request_id,
          result,
        } as T;
      }
      if (name === "backend_mode") return backendMode as T;
      if (name === "launch_profile") return (savedProfile ?? "shtabium") as T;
      if (name === "session_browser_login") {
        assert.equal(document.querySelector("#password"), null);
        signedIn = true;
        return undefined as T;
      }
      if (name === "launcher_navigation") {
        const next = navigation;
        navigation = undefined;
        return next as T;
      }
      if (name === "launcher_navigation_login") {
        signedIn = true;
        return undefined as T;
      }
      if (name === "launcher_payment_return") {
        assert.equal(args?.revision, 4);
        return (
          calls.filter((call) => call === name).length === 1
            ? "credit_pending"
            : "credited"
        ) as T;
      }
      if (name === "session_access")
        return (access?.(() => {
          signedIn = false;
        }) ?? {
          state: "active",
          credential_stored: true,
        }) as T;
      if (name === "session_status") return signedIn as T;
      if (name === "session_login") {
        assert.equal(
          document.querySelector<HTMLInputElement>("#password")!.value,
          "",
        );
        if (args?.login !== "login" || args?.password !== "password")
          throw Error("Invalid test account");
        signedIn = true;
        return undefined as T;
      }
      if (name === "managed_startup") {
        pending = true;
        await new Promise<void>((resolve) => {
          finish = resolve;
        });
        pending = false;
        phase = "ready";
        return {} as T;
      }
      if (name === "launch_snapshot")
        return (snapshotOverride ?? {
          signed_in:
            signedIn ||
            (window.localStorage.getItem("shtabium.bridge.profile") ===
              "byok" &&
              calls.includes("managed_startup")),
          shtabium_signed_in: signedIn,
          phase,
          busy: pending,
        }) as T;
      if (name === "session_logout") {
        signedIn = false;
        return undefined as T;
      }
      return undefined as T;
    },
  };
  const dispose = mountLauncher(document, transport);
  return {
    document,
    calls,
    dispose,
    window,
    openNavigation: (kind: "account" | "payment", revision: number) => {
      navigation = { kind, revision };
      window.dispatchEvent(new window.Event("bridge-navigation"));
    },
    finish: () => finish(),
    snapshot: (value: Record<string, unknown> | null) => {
      snapshotOverride = value;
    },
    phase: (next: string) => {
      phase = next;
    },
    logout: () => {
      signedIn = false;
    },
  };
}

test("a cold website entry shows the account without launching Codex or signing in", async () => {
  const launcher = fixture(
    false,
    undefined,
    undefined,
    "byok",
    "hosted",
    undefined,
    {
      kind: "account",
      revision: 1,
    },
  );
  try {
    await tick();
    assert.match(
      launcher.document.querySelector("dialog")!.textContent!,
      /Sign in to Shtabium/,
    );
    assert.ok(!launcher.calls.includes("managed_startup"));
    assert.ok(!launcher.calls.includes("session_browser_login"));
    assert.ok(!launcher.calls.includes("launcher_navigation_login"));
    launcher.document
      .querySelector<HTMLButtonElement>("dialog .primary")!
      .click();
    await tick();
    assert.ok(launcher.calls.includes("launcher_navigation_login"));
    assert.match(
      launcher.document.querySelector("dialog")!.textContent!,
      /You’re signed in/,
    );
    assert.equal(
      launcher.window.localStorage.getItem("shtabium.bridge.profile"),
      "byok",
    );
    assert.ok(!launcher.calls.includes("managed_startup"));
  } finally {
    launcher.dispose();
    await launcher.window.happyDOM.close();
  }
});

test("a warm checkout return shows pending credit and refreshes only the returned order", async () => {
  const launcher = fixture(true, undefined, undefined, undefined, "hosted");
  try {
    await tick();
    launcher.finish();
    await tick();
    launcher.openNavigation("payment", 4);
    await tick();
    assert.match(
      launcher.document.querySelector("dialog")!.textContent!,
      /Updating your balance/,
    );
    launcher.document
      .querySelector<HTMLButtonElement>("dialog .primary")!
      .click();
    await tick();
    assert.match(
      launcher.document.querySelector("dialog")!.textContent!,
      /Your balance has been topped up/,
    );
    assert.equal(
      launcher.calls.filter((call) => call === "managed_startup").length,
      1,
    );
    assert.ok(!launcher.calls.includes("go_to_shtabium"));
  } finally {
    launcher.dispose();
    await launcher.window.happyDOM.close();
  }
});

test("startup reconciles a lost reply before showing an error and ignores another attempt's readiness", async () => {
  for (const sameLaunch of [true, false]) {
    const window = new Window();
    const document = window.document as unknown as Document;
    document.body.innerHTML =
      '<div class="shell"><div class="brand-bar"><button id="auto-close"></button><button id="support"></button><button id="close-launcher"></button></div><section id="app"></section></div>';
    let launchId: string | undefined;
    let started = 0;
    let finish!: () => void;
    const transport: ManagerTransport = {
      async invoke<T>(name: string, args?: Record<string, unknown>) {
        if (name === "backend_mode") return "demo" as T;
        if (name === "session_status") return true as T;
        if (name === "managed_startup") {
          started++;
          await new Promise<void>((resolve) => (finish = resolve));
          launchId = sameLaunch ? String(args?.launchId) : "previous-launch";
          throw Error("Launcher IPC interrupted");
        }
        if (name === "launch_snapshot")
          return {
            signed_in: true,
            busy: false,
            phase: "ready",
            launch_id: launchId,
          } as T;
        return undefined as T;
      },
    };
    const dispose = mountLauncher(document, transport);
    try {
      await new Promise((resolve) => setTimeout(resolve, 230));
      assert.equal(started, 1);
      assert.equal(
        document.querySelector<HTMLButtonElement>("#go-to-shtabium")!.disabled,
        true,
      );
      assert.equal(document.querySelector<HTMLElement>("#error")!.hidden, true);
      finish();
      await tick();
      const alert = document.querySelector<HTMLElement>("#error")!;
      assert.equal(alert.hidden, sameLaunch);
      if (sameLaunch)
        assert.match(document.querySelector("#phase")!.textContent!, /ready/i);
      else assert.match(alert.textContent!, /Launcher IPC interrupted/);
      assert.equal(started, 1);
    } finally {
      finish?.();
      dispose();
      await window.happyDOM.close();
    }
  }
});

test("launcher resolves and applies the shared light theme preference", () => {
  const f = fixture(false, undefined, "light");
  try {
    assert.equal(f.document.documentElement.dataset.theme, "light");
    assert.equal(f.document.documentElement.style.colorScheme, "light");
  } finally {
    f.dispose();
  }
});
test("launcher applies the persisted appearance before fitting the first window", async () => {
  const window = new Window();
  const document = window.document as unknown as Document;
  document.body.innerHTML = '<section id="app"></section>';
  window.localStorage.setItem("shtabium.theme", "light");
  document.querySelector<HTMLElement>("#app")!.getBoundingClientRect = () =>
    new window.DOMRect(0, 0, 480, 400) as unknown as DOMRect;
  const fitting: (string | undefined)[] = [];
  const dispose = mountLauncher(document, {
    async invoke<T>(name: string) {
      if (name === "appearance_get")
        return { preference: "dark", resolved: "dark" } as T;
      if (name === "fit_window")
        fitting.push(document.documentElement.dataset.theme);
      return undefined as T;
    },
  });
  try {
    await new Promise((resolve) => setTimeout(resolve, 60));
    assert.equal(document.documentElement.dataset.theme, "dark");
    assert.ok(fitting.length > 0);
    assert.ok(fitting.every((theme) => theme === "dark"));
  } finally {
    dispose();
    await window.happyDOM.close();
  }
});

test("BYOK launcher is a compact launch gate and never renders provider credentials", async () => {
  const f = fixture(false, undefined, undefined, "byok");
  try {
    await tick();
    assert.equal(f.document.querySelector('input[name="secret"]'), null);
    // A remembered BYOK profile is a launchable connection even without a
    // hosted session; startup resumes directly instead of reopening chooser.
    assert.deepEqual(
      f.calls.find((name) => name === "managed_startup"),
      "managed_startup",
    );
    f.finish();
  } finally {
    f.dispose();
    await f.window.happyDOM.close();
  }
});
test("BYOK restart confirmation keeps the profile without hosted auth and submits once", async () => {
  const window = new Window();
  window.document.body.innerHTML = '<section id="app"></section>';
  const calls: { name: string; args?: Record<string, unknown> }[] = [];
  let finish!: () => void;
  let launches = 0;
  const transport: ManagerTransport = {
    async invoke<T>(name: string, args?: Record<string, unknown>): Promise<T> {
      calls.push({ name, args });
      if (name === "backend_mode") return "hosted" as T;
      if (name === "session_status") return false as T;
      if (name === "managed_startup") {
        launches++;
        assert.equal(
          (args?.options as Record<string, unknown>).profile,
          "byok",
        );
        if (launches === 1)
          return {
            decision: "restart_required",
            restart_inventory: "42:900",
            instances: 1,
          } as T;
        await new Promise<void>((resolve) => {
          finish = resolve;
        });
        return {} as T;
      }
      if (name === "launch_snapshot")
        return {
          signed_in: launches > 0,
          shtabium_signed_in: false,
          busy: launches > 1,
          phase: launches > 1 ? "waiting" : "decision",
        } as T;
      return undefined as T;
    },
  };
  const document = window.document as unknown as Document;
  const dispose = mountLauncher(document, transport);
  try {
    await tick();
    document.querySelector<HTMLButtonElement>("#profile-byok")!.click();
    document.querySelector<HTMLButtonElement>("#continue-byok")!.click();
    await tick();
    const restart = document.querySelector<HTMLButtonElement>(
      "#connection-choice .secondary",
    )!;
    assert.equal(restart.textContent, "Restart all");
    restart.click();
    restart.click();
    await tick();
    assert.equal(launches, 2);
    assert.deepEqual(
      calls.filter((call) => call.name === "managed_startup").at(-1)?.args
        ?.options,
      { restart_inventory: "42:900", profile: "byok" },
    );
    assert.equal(
      calls.some((call) =>
        ["session_login", "session_browser_login", "session_access"].includes(
          call.name,
        ),
      ),
      false,
    );
    finish();
    await tick();
    assert.equal(document.querySelector<HTMLElement>("#error")?.hidden, true);
  } finally {
    dispose();
    await window.happyDOM.close();
  }
});
test("connection choices yield to dedicated auth/BYOK steps, with focus and safe back navigation", async () => {
  const f = fixture();
  try {
    await tick();
    const choices = f.document.querySelector<HTMLElement>(
      "#connection-choices",
    )!;
    const content = f.document.querySelector<HTMLElement>("#profile-content")!;
    assert.equal(choices.hidden, false);
    assert.equal(content.hidden, true);
    f.document.querySelector<HTMLButtonElement>("#profile-shtabium")!.click();
    assert.equal(choices.hidden, true);
    assert.equal(content.hidden, false);
    assert.equal(f.document.activeElement, content.querySelector("h1"));
    assert.equal(
      f.document.querySelector("#register")!.getAttribute("aria-pressed"),
      "true",
    );
    const login = f.document.querySelector<HTMLInputElement>("#login")!;
    const password = f.document.querySelector<HTMLInputElement>("#password")!;
    login.value = "typed-login";
    password.value = "typed-password";
    f.document.querySelector<HTMLButtonElement>("#signin")!.click();
    assert.equal(f.document.querySelector("#login"), login);
    assert.equal(password.value, "typed-password");
    assert.equal(password.autocomplete, "current-password");
    f.document.querySelector<HTMLButtonElement>("#profile-back")!.click();
    assert.equal(choices.hidden, false);
    assert.equal(content.hidden, true);
    assert.equal(f.document.querySelector("#password"), null);
    assert.equal(f.document.activeElement?.id, "profile-shtabium");
    f.document.querySelector<HTMLButtonElement>("#profile-byok")!.click();
    assert.equal(choices.hidden, true);
    assert.ok(content.querySelector("#continue-byok"));
    assert.equal(content.querySelector("form"), null);
    f.document.querySelector<HTMLButtonElement>("#profile-back")!.click();
    assert.equal(f.document.activeElement?.id, "profile-byok");
    assert.equal(f.calls.includes("session_login"), false);
    assert.equal(f.calls.includes("managed_startup"), false);
  } finally {
    f.dispose();
    await f.window.happyDOM.close();
  }
});

test("launcher settings replace the account strip, restore focus and preserve session actions", async () => {
  const f = fixture(true);
  try {
    await tick();
    f.finish();
    await tick();
    assert.equal(f.document.querySelector(".account"), null);
    const toggle =
      f.document.querySelector<HTMLButtonElement>("#launcher-settings")!;
    toggle.click();
    assert.equal(toggle.getAttribute("aria-expanded"), "true");
    assert.equal(f.document.activeElement?.id, "change-profile");
    const menu = f.document.querySelector("#launcher-settings-menu")!;
    menu.dispatchEvent(
      new f.window.KeyboardEvent("keydown", {
        key: "Escape",
        bubbles: true,
      }) as unknown as Event,
    );
    assert.equal(f.document.activeElement, toggle);
    toggle.click();
    f.document.querySelector<HTMLButtonElement>("#change-profile")!.click();
    assert.ok(f.document.querySelector("#profile-shtabium"));
    assert.equal(f.calls.filter((c) => c === "managed_startup").length, 1);
  } finally {
    f.dispose();
    await f.window.happyDOM.close();
  }
});

test("BYOK without Shtabium session has no logout; an authenticated BYOK session can sign out", async () => {
  const f = fixture(false);
  try {
    await tick();
    f.document.querySelector<HTMLButtonElement>("#profile-byok")!.click();
    f.document.querySelector<HTMLButtonElement>("#continue-byok")!.click();
    await tick();
    f.finish();
    await tick();
    const logout = f.document.querySelector<HTMLButtonElement>("#logout")!;
    assert.equal(logout.hidden, true);
    logout.click();
    await tick();
    assert.equal(f.calls.includes("session_logout"), false);
  } finally {
    f.dispose();
    await f.window.happyDOM.close();
  }
  const signed = fixture(true);
  try {
    await tick();
    signed.finish();
    await tick();
    signed.document
      .querySelector<HTMLButtonElement>("#change-profile")!
      .click();
    signed.document.querySelector<HTMLButtonElement>("#profile-byok")!.click();
    signed.document.querySelector<HTMLButtonElement>("#continue-byok")!.click();
    await tick();
    signed.finish();
    await tick();
    const logout = signed.document.querySelector<HTMLButtonElement>("#logout")!;
    assert.equal(logout.hidden, false);
    logout.click();
    await tick();
    assert.equal(signed.calls.filter((c) => c === "session_logout").length, 1);
    assert.ok(signed.document.querySelector("#profile-shtabium"));
  } finally {
    signed.dispose();
    await signed.window.happyDOM.close();
  }
});

function submit(f: ReturnType<typeof fixture>, password = "password") {
  f.document.querySelector<HTMLInputElement>("#login")!.value = "login";
  f.document.querySelector<HTMLInputElement>("#password")!.value = password;
  f.document.querySelector("form")!.dispatchEvent(
    new f.window.Event("submit", {
      cancelable: true,
      bubbles: true,
    }) as unknown as Event,
  );
}
test("first launch gates startup, clears credential input, and registration stays the local fixture", async () => {
  const f = fixture();
  try {
    await tick();
    f.document.querySelector<HTMLButtonElement>("#profile-shtabium")!.click();
    assert.deepEqual(f.calls, [
      "language_get",
      "appearance_get",
      "backend_mode",
      "launch_profile",
      "session_status",
      "launcher_navigation",
    ]);
    submit(f, "wrong");
    await tick();
    assert.match(f.document.querySelector("#error")!.textContent!, /Invalid/);
    assert.equal(f.calls.includes("managed_startup"), false);
    f.document.querySelector<HTMLButtonElement>("#register")!.click();
    assert.match(
      f.document.querySelector("#continue")!.textContent!,
      /test account/,
    );
    submit(f);
    await tick();
    assert.equal(f.calls.filter((n) => n === "managed_startup").length, 1);
    assert.equal(f.document.querySelector("#login"), null);
    f.phase("relaunching");
    await new Promise((r) => setTimeout(r, 220));
    assert.match(
      f.document.querySelector("#phase")!.textContent!,
      /Relaunching/,
    );
    f.finish();
    await tick();
    assert.match(f.document.querySelector("#phase")!.textContent!, /ready/);
    f.document.querySelector<HTMLButtonElement>("#logout")!.click();
    await tick();
    f.document.querySelector<HTMLButtonElement>("#profile-shtabium")!.click();
    assert.ok(f.document.querySelector("#account-form"));
    submit(f);
    await tick();
    assert.equal(f.calls.filter((n) => n === "managed_startup").length, 2);
    f.finish();
    await tick();
  } finally {
    f.dispose();
    await f.window.happyDOM.close();
  }
});
test("hosted sign-in uses browser SSO and Core provisioning before desktop setup", async () => {
  const f = fixture(false, undefined, undefined, undefined, "hosted");
  try {
    await tick();
    f.document.querySelector<HTMLButtonElement>("#profile-shtabium")!.click();
    assert.equal(f.document.querySelector("#password"), null);
    assert.match(
      f.document.querySelector("#continue")!.textContent!,
      /browser/,
    );
    f.document.querySelector<HTMLFormElement>("#account-form")!.dispatchEvent(
      new f.window.Event("submit", {
        cancelable: true,
        bubbles: true,
      }) as unknown as Event,
    );
    await tick();
    assert.ok(
      f.calls.indexOf("session_access") >
        f.calls.indexOf("session_browser_login"),
    );
    assert.ok(
      f.calls.indexOf("managed_startup") > f.calls.indexOf("session_access"),
    );
    assert.equal(f.calls.includes("session_login"), false);
    f.finish();
    await tick();
  } finally {
    f.dispose();
    await f.window.happyDOM.close();
  }
});
test("an expired hosted session returns to sign-in without flashing a startup error", async () => {
  const f = fixture(
    true,
    undefined,
    undefined,
    undefined,
    "hosted",
    (expireSession) => {
      expireSession();
      throw Error("Shtabium session expired; sign in again");
    },
  );
  try {
    await tick();
    assert.ok(f.document.querySelector("#profile-shtabium"));
    assert.equal(f.document.querySelector("#phase"), null);
    assert.equal(f.document.querySelector("#error"), null);
    assert.equal(f.calls.includes("managed_startup"), false);
  } finally {
    f.dispose();
    await f.window.happyDOM.close();
  }
});
test("close launcher hides only the launcher window", async () => {
  const f = fixture();
  try {
    await tick();
    f.document.querySelector<HTMLButtonElement>("#close-launcher")!.click();
    await tick();
    assert.equal(f.calls.includes("dismiss_launcher"), true);
  } finally {
    f.dispose();
  }
});
test("remembered account skips form, stage polls retain DOM, and Settings logout returns to login", async () => {
  const f = fixture(true);
  try {
    await tick();
    const card = f.document.querySelector(".card");
    assert.equal(f.document.querySelector("#account-form"), null);
    f.phase("helper_store");
    await new Promise((r) => setTimeout(r, 220));
    assert.match(
      f.document.querySelector("#phase")!.textContent!,
      /Opening local Bridge data/,
    );
    f.phase("helper_ipc");
    await new Promise((r) => setTimeout(r, 220));
    assert.match(
      f.document.querySelector("#phase")!.textContent!,
      /Waiting for the helper connection/,
    );
    f.phase("injecting");
    await new Promise((r) => setTimeout(r, 220));
    assert.equal(f.document.querySelector(".card"), card);
    assert.match(
      f.document.querySelector("#phase")!.textContent!,
      /Attaching Bridge UI/,
    );
    f.finish();
    await tick();
    f.logout();
    await new Promise((r) => setTimeout(r, 220));
    f.document.querySelector<HTMLButtonElement>("#profile-shtabium")!.click();
    assert.ok(f.document.querySelector("#account-form"));
    assert.equal(f.calls.filter((n) => n === "managed_startup").length, 1);
  } finally {
    f.dispose();
    await f.window.happyDOM.close();
  }
});
test("launcher opens the widget for guests and signed-in accounts without a contact field", async () => {
  for (const signed of [false, true]) {
    const f = fixture(signed, undefined, undefined, undefined, "hosted");
    try {
      await tick();
      f.document.querySelector<HTMLButtonElement>("#support")!.click();
      await tick();
      assert.ok(
        f.calls.includes("launcher_support_session"),
        f.document.body.innerHTML,
      );
      assert.equal(f.document.querySelector("#support-contact"), null);
      assert.equal(f.document.querySelector("#support-subject"), null);
      assert.equal(
        f.document.querySelector<HTMLTextAreaElement>("#support-message")!
          .disabled,
        false,
      );
      assert(f.calls.includes("launcher_support_session"));
      assert(f.calls.includes("launcher_support"));
    } finally {
      f.dispose();
      await f.window.happyDOM.close();
    }
  }
});
test("launcher support opens with file attachments and closes cleanly", async () => {
  const f = fixture();
  try {
    await tick();
    f.document.querySelector<HTMLButtonElement>("#support")!.click();
    assert.ok(f.document.querySelector(".support-modal"));
    assert.ok(f.document.querySelector<HTMLInputElement>("#support-files"));
    assert.ok(
      f.document
        .querySelector<HTMLButtonElement>(".support-close")!
        .querySelector("svg"),
    );
    assert.ok(f.document.querySelector(".support-emoji-panel-portal"));
    f.document
      .querySelector<HTMLButtonElement>(".support-emoji-button")!
      .click();
    assert.ok(
      f.document.querySelector(".support-emoji-panel-portal.is-visible"),
    );
    const composer =
      f.document.querySelector<HTMLTextAreaElement>("#support-message")!;
    f.document
      .querySelector<HTMLButtonElement>(".support-emoji-panel-portal button")!
      .click();
    assert.equal(composer.value, "😀");
    assert.ok(
      f.document.querySelector(".launcher-support-messages .support-date-pill"),
    );
    f.document.querySelector<HTMLButtonElement>(".support-close")!.click();
    assert.equal(f.document.querySelector(".support-modal"), null);
    assert.equal(f.document.querySelector(".support-emoji-panel-portal"), null);
  } finally {
    f.dispose();
    await f.window.happyDOM.close();
  }
});
test("a removed attachment is excluded and a sent message stays visible in the widget", async () => {
  const f = fixture(false, undefined, undefined, undefined, "hosted");
  try {
    const styles = f.document.createElement("style");
    styles.textContent = readFileSync(
      new URL("../src/launcher.css", import.meta.url),
      "utf8",
    );
    f.document.head.append(styles);
    await tick();
    f.document.querySelector<HTMLButtonElement>("#support")!.click();
    await tick();
    const input = f.document.querySelector<HTMLInputElement>("#support-files")!;
    const file = new f.window.File(["log text"], "debug.txt", {
      type: "text/plain",
    });
    Object.defineProperty(input, "files", {
      configurable: true,
      value: [file],
    });
    input.dispatchEvent(new f.window.Event("change") as unknown as Event);
    assert.match(
      f.document.querySelector(".attachment-chip")!.textContent!,
      /debug\.txt/,
    );
    f.document.querySelector<HTMLButtonElement>(".attachment-remove")!.click();
    assert.equal(f.document.querySelector(".attachment-chip"), null);
    const message =
      f.document.querySelector<HTMLTextAreaElement>("#support-message")!;
    message.value = "Please help";
    message.dispatchEvent(
      new f.window.Event("input", { bubbles: true }) as unknown as Event,
    );
    f.document
      .querySelector<HTMLButtonElement>(".support-send-button")!
      .click();
    for (
      let i = 0;
      i < 20 && !f.document.querySelector('[data-delivery-state="sent"]');
      i++
    )
      await tick();
    assert.ok(f.document.querySelector(".support-modal"));
    const sent = f.document.querySelector('[data-delivery-state="sent"]')!;
    assert.match(sent.textContent!, /Please help/);
    const footer = sent.querySelector(".support-delivery-footer")!;
    assert.ok(footer.querySelector("time"));
    const icon = footer.querySelector('[data-appearance="sent"] svg')!;
    const label = footer.querySelector("[role=status]")!;
    assert.equal(label.textContent, "Delivered");
    const iconStyle = f.document.defaultView!.getComputedStyle(icon);
    assert.equal(iconStyle.width, "10px");
    assert.equal(iconStyle.height, "10px");
    assert.equal(
      f.document.defaultView!.getComputedStyle(label).clipPath,
      "inset(50%)",
    );
    assert.equal(f.calls.includes("widget_send"), true);
  } finally {
    f.dispose();
    await f.window.happyDOM.close();
  }
});

test("launcher support sends on Enter and keeps Shift+Enter available for new lines", async () => {
  const f = fixture(false, undefined, undefined, undefined, "hosted");
  try {
    await tick();
    f.document.querySelector<HTMLButtonElement>("#support")!.click();
    await tick();
    const input =
      f.document.querySelector<HTMLTextAreaElement>("#support-message")!;
    assert.ok(
      input
        .closest(".support-modal")
        ?.querySelector(".support-launcher-composer"),
    );
    input.value = "Please help";
    input.dispatchEvent(
      new f.window.Event("input", { bubbles: true }) as unknown as Event,
    );
    const enter = new f.window.KeyboardEvent("keydown", {
      key: "Enter",
      bubbles: true,
      cancelable: true,
    });
    input.dispatchEvent(enter as unknown as Event);
    assert.equal(enter.defaultPrevented, true);
    for (
      let i = 0;
      i < 30 && !f.document.querySelector('[data-delivery-state="sent"]');
      i++
    )
      await tick();
    assert.equal(f.calls.includes("widget_send"), true);
    assert.ok(f.document.querySelector('[data-delivery-state="sent"]'));

    input.value = "first";
    input.dispatchEvent(
      new f.window.Event("input", { bubbles: true }) as unknown as Event,
    );
    const shiftEnter = new f.window.KeyboardEvent("keydown", {
      key: "Enter",
      shiftKey: true,
      bubbles: true,
      cancelable: true,
    });
    input.dispatchEvent(shiftEnter as unknown as Event);
    assert.equal(shiftEnter.defaultPrevented, false);
  } finally {
    f.dispose();
    await f.window.happyDOM.close();
  }
});

test("handoff serializes rapid clicks, keeps failure visible, retries without startup replay, and permits reopening", async () => {
  let reject!: (reason: Error) => void;
  let attempt = 0;
  const f = fixture(true, async () => {
    if (++attempt === 1)
      await new Promise<void>((_, fail) => {
        reject = fail;
      });
  });
  try {
    await tick();
    f.finish();
    await tick();
    const go = f.document.querySelector<HTMLButtonElement>("#go-to-shtabium")!;
    go.click();
    go.dispatchEvent(new f.window.Event("click") as unknown as Event);
    assert.equal(go.disabled, true);
    assert.equal(f.calls.filter((n) => n === "go_to_shtabium").length, 1);
    reject(Error("Focus refused"));
    await tick();
    assert.match(
      f.document.querySelector("#error")!.textContent!,
      /Focus refused/,
    );
    assert.equal(f.calls.includes("dismiss_launcher"), false);
    assert.equal(go.disabled, false);
    go.click();
    await tick();
    assert.equal(go.disabled, false);
    assert.equal(f.calls.filter((n) => n === "managed_startup").length, 1);
    assert.equal(f.calls.filter((n) => n === "go_to_shtabium").length, 2);
    f.window.dispatchEvent(new f.window.Event("focus"));
    await tick();
    assert.equal(f.calls.includes("launch_snapshot"), true);
  } finally {
    f.dispose();
    await f.window.happyDOM.close();
  }
});

test("automatic close is opt-in, pauses for support, and cannot race a handoff", async () => {
  let finish!: () => void;
  const f = fixture(
    true,
    () =>
      new Promise<void>((r) => {
        finish = r;
      }),
  );
  try {
    await tick();
    f.finish();
    await tick();
    await new Promise((r) => setTimeout(r, 1150));
    assert.equal(f.calls.includes("dismiss_launcher"), false);
    f.document.querySelector<HTMLButtonElement>("#auto-close")!.click();
    f.document.querySelector<HTMLButtonElement>("#support")!.click();
    await new Promise((r) => setTimeout(r, 1150));
    assert.equal(f.calls.includes("dismiss_launcher"), false);
    f.document.querySelector<HTMLButtonElement>(".support-close")!.click();
    f.document.querySelector<HTMLButtonElement>("#go-to-shtabium")!.click();
    await new Promise((r) => setTimeout(r, 1150));
    assert.equal(f.calls.includes("dismiss_launcher"), false);
    finish();
    await tick();
  } finally {
    finish?.();
    f.dispose();
    await f.window.happyDOM.close();
  }
});

test("drag accepts only background left-button presses and ignores controls and support", async () => {
  const f = fixture();
  try {
    await tick();
    const press = (selector: string, button = 0) =>
      f.document.querySelector(selector)!.dispatchEvent(
        new f.window.PointerEvent("pointerdown", {
          button,
          bubbles: true,
        }) as unknown as Event,
      );
    press(".drag-strip", 2);
    press("#support");
    assert.equal(f.calls.includes("start_dragging"), false);
    press(".drag-strip");
    await tick();
    press(".brand-bar");
    await tick();
    assert.equal(f.calls.filter((n) => n === "start_dragging").length, 2);
    f.document.querySelector<HTMLButtonElement>("#support")!.click();
    press(".drag-strip");
    await tick();
    assert.equal(f.calls.filter((n) => n === "start_dragging").length, 2);
  } finally {
    f.dispose();
    await f.window.happyDOM.close();
  }
});

test("Auto restart authorizes setup without another prompt and reports the real restart phase", async () => {
  const window = new Window();
  const document = window.document as unknown as Document;
  document.body.innerHTML =
    '<div class="shell"><button id="auto-restart" role="switch" aria-checked="false"></button><section id="app"></section></div>';
  const options: Record<string, unknown>[] = [];
  let pending = false;
  let finish: (() => void) | undefined;
  const transport: ManagerTransport = {
    async invoke<T>(name: string, args?: Record<string, unknown>) {
      if (name === "backend_mode") return "demo" as T;
      if (name === "session_status") return true as T;
      if (name === "managed_startup") {
        const value = args!.options as Record<string, unknown>;
        options.push(value);
        if (!value.auto_restart)
          return {
            decision: "restart_required",
            restart_inventory: "current",
          } as T;
        pending = true;
        await new Promise<void>((resolve) => {
          finish = resolve;
        });
        pending = false;
        return {} as T;
      }
      if (name === "launch_snapshot")
        return {
          signed_in: true,
          busy: pending,
          phase: pending ? "restarting" : "runtime",
        } as T;
      return undefined as T;
    },
  };
  const dispose = mountLauncher(document, transport);
  try {
    await tick();
    assert.equal(options.length, 1);
    document.querySelector<HTMLButtonElement>("#auto-restart")!.click();
    await new Promise((resolve) => setTimeout(resolve, 500));
    assert.equal(options.length, 2);
    assert.equal(options[1].auto_restart, true);
    assert.equal(window.localStorage.getItem("shtabium.auto-restart"), "true");
    assert.equal(
      document.querySelector("#phase")!.textContent,
      "Restarting Codex…",
    );
    assert.equal(
      document.querySelector('[data-step="2"] .status-label')!.textContent,
      "Restarting Codex…",
    );
    assert.equal(document.querySelector("#connection-choice")!.textContent, "");
    finish!();
    await tick();
  } finally {
    finish?.();
    dispose();
    await window.happyDOM.close();
  }
});

test("restart is opt-in, cancellation preserves Codex, and multiwindow choice sends an exact target", async () => {
  const window = new Window();
  window.document.body.innerHTML =
    '<div class="shell"><button id="auto-restart" aria-checked="false"></button><section id="app"></section></div>';
  window.localStorage.setItem("bridge-auto-restart", "true");
  const calls: { name: string; args?: Record<string, unknown> }[] = [];
  let result: unknown = {
    decision: "restart_required",
    restart_inventory: "42:900",
    instances: 2,
  };
  const transport: ManagerTransport = {
    async invoke<T>(name: string, args?: Record<string, unknown>) {
      calls.push({ name, args });
      if (name === "backend_mode") return "demo" as T;
      if (name === "session_status") return true as T;
      if (name === "managed_startup") return result as T;
      if (name === "launch_snapshot")
        return { signed_in: true, busy: false, phase: "decision" } as T;
      return undefined as T;
    },
  };
  const document = window.document as unknown as Document;
  const dispose = mountLauncher(document, transport);
  try {
    await tick();
    assert.equal(
      document.querySelector("#auto-restart")!.getAttribute("aria-checked"),
      "false",
    );
    assert.match(
      document.querySelector("#connection-choice")!.textContent!,
      /Restart Codex\?/,
    );
    assert.match(
      document.querySelector("#connection-choice")!.textContent!,
      /Windows detected: 2/,
    );
    assert.deepEqual(
      calls.find((c) => c.name === "managed_startup")!.args?.options,
      {
        profile: "shtabium",
      },
    );
    document
      .querySelector<HTMLButtonElement>("#connection-choice .small-button")!
      .click();
    await tick();
    assert.equal(calls.filter((c) => c.name === "managed_startup").length, 1);
    document.querySelector<HTMLButtonElement>("#go-to-shtabium")!.click();
    await tick();
    result = {
      decision: "choose_window",
      windows: [
        { label: "Codex window 1", port: 4000, target_id: "A" },
        { label: "Codex window 2", port: 4000, target_id: "B" },
      ],
    };
    document
      .querySelector<HTMLButtonElement>("#connection-choice .secondary")!
      .click();
    await tick();
    assert.deepEqual(
      calls.filter((c) => c.name === "managed_startup").at(-1)!.args?.options,
      { profile: "shtabium", restart_inventory: "42:900" },
    );
    const choices = document.querySelectorAll<HTMLButtonElement>(
      "#connection-choice .secondary",
    );
    assert.equal(choices.length, 2);
    result = {};
    choices[1].click();
    await tick();
    assert.deepEqual(
      calls.filter((c) => c.name === "managed_startup").at(-1)!.args?.options,
      { profile: "shtabium", port: 4000, target_id: "B" },
    );
    assert.equal(
      calls.some(
        (call) =>
          (call.args?.options as Record<string, unknown> | undefined)
            ?.auto_restart === true,
      ),
      false,
    );
  } finally {
    dispose();
    await window.happyDOM.close();
  }
});

test("restart prompt counts windows rather than processes and discloses mixed/all-non-debug scope", async () => {
  for (const [keep, open] of [
    [2, 0],
    [0, 1],
  ]) {
    const window = new Window();
    window.document.body.innerHTML = '<section id="app"></section>';
    const calls: { name: string; args?: Record<string, unknown> }[] = [];
    const decision = {
      decision: "restart_required",
      restart_inventory: "reviewed-scope",
      instances: 1,
      total_windows: keep + 2,
      close_windows: 2,
      keep_windows: keep,
      open_windows: open,
    };
    const transport: ManagerTransport = {
      async invoke<T>(name: string, args?: Record<string, unknown>) {
        calls.push({ name, args });
        if (name === "backend_mode") return "demo" as T;
        if (name === "session_status") return true as T;
        if (name === "managed_startup") return decision as T;
        if (name === "launch_snapshot")
          return { signed_in: true, busy: false, phase: "decision" } as T;
        return undefined as T;
      },
    };
    const document = window.document as unknown as Document;
    const dispose = mountLauncher(document, transport);
    try {
      await tick();
      const box = document.querySelector<HTMLElement>("#connection-choice")!;
      assert.match(
        box.textContent!,
        new RegExp(`Windows detected: ${keep + 2}`),
      );
      assert.match(box.textContent!, /Windows to close: 2/);
      assert.match(
        box.textContent!,
        new RegExp(`Debug windows to keep: ${keep}`),
      );
      assert.match(box.textContent!, /will not be restored/);
      assert.match(
        box.textContent!,
        keep
          ? /connect to the existing debug windows/
          : /new debug window will open/,
      );
      assert.equal(
        box.querySelector(".secondary")!.textContent,
        keep ? "Close non-debug windows" : "Restart all",
      );
      box.querySelector<HTMLButtonElement>(".small-button")!.click();
      await tick();
      assert.equal(
        calls.filter((call) => call.name === "managed_startup").length,
        1,
      );
    } finally {
      dispose();
      await window.happyDOM.close();
    }
  }
});

test("restart prompt explains a tray-only Codex instance instead of showing zero of zero windows", async () => {
  const window = new Window();
  window.document.body.innerHTML = '<section id="app"></section>';
  const decision = {
    decision: "restart_required",
    restart_inventory: "tray-scope",
    total_windows: 0,
    close_windows: 0,
    keep_windows: 0,
    open_windows: 1,
    close_instances: 1,
  };
  const transport: ManagerTransport = {
    async invoke<T>(name: string) {
      if (name === "backend_mode") return "demo" as T;
      if (name === "session_status") return true as T;
      if (name === "managed_startup") return decision as T;
      if (name === "launch_snapshot")
        return { signed_in: true, busy: false, phase: "decision" } as T;
      return undefined as T;
    },
  };
  const dispose = mountLauncher(
    window.document as unknown as Document,
    transport,
  );
  try {
    await tick();
    const text =
      window.document.querySelector("#connection-choice")!.textContent!;
    assert.match(text, /running in the tray/i);
    assert.match(text, /no open windows/i);
    assert.doesNotMatch(text, /Detected 0 windows/);
  } finally {
    dispose();
    await window.happyDOM.close();
  }
});

test("tray-only Restart all submits the reviewed process identity and settles after one restart", async () => {
  const window = new Window();
  window.document.body.innerHTML = '<section id="app"></section>';
  const calls: { name: string; args?: Record<string, unknown> }[] = [];
  let startup = 0;
  const inventory =
    '{"processes":"13304:639289030159918531","windows":{},"debug_pids":[]}';
  const transport: ManagerTransport = {
    async invoke<T>(name: string, args?: Record<string, unknown>) {
      calls.push({ name, args });
      if (name === "backend_mode") return "demo" as T;
      if (name === "session_status") return true as T;
      if (name === "managed_startup")
        return (
          startup++ === 0
            ? {
                decision: "restart_required",
                restart_inventory: inventory,
                total_windows: 0,
                close_windows: 0,
                keep_windows: 0,
                open_windows: 1,
                close_instances: 1,
              }
            : {}
        ) as T;
      if (name === "launch_snapshot")
        return { signed_in: true, busy: false, phase: "decision" } as T;
      return undefined as T;
    },
  };
  const dispose = mountLauncher(
    window.document as unknown as Document,
    transport,
  );
  try {
    await tick();
    (
      window.document.querySelector(
        "#connection-choice .secondary",
      ) as unknown as HTMLButtonElement
    ).click();
    await new Promise((resolve) => setTimeout(resolve, 20));
    assert.equal(calls.at(-1)?.name, "managed_startup");
    assert.deepEqual(calls.at(-1)?.args?.options, {
      profile: "shtabium",
      restart_inventory: inventory,
    });
    assert.equal(
      window.document.querySelector("#phase")!.textContent,
      "Shtabium ready",
    );
    assert.equal(
      (
        window.document.querySelector(
          "#connection-choice",
        ) as unknown as HTMLElement
      ).hidden,
      true,
    );
  } finally {
    dispose();
    await window.happyDOM.close();
  }
});

test("an expired Shtabium session leaves the in-progress BYOK launch usable", async () => {
  const f = fixture(true, undefined, undefined, "byok", "hosted");
  try {
    await tick();
    f.snapshot({
      profile: "byok",
      signed_in: true,
      shtabium_signed_in: false,
      busy: true,
      phase: "injecting",
    });
    await new Promise((resolve) => setTimeout(resolve, 230));
    assert.ok(f.document.querySelector("#phase"));
    assert.equal(f.document.querySelector("#account-form"), null);
    f.finish();
    await tick();
    assert.match(f.document.querySelector("#phase")!.textContent!, /ready/i);
    assert.equal(f.calls.includes("session_access"), false);
  } finally {
    f.dispose();
    await f.window.happyDOM.close();
  }
});

test("injected logout during startup restores the neutral chooser and ignores a late launch reply", async () => {
  const f = fixture(true, undefined, undefined, "byok");
  try {
    await tick();
    f.logout();
    f.snapshot({
      profile: "shtabium",
      signed_in: false,
      shtabium_signed_in: false,
      sign_out_revision: 1,
      busy: true,
      phase: "runtime",
    });
    await new Promise((r) => setTimeout(r, 230));
    assert.ok(f.document.querySelector("#profile-byok"));
    assert.ok(f.document.querySelector("#profile-shtabium"));
    assert.equal(
      f.document.querySelector(".mode-option[aria-pressed=true]"),
      null,
    );
    f.finish();
    f.snapshot(null);
    await tick();
    assert.equal(f.document.querySelector("#phase"), null);
    f.document.querySelector<HTMLButtonElement>("#profile-shtabium")!.click();
    submit(f);
    await tick();
    assert.equal(f.calls.filter((n) => n === "managed_startup").length, 2);
    f.finish();
    await tick();
    assert.ok(f.document.querySelector("#phase"));
  } finally {
    f.dispose();
    f.window.happyDOM.abort();
  }
});

test("login immediately after injected logout waits for the old launch without replay or conflict", async () => {
  const f = fixture(true);
  try {
    await tick();
    f.logout();
    await new Promise((r) => setTimeout(r, 230));
    f.document.querySelector<HTMLButtonElement>("#profile-shtabium")!.click();
    submit(f);
    await tick();
    assert.equal(f.calls.filter((n) => n === "managed_startup").length, 1);
    f.finish();
    await tick();
    assert.equal(f.calls.filter((n) => n === "managed_startup").length, 2);
    assert.equal(f.document.querySelector("#error")?.textContent, "");
    f.finish();
    await tick();
    assert.match(f.document.querySelector("#phase")!.textContent!, /ready/);
  } finally {
    f.dispose();
    f.window.happyDOM.abort();
  }
});

test("hosted access reconciles automatically and stale runtime readiness cannot bypass the access gate", async () => {
  let reads = 0;
  const f = fixture(true, undefined, undefined, "shtabium", "hosted", () => ({
    state: ++reads === 1 ? "pending" : "active",
    credential_stored: reads > 1,
  }));
  try {
    await tick();
    assert.equal(reads, 1);
    assert.equal(f.calls.includes("managed_startup"), false);
    f.phase("ready");
    await new Promise((r) => setTimeout(r, 4100));
    assert.equal(
      f.document.querySelector("#phase")?.textContent,
      "Preparing Shtabium access…",
    );
    await new Promise((r) => setTimeout(r, 1100));
    assert.equal(reads, 2);
    assert.equal(f.calls.filter((c) => c === "managed_startup").length, 1);
    f.finish();
    await tick();
  } finally {
    f.dispose();
  }
});

test("session management opens Keycloak without duplicating local logout", async () => {
  const f = fixture(true, undefined, undefined, "shtabium", "hosted");
  try {
    await tick();
    f.finish();
    await tick();
    f.document.querySelector<HTMLButtonElement>("#manage-sessions")!.click();
    await tick();
    assert.equal(
      f.calls.filter((c) => c === "session_manage_sessions").length,
      1,
    );
    assert.equal(f.calls.includes("session_logout"), false);
  } finally {
    f.dispose();
  }
});

test("launcher language retains the edited form and remains available after changing connection", async () => {
  const f = fixture();
  try {
    await tick();
    f.document.querySelector<HTMLButtonElement>("#profile-shtabium")!.click();
    const input = f.document.querySelector<HTMLInputElement>("#login")!;
    input.value = "unsent-draft";
    const language =
      f.document.querySelector<HTMLElement>(".launcher-language")!;
    const trigger =
      language.querySelector<HTMLButtonElement>('[role="combobox"]')!;
    assert.equal(language.querySelector("select"), null);
    trigger.click();
    language
      .querySelector<HTMLButtonElement>('[role="option"][data-value="fr"]')!
      .click();
    await tick();
    assert.equal(f.document.documentElement.lang, "fr");
    assert.equal(
      language.querySelector(".launcher-language-label")?.textContent,
      "Français",
    );
    assert.equal(f.document.querySelector("#login"), input);
    assert.equal(input.value, "unsent-draft");
    f.document.querySelector<HTMLButtonElement>("#change-profile")!.click();
    assert.equal(f.document.querySelector(".launcher-language"), language);
    trigger.dispatchEvent(
      new f.window.KeyboardEvent("keydown", {
        key: "ArrowDown",
        bubbles: true,
      }) as unknown as KeyboardEvent,
    );
    assert.equal(trigger.getAttribute("aria-expanded"), "true");
    language
      .querySelector<HTMLButtonElement>('[role="option"][data-value="it"]')!
      .click();
    await tick();
    assert.equal(f.document.documentElement.lang, "it");
    assert.equal(trigger.getAttribute("aria-label"), "Lingua");
    assert.equal(
      language.querySelector(".launcher-language-label")?.textContent,
      "Italiano",
    );
    assert.equal(trigger.getAttribute("aria-expanded"), "false");
    assert.equal(f.calls.filter((name) => name === "language_set").length, 2);
  } finally {
    f.dispose();
    const { applyLanguage } = await import(
      "../../../packages/bridge-i18n/src/index.js"
    );
    applyLanguage({ preference: "en", system_languages: ["en"] });
    await f.window.happyDOM.close();
  }
});

test("an already visible startup failure follows the selected language", async () => {
  const f = fixture(true, async () => {
    throw {
      code: "CODEX_LISTENER_UNCONFIRMED",
      message: "Internal activation diagnostics",
    };
  });
  try {
    await tick();
    f.finish();
    await tick();
    f.document.querySelector<HTMLButtonElement>("#go-to-shtabium")!.click();
    await tick();
    const error = f.document.querySelector<HTMLElement>("#error")!;
    assert.match(error.textContent!, /trusted Codex connection/);
    const language =
      f.document.querySelector<HTMLElement>(".launcher-language")!;
    language.querySelector<HTMLButtonElement>('[role="combobox"]')!.click();
    language
      .querySelector<HTMLButtonElement>('[role="option"][data-value="ru"]')!
      .click();
    await tick();
    assert.equal(f.document.documentElement.lang, "ru");
    assert.match(error.textContent!, /доверенное подключение к Codex/);
    assert.doesNotMatch(error.textContent!, /Internal activation diagnostics/);
  } finally {
    f.dispose();
    const { applyLanguage } = await import(
      "../../../packages/bridge-i18n/src/index.js"
    );
    applyLanguage({ preference: "en", system_languages: ["en"] });
    await f.window.happyDOM.close();
  }
});

test("macOS restart guidance tells the user to quit Codex and retry from Bridge", async () => {
  const { applyLanguage } = await import(
    "../../../packages/bridge-i18n/src/index.js"
  );
  const f = fixture(true, async () => {
    throw {
      code: "CODEX_RESTART_REQUIRED",
      message: "Internal activation diagnostics",
    };
  });
  try {
    await tick();
    f.finish();
    await tick();
    f.document.querySelector<HTMLButtonElement>("#go-to-shtabium")!.click();
    await tick();
    const language =
      f.document.querySelector<HTMLElement>(".launcher-language")!;
    language.querySelector<HTMLButtonElement>('[role="combobox"]')!.click();
    language
      .querySelector<HTMLButtonElement>('[role="option"][data-value="ru"]')!
      .click();
    await tick();
    const text = f.document.querySelector("#error")!.textContent!;
    assert.match(text, /перезапустить Codex.*⌘Q.*повторите запуск в Bridge/);
    assert.doesNotMatch(text, /Internal activation diagnostics/);
  } finally {
    f.dispose();
    applyLanguage({ preference: "en", system_languages: ["en"] });
    await f.window.happyDOM.close();
  }
});

test("a successful tray retry clears the previous snapshot failure", async () => {
  const f = fixture(true);
  try {
    await tick();
    f.finish();
    await tick();
    f.snapshot({
      signed_in: true,
      phase: "failed",
      busy: false,
      error: {
        code: "CODEX_COMPOSER_UNSUPPORTED",
        message: "A non-Codex composer is already open.",
      },
    });
    await new Promise((resolve) => setTimeout(resolve, 240));
    assert.match(
      f.document.querySelector("#error")!.textContent!,
      /Switch to a Codex workspace/,
    );
    f.snapshot({ signed_in: true, phase: "ready", busy: false });
    await new Promise((resolve) => setTimeout(resolve, 240));
    assert.match(f.document.querySelector("#phase")!.textContent!, /ready/i);
    assert.equal(f.document.querySelector<HTMLElement>("#error")!.hidden, true);
  } finally {
    f.dispose();
    await f.window.happyDOM.close();
  }
});

test("a hosted snapshot cannot replace BYOK while the launch step is being read", async () => {
  const f = fixture(false, undefined, undefined, undefined, "hosted");
  try {
    await tick();
    f.snapshot({
      profile: "shtabium",
      signed_in: false,
      shtabium_signed_in: false,
      busy: false,
      phase: "runtime",
    });
    f.document.querySelector<HTMLButtonElement>("#profile-byok")!.click();
    await new Promise((resolve) => setTimeout(resolve, 450));
    assert.equal(
      f.window.localStorage.getItem("shtabium.bridge.profile"),
      "byok",
    );
    f.document.querySelector<HTMLButtonElement>("#continue-byok")!.click();
    await tick();
    assert.equal(f.calls.includes("session_access"), false);
    assert.equal(
      f.calls.filter((name) => name === "managed_startup").length,
      1,
    );
    f.snapshot(null);
    f.finish();
    await tick();
  } finally {
    f.dispose();
    await f.window.happyDOM.close();
  }
});

test("a stale hosted snapshot cannot cancel a newly selected BYOK launch", async () => {
  const f = fixture();
  try {
    await tick();
    f.snapshot({
      profile: "shtabium",
      signed_in: false,
      shtabium_signed_in: false,
      busy: false,
      phase: "runtime",
    });
    f.document.querySelector<HTMLButtonElement>("#profile-byok")!.click();
    f.document.querySelector<HTMLButtonElement>("#continue-byok")!.click();
    await new Promise((resolve) => setTimeout(resolve, 240));
    assert.equal(
      f.window.localStorage.getItem("shtabium.bridge.profile"),
      "byok",
    );
    assert.equal(f.document.querySelector("#profile-byok"), null);
    assert.equal(
      f.calls.filter((name) => name === "managed_startup").length,
      1,
    );
    f.snapshot(null);
    f.finish();
    await tick();
    assert.ok(f.document.querySelector("#go-to-shtabium"));
    assert.equal(f.document.querySelector("#profile-byok"), null);
  } finally {
    f.dispose();
  }
});
