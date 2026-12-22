# Shtabium Bridge — architecture and delivery contract

Revision: 12. Date: 2026-10-23. Status: approved product decisions with implementation in progress. Current artifacts, exact environments and capability limits are recorded in the local implementation status file. No accepted MVP or certified Desktop engine capability is claimed.

## Contents

- [Authority and evidence](#authority)
- [Decisions and alternatives](#decisions)
- [Scope](#scope)
- [Components](#components)
- [Integrated UX](#ux)
- [Desktop integration](#desktop)
- [Conversation continuity](#continuity)
- [Local contracts](#contracts)
- [Gateway and Managed Responses](#gateway)
- [Channels and fallback](#channels)
- [Core and NewAPI](#hosted)
- [Identity and payments](#commerce)
- [Accounting](#accounting)
- [Local data](#data)
- [Security](#security)
- [Restore](#restore)
- [Compatibility](#compatibility)
- [Research gates](#research)
- [Delivery](#delivery)
- [Verification](#verification)
- [Sources](#sources)

<a id="authority"></a>

## 1. Authority and evidence

This is the engineering source of truth for the fresh `shtabium/bridge` implementation. It incorporates the owner's decisions of 2026-10-09: the continuation ladder, Windows-first internal MVP, mandatory early Windows/macOS release, fresh implementation, UI-first delivery, managed Shtabium Responses route, the original demo Cheaper → Official fallback (hosted custom fallback superseded on 2026-10-23), ShtabPay, and English documentation.

The independent API Core contract governs hosted product/account/payment policy; this file governs Bridge's local integration and client behavior. Do not duplicate the backend architecture here.

Current explicit user instructions override this document. `AGENTS.md` defines agent workflow; this file defines architecture; `docs/DOCS.md` explains the product. Historical concepts and reverse engineering remain background, not requirements overriding this contract.

| Evidence label    | Meaning                                                                     |
| ----------------- | --------------------------------------------------------------------------- |
| DECIDED           | Accepted policy for implementation                                          |
| OWNER-REPORTED    | Supplied by owner; not independently exercised here                         |
| SOURCE-VERIFIED   | Found in inspected code or official docs; not Desktop E2E                   |
| PROPOSED CONTRACT | Our interface to implement; not an existing external API                    |
| RESEARCH GATE     | Concrete source-inspection or experiment requirement                        |
| LIVE-VERIFIED     | Executed with recorded OS, Desktop/engine build, Bridge build, and evidence |

Initial documentation baseline (historical):

- Repository: documentation only; no application scaffold or test suite yet.
- managed Shtabium Responses compatibility with Codex Responses and `gpt-6-astra` / `gpt-6.1-sol` is OWNER-REPORTED. Neither has been live-tested by Bridge.
- NewAPI is deployed but incompletely configured. The owner can configure it manually; its checkout will be supplied later.
- A colleague is developing ShtabPay. Its API, wallet/ledger responsibilities, and cashier contracts have not been inspected.
- CodexPlusPlus reference commit: `41048a2c0d687fd126cb12cfbf1a7c533f96d781`. Its code illustrates mechanisms, not certified Bridge compatibility.
- No Desktop build on either OS is currently certified.

<a id="decisions"></a>

## 2. Decisions and alternatives

| ID  | Decision                                                                                      | Alternatives and rationale                                                                                                                                                                                             |
| --- | --------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| D01 | Extend official Codex Desktop                                                                 | A new chat client changes the central promise of preserving the workflow                                                                                                                                               |
| D02 | Native inference bypasses Bridge                                                              | A universal proxy eases observation but makes native dependent on Bridge and broadens OAuth exposure                                                                                                                   |
| D03 | Rust + Tauri + TypeScript, local SQLite                                                       | Electron/Node offers one language; separate native apps duplicate work. Chosen stack fits local process/config work                                                                                                    |
| D04 | Reuse techniques, not Codex++ implementation                                                  | Fork/backend/UI transplant inherits unrelated features and coupling. No Codex++ runtime dependency                                                                                                                     |
| D05 | Integrated UI first, then smallest live backend slice                                         | Commerce-first delays the central experiment; typed mocks unblock UX without pretending readiness                                                                                                                      |
| D06 | Prefer safe-boundary same-thread; recover via fork, then summary/new chat                     | Universal same-thread is unproven. Every branch preserves the original and identifies what changed                                                                                                                     |
| D07 | No automatic coding-turn replay                                                               | Partial execution can have side effects; callbacks and migration prepare the next user-send only                                                                                                                       |
| D08 | Windows 11 x64 internal MVP; macOS Apple Silicon before early external release                | Supersedes macOS-first. Platform boundaries exist from the initial scaffold                                                                                                                                            |
| D09 | One executable managed restart/start and automatic UI injection                               | Owner revised on 2026-10-24: preserve debug instances; confirm closing non-debug instances unless Auto restart is explicitly enabled; launch one only if no debug instance remains; do not restore closed window state |
| D10 | Local Responses gateway for external inference                                                | Direct remote config alone lacks local lifecycle/correlation/control. Provider-native BYOK translation follows the transport contract                                                                                  |
| D11 | Direct Managed Responses developer adapter, then Core/NewAPI                                            | Hosted dependencies do not block the first request. Never distribute a developer upstream credential                                                                                                                   |
| D12 | Token-authorized dynamic routes/models/prices from NewAPI; fixed tiers are developer fixtures | See hosted integration sections and the independent API Core contract.                                                                                                                                                 |
| D13 | Bounded Cheaper-to-Reliable preference where configured; reverse/off supported                | See hosted integration sections and the independent API Core contract.                                                                                                                                                 |
| D14 | NewAPI-owned request isolation and retry policy; no account-wide group mutation               | See hosted integration sections and the independent API Core contract.                                                                                                                                                 |
| D15 | Shtabium pays failed attempts                                                                 | Customers pay only successful delivered inference under accepted pricing. Upstream no-charge-on-failure is owner-reported                                                                                              |
| D16 | SSO, automatic access, Core → hosted Pay for Bridge MVP, referrals/support/news               | See hosted integration sections and the independent API Core contract.                                                                                                                                                 |
| D17 | BYOK and Codex CLI optional after v1                                                          | Shtabium Desktop is the present priority                                                                                                                                                                               |
| D18 | English canonical docs/copy, seven-language Bridge UI, one-way Russian docs adaptation        | One requirements source avoids drift                                                                                                                                                                                   |
| D19 | Local diagnostics 14d, usage detail 90d, daily aggregates 365d                                | No content logs by default; do not change NewAPI logs/settings                                                                                                                                                         |
| D20 | Unknown builds disable unverified mutations                                                   | Do not trade conversation/config safety for guessed compatibility                                                                                                                                                      |

Open deployment/verification inputs: distribution license, actual external service contracts/configuration, measured compatibility, effective prices and model behavior. Financial ownership and first crypto-MVP scope are decided by API Core. Track these in [research](#research); do not invent defaults.

<a id="scope"></a>

## 3. Scope and release definitions

### 3.1 Promise

Preserve official Codex Desktop and add Shtabium models, channel choice, visible cost, and recoverable continuation. Keep native available independently of Shtabium. Show the destination before switching. Native quota is not reset; external access is explicitly chosen. Hosted channel failover is owned by stock NewAPI.

### 3.2 Technical MVP

- Windows 11 x64, official Desktop, managed launcher if needed.
- Complete primary injected UX: route/model/channel controls, panel, quota CTA, continuation dialogs, settings, recovery, loading/error states.
- Clearly marked developer mocks allowed for auth, balance, provisioning, checkout, and not-yet-configured dual-channel routing.
- At least one real Managed Responses coding workflow and verified native isolation.
- Same-thread experiment and functional recovery ladder. Unsupported same-thread/fork must explain limitations and provide actual summary/new-chat continuation, not fake success.
- Separate channel prices/policy representation even before two real routes exist. Mock execution is not evidence of real fallback.
- Protected credentials, operation/config journals, request metadata, restore, and focused tests.

A UI demo is M1, not finished MVP. A text-only model test is not a verified coding workflow.

### 3.3 Early release and commercial v1

Windows 11 x64 and macOS Apple Silicon are mandatory for early external release. Windows-only internal tests/MVP are allowed. Intel macOS, Windows ARM, Linux Desktop, and remote-host injection are initially uncertified.

First commercial MVP requires Keycloak SSO, idempotent user-owned NewAPI access, hosted checkout through Core/`pay-new`, configurable referrals/grants, support and service/news notifications, authoritative NewAPI wallet/receipts and qualified routing/fallback. Each payment rail has a separate activation gate. Platform signing/recovery acceptance remains Bridge-owned.

Per-message/action token/ruble footers are desired, not a technical-MVP blocker. V1 requires conversation spend and useful request/turn detail; unsupported fine-grained allocation must not be fabricated or delay release indefinitely.

Out of v1: BYOK, Codex CLI integration/patching, general protocol translation, arbitrary scripts, marketplace, ChatGPT/LibreChat sync, team wallets, media, and replacement chat UI.

<a id="components"></a>

## 4. Components and ownership

```mermaid
flowchart TB
    UI[Injected Bridge UI] --> Control[Local control service]
    Manager[Tauri manager and recovery CLI] --> Control
    Control --> Adapter[Versioned Desktop adapter]
    Adapter --> Engine[Original Codex engine]
    Engine -->|Native direct| Native[Original native upstream]
    Engine -->|External Responses| Gateway[Local Bridge gateway]
    Gateway -->|Developer test| Managed Responses[Managed Responses]
    Gateway -->|Hosted| Edge[Shtabium inference ingress]
    Edge --> NewAPI[NewAPI wallet, routing and gateway]
    NewAPI --> Upstreams[Configured upstream channels]
    Control --> Vault[OS credential store]
    Control --> DB[Local SQLite]
    Control -->|SSO, policy, balance, checkout| Core
    Core[API Core management] --> Pay[`pay-new`]
    Core -.-> Fiat[Phase two Shtab Pay SBP]
```

Existing-thread rebind is a research gate. The diagram is a target boundary, not proof of an implemented connection. Hosted logical components may share a deployment; microservices are not required.

### 4.1 Component layout

Component boundaries below mix implemented paths and planned test/evidence directories; inspect the actual tree and the local implementation status file for implementation state. Build commands belong only in [BUILD.md](docs/implementation/BUILD.md):

```text
apps/bridge-manager/    Tauri onboarding, settings, secure entry, recovery
apps/bridge-helper/     Rust launcher, control and gateway lifecycle
crates/bridge-core/     domain types, state machines, orchestration
crates/bridge-platform/ Windows/macOS discovery, launch, IPC, vault
crates/bridge-codex/    config, CDP, version adapters, engine integration
crates/bridge-gateway/  Responses, correlation, streaming, cancellation
crates/bridge-storage/  SQLite migrations, ownership/operation journals
crates/bridge-services/ Managed Responses test and hosted Core client adapters
packages/bridge-contracts/ shared/generated contracts and fixtures
packages/bridge-ui/     own reusable controls and formatting
packages/bridge-inject/ bounded injection runtime and Desktop hosts
tests/contracts/       mock/real contracts and sanitized fixtures
tests/e2e/             controlled Desktop and failure scenarios
compatibility/         exact-build manifests and evidence metadata
```

The private Landing project develops and packages the marketing site independently.
It uses the Bridge UI, contracts, and translations from a sibling working tree in
local preview and from a fresh Bridge `dev` checkout in release builds. The
Landing export records both revisions. Bridge Development Studio has no Landing
routes or dependency on its checkout.

Create modules as required by delivery, not empty abstractions to fill this tree. Some boundaries may initially share a crate.

| Component         | Owns                                                                                        | Must not own                                                      |
| ----------------- | ------------------------------------------------------------------------------------------- | ----------------------------------------------------------------- |
| Injected UI       | Rendering, input, view subscriptions                                                        | Secrets, authoritative charges, disk mutations                    |
| Local core/helper | Operations, bindings, credentials references, config                                        | Native tools or hosted wallet truth                               |
| Desktop adapter   | Version-specific launch/CDP/engine interfaces                                               | Pricing and payment processing                                    |
| Local gateway     | External requests, stream/cancel, metadata                                                  | Native inference or independent hosted retries                    |
| Core              | Identity/access, product config, credit history, referrals/support/news; catalog projection | Independent inference debits/retries or a second spendable wallet |
| NewAPI            | Shared spendable wallet, inference admission/debits, routes/models/prices and receipts      | Core's referral journal or native Codex OAuth                     |
| `pay-new`         | USD crypto and RUB YooKassa with separate activation gates                                  | Browser redirect as proof of credit                               |

Start with one local long-lived helper for control and gateway, using separate logical authentication surfaces. Closing manager does not kill active inference. Graceful shutdown rejects new work, drains/cancels requests, and persists recovery state. Codex keeps its own tool execution; Bridge must not create another agent loop or shell executor.

<a id="ux"></a>

## 5. Integrated UX

### 5.1 Surfaces

1. Single Shtabium logo button immediately left of the native composer model selector. The popup is the primary entrypoint; a verified exhausted-quota notification may additionally offer its scoped continuation CTA; transparent resting circle, dark-theme `#464646` hover, native control height. Panel width/left edge match the input surface, separated by 8 CSS px; no shadow. Toggle click, outside click and Escape dismiss it. Styled model/channel option menus support keyboard navigation. The active external route colors the composer launcher green; the panel title logo crossfades to owner-supplied original brand colors on hover, with a two-line italic message. Keep one owned launcher alive across native subtree replacement. Discover placement from editor/form/toolbar structure and semantic control attributes; a missing model-selector attribute or route adapter must not hide it. Retain its last measured position during replacement, then reattach the same node without resetting its menu. UI attachment waits only for the official main document, while thread identity and mutation capabilities remain separate. Use a body-level panel portal for zoom alignment.
2. Shtabium model picker with catalog-driven labels and separate transport IDs for `gpt-6-astra` and `gpt-6.1-sol`.
3. Token-authorized hosted route/model choices and effective prices; current Cheaper/Balanced/Official tiers are developer fixtures. Hosted retries use NewAPI configuration and Bridge does not expose a client fallback control.
4. Popup overview: a compact full-width strip with click-only Balance, lifetime tokens in readable K/M units, and This chat context, tokens and Shtabium spend; chat metrics wrap onto a second line in narrow panels. This chat shows unknown Tokens/Spend as dashes. When only part of the ledger is known, show recorded token/cost subtotals with `+` and explain missing requests; canonical complete totals remain unknown. Context shows unknown until the engine reports it, including immediately after a fork; inherited history must not be presented as empty context. Balance and lifetime totals retain their unknown states. Persist numeric usage independently of renderer navigation, freeze inherited request attribution at fork time and deduplicate lifetime totals. Input/output/cache rates appear in each model option for the selected channel; per-1K/per-1M switch outside the picker. Cheaper and Balanced savings pills compare matching-currency component rates with Official; show one percentage only when input/output/cache discounts agree, otherwise `Lower price`. Tooltip explains model identity, availability and pricing without promising equivalent uptime or unverified model quality. Settings/Top up/Invite & Earn/Support share a compact persistent bottom navigation with individual `#343434` backgrounds, lighter hover, 2 px gaps and no shadows; the row remains transparent. Navigation morphs from its current frame across tabs and Back appearance. Inactive buttons expand to their label width on hover and keyboard focus. The active view stays expanded as text; a circular back button appears to their left outside the main view. On the main view, no space is reserved for Back. Utility views retain the main panel width. The Top up amount form fits its content within the available height. Checkout status uses the main panel’s height, with scrollable content above the persistent actions when space is limited. Settings scrolls above the navigation. Support and Top up dynamically fill the available inner height without fixed inner heights, with hidden but functional overflow scrolling. Send to support, Checkout and the main Switch action each occupy half the full panel width on the right; Support has no Cancel button. Text input focus uses subtle tonal feedback rather than white outlines. Settings groups account, appearance/language and continuity above this navigation. Recovery and diagnostics are not exposed in injected Settings. Top up uses USD for the amount and projected credit. The hosted Pay page owns available payment methods, asset and network details, and transfer instructions. Its editable amount field and up to eight Core-projected presets appear with the exact quote and consent on the same screen. Presets show payment, USD credit and any positive absolute bonus. Built-in examples are labelled indicative until the Core projection arrives. An explicit empty server list takes precedence. A failed policy read pauses checkout and offers retry. A fresh form selects 20 USD. Editing requests a new Core quote for the valid amount while retaining the totals card and labelling the previous credit and bonus until the quote arrives. The renderer uses the supplied absolute amounts and requires fresh consent for the new quote. The header opens paginated Top-up history and returns to the same form. History shows server credit rows with the credit state, date, and separate paid and balance-credit amounts when Core provides payment details. On narrow panels the primary action has its own row above the navigation. Bridge reconciles uncertain order creation before releasing the draft. Back to amount returns from a known order to the amount form. Orders shows the account’s active order count and lists the original order details and available actions alongside History. An empty result disables Orders and explains how to create one. Core enforces the open invoice limit. Exact payable and credited amounts appear in the server-quoted checkout. Development previews cannot create charges or credit.
5. Main action `Switch to Shtabium`. Reserve `Continue with Shtabium` for a source/DOM-verified exhausted-quota action area beside native purchase/upgrade actions. The scoped UI adapter supports this CTA; current live adapter attachment remains a research/acceptance gate.
6. Preserve the selected chat through same-thread switching. A definite same-thread refusal opens a native fork review with a choice to keep, archive, or delete the original after creation. Before a destination change, compressed history can require an editable context review. Cancel keeps the current route.
7. Settings: account, appearance/language and continuity. Ownership-aware restore and diagnostic exports remain local manager/control capabilities, outside injected Settings.
8. Later, token/ruble footers where exact attribution exists.

Account reads start after authenticated session discovery, before utility views open. Coalesce identical reads, bound independent concurrency, and retain account/context-scoped data in memory during revalidation. Background preparation must not acknowledge support messages or notifications. Mutation identities, delivery reconciliation, authoritative money checks and native route boundaries remain separate from read caching. Cold-start/unavailable data remains unknown. Routine provisioning revisions and internal file events do not belong in the customer inbox. Support editing and its local greeting do not depend on history; resolving the destination ticket is a delivery dependency, and first-ticket creation must serialize until its receipt exists. Temporary error content is excluded from retained secondary-view geometry; leaving the view releases fixed heights.

Expandable views opened from the left navigation use their measured content height up to the visible viewport margins. Keep the top aligned with the navigation entry while the view fits below it. Shift up by the overflow when more space is needed and scroll any remaining content inside the view. Use the same height bounds when predicting whether the scrollbar is needed.

Notifications stay open across left controls, preserve list DOM/scroll without replaying the entrance animation, and close through the bell. The full-width detail back arrow sits below the bell on the right. Left-pane scrolling gently dismisses its open model/channel picker; scrolling the picker itself keeps it open. Dropdown gutters appear only on overflow. Notification pane resizing and content fades stay clipped inside their respective surfaces; no floating content clones cross pane boundaries. Injected scrollbar thumbs smoothly grow from 1 to 3 px only when the pointer is over the scrollbar within its 8 px target; wheel scrolling over content keeps the resting thumb. Every overflowing Bridge surface uses the same lower fade, removed at the bottom, and thin animated scrollbar with the default cursor; hover widening takes 380 ms and color interpolation 220 ms. Chromium surfaces, including Settings, reset native scrollbar color/width overrides so the owned thumb animation applies. Closing notifications retains the real pane inside a shrinking track until its fade completes; both endpoints use actual grid gaps and two tracks to prevent a final layout snap.

The launcher chooser uses a primary Shtabium card and a quieter BYOK option. Its full-width introduction leads with the mid-task quota pain in the owner’s direct, irreverent voice, followed by model choice, free test credits and spending visibility. Launcher marketing copy follows current source; it does not expand the qualified model/provider support matrix. A subdued green Recommended caption has no pill background; the test-credit offer remains. Launcher outer corners use 44 px, launcher form/action controls use 40 px height, with compact account/BYOK controls at 36 px and 13 px text/20 px line height. The complete account segmented selector also measures 36 px, including its padding. Account navigation uses an owned 16 px SVG back arrow, a brighter hover/focus label and an underline spanning label and arrow with a 4 px leading inset, revealed from right to left without a filled hover surface. Launcher/Support close controls use centered 16 px SVG X marks with a 2-unit stroke. Dedicated steps use a 24 px section gap and the account form uses 20 px between fields/actions. Support form/message scrollbars share injected UI hit testing, an 8 px track and 380 ms inset/220 ms color transitions. Selecting either hides the chooser and opens a dedicated account or BYOK launch step with Back. Account tabs preserve editable inputs; leaving authentication removes credential fields. The account strip is replaced by a gear menu left of the launch switches, with Change connection and session-dependent Log out. The gear uses a persistent circular background, a resting icon tone mixed 30% toward primary foreground, brighter hover and a 12 px gap before the first launch switch; the two switches retain their own spacing. Progress headings have no empty two-line reservation and use equal 28 px gaps between heading and description, above the readiness group and between that group and the launch action. The downward menu remains within launcher bounds and supports keyboard dismissal/navigation. Account actions have extra separation from the final field. The owner requested removal of the inline local-preview credential disclaimer; registration remains a local fixture with no production signup or free-credit entitlement.

Logout clears the local session and detaches injected UI without foregrounding the launcher; the neutral BYOK/Shtabium chooser is available from the tray when the user explicitly opens it. Existing native authentication and chats remain intact. Both launcher and injected logout use the same helper cleanup; BYOK alone never supplies a Shtabium session or a logout action. Lifecycle requests retain renderer ownership checks but tolerate concurrent chat revisions. Lost logout replies reconcile the original operation ID; the retained account action recovers from rejection or timeout. Support emoji grids account for padding and scrollbar width, align from the trigger on the left and clamp inside the popup and viewport. Operation reconciliation is automatic, bound to the initiating conversation/composer and never presented as a manual Resume switch/check-operation task. Only positively rejected, unstarted mutations may be retried under a fresh operation ID; unknown outcomes reconcile the original ID without replay.

The title-logo message cycles through five tips on click, wraps to the original tip and retains its session index across menu redraws. Switch to Codex has white text. The handshake button between Top up and Support opens Invite & Earn. It shows a personal link, locally generated QR with PNG export, available referral balance, lifetime earnings, anonymized referrals and expandable rules. It uses the global display currency without changing accruals. Its header expansion reuses Settings sizing/transitions and the Model settings intrinsic-content height bound; its dialog uses the common scrollbar and hides it when expanded content fits. Native details open/close changes invalidate the intrinsic measurement. The referral description and rules are configurable plain text rendered by Core. Bridge reads the public policy on entry, including when signed out, and omits unconfigured or unavailable copy. The typed demo fixture remains isolated from hosted policy and real account money. Launcher and tray windows fit their measured content via an origin-validated bounded native resize; the tray uses one divided Balance/Usage strip and no scroll surface. Launcher fitting responds to account/status/error changes and does not restart Desktop.

Per-model parameter descriptors (key, kind, choices, numeric bounds, provider default, group and help text) drive the compact reasoning mode controls and staged advanced Model settings form. A fixed-size gear sits left of reasoning effort; Standard/Pro sits right where supported. The full Standard/Pro capsule toggles on any click and animates only when its value changes. Advanced fields use a compact two-column layout, owned keyboard-accessible option menus and per-field help. Rust validates every override against the bundled catalog before route preparation or next-request preference updates. Preferences can change during active output/tools; persisted exact-thread bindings affect subsequent API admissions, while already admitted requests retain their immutable parameter snapshots. No native thread-setting mutation or turn submission occurs for these preference updates. Gateway serialization preserves native tool/context bodies while applying only catalog-approved external model fields. Hosted catalog descriptors now feed the same model controls. The helper validates parameter IDs, values, bounds, steps and allowlisted Responses wire paths; exact-thread preference changes affect only future gateway admissions. Unsupported server controls remain unavailable. The form can represent legacy sampling fields without advertising support for those fields or adding model IDs to the current routing allowlist.

Respect native themes, keyboard/focus behavior, accessible labels, and narrow windows. Mount owned sibling roots. An acknowledged Shtabium route replaces the visible native model selector with a persistent context/spend pill in the previous pill’s 117 px width and native height. Show current engine-reported occupied/available context with a ring, plus the recorded conversation cost in the main menu’s display currency. Never substitute cumulative request tokens or reprice historic cost from a newly selected channel/model. Unknown values stay unknown; show estimates, pending costs and inherited attribution explicitly, with precise values available on hover/focus. Color the active external launcher green and update the pill in place, including usage-only events; restore native controls on native selection/detach. Keep a second entry below the main navigation rail destinations; it opens the same panel even without a composer. Recognize the Codex-backed editor in both Codex mode and ChatGPT Work through its verified native scope and composer marker. Preserve the active mode during attachment. Hide the composer entry when that editor is absent, including voice/recording, and do not attach it to the ordinary ChatGPT Chat composer. Without a visible Codex composer, disable Switch with `Composer unavailable`. Store explicit global mode preference for new composers only; existing chats display their actual route. Fresh selection arms only the exact source-qualified composer and creates no thread until its first native user submission. Preserve native prompt/attachment references, project/policies, title and callbacks; pause the created-child callback before its first turn until the helper validates and durably binds that child. Failed or timed-out setup cannot replay a turn. All Bridge hints use rounded owned surfaces with wrapped text; the composer launcher hint appears above its button and says `Shtabium mode is on` for an acknowledged external route, `Preparing Shtabium mode` during preparation and `Shtabium` on native. The context/spend hover uses a compact tray-style surface with header, context meter, spend state and scoped notes; usage explanations support focus as well as hover. Do not change Codex locale or remove native model choices. In a positively matched exhausted-quota card, show a continuation CTA occupying half the card width on native routes; hide the card on acknowledged Shtabium routes and restore it on native selection/detach. Scope the installed native subscription-quota predicate to each acknowledged external composer; preserve native quota and all non-quota submission checks. A native fork used by Switch keeps the source and opens the new chat with inherited history. Resolve missing native models from actual Codex settings/model catalog.

Canonical hosted credit is USD, normally displayed as dollars; optional display currencies/coefficient settings and per-1K/per-1M token units affect presentation only. The current USD/RUB development coefficient is a fixture. These are display choices, not changes to canonical charges. The default compact view prioritizes the current route, channel and balance over technical counters.

The launcher Support form requires an explicit reply `Contact` (email or public Telegram username/link) for signed-in and signed-out users, with inline frontend syntax validation. It replaces the subject field. Contact validation does not verify account existence or delivery; the current form has no connected support transport.

BYOK probe results are observations, not routing permissions. Untested models and temporary probe failures (including HTTP 429) must not lock configured models or silently substitute another model. Saved credentials are resolved again from the OS vault before forwarding; missing, rejected and revoked keys remain actionable failures. Changing the BYOK model/provider while external mode is active applies the exact choice through the existing scoped route transition, including an armed fresh composer, without sending a coding turn. Native mode stages the selection until the explicit switch. Probe history does not gate compaction model selection; configured protocol, prices and context/body limits still apply.

Bundled catalog updates add newly introduced models to saved providers that still use the official connection settings. Saved models keep their custom settings. Earlier deletions are respected. The next configuration save records the applied catalog revision so later deletions persist.

### Bridge interface languages

The approved Bridge UI languages match the landing: English (en), Simplified Chinese (zh-Hans), Ukrainian (uk), Russian (ru), German (de), French (fr) and Italian (it). The Language control sits beside Theme in injected Settings; the launcher also exposes the preference before sign-in. Language names use their autonyms, without flags. System default follows the ordered OS language preferences; unsupported languages fall through to the next supported preference, then English. Traditional Chinese is not silently treated as Simplified Chinese. A manual choice takes precedence.

The shared packages/bridge-i18n package owns stable message IDs, English canonical text, six adapted catalogs, ICU plural/select messages and generated typed arguments/precompiled ASTs. Native tray/menu text is generated from the same catalogs. Never concatenate English plural suffixes or infer translations from arbitrary DOM text. Repository-owned bundled model descriptors may use exact provenance-qualified catalog labels; custom/provider labels, model IDs, news and conversation content retain their original text. Bridge helper errors use typed codes for localized guidance and retain original payloads for diagnostics/recovery.

A protected local language.json file with its own compare-and-set revision is authoritative across manager/helper processes. Language changes use a dedicated generation-bound local preference channel with stable operation IDs and compare-and-set language revisions, independent of conversation operations and their mutex. Uncertain replies reconcile by reading without repeating writes. Explicit validation rejections before acceptance are terminal, never pending route operations. Renderer localStorage is a startup cache only. The checkout operation journal is held in the helper's protected SQLite database, keyed by installation and customer rather than window; the helper persists each mutation identity before calling Core. A readable legacy renderer journal may be imported once. Without a journal, the helper checks Core's owned recoverable-order list before any new quote; if Core cannot answer, checkout remains blocked. Injected windows receive content-free preference observations; manager surfaces read the preference independently of status/hosted RPCs. Changing language never modifies native Codex configuration, OAuth, inference routing, conversation content or account entitlements.

Retained text/attribute bindings update Bridge-owned nodes in place: no view remount, draft reset, attachment loss or operation replay. Set lang only on Bridge roots in the injected document; standalone manager windows own their document language. Preserve focus, selection and scroll, and remeasure content through the existing fitting/positioning mechanisms. Intl formats display numbers/dates while stored API amounts retain their canonical decimal representation. Support controls are localized; automatic support-message translation is outside MVP. Native build/packaging and visual acceptance remain owner-run checks for this implementation.

### 5.2 Truthful states

| State                            | Behavior                                                                                                                                       |
| -------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| Connecting                       | Progress without claiming external route readiness                                                                                             |
| Unsupported build                | Safe diagnostics/native available; unverified mutation disabled                                                                                |
| Signed out                       | Sign-in, no fabricated balance                                                                                                                 |
| Provisioning                     | Resume original operation; no repeated account creation                                                                                        |
| Ready                            | Destination/model/channel and prices                                                                                          |
| Active turn / approval           | A user-selected switch stops the scoped turn and approval wait; preserve policy                                                                |
| Applying / reconciling           | Stable operation ID; no duplicate transition                                                                                                   |
| External selected, not observed  | Distinguish binding selection from successful inference                                                                                        |
| Continuation incompatible        | Explain; offer fork; original preserved                                                                                                        |
| Fork failed/unavailable          | Offer automatically prepared summary/new chat                                                                                                  |
| Stale balance                    | Last successful value/time; server still checks admission                                                                                      |
| Payment received, credit pending | Reconcile order, do not suggest another payment                                                                                                |
| Missing usage / pending charge   | `Usage unavailable` / `Pending`; known chat subtotals use `+`, unknown Tokens/Spend use dashes; only Context retains its explained visual zero |
| Mock mode                        | Persistent `Development preview`; no real charge/entitlement claims                                                                            |

Final recovery copy: `Sorry, we couldn't continue or fork this conversation. Start a new chat with a summary of this conversation?` Expand technical details separately.

### 5.3 UI-first contract

Implement real injected layout against a typed `BridgeClient` and deterministic mock scenarios. Mock/live clients use the same operations/results/events. Explicitly select development mocks; prohibit mock credit/auth in production builds.

The delivery order remains real Desktop injection in M1, then a live managed Shtabium slice before expanding commerce. A standalone preview is useful but not injection acceptance; current results and the next incomplete gate are in the local implementation status file. Investigate continuity alongside integration without blocking independent UI work.

Hosted failover follows the configured NewAPI policy. Native-to-external routing is a separate explicit choice. Auth/payment callbacks update state; they do not confirm a pending switch or send a turn.

<a id="desktop"></a>

## 6. Desktop integration

### 6.1 Attach and launch

1. Discover official package/bundle and current process identity.
2. On the Windows Bridge entrypoint, validate the supported installation and bundled UI assets. Preserve all already-running official debug instances with a trusted loopback CDP listener and attach each supported main window. If non-debug instances also exist, show the exact detected/closing/retained/opening window counts and require explicit confirmation for close operations unless the launcher Auto restart preference is enabled. Revalidate reviewed process lifetimes and stop only the current user's exact official non-debug main processes. In a mixed inventory open no replacement; when no trusted debug instance exists, close the confirmed non-debug instances and launch one debug window. A cold launch requires no restart confirmation. MVP deliberately does not capture/recreate closed window state, chat paths, geometry or drafts; disclose that loss before closing.
3. When launch is needed, launch official Codex once with loopback debugging. Poll read-only readiness and inject automatically. Host the local runtime through the same executable’s private service mode; no separate helper executable/startup task is distributed.
4. Attach every supported main renderer across all trusted listeners. Prefer a focused or previously active target for foreground handoff. Bind each exact listener/target/document generation; each window owns a separate route/session/preparation projection. Exclude embedded browser, quick-chat, remote/unknown host, and auxiliary targets unless separately supported.
5. Install minimal binding/owned scripts with generation IDs and disposers.
6. Reconnect with bounded backoff and revalidate identity after updates/reloads. Old sessions cannot resolve new-generation operations.

MVP may reimplement Codex++'s documented external-launch/CDP technique; it must not require Codex++. An arbitrary process without a suitable endpoint is not assumed injectable. Trusted-listener reuse avoids a restart; it does not qualify attachment to arbitrary non-debuggable processes.

The internal development launcher starts hidden in the tray and becomes visible only after an explicit user action. Hosted mode uses system-browser Keycloak Code + PKCE and Core registration/provisioning, with credentials stored only in the OS vault. Explicit demo mode retains the local `login` / `password` fixture and protected versioned marker, never the password. The helper still reports `access_pending`, grants no hosted entitlement/credit and leaves checkout disconnected. This fixture is for internal frontend candidates, not production authentication. Subsequent opens show the remembered account and actual content-free helper stages. Login gates launch/injection; Settings logout clears the marker, stops new gateway admission without replaying/cancelling active turns, disables auto-attach, disposes owned UI and leaves the chooser available in the tray. Native OAuth/history stay intact. Reload cannot repeat a restart; an uncertain result offers listener-only reconciliation. Listener discovery restricts process queries to the exact official executable; the launcher reuses its ready CDP session for injection and readiness polling. No fixed phase delays or progress percentages are fabricated. Hosted sign-in follows section 12; deployed SSO/provisioning and native Windows acceptance remain unverified. Hosted catalog/wallet reads use Core observations, while demo prices, wallet, referrals, chat and notifications cannot appear as production results. A second launcher never wakes or foregrounds the existing one; it only reports an explicit ownership error when the build cannot be qualified. Different or unverifiable versions show an explicit startup error; never silently forward a new build to an old GUI. Validate the packaged injection as nonempty UTF-8 before closing or launching Desktop; packaging enforces the same validity checks. Report its byte size diagnostically without an arbitrary admission ceiling.

The owner revised MVP window handling on 2026-10-24: launcher and tray preserve debug instances and confirm closing non-debug instances unless Auto restart is explicitly enabled. The owner restored explicit Auto restart authorization on 2026-10-25: the launcher preference defaults off and uses a new stored key; when enabled, privileged control may restart the freshly verified non-debug scope without another prompt. All-non-debug confirmation uses `Restart all`; mixed inventories explicitly close only non-debug instances. Auto-close retains its visible label/help and defaults off. Count actual native main windows, not Electron processes. Bind the reviewed process/window/debug scope to confirmation; changed scope requires a new decision. With any retained debug instance, launch no replacement. Otherwise launch official Desktop once with debugging access, without sending New Window restoration messages. Do not attempt to restore closed windows, routes, geometry, drafts or attachments; disclose possible work/draft loss. Newly opened ordinary windows within a debug instance use the existing CDP listener and must receive independent generation-scoped injection. Accept only inspected ordinary `initialRoute` values in both CDP/frame validation and the injected host guard; keep remote, auxiliary, duplicate and unknown query parameters excluded. For a ChatGPT workspace, retry the scoped Codex picker as it mounts; an already visible Codex composer/chat stays in place. Workspace readiness failure must not trigger another Desktop restart. Native TCP/process/user/session checks replace PowerShell in frequent listener discovery; cache the validated installation for background scans and rediscover after an installation-path change. UI progress reflects actual phases; no timing or startup-speed claim follows merely from removing work in source. Provider switching and inference never implicitly restart Desktop. Closing the manager hides it to the Windows tray. Right-click opens a shadow-free Bridge-owned webview tray panel matching the injected UI; its allowlisted Rust commands expose Show/Hide Shtabium in Codex (attach/detach), local estimated balance, deduplicated lifetime usage and quit. Show rediscovers and validates the existing listener, cold-launches debug Codex if closed, or opens the launcher for an explicit restart/window decision. Actual window presence drives the Codex is closed state and clears stale Showing feedback; a cleared cached port after Hide does not disable Show. The tray uses background focus feedback without a white outline or automatic button focus. Show/Hide remains open with animated pending feedback and a 0.8-second success confirmation with custom SVG status marks and transform/fade transitions before restoring its action; success feedback never blocks the reverse action; all stats/button/separator gaps match its 16 px padding. Outside click/focus loss and Escape close the tray panel. Quit always remains actionable during other operations and IPC failures, bypasses the launch lock, cancels pending attach, and bounds runtime/UI cleanup before exiting Bridge while leaving Codex open. A protected identity-scoped exit signal covers an unresponsive helper; unconfirmed cleanup is not reported as confirmed. Windows IPC accepts bounded concurrent requests so a long readiness wait cannot monopolize Status/Hide/Quit.

The launcher starts hidden in the tray and background sign-in/profile/lifecycle work never foregrounds it. A verified browser sign-in explicitly initiated from the launcher restores and attempts to focus that same window once, after secure session persistence and before access preparation; background refresh and reauthentication do not take foreground authority. Explicit tray or launcher actions may show it; auto-close remains opt-in and pauses for support and pending actions. Explicit Go restores/opens Desktop, keeps the foreground handoff in the manager, confirms native foreground focus, then hides Bridge surfaces. A denied focus leaves the launcher hidden or visible according to the user's last explicit action and does not turn a valid connection into a restart. Only a missing trusted debug listener invokes managed setup; focus denial never triggers a restart. Activation validates exact executable/session and main-frame eligibility, uses asynchronous show, respects native modal dialogs and never changes foreign window styles/enablement or synthesizes input. If ordinary activation fails, it temporarily joins the foreground/target input queues only around synchronous activation and detaches before returning. Pending attach uses a serialized connection claim plus a UI-intent epoch; Hide/logout/shutdown invalidate it before injection. Reconnect keeps bounded backoff without a permanent retry cutoff and never replays launch or inference.

Windows: handle AppX/package identity, changing paths, non-elevated activation, pinned shortcuts, ports, and updates. Before the manager obtains its singleton or starts the private service, an elevated entrypoint relaunches the same executable through the ordinary interactive shell. Verify the shell and suspended child have the same user and session, and resume only an ordinary child. A missing or foreign shell token blocks startup with localized recovery guidance. Read-only listener inventory retains executable, owner and session checks regardless of the caller’s elevation. macOS: discover bundle identity, running instances, arguments, and signed bundles. Never rewrite the official bundle/executable.

Desktop identity is platform scoped behind the same `DesktopInstallation` and
`EndpointAuthority` contract. Windows retains AppX identity validation; macOS
uses bundle/executable semantics and standard user application roots without
reusing Windows package assumptions. The route layer receives only the verified
installation, listener, target and renderer generation, so platform-specific
discovery cannot silently change provider or thread ownership.

`Context` carries the optional target and renderer-generation identity once a
session is attached. The helper binds these fields before the first injected
IPC request, and adapter validation rejects a request whose target or renderer
generation differs. The renderer generation is CDP's unique main execution-context
identity, rather than a process/target label that survives reload. Native calls,
UI installation, replies and cleanup target the captured unique execution worlds;
a stale session cannot evaluate cleanup or route code in a replacement document.
An existing session selects its exact target even when another main window opens;
unbound discovery selects an eligible main window and schedules the remaining eligible windows. Renderer requests select their server-attested projection; attaching a second window never invalidates the first. Usage notifications use a shared epoch observed independently by every window. Reattachment discovers
a fresh document generation and discards renderer-local preparations while keeping
operation journal results for reconciliation. Pre-attach fixtures may omit the
identity fields; they cannot authorize a privileged route mutation after attach.

The 2026-10-11 panel refinement locates the nearest native flex row around `[data-codex-intelligence-trigger="true"][data-composer-navigation-target="reasoning"]` within that scoped surface and inserts the owned root before its model wrapper, outside intervening block/contents wrappers. The native row supplies the 4 px inter-control gap. This marker and geometry were verified in the running Windows Desktop; broader hand acceptance remains open. Current Windows UI probe uses a unique `[data-codex-composer][contenteditable="true"]` editor to locate its enclosing `[data-composer-layout][data-composer-surface-variant]` surface, then mounts Bridge-owned UI in the surface’s parent, outside the native editor. This structure was observed live on package `26.1007.2314.0`; it establishes neither thread identity nor engine mutation authority. Missing or multiple editors reject attachment. See the checkpoint evidence for actual mount/cleanup results.

### 6.2 Runtime lifecycle

- Own minimal runtime; no arbitrary user scripts.
- Mark roots; targeted MutationObservers, bounded reconciliation, generation guards, and full cleanup.
- Business state lives in Rust; renderer/DOM state is disposable. Native host-client methods return asynchronous remote proxies; await results before reading properties or passing data through structured-clone IPC. Use the native client for request scheduling and complete/chunked replies, and the native Fork operation for child hydration, project placement and metadata. Retain only bounded identity/settings receipts across the helper boundary.
- Avoid repeated full-DOM scans and dependence on one minified class name.
- Private app-server access uses verified runtime capabilities; DOM injection alone does not prove engine control.
- Validate every privileged binding's schema, size, deadline, context, and permissions in Rust.
- Shadow DOM is style isolation, not a security sandbox.

The route runtime is capability based. `DesktopUiSession::install` mounts the
Bridge transport and owned UI before attempting native route discovery, so a
changing or unavailable Desktop route boundary cannot remove account, balance,
checkout, diagnostics, or native Codex access. A renderer-generation-scoped,
read-only behavioral diagnostic records composer, protocol, and resource
evidence. Route discovery is a separate retryable operation represented by a
typed capability graph (`readRoute`, `findVisibleComposer`, fresh-composer arm
and disarm, native creation interception, saved-conversation fork/navigation,
and reconciliation). The graph is invalidated with the renderer generation;
failed discovery remains an explicit unavailable state and never silently
routes a user-selected Shtabium request to Native. Resource inspection uses a
bounded parallel import cache only as a transitional evidence path; future
protocol or behavior boundaries can satisfy the same graph without changing
UI or control-plane contracts.

Declarative `CapabilityPlan` records carry a runtime fingerprint, required
capabilities, invalidation events, payload digest and signature. The Rust route
layer verifies the canonical payload digest and Ed25519 signature using a
trusted public key supplied by the signed Bridge update channel before
`CapabilityGraph` accepts it; plans contain no executable renderer code and
are rejected when observed runtime evidence does not match.

Accepted plan metadata is persisted through Bridge SQLite's protected,
allowlisted metadata channel under the full runtime fingerprint. Loading is
untrusted and requires signature verification again; retention and diagnostics
never include plan code, prompts, responses, tool arguments or credentials.

When route discovery is unavailable during attach, the helper records a
redacted compatibility incident in the same channel. It includes only OS/arch,
Desktop identity, Bridge version, runtime/renderer generations, capability
stage, stable error class, bounded resource count and correlation ID. Recording
the incident never blocks UI attach or native Codex availability.

Behavioral module classification first identifies the semantic host-client
boundary, then probes only typed atoms in the matching root scope. RPC access
uses a scope proxy with direct mutations, store writes and subscriptions blocked;
discovery does not invoke unrelated exported functions. Bridge supplies its own
derived quota selector and discovers the native subscription predicate from its
auth/account/rate-limit relationships in the current local module source. The
module's export graph resolves the observed object; no fixed export names or
build table are stored. Missing or ambiguous evidence rejects the mutation.
On the Rspack renderer the adapter keeps the native quota atom's identity so
the already mounted send-reason selector updates for both Send and Enter.
The Jotai store dependency operation is verified on disposable Bridge atoms
before it attaches a route revision to the existing native dependency graph.
Only an acknowledged local external route releases the native subscription
quota condition. Detaching restores the owned reader and notifies the same
subscribers. The older resolver path still refreshes its scoped readers on
route, quota, composer and relevant control changes. Native submission owns
all other blockers. Bridge does not submit or replay input.

The visible editor's fiber ancestry identifies the composer and its submission
owner without component-name matching. Saved-fork navigation uses the native host-message dispatcher with explicit local thread selection, without rebinding the source composer. An older Bridge saved-to-saved alias is repaired only to the child’s own canonical identity through the uniquely identified native identity mapper; provisional first-Send identities are preserved. The creation boundary
is installed and verified without starting a conversation, and owned descriptors
are restored on disposal. Module imports use finite batch/operation deadlines;
CDP distinguishes short reads from awaited route operations.

The current-provider admission coordinator discovers the native request-client queue from already instantiated exports by behavior. It serializes local provider-sensitive operations across installed windows with an engine-scoped Web Lock before native queue accounting. The focused window's active chat owns the persistent provider selection; other chat admissions temporarily select their exact provider and restore the focused intent after a definite native reply. No version allowlist, fixed-delay toggle, message replay or inference proxy for native routes is allowed. Unknown outcomes fence later provider changes until the matching native receipt reconciles them. The native provider definition, OAuth and admitted requests remain separate from this scheduling selection.

Automatic Desktop metadata is a separate operation from coding inference. On the qualified Windows runtime, intercept metadata/text/Git generation at its native service boundary and use the existing lightweight, tool-free native text generator for titles, descriptions and summaries. Native metadata inference stays direct to Codex, including when a quota snapshot is exhausted. The owner-authorized metadata fallback requires a definite, observed native admission refusal and an unchanged, identified external source; it is never inferred from local quota, an empty response, cancellation or an uncertain transport outcome. Freeze the source for that operation, serialize provider admission through the existing coordinator, and restore the focused provider after the operation. Do not forward OAuth through Bridge or start/replay a coding turn. Generic helpers that hide their failure cannot authorize a paid fallback.

### 6.3 Configuration

Treat `CODEX_HOME`, layers, environment overrides and project requirements as user-owned. Add a unique custom provider; never redirect native base URL to localhost or override reserved built-in providers.

Illustrative provider fragment to validate against the exact engine:

```toml
[model_providers.shtabium_bridge]
name = "Shtabium Bridge"
base_url = "http://127.0.0.1:<allocated-port>/v1"
wire_api = "responses"
```

This is not complete install configuration: runtime allocates the port and establishes scoped local authentication. Prefer supported command-backed auth or controlled child environment after schema validation. GUI launch does not necessarily inherit shell environment. Upstream secrets must not appear in catalogs or renderer state.

Use structured TOML editing, protected backup, locking, current-hash checks, atomic replacement, and field-level ownership. Journal provider selection independently from provider definitions, retaining the original field (including absence), last owned write and operation ID. Restore only owned selection on release/startup and preserve foreign edits; catalog refresh must not reset the focused selection. Preserve unrelated fields/comments. A text “managed block” alone does not solve top-level/table conflicts. Persist each sealed thread provider definition before creating/arming its route, with typed field ownership and protected preimage backups. Retain the gateway port across restarts and fail on a busy retained port. Restore routes from Bridge metadata and command-backed OS credentials; legacy repair may read only the bounded metadata header of an exact saved rollout. Disk changes do not prove loaded-thread rebind. A second standalone app-server cannot be assumed to control Desktop's active engine.

<a id="continuity"></a>

## 7. Conversation continuity

### 7.1 Identity and safe boundary

Key routes by `(installation_id, host_id, thread_id)`. Track `session_id` independently when available; forks may have distinct thread/session identities. Defaults apply to future threads, not unidentified current requests.

Persist current/desired route, model, channel policy reference, revision, native binding reference without OAuth, and operation state. Process generation invalidates stale state after restart.

A safe boundary has no active turn, unresolved approval, executing tool, or in-flight request associated with a same-thread binding mutation. The switch action is available after the current turn settles. On supported Desktop builds, reserve admission for the selected thread, verify that it is idle, detach its Desktop subscriber, and resume the same ID with the destination provider. Authorize only the exact resume RPC invocation. If the renderer cannot identify the asynchronous resume request, refuse the in-place switch before detaching and offer the native fork. Verify effective provider/model, cwd, permissions and complete history before committing. A definite refusal releases the pause once the original provider, identity and history are confirmed and active permissions are equal or demonstrably narrower. The user’s Switch action then authorizes a native fork with the original kept. An uncertain reply stays paused for reconciliation and never authorizes a second mutation or fork. Native `forkConversationFromLatest` remains the fallback when same-thread is unsupported or history/policy proof fails. Do not approve tools, send a hidden turn, replay turns or rewrite IDs. Work already performed is not undone, and an unconfirmed Stop is not a claim that execution ceased.

```text
preparing -> applying native fork -> verifying child -> committed
                 |                       |
                 +-> failed              +-> indeterminate/reconcile
```

Switch reconciliation reads acknowledged native settings/history; it must not use a bare resume as a status read. A definite JSON-RPC rejection restores the original Desktop lifecycle. Where rollback leaves only demonstrably narrower permissions, retain the acknowledged policy and verify the original conversation before continuing in a fork. A preceding turn’s currentPermissions is not authoritative over acknowledged latestThreadSettings for the next turn; runtime workspace-list differences alone are not a permission failure when cwd, full sandbox policy, approval routing and active permission profile are preserved.

Persist intent before mutation. Serialize transitions per thread and check expected revision/generation. Lost replies require reconciliation. Never race write RPC with a timeout and send another turn while the write may arrive late.

### 7.2 Same-thread path

Owner update (2026-10-30): an already Bridge-bound BYOK conversation changes model/provider by updating its exact-thread gateway binding. Keep the effective native provider ID and cached engine bearer usable; never generate an unused native provider identity for this operation. Commit only future admissions, preserving each already-admitted request's immutable provider/model/credentials/tariff snapshot. This path does not interrupt, drain, detach, fork or restart. Its context preflight may read settled history and prepare a local fallback without requiring a native resume or idle response. If the route is already bound to Bridge, native lifecycle availability is irrelevant to the gateway rebind. Native/external boundary transitions retain the engine lifecycle below. A former external provider is not itself evidence of incompatible history and must never unconditionally veto a native fork.

1. Capture source thread/host/cwd/project, effective permissions, complete history and execution state.
2. Validate exact-build capability, credentials, model, pricing/policy, and known history constraints.
3. The user’s Switch action authorizes a same-thread attempt and automatic local context preparation under the default Automatic setting. Manual confirmation prepares a protected, versioned review before changing the binding. The commit revalidates the source, history and approved content version under the exact-thread admission reservation. Fork creation and the selected cleanup require explicit confirmation. Summary/new-chat continuation requires separate authorization.
4. At the safe boundary stop, drain, detach and use the verified engine rebind/resume lifecycle.
5. Verify binding, identity, complete history visibility and permissions; commit revision.
6. Show durable sidecar marker; wait for next user-send.
7. Correlate that real request with selected binding. Wrong destination is an error.

Do not send a hidden billable coding turn to verify switching. Distinguish selected binding, engine acknowledgment, and observed successful inference. If history compatibility fails on the next send, stop, reconcile usage and offer recovery without replay.

A tested build may require disclosed restart for rebind; allowed for MVP, undesirable normally. If history/permissions cannot be preserved, do not label same-thread supported.

### 7.3 Recovery ladder

Switch the existing thread where the installed engine supports it. Where it is known to refuse or definitively refuses, Switch opens a review showing the destination and the three original-chat choices. Create one native fork with inherited history after confirmation. Remember the confirmed cleanup choice for the next review. Cancelling leaves the choice and original chat unchanged. Reconcile an uncertain outcome by the original operation ID. Context preparation checks compressed history before switching to an external route; an explicit Review context can also recover a missing transfer for the current route. Automatic builds a bounded local reconstruction for saved external transitions, so hidden compaction markers have a fallback; the gateway uses it only when required. Manual uses the shared Bridge review dialog and protected content transport. Both attach prepared text to the exact resulting route session before gateway admission. Never use it to bypass a route refusal or create an empty replacement chat. Genuine engine policy restrictions remain a compatibility limit and cannot be disguised as a successful switch.

Fork creates a new ID and preserves the source/provenance. Owner update (2026-10-12): settings default to archiving the original after an acknowledged child route and confirmed navigation. Optional permanent deletion defaults off. Use Desktop’s native archive-then-delete lifecycle (without worktree cleanup), ending in scoped `thread/delete`, after the engine acknowledges a distinct child, its destination/navigation, and durable child route/usage attribution. Do not add source/child idle, rollout-path, or history-metadata preflight vetoes to explicitly chosen cleanup. Deletion removes the original chat and its spawned subagents according to the native engine. The owner explicitly accepts deletion risk; paginated history is not a Bridge preflight veto. Native engine dependency rejection or an uncertain reply remains visible and is not fabricated as success. Never bypass a native rejection by rewriting lineage, rollout files or databases. Cleanup is captured in the reviewed fork intent, and failure preserves the source. Continue with Shtabium uses the same switching flow as the main route action. A fresh composer requires separate no-turn preparation that preserves its native draft/project/policies; it must never attempt to fork a nonexistent rollout. Prefer actual engine fork; do not implement it by blindly replacing IDs in JSONL. Provider-specific history can make the fork fail too.

Preflight known incompatibility. Explain when fork is unsupported; do not repeatedly call a known-unsupported method. After timeout, reconcile whether a child was created before retrying. Keep created children identifiable; preserve the source on failure or uncertainty and never automatically delete a partially usable fork. Resolve indeterminate execution before starting another session.

The retained summary/new-chat service is a separately authorized diagnostic capability, not a switch recovery or same-thread evidence. The new conversation must appear in Desktop, preserve cwd/project/effective policies, and contain the summary in an automatically populated **editable initial draft**. A verified context-insertion API may alternatively prepopulate history if it does not run a turn. Setup never executes the old failed prompt.

### 7.4 Summary contract

Bounded package from the selected source:

```text
Source conversation/checkpoint
Task and last user request
Project / cwd / branch where known
Constraints and decisions
Completed work and observed changed files
Tests run, actual outcomes, unresolved failures
Tool effects already performed; actions not to repeat blindly
Open questions and next intended step
Missing/truncated/provider-specific history
```

Do not depend on an exhausted native model. The handoff summary is generated by Shtabium through its hosted Responses API at `https://api.shtabium.com/v1/responses`; select the production model ID from the authenticated hosted catalog, never a locally guessed alias. Development/source tests use `gpt-6.1-sol`. A bounded, redacted local extraction from the exact selected conversation is input to that request, not a substitute summary. Upload only after an explicit user choice with the hosted destination and applicable price visible. If hosted auth, catalog, or summarization is unavailable, report that clearly and retain the source/extracted material for retry or copy; do not claim a Shtabium-generated summary or silently fall back to a native model. Never invent facts or claim decryption of native reasoning/compaction blobs.

Prefer supported read-only history APIs. Native rollout reading needs a versioned bounded parser with concurrent-write handling and exact source selection. Do not traverse/upload unrelated chats or the entire repository. Redact recognized credentials, allow preview/editing, and do not promise perfect detection.

Imported tool calls are context, not commands; approvals are not transferable authorization. No execution of imported calls, diagnostic content logging, or public share-service migration. Protect the package as user content.

If new-chat creation fails, retain the prepared package locally and offer retry/copy with an accurate error. Summary service failure must not erase source or trap the user.

### 7.5 Return to native

Local-only return must work without Core, balance, login, or ShtabPay. Verify native endpoint/binding, restore raw thread quota treatment, and retain usage/provenance. Native may remain quota-limited.

External history can be incompatible in reverse too. Preserve a link to the original native source and reopen it or offer explicit native continuation rather than promise arbitrary external history portability. Never require the external service to recover original native access.

<a id="contracts"></a>

## 8. Local contracts

PROPOSED Bridge contracts, not Codex/NewAPI method names. Version shared envelopes across mocks and live adapters.

Mutation envelope: `api_version`, `operation_id`, `installation_id`, applicable `host_id/thread_id/process_generation`, `expected_revision`, and `payload`. Result: stable operation ID, state/revision, safe error code, retryability, and recovery/capability details.

Errors include `UNSUPPORTED_BUILD`, `CONTEXT_CHANGED`, `TURN_BUSY`, `AUTH_REQUIRED`, `HISTORY_INCOMPATIBLE`, `POLICY_EXPIRED`, `INSUFFICIENT_BALANCE`, `UPSTREAM_UNAVAILABLE`, `OPERATION_INDETERMINATE`, `CONFIG_CONFLICT`.

Use separate deadlines for short control reads, durable mutations, upstream connection establishment, stream idle time, and total execution. A UI deadline never cancels an already accepted mutation implicitly. Configure finite body/buffer/concurrency limits and bounded reconnect/poll intervals; record concrete defaults and measured resource use in the implementation milestone rather than claiming unmeasured latency or memory guarantees here.

| Operation                                     | Contract                                                 |
| --------------------------------------------- | -------------------------------------------------------- |
| `capabilities.get`, `thread.context.get`      | Safe build/context metadata                              |
| `route.prepare`                               | Source/destination, price/policy/history/restart preview |
| `route.commit`, `operation.get`               | Apply once; reconcile after timeout/disconnect           |
| `route.returnNative`                          | Local native recovery                                    |
| `continuation.fork.prepare/commit`            | Explicit child; source preserved                         |
| `continuation.summary.prepare`                | Protected package, provenance/completeness               |
| `continuation.newChat.commit`                 | Create/bind and insert draft, no turn start              |
| `catalog.get`, `routingPolicy.prepare/commit` | Versioned model/channel/price policy                     |
| `account.get`, `auth.start/cancel`            | Safe account state and browser operation                 |
| `checkout.create/get`                         | Order/status, no trust in browser success                |
| `usage.list`, `balance.get`                   | Estimated/authoritative, stale/pending states            |
| `integration.restore.preview/commit`          | Owned edits/conflicts and recovery                       |
| `diagnostics.export`                          | Bounded redacted support bundle with preview             |

Use OS IPC for manager/helper and a narrow CDP binding for injection. Inference HTTP must not expose management mutation routes. Any future HTTP management surface needs separate authentication/origin/CSRF controls.

Events carry IDs, revisions, timestamps. Reconnect refreshes snapshots; stale/duplicate revisions cannot overwrite new state. Callbacks target the captured operation context, not the currently active tab.

<a id="gateway"></a>

## 9. Gateway and Managed Responses

### 9.1 Endpoints and phases

| Mode              | Base URL                      | Inference URL                           | Status                                                                 |
| --------------------------- | ----------------------------- | --------------------------------------- | ---------------------------------------------------------------------- |
| Developer Managed Responses | `https://api.shtabium.com/v1`   | `https://api.shtabium.com/v1/responses`   | Scoped Sol smoke test verified; Astra/tools/history qualification open |
| Hosted Shtabium   | `https://api.shtabium.com/v1` | `https://api.shtabium.com/v1/responses` | Deployment/integration pending                                         |
| Local provider    | `http://127.0.0.1:<port>/v1`  | Local `/responses`                      | To implement                                                           |

Separate base URL from endpoint path; avoid duplicate `/v1` or `/responses`. Initial model IDs are exactly `gpt-6-astra` and `gpt-6.1-sol`. Store capabilities, upstream mapping and prices in versioned catalog data, not scattered UI constants. Never substitute an unavailable model without an explicit choice.

The development route requires a developer-supplied credential in the OS vault and a visibly identified test destination. Do not embed this key in source, fixtures, installers, or public releases. The initial 2026-10-09 documentation baseline had no live inference evidence; later scoped Managed Responses/Windows results are recorded in the local implementation status file. Hosted mode uses a scoped Shtabium credential; provider procurement secrets remain server-side.

### 9.2 Transport contract

Expose authenticated local Responses ingress, health/readiness, and only additional endpoints required by the verified client. Implement `/v1/models` if needed; `model_catalog_json` and `/models` are different integration surfaces. Compaction endpoints require explicit capability testing, not an empty successful placeholder.

Preserve required request/response semantics, item IDs, tool-call/result pairing, phase fields, usage and error types. Do not remove provider-bound history IDs indiscriminately or fabricate encrypted content. BYOK and Shtabium use one provider request compiler and stream decoder. Admission, credentials, trusted endpoint, selected settings and pricing authority remain mode-specific; provider semantics do not. A fix to a provider compiler/decoder applies to both modes.

Hosted provider dialects are selected only by the admitted catalog’s explicit `adapter.provider` and `adapter.protocol`. Core validates and projects that descriptor; NewAPI retains route authorization, pricing, debits and retry ownership. Bridge derives the native endpoint beneath the trusted inference origin and compiles before sending; NewAPI is not the Codex compatibility layer. Native protocol availability and every selected setting’s canonical/native wire paths must be qualified on the exact route. Entries without a descriptor keep their existing Responses behavior. Never infer a hosted dialect from a model name or accept a renderer-supplied upstream URL. [Research and qualification sequence](docs/implementation/research/2026-11-08-provider-adapters.md).

Request byte bounds come from the bundled per-model catalog, independently of token context and output limits. The 2026-10-18 official references specify Sol/Astra 1,050,000 context tokens, 128,000 output tokens and up to 512 MB total image-request payload; DeepSeek Flash specifies 1,048,576 context tokens, 393,216 output tokens and a 48 MiB HTTP body. Do not impose a smaller generic 1 MiB inference limit or truncate history to fit. Enforce the selected frozen model's byte bound before upstream admission and after parameter serialization; a local size refusal identifies the bound and confirms no provider contact. Attachment-count/file-size metadata does not claim local upload support or exact local token counting. Provider-side validation remains authoritative. Input image detail overrides are opt-in, scoped to image parts, and preserve image bytes, file references and tool pairing; DeepSeek file-ID image detail remains provider-controlled. DeepSeek configuration exposes only supported Responses controls with thinking-dependent sampling and required structured-output/tool-name fields; never inject OpenAI Pro/verbosity defaults into it.

For streaming: bounded buffers, backpressure, idle/overall timeouts, downstream-disconnect cancellation, and reliable completion/error classification. Do not buffer a whole agent response merely to make failover appear seamless. Never combine fragments from different upstream attempts into one answer.

BYOK and Shtabium store canonical Codex-compatible Responses items in Desktop. Protocol shaping happens at send time. Before any external response item reaches Desktop, extract provider-private encrypted reasoning/signatures into a separate protected SQLite continuation table, retaining text/tool IDs/arguments/results and usage. Hydrate only the exact installation/host/thread and provider/endpoint/model/credential-key identity; changing providers or credentials must not disclose/replay another origin's private fields. Freeze/copy sidecar inheritance with a Bridge fork. Do not put private fields in renderer snapshots, generic metadata, logs or exports; fail visibly if private state cannot be persisted. Previously stored opaque native history is not silently rewritten. External fresh/fork configuration uses code mode plus strict third-party deferral and native tool search together; code mode alone still eagerly embeds the tool schemas. Preserve unrelated features, permissions, providers and project context.

Both modes translate Responses history to a provider-native protocol. Generic function/custom tools, namespaces and dynamically discovered tool definitions must remain independent of tool names and inventory changes; restore the original Codex identity on streamed calls. Map provider-native server tools only when the provider has a semantic equivalent and requested policy can be preserved. Reject unsupported content, opaque history and built-in tool protocols before HTTP with a specific reason; never silently drop a tool, result, approval boundary or content block. Tool declaration and returned-call conversion are one compatibility contract and require request, stream and follow-up history coverage. This translation does not move tool execution, sandboxing or approvals into Bridge. DeepSeek Flash on Responses uses `deepseek_web_search`, while V4 Pro uses `web_search`. Both carry client tools as function declarations. Gemini uses `googleSearch` with native server invocation parts and function declarations in validated mode. Keep search actions and citations portable and retain provider continuation fields only for the same origin. These mappings require live web access and reject search policies the destination cannot enforce.

Use HTTP streaming first if the installed engine supports disabling external WebSocket transport. WebSocket-only behavior becomes an explicit compatibility gate; do not silently claim support. Cancellation propagation is best effort and does not prove upstream consumed no tokens.

### 9.3 Request identity

Each accepted external request records `bridge_request_id`, route/policy revision, model, start time, lifecycle state, and available thread/turn/item references. Upstream and hosted request/attempt IDs are separate fields.

Discover and verify actual Desktop-to-gateway correlation. A trusted per-thread route handle or authenticated adapter-supplied context may be used; exact mechanism is a gate. `previous_response_id`, active UI tab, prompt hashing, and a global selected model are not thread identity.

Reject ambiguous requests rather than route them through another thread's selection. The response/operation state must explain missing correlation. Thread IDs supplied to hosted services are attribution hints, never authorization credentials.

The authenticated thread binding owns model selection for every external request, including permission review and other engine service requests. Treat the incoming Responses model as an engine hint and normalize it to the request's frozen selected model; no model-name allowlist or model-mismatch refusal is needed. Preserve tools, tool arguments, history and native approval policy. Bridge routes inference and does not implement a second tool-approval layer. Model preference and price edits refresh future request snapshots only; requests already admitted retain their settings and prices.

### 9.4 Retry ownership

Hosted channel retries belong to the server routing owner. Local gateway forwards once and does not add its own paid failover loop. In developer-direct mode default to no automatic inference replay until provider failure semantics are tested; mock the channel UI independently.

Account for Codex's own retry behavior and NewAPI retries. A network timeout means outcome unknown, not safe-to-repeat. Deduplication requires a proven stable request identity and supported server behavior; do not deduplicate arbitrary same-text requests. If client retries cannot be correlated reliably, expose the limitation and bound/reduce configured retries where supported.

<a id="channels"></a>

## 10. Channels and automatic fallback

### 10.1 Token-aware catalog

Hosted route IDs, names, descriptions, permitted models and effective prices come from the complete NewAPI catalog for the current application token. Do not hardcode semantic route names as the production catalog. Each route has its own model set; changing route retains a model only when still authorized and compatible, otherwise requires a new choice. The helper refreshes the full catalog periodically and keeps the last validated snapshot during transient failures.

The existing three-tier UI/catalog is a developer fixture; its fixed prices and semantic labels are not live offers. Hosted route labels and descriptions are rendered only from the current NewAPI catalog; no client-side reference route or savings comparison is inferred.

The independent API Core catalog contract defines the integration boundary. A dashboard's user-group list or an auto-group union of models is not proof of per-token, per-route availability.

### 10.2 Isolation and admitted policy

A thread's route change must never change the user's account-wide NewAPI group or mutate a shared key for another chat/device. NewAPI validates request-scoped policy or immutable route-scoped access derived from the customer's authorized token. Core may project the catalog/provision access; it is not an independent inference router.

Freeze route, model and parameter/price revision for each admitted request. Changes affect later admissions only. Never silently substitute a model, discard provider-bound history, or send a coding turn from selection/callback handling.

### 10.3 Stock NewAPI failover

Owner decision (2026-10-23): hosted mode uses NewAPI's existing channel priorities, configured retry rules, affinity and auto-group failover. Bridge does not choose a backup route, send private fallback/price-ceiling headers or enforce a second attempt budget. The separate hosted fallback planner and controls are removed. Legacy policy fields remain serialized for compatibility and are forced to `off` by the development route.

NewAPI is the sole hosted retry/fallback owner. An explicit route stays within its authorized group; configured auto-group behavior belongs to NewAPI. Qualify actual retry/stream/tool behavior on the deployed version before making safety claims.

Fallback requires compatible model/history/tools, a classified retryable failure before any response event/content/tool call is exposed, no unresolved side effects or live attempt, and the configured NewAPI authorization and retry policy. Invalid/auth/context errors, insufficient funds and ambiguous timeouts are not automatic capacity failures. Never splice streams or replay executed tools.

Native-to-Shtabium is always an explicit user action. Paid fallback never changes native access or a different chat. If no safe backup is available, report the failure and preserve recovery options.

### 10.4 Charges and display

NewAPI owns reservations, settlement and receipts. Customers pay completed successful requests at the accepted actual route price; failed/partial/cancelled unfinished requests are free across all NewAPI ingress. Earlier completed requests in a multi-request agent task remain chargeable. Shtabium absorbs failed supplier attempts.

Interrupted streams and missing usage require NewAPI qualification/reconciliation; a cancelled UI action is not proof of zero provider cost or final settlement. Bridge shows source-backed settled/pending/unknown states, never compensating local or Core debits.

<a id="hosted"></a>

## 11. Core and NewAPI boundary

### 11.1 Separate owners

The independent API Core architecture owns backend design. Bridge owns Desktop integration and a typed client adapter. Do not implement NestJS, payment custody, referral journals or an inference billing engine in this Rust/Tauri repository.

NewAPI owns the shared spendable user wallet, inference admission/debits, effective route/model authorization and final usage/charge records. Core owns identity mapping, application provisioning, commercial quotes/payment orders, credit obligations/history, a separate referral journal, support and notifications. Core does not mirror every inference debit or keep a second spendable balance.

The public inference target api.shtabium.com/v1 belongs to NewAPI's authenticated ingress when configured. Core management uses a separately configured origin/path; no ambiguous shared /v1 handlers. Native inference/OAuth remain direct and untouched.

### 11.2 Bridge-facing contracts

Catalog discovery is a cached observation, not an authorization lease. Keep the last owned catalog across refresh delays/failures and replace it atomically after a successful observation. Refresh in the background on access/session changes and at a five-minute discovery interval, coalescing requests with backoff after failures. A stale observation timestamp or unrelated global catalog revision never blocks UI, route binding or inference locally. NewAPI resolves actual current ownership, model/route access, parameters and prices at admission; the admitted snapshot stays immutable throughout the request. A positively observed withdrawal suspends only affected selections; sign-out or account changes invalidate the old owner's bindings. Wallet observation failures cannot erase catalog availability.

Use the independent contract's API and event definitions, rather than the superseded /bridge/v1 proposal:

| Purpose               | Required integration                                                                                                           |
| --------------------- | ------------------------------------------------------------------------------------------------------------------------------ |
| Public product policy | Core GET /v1/public/policy: enabled methods, exact limits, promotions, grants, referral schedule and support rules.            |
| Account/access        | Core /v1/me, /v1/me/access and POST /v1/apps/bridge/access; safe metadata, operation reconciliation and explicit reconnect.    |
| Catalog               | Core GET /v1/access/{id}/catalog or the qualified NewAPI-owned export, bound to current access.                                |
| Wallet                | Restricted NewAPI user-wallet read, or the optional read-only Core /v1/access/{id}/balance facade with observedAt/stale state. |
| Requests/usage        | Owned NewAPI receipt/history interface; local estimates remain labeled. No mandatory Core expense mirror.                      |
| Top-ups/credits       | Core /v1/topups/quotes, orders and attempts; owned order status; /v1/credits for credit history.                               |
| Referrals             | Core /v1/referrals with exact available/reserved funds, transfer and withdrawal operations.                                    |
| Support/notifications | Core /v1/support and /v1/notifications contracts; durable IDs/cursors/read state and private attachments.                      |

These are proposed/required integration contracts, not claims that handlers exist. Generate matching typed DTOs after the actual backend contract is pinned. Validate privileged requests again in Rust. Keep customer/access/installation/thread and financial operation IDs distinct; renderer gets no admin/inference/refresh secret.

### 11.3 Wallet observations and recovery

Read the USER wallet, not merely a token's allowance. Refresh on login/view entry, known credit completion and coalesced inference completion, with configurable bounded polling while relevant UI is visible. Include observation time/stale state. Concurrent devices can spend between observations; displayed balance is not a reservation.

Do not calculate a request cost by subtracting balances. Prefer a NewAPI final owned receipt; keep local numerical chat estimates, partial-known totals and unknown usage distinct. Disable the developer USD 5 wallet writer in hosted mode. Do not relabel installation-local lifetime counters as all-device totals.

Mutations use stable operation IDs, input hashes and expected revision/context. Lost replies reconcile the same operation. Payment received/credit pending is an honest persisted state, not another checkout request. Cabinet revocation is authoritative; no background key resurrection.

When Core advertises the internal test-payment rail, Bridge retains its routing mode and original amount/request ID in the helper's recovery journal. Customer-facing quote review, payment progress and credit history use the ordinary top-up presentation; the rail difference stays inside the Pay/Core settlement path. Bridge follows the owned order through the ordinary credit status flow and refreshes the shared NewAPI wallet after confirmation.

### 11.4 Configuration and privacy

Consume only the backend's allowlisted public/customer policy. Replace hardcoded rates, schedules, thresholds, promotions, upload limits and response text when hosted integration is implemented. Canonical credits are USD; optional user display coefficients do not alter money.

SSO, NewAPI and `pay-new` have separate credentials/deployment boundaries. Keep secrets in the helper vault/server; do not expose them to the injected renderer or logs. Core's policy is config.yaml; its secrets/deployment parameters are .env, not local Bridge settings. Do not change NewAPI's logging/retention as part of Bridge cleanup.

<a id="commerce"></a>

## 12. Identity, provisioning, and payments

### 12.1 SSO and access

Target flow: browser Keycloak login -> stable customer mapping -> automatic user-owned NewAPI application key -> ready access -> explicit next user-send. Email/password, Telegram and GitHub are MVP methods. Social email is optional; branded Keycloakify pages support linking/recovery and voluntary TOTP/email OTP.

Use system-browser Authorization Code + PKCE, state/nonce, registered callbacks, short-lived one-time state and validated issuer/audience. Desktop is public and contains no client secret. Helper stores access/refresh/inference credentials in the OS vault; renderer receives masked status only.

The Shtabium Desktop client requests Keycloak's optional `offline_access` scope for a persistent Bridge session. Keycloak enforces seven days without renewal and a fourteen-day absolute limit for this client. It still issues short-lived access tokens and rotates the refresh credential. Browser and cabinet session limits are independent. The helper revokes the current persistent token on explicit sign-out, after local clear and outside the Desktop state lock. Browser SSO logout remains a separate request. Financial step-up still requires fresh browser authentication for the same customer. A saved online session keeps its original limits until the next sign-in.

Bridge-first and cabinet-first login must converge on the same customer/NewAPI user. Email/Contact are not identity keys or account-recovery proof. Log out clears local Bridge credentials and opens RP-initiated Keycloak logout for the current browser session; opening the browser is not completion evidence. Manage sessions opens the issuer-scoped Keycloak account sessions page for explicit other-device termination. It must not duplicate local logout under an all-device label. Access revoke and account suspension remain separate. The login callback publishes success only after token validation, Core identity checks and secure persistence. Its self-contained result page uses the Shtabium Keycloakify theme and shared seven-language catalogs. Only success attempts browser-tab closure after seven seconds; a browser refusal displays an explicit manual-close fallback. Failed results stay open. The callback page never launches an arbitrary return URL or changes native routing. Access preparation separately reconciles its original operation automatically. Preserve native login, chats and other devices. Reconcile provisioning failures without duplicate users/grants/keys.

### 12.2 Checkout and credit

Bridge MVP opens hosted checkout through Core and `pay-new`. Bridge displays the order currency, quoted amount, credit, deadline and status. Pay owns the payment methods, assets, networks and transfer instructions. For new orders, country hints can preselect RUB card/SBP or international USDT. Users can change this choice while both methods are available. Each rail has its own policy gate and requires isolated payment and credit acceptance before activation.

Core creates an immutable quote/order/invoice attempt and verifies Pay's settled invoice and payment evidence. It credits NewAPI through a unique queryable external credit operation and records the receipt/history. Browser return is not proof of payment. Bridge presents enabled server offers and exact order and credit amounts. Pay owns custody keys, and NewAPI receipts establish credit.

Display payment_received -> credit_pending -> credited separately from access provisioning. Partial/late/excess payments and uncertain results use Core's typed review/reconciliation states. No voluntary refund feature/button, automatic referral clawback or refund-slot restoration in MVP. Do not invent future fiat signatures/endpoints.

Pay applies the browser-supplied return fragment only after a verified paid snapshot. Web checkout goes to the canonical NewAPI wallet. A desktop return also matches the Pay merchant attempt, then the launcher reconciles the exact owned commercial order through Core. The protected local receipt is scoped to the checkout account and consumed after the first successful read. Neither that link nor the website's account entry transfers authentication, switches a chat or sends a turn.

### 12.3 Grants and referrals

Core config initially grants USD 0.20 once at registration; zero disables it. It becomes shared NewAPI wallet credit. Gifts/grants/referral transfers do not count as paid top-ups or earn rewards.

Registration-time attribution is durable and normally immutable. Self-invited new/multiple accounts are allowed. Default reward: actual paid basis, first seven eligible paid+credited top-ups, 25% before 2027-02-01 00:00 Europe/Moscow and 15% from that instant. Date/timezone, rates, cap and thresholds come from versioned Core config, not frontend constants.

Support arbitrary exact amounts/Max: referral-to-wallet transfer from USD 1 inclusive; manual USDT/BSC withdrawal from USD 5 inclusive via authenticated support. Shtabium pays network fees in addition. Reservation/unknown/result states are Core-owned; opening a notification cannot alter money.

### 12.4 Support and notifications

Launcher and Desktop use the shared HelpDesk widget UI. Before sign-in, both surfaces use a guest session backed by the same Core-issued token in the native vault. Signed-in messages use the verified account email as the HelpDesk contact name when available. Guest and account conversations have independent storage, and account conversations are shared across surfaces.

Core forwards public messages and files to the dedicated HelpDesk widget connection. The first customer submission that opens a HelpDesk ticket stores a private startup note containing bounded native Bridge/build/platform diagnostics and trusted-proxy public IP/country. Tools chooses the ticket and conditionally writes its note in the same transaction. Core retains the exact serialized intent across uncertain sends and projects public history, file references and a monotonic read cursor.

Support replies are acknowledged only after exposure in the focused chat. Signed webhooks update the Core projection and wake account clients. Open chats repair recent history with bounded polling. The HelpDesk widget accepts up to ten supported attachments under the current Core policy. Bridge supports policies up to 150 MiB per file and per message. Replies are authored by operators in Tools. Core retains authority over recovery, withdrawals and unrelated service notifications.

Unified customer/staff portals, targeted campaigns, LibreChat, customer AI Telegram bot, organizations and other paid services are future extensions in API Core. No backend implementation or future frontend is required just to complete a Bridge technical candidate.

<a id="accounting"></a>

## 13. Accounting and attribution

### 13.1 Sources of truth

| Data                 | Source                                                     | UI                                                               |
| ------------------- | ---------------------------------------------------------- | ---------------------------------------------------------------- |
| Native quota/tokens  | Observed Codex state                                       | Quota/reset/tokens, never fabricated per-token subscription cost |
| Managed route usage | Provider response                                          | Counters or unavailable                                          |
| Direct test cost     | Configured price snapshot × usage                          | Estimated, not Shtabium settlement                               |
| Hosted charges       | NewAPI final owned receipts/history                        | Pending / settled / reconciled; missing is unknown               |
| Hosted balance       | NewAPI user-wallet observation, direct or read-only facade | Observed amount/time and stale/unknown state                     |

Completed hosted usage may produce a display-only estimate from the catalog captured at admission. Interpret only qualified, bounded token pricing and input-length tiers; unknown expressions stay pending. Token estimates may omit separately metered server-tool charges; these are established by the final receipt. Mark estimates explicitly, retain them while a receipt is pending, and replace them only with the owned final receipt. Neither these estimates nor their reconciliation mutate the wallet.

Do not infer charges from observed balance decreases; the account may have other consumers or top-ups. Do not charge again from local JSONL or cumulative token counts.

### 13.2 Identity and numeric types

Keep customer, installation, host, thread, session, turn, item, logical inference request, attempt, upstream request, charge, payment, and policy IDs distinct. Correlation may be incomplete; show that rather than attach a charge to the active tab heuristically.

Financial API amounts use decimal strings plus currency/scale, never binary floating-point. Canonical hosted credit is USD. NewAPI owns its actual quota precision/conversion; Core's credit/referral amounts use exact decimal strings. Local developer/BYOK estimates are not a second hosted ledger. Implement adequate internal fractional precision for token pricing, with explicit rounding at settlement; UI two-decimal rounding does not define the stored precision. Price snapshots include unit, version, effective time, and input/cached/output rates. Optional display FX includes rate/source/time and never rewrites historical charges.

Local token estimates may use ordinary input pricing when cache telemetry/breakdowns are absent; preserve the missing raw fields and disclose the approximation. This does not infer a hosted settlement or fill missing input/output counters. Completed unavailable BYOK estimates may be reconciled against their captured tariff. A narrowly recognized legacy editor defect may also correct known local BYOK estimates only when both the captured tariff shape and recorded estimate match the former broken coefficient algorithm; atomically retain the original numerical records. Do not apply current tariffs to arbitrary history or reprice interrupted requests or hosted receipts.

Cached input is normally a subset of input; reasoning may be a subset of output. Respect each provider's declared semantics, normalize once, and do not double count. Cumulative usage requires delta/dedup/reset handling and model-bound attribution. Missing usage stays unknown.

### 13.3 Lifecycle and failed operations

```text
authorized -> reserved -> running -> completion_observed -> captured
                           |                              |
                           +-> failed -> released         +-> reversed
                           +-> unknown -> reconciliation
```

NewAPI admission atomically handles authorized budgets/reservations across concurrent requests; a UI balance check is insufficient. The lifecycle above belongs to NewAPI, not a duplicate Core/Bridge spending state machine. Enforce request/output limits consistent with that budget. Longer work needs explicit incremental authorization or a defined stop policy, not accidental negative balance.

At most one successful customer charge per logical request, keyed by an enforceable idempotency identity. Record every upstream attempt/cost separately. No customer debit for failed attempts, including partial stream failure; Shtabium absorbs any supplier expense. If initially captured and later classified failed, append an auditable reversal.

Cancellation must distinguish completed-delivered output from partial/failed execution. Under this policy, charge only a completed result whose delivery criterion is met; otherwise release/reverse after reconciliation. Define the best observable delivery criterion at hosted ingress (complete response written to the requesting transport) and record uncertainty. No claim that network write proves the user read the answer. Resolve ambiguous outcomes through the ledger/support workflow, not silent final charges or premature reservation release while execution may continue.

NewAPI inference corrections and supplier costs are distinct from Core credit/referral history. Voluntary payment/referral refunds are not an MVP feature. Preserve financial facts and reconcile uncertainty through the owning service; Bridge does not issue a compensating debit/credit.

### 13.4 Per-message/action costs

One agent turn can contain many inference requests and tool actions. Annotate an individual message/action only when a verified mapping and allocation basis exist. A model request can produce several items; repeating its full price under each item double counts.

Initial trustworthy display: conversation total plus request/turn breakdown, with pending/estimated markers. Later use exclusive item allocation or a clearly labeled shared request-cost group whose aggregate is counted once. Do not fabricate a separate cost for a local shell action or split tokens arbitrarily among DOM messages. Native annotations show observed tokens/limits, not invented subscription-token prices.

Persist usage independent of renderer lifecycle; closing a window must not lose final charges. Owned NewAPI receipts/cursors reconcile missed hosted observations where supported; Core does not replicate each debit. Local usage storage and fork attribution remain Bridge-owned.

<a id="data"></a>

## 14. Local data and retention

### 14.1 Local SQLite model

Own database outside the repository and native Codex DB. Schema migrations are versioned and backed up before incompatible changes. Use bounded writes, appropriate OS permissions, and one logical writer; do not treat SQLite as a hosted ledger.

| Entity                   | Minimum content                                                                  |
| ------------------------ | -------------------------------------------------------------------------------- |
| Installation             | ID, schema version, platform/app identities, helper generation                   |
| Provider reference       | Kind/base URL, credential reference, enabled capabilities                        |
| Catalog cache            | Models/channels/prices, source/revision/expiry                                   |
| Thread binding           | Compound key, desired/current route, policy/model, revision, native reference    |
| Operation                | ID/type/context, expected revision, state, safe result/error, timestamps         |
| Continuation link        | Source/destination IDs, fork/summary kind, checkpoint, completeness              |
| Route event              | Event ID, revision, from/to, before/after turn reference, time                   |
| Request/attempt metadata | IDs, policy/channel/model, usage, status, timing, safe error                     |
| Charge cache             | Authoritative ID/revision/state/amount, local correlation; no debit authority    |
| Integration journal      | Owned resource/field, before/written hash/value, current conflict, restore state |

Credentials live in Keychain on macOS and Windows secure credential/DPAPI-backed storage under the signed-in user. SQLite stores references, not secrets. Do not silently fall back to plaintext on vault failure; an explicit in-memory-only developer session may be supported.

### 14.2 Retention policy

| Local data                                          | Default                                                                                                            |
| --------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------ |
| Redacted diagnostics                                | 14 days, bounded size/rotation                                                                                     |
| Detailed usage metadata                             | 90 days                                                                                                            |
| Daily usage aggregates                              | 365 days                                                                                                           |
| Provider-private continuation fields                | Separate protected SQLite table until local Bridge data removal; exact-origin hydration, no renderer/export access |
| Numeric lifetime ledger and frozen fork attribution | Until local Bridge data removal; no conversation content                                                           |
| Prompts/responses/tool arguments                    | Not logged by default                                                                                              |
| Opt-in content diagnostic capture                   | Explicit scoped session, redacted export, auto-expire within 24 hours by default                                   |
| Prepared summary content                            | Until inserted or cancelled; abandoned draft expires after 24 hours unless explicitly saved                        |
| Operation dedup/recovery records                    | Retain unresolved operations; compact terminal records after 90 days, never expire an unresolved mutation blindly  |
| Binding/continuation/ownership metadata             | While relevant to active integration/history/recovery; bounded cleanup after explicit removal                      |

Native conversation retention is controlled by Codex and unchanged. Inserted summaries become part of the user's native conversation/draft lifecycle. The hosted financial retention policy belongs to the canonical backend and must be documented separately. **Do not modify NewAPI's own logs or log configuration.**

Config backups can contain pre-existing secrets: protect them and avoid diagnostics export. After successful restore and verification, permit user-controlled backup cleanup; do not delete the only recovery record during an interrupted restore.

<a id="security"></a>

## 15. Security boundaries

- Bind inference to loopback only, with scoped local authentication, strict expected host handling, body/concurrency limits, and no wildcard browser CORS. Do not bind to LAN/public interfaces by default.
- Loopback is not protection from all same-user processes. CDP is a privileged debugging interface; `remote-allow-origins` and our RPC allowlist are not a complete CDP security boundary. Minimize endpoint lifetime/exposure, validate identity, and document this limitation.
- Never accept a request-supplied arbitrary upstream URL or forward incoming native Authorization. Select fixed configured provider credentials after authenticated route resolution. Strip irrelevant headers and reject cross-origin authenticated redirects.
- Hosted routes require HTTPS with certificate validation. No production disable-TLS-verification switch or public plaintext upstream. Future local BYOK exceptions need separate explicit scope.
- Injection receives masked credential state only. Secure key entry belongs in the controlled manager where needed. No OAuth/upstream secrets in globals, catalog, source maps, screenshots, support bundles or model context.
- Summary/history/tool content is untrusted data. Do not let it invoke privileged control operations. Main-world injection is not a sandbox; avoid arbitrary script loading.
- SSO callbacks validate operation/state/nonce/code lifetime and registered redirect; no arbitrary return URL execution. Payment callbacks are verified server-side.
- Permission changes are not a workaround for a failed provider switch. Preserve effective sandbox/approval/MCP policy and stop if it cannot be represented.
- No content telemetry by default. Any diagnostic export must be previewable/redacted; hosted observability must not imply BYOK/private content is centrally collected.

<a id="restore"></a>

## 16. Restore and failure recovery

`Return to Native` changes the current binding. `Restore Original Codex` removes Bridge-owned integration. `Uninstall Bridge` removes the application after an integration restore preview. These are different operations.

Restore is local and available via manager/recovery CLI even if injected UI or hosted services fail:

1. Stop admitting new external work; explicitly drain or cancel active work at a safe boundary.
2. Persist operation and determine current process/config state.
3. Dispose owned UI/scripts/bindings/listeners. If cleanup cannot be verified, use a disclosed restart.
4. Restore only fields still equal to Bridge-written values. Preserve external edits and surface conflicts.
5. Remove only owned shortcuts/protocol entries; do not modify the official app bundle.
6. Recover native provider/binding or reopen preserved native source where history requires it.
7. Verify local native configuration/destination without requiring Shtabium. Successful configuration restore is distinct from native quota/network availability.
8. Keep protected recovery records until verified; preserve all original conversations/projects/skills/MCP/plugins.

Never restore an obsolete `auth.json` snapshot over current OAuth. Never “repair” a failure by editing a live native database. If a future version needs offline repair, it is a separate explicit previewed operation with stopped-writer checks and dedicated tests, not ordinary switching.

Helper crash: native direct sessions remain independent; external requests fail transparently. Restart helper, reconcile operations/charges, and offer local native recovery; do not silently resend. Database corruption: isolate the bad local store, preserve native state and recovery journal/backups, and report the loss of local metadata rather than inventing route state.

<a id="compatibility"></a>

## 17. Compatibility and distribution

Manifests record OS/arch, Desktop package/bundle build, engine version/schema hash, Bridge version, CDP target guards, UI anchors, supported start/resume/fork/insert behaviors, history/tool/compaction cases, auth configuration, restart needs, and restore outcomes.

Unknown build behavior is capability-specific: safe discovery/UI-only diagnostics may work, but provider changes and quota unlocking require a verified adapter. No guessed live database/DOM mutation. Remote/unknown hosts fail closed; do not silently apply local routing to remote workspaces.

Maintain sanitized evidence per build: test IDs, timestamps, thread identity/provenance, route observations, request/charge correlation, outcomes and known limits. Never certify macOS from Windows results or Desktop from CLI tests.

Distribution: Bridge ships its own Windows installer and macOS app without patching the official bundle. Public updater artifacts require Tauri signatures bound to the released version. OS code signing and Apple notarization are separate and may be unavailable in early releases. Publish checksums and use a higher version to roll back a broken release. Do not download and execute unsigned remote adapter code as an emergency fix. Persist data migrations safely and avoid updates/restarts during active work. Code signing identities, release CI and exact packagers are implementation/release gates.

Public installer must expose uninstall/restore and an understandable first CDP launch/restart. Existing plain Codex launch may run without injection; do not claim all original launch paths are intercepted. Improve attach/entrypoint integration when proven, without making it an MVP blocker.

<a id="research"></a>

## 18. Research gates

Bridge-specific acceptance remains separate from backend implementation. The actual deployed NewAPI/Keycloak/payment configuration is unverified; backend research and deployment evidence remain in the internal project backup, not this public client repository.

| ID  | Evidence required                                                                                            | Owner / blocks                           |
| --- | ------------------------------------------------------------------------------------------------------------ | ---------------------------------------- |
| R01 | Windows/macOS discovery, trusted attach/CDP, target identity and reinjection/cleanup.                        | Bridge; platform qualification.          |
| R02 | Exact bundled engine schema, switch/fork/draft operations and effective-policy preservation.                 | Bridge; continuation capability.         |
| R03 | Tools, compaction, provider-bound history/signatures and native return.                                      | Bridge; continuity matrix.               |
| R04 | Trusted per-thread inference correlation, independent windows and safe restart recovery.                     | Bridge; route isolation.                 |
| R05 | Actual managed Shtabium Responses model/tools/stream/cancel/usage corpus for each advertised model.                   | Bridge; live developer adapter.          |
| R06 | Quota CTA scope, editable summary insertion, no-send behavior and lifecycle.                                 | Bridge; integrated UX.                   |
| H01 | Pinned management contract, PKCE callback, automatic user-owned access, revoke and lost-result recovery.     | Core G01–G04/G14 + Bridge client.        |
| H02 | Token-aware routes/models/prices, configured stock NewAPI failover and qualified no-charge-failure behavior. | NewAPI/Core G06–G08 + Bridge projection. |
| H03 | Final crypto/credit contract, pending-credit recovery, referral/support/news behavior and real environments. | Core G05/G09–G13 + Bridge client.        |
| L01 | Bridge provenance/license, signed distribution and platform restore.                                         | Bridge/release owner.                    |

Backend gate definitions and evidence belong in the independent API Core project. Do not create a second backend backlog here. Shtab Pay/SBP has a future phase-two contract gate, not a mandatory first crypto-MVP integration.

Do not invent endpoints, fallback authorization, prices or financial outcomes from mocks. Missing dependencies block that hosted claim while independent Bridge work can continue.

<a id="delivery"></a>

## 19. Delivery plan and completion gates

Current rewrite acceptance scope (owner update, 2026-10-17): Windows 11 x64.
macOS implementation and live qualification are deferred and do not block
completion of this rewrite goal. Preserve platform boundaries; M4 remains the
separate gate for a future cross-platform public release.

### M0 — Documentation baseline (historical)

The initial documentation baseline established consistent decisions, bounded unresolved research and internal links. Subsequent implementation/checkpoints exist; use the local implementation status file for the next incomplete gate. The baseline alone certified no runtime support.

### M1 — Fresh injected UX on Windows

- Create minimal Rust/Tauri/TypeScript scaffold and establish real format/typecheck/test/build commands.
- Implement own launch/discovery/CDP runtime and safe UI-only attach, using reference techniques.
- Render all primary controls and recovery/auth/payment states against typed mocks.
- Verify keyboard/theme/narrow-window behavior, reload/navigation/cleanup, correct thread context and no accidental mutations.
- Preserve native operation and restore scoped exhausted-quota action replacements on detach. Developer mocks stay visibly marked.

Exit: working UI inside a real Windows Codex build, recorded evidence and clean detach/restore. Browser-only preview is insufficient. No payment backend prerequisite.

### M2 — First live managed Shtabium slice

- OS-vault credential, one external custom provider, local authenticated gateway and request metadata.
- Test both named model IDs; qualify capabilities independently.
- Probe exact engine switching and observe first real request in the existing session where possible.
- Verify native direct path and recovery when the external service/helper is down.
- Run a real coding task with tool/approval/cancel behavior; no permission weakening.

Exit: at least one working external coding model and accurate capability status for the other; record failures explicitly. Both named models must pass advertised v1 capabilities before v1 catalog availability. Same-thread failure proceeds to M3, not a false success or indefinite halt of all work.

### M3 — Windows technical MVP

- Finish same-thread/fork/summary ladder and automatic initial-draft insertion.
- Exercise history incompatibility, partial failures, two chats/windows, restart and local restore.
- Complete channel/pricing controls, stock NewAPI failover qualification and request/turn cost metadata; mark unconfigured real dual-channel execution as development-only.
- Persist operations, ownership, history links and usage; test crash reconciliation.
- Auth/payment/NewAPI stubs allowed and clearly identified.

Exit: a tester completes a real coding task and continuation through the supported branch, understands route/cost status, and returns to native without loss. Research limitations remain visible per build.

### M4 — macOS and early cross-platform release

- Implement/test platform discovery, CDP lifecycle, vault, installer, restore and all MVP journeys on Apple Silicon.
- Verify actual native/external behavior, not only compilation.
- Finish signing/notarization and support diagnostics for any external distribution.

Exit: both target platforms pass technical-MVP acceptance. No early public Windows-only launch. Hosted integration may proceed independently once M2/M3 establish the core behavior.

### M5 — Hosted Core/NewAPI client integration

- Pin the independent management and NewAPI catalog/receipt contracts; keep local mocks as an explicit demo/development path.
- Integrate SSO/application access, token-authorized route-specific catalogs and NewAPI wallet observations.
- Preserve per-thread request snapshots and the one NewAPI retry owner; qualify two real compatible priced routes where fallback is advertised.
- Verify access revocation, concurrent devices, unknown receipts and failed/cancelled charging semantics with backend evidence.

Exit: real hosted client journeys pass their contracts while native remains independent. Backend source/mocks alone do not qualify Bridge Desktop behavior.

### M6 — First commercial MVP

- Integrate hosted checkout through Core and `pay-new`, automatic one-time NewAPI credit and pending-state recovery. RUB YooKassa requires separate activation.
- Connect configurable grants/referrals, transfer/manual payout, authenticated support, launcher Contact, service notifications and NewAPI-authored news.
- Exercise duplicate callbacks, lost responses, refresh/restart, revocation and no automatic coding submission.
- Qualify signed distribution, restore and the required platform scope separately from payment readiness.

Exit: advertised crypto/identity/support/inference journeys have live evidence and no fixture entitlements. RUB and USD activate independently after their respective live gates. API Core owns financial recovery/operations; Bridge owns truthful client state and native safety.

### M7 — Optional improvements

Fine-grained message/action annotation; more no-restart attachment; additional tested models/protocols; BYOK; CLI integration. These must not displace core v1 delivery. Cross-client synchronization, teams and marketplaces need separate product decisions.

<a id="verification"></a>

## 20. Verification matrix

Use unit/contract tests for logic and real Desktop E2E for integration. Tests must demonstrate behavior, not only search for source strings. Fixtures are sanitized; no live keys/transcripts committed. Current build commands are in [BUILD.md](docs/implementation/BUILD.md). The matrix below defines milestone qualification; it is not a checklist to repeat before each internal candidate. For a specific request, apply the scoped verification and delivery rules in [AGENTS.md](AGENTS.md).

| Area             | Required checks                                                                                                                                               | Gate                       |
| ---------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------- |
| UI injection     | Main target only, dark/light, keyboard/focus, narrow view, reload/nav, bounded observers, cleanup, no raw secrets                                             | M1, both OS at M4          |
| Config           | Unrelated fields/comments, existing providers, managed requirements, concurrent edit, crash mid-write, conflict-aware restore, OAuth refresh preserved        | M2–M4                      |
| Native isolation | External request never receives OAuth; native connects directly with hosted down; original quota actions intact                                               | M2 onward                  |
| Live inference   | Both model IDs independently checked; SSE/nonstream, tools, phase/item pairing, context/compaction, malformed errors, cancellation                            | M2 and hosted M5           |
| Same-thread      | ID/cwd/history/permissions, idle boundary, actual route, restart variant labeled, failed/indeterminate state                                                  | M2–M3                      |
| Recovery         | Visible failure → fork; fork unavailable/fails → prepared summary/new chat; source preserved; no send/replay; summary works without native quota              | M3                         |
| History          | Before/after compaction, provider-bound IDs/signatures, interrupted turn, pending approval, reverse return                                                    | M3                         |
| Isolation        | Two threads/windows/devices, stale callback context, unidentified gateway request rejected, switch does not alter another route                               | M3/M5                      |
| Fallback         | Stock NewAPI channel/auto-group retries and affinity, no Bridge replay, actual deployment behavior qualified                                                  | M5                         |
| Money            | Concurrent reservation, duplicate usage, missing counters, cancellation, failed attempt zero customer cost, supplier-cost trace, price changes, reversal sync | M5–M6                      |
| SSO/provisioning | Duplicate login, existing mapping, partial provisioning, token expiry/revoke, wrong callback state, no admin secret in client                                 | M5–M6                      |
| Payments         | Hosted checkout via Core and `pay-new`, duplicate/out-of-order events, pending credit/restart and review states                                               | M6; qualify RUB separately |
| Lifecycle        | Helper crash, closed UI mid-stream/payment, occupied port, restart/update during active work prevented, database migration/recovery                           | M3–M6                      |
| Packaging        | Install/update/uninstall/restore on Windows and macOS, signed artifacts, original plain launch behavior disclosed                                             | M4/M6                      |
| Privacy          | Redacted logs/export, retention expiry, summary scope, NewAPI logging untouched, no plaintext vault fallback                                                  | M3–M6                      |

Evidence record: OS/arch, Desktop/package/bundle build, bundled engine/schema, Bridge revision, test scenario, exact capability result, source/destination thread IDs or redacted references, route observations, request/charge IDs, restart needs, sanitized screenshots/traces, date and limitations.

Do not invent exact launch/runtime versions, benchmarks, signing success, pricing or service readiness. A passed Windows test does not certify macOS. A contract mock does not certify NewAPI, Core or `pay-new`. Missing services/hardware are specific blocked checks; keep making independent progress.

<a id="sources"></a>

## 21. Sources and maintenance

Historical concepts, superseded implementation snapshots and operational evidence are retained in the internal GitLab backup. They are excluded from this public checkout and do not create current tasks or prerequisites.

Reference checkout: `/home/sabat/workspace/codexplusplus`, commit `41048a2c0d687fd126cb12cfbf1a7c533f96d781`. Relative source links inside the historical report resolve against that checkout, not `bridge/docs`; resolve them explicitly when investigating. Consult relevant symbols/paths only. No UI/backend code port is authorized by this architecture.

Official documentation consulted on 2026-10-09:

- [App Server](https://learn.chatgpt.com/docs/app-server): documents start/resume/fork and generating schemas for the installed version. This supports schema-first investigation, not a promise of Desktop provider rebind or portable encrypted history.
- [Configuration Reference](https://learn.chatgpt.com/docs/config-file/config-reference): documents Responses provider wire configuration. Match the installed engine before writing settings.
- [Advanced Configuration](https://learn.chatgpt.com/docs/config-file/config-advanced): custom providers and configuration behavior; avoid copying stale profile syntax from older examples.

For the initial 2026-10-09 design, no live Managed Responses, NewAPI, ShtabPay or Desktop request was executed. Later scoped managed Shtabium/Desktop evidence is recorded in the local implementation status file. Read-only web research does not establish endpoint behavior, and untested service/model capabilities remain labelled accordingly.

Maintain accepted decisions with rationale and versioned evidence. Resolve research gates by updating this document, not silently replacing hypotheses with claims. Update `docs/DOCS.md` when human-visible scope, behavior or status changes. Do not change historical files merely to hide past differences.

### Shtabium presentation restoration (2026-10-28)

The Landing presentation is the Shtabium reference. Hosted Support and Invite & Earn bind their transport to the reference views instead of maintaining separate DOM implementations. Top up retains its amount tiles/currency/custom editor and continues in the same panel through Conditions → Payment → Credit. Checkout automatically reconciles the helper journal and recoverable orders before requesting the selected exact-cent server quote; it never asks for the amount twice. Review presents exact payment/credit and published terms, with one primary action. Expired quotes replace payment with refreshed terms and reset consent. Existing accepted orders resume their original invoice attempt; uncertain replies reconcile before another action. Browser payment, received/credit-pending, credited, closed and review-required states have separate guidance. Primary actions remain in the reserved footer; inactive secondary navigation stays circular and translated active labels reserve their measured width before interaction. Opening one non-support notification is an explicit acknowledgement of that original item only; support replies are acknowledged through the visible conversation cursor; an unknown acknowledgement retains its retry identity. BYOK presentation and transport stay separate. NewAPI currently has no Bridge-facing fallback toggle contract; its reference control remains disabled in hosted mode instead of inventing cross-group routing.

### Container release policy

Shtabium backend Docker builds and deployment are owned by separate repositories. Bridge's release pipeline publishes only desktop artifacts and updater metadata. Backend image channels, operator boundaries and production deployment are outside this repository.
