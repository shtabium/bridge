# Windows launcher and tray validation

Unsigned internal candidate; this checklist is not evidence of a passed MVP. Use the local implementation status file for the exact candidate/hash, source revision, Desktop build and existing results. Source documentation updates do not change an already packaged ZIP.

Extract a fresh copy with Shtabium Bridge.exe and its adjacent injection bundle. Run as the normal user with WebView2 available. Build prerequisites and commands belong only in [BUILD.md](../../docs/implementation/BUILD.md); do not rebuild or rerun a visual matrix unless the task needs it.

## Launcher and native preservation

1. With Codex closed, launch Bridge. Check cold launch, readiness and injection into the intended official Codex window. Existing trusted debugging sessions are reused.
2. Check at least two windows in each inventory: all debug, mixed, and all non-debug. The prompt must count native windows (including two in one process), disclose closing/retained/new counts and state loss, and honor Not now. Keep every debug instance; close only confirmed non-debug instances. Mixed: open no replacement. No debug instance: launch one debug window. Do not recreate closed windows or drafts. Verify the exact Restart all action with no debug windows. Old Auto-restart preferences and legacy IPC flags cannot bypass confirmation. Auto-close defaults off; changed process/window/debug scope needs a new decision. Keep other installations/users untouched.
3. Open an ordinary new window from an existing debug window. It must receive its own Bridge UI without a restart, including native `initialRoute` URLs. Test a ChatGPT workspace whose picker mounts late, a current Codex chat/draft that must stay intact, Hide/Quit during preparation, and unsupported auxiliary/remote pages. Record actual startup/attach time separately from compilation; no coding turn may be sent.
4. Choose Shtabium or BYOK. Current Shtabium login is a local fixture, not SSO; no account or credit is created. BYOK launches without requiring Shtabium login or collecting keys in launcher.
5. Open HelpDesk support while signed out and signed in. Verify independent guest history, a shared account conversation between Launcher and Desktop, the 10 MiB attachment limit and an operator reply.
6. Confirm one scoped composer button and no duplicate attachment across navigation/reload. Native draft, attachments, project, approvals and tools remain available. Unknown builds disable unverified mutations without pretending native/diagnostics are unavailable.

## Panel and route controls

- Open/dismiss through the composer button, outside click and Escape; exercise keyboard/focus and the owner's requested theme/layout cases only.
- Check model/route, reasoning/settings, prices/units, unknown usage, balance navigation, fixture top-up/referrals/notifications and support entry points. Fixed tier discounts and developer balance are not live offers.
- A fresh composer is prepared without creating or sending a turn. If Codex cannot switch a saved chat in place, Switch opens a native fork and keeps the original. A lost response is reconciled against the original operation.
- A positively matched native quota CTA is explicit. In acknowledged external mode the matched quota card is hidden; returning native restores it. Do not broadly hide purchase controls or remove unrelated send/sandbox checks.
- BYOK setup is in injected Models/Settings through controlled vault transport, not an obsolete diagnostics form. No secret in shared renderer state, logs or export. Credential/inference probes require the applicable separate authorization.
- Support presence fixtures do not meet the commercial contract: up-to-24-hour response, no online/last-seen/typing. Service/news transport and financial actions remain unverified.

No launch, view change, login/payment callback or route preparation may submit/replay a coding turn. A visible route control does not prove inference or model compatibility.

## Tray and lifetime

1. Left-click opens launcher; right-click opens the quick panel with Show/Hide and Quit. Actual Codex window state drives closed/attached feedback; missing counters remain unknown.
2. Hide/detach removes owned UI and restores native controls without ending Codex. Show reuses a valid target, cold-launches closed Codex or offers the required restart/window decision.
3. Closing launcher hides it to tray; another launch must not create duplicate runtime/tray or restart Codex. Auto-close only hides after confirmed focus; focus failure never triggers restart.
4. Quit stays available during pending operations, bounds cleanup and leaves Codex open. Unconfirmed cleanup is reported honestly.
5. Check source/history/native auth preservation and recovery after the relevant stop/restart case. Restore does not require hosted service availability.

Record exact OS/Desktop/candidate identities, passed/failed/not-exercised steps, sanitized findings and no-send observations. Screenshots are optional; detailed visual acceptance belongs to the owner. See [MVP validation](mvp-validation.md) for broader capabilities, which are not prerequisites for every internal candidate.
