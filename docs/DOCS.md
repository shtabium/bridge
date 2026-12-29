# Shtabium Bridge

Document revision: 98 · Updated: 2026-11-27

**Bridge is under active development.** See [Releases](https://github.com/shtabium/bridge/releases) for public packages and their limits. Packaging and updater checks do not qualify every Codex Desktop build or hosted feature.

## What it does

Bridge adds Shtabium model access inside the official Codex Desktop while preserving native chats, projects, tools, sandbox and approvals. Native Codex connects directly to its original upstream; Bridge never forwards native OAuth or resets subscription quota.

There are two connection choices: Shtabium (shared account and hosted credit) and BYOK (your own provider credentials/billing). Hosted source now connects browser Keycloak sign-in, Core account/access provisioning, wallet/catalog observations, dynamic NewAPI Responses routing, owner cost receipts, referral projections and notification/news reads. Configure the process using the [hosted environment example](implementation/hosted.env.example). Checkout, transfers, withdrawals and support chat now have Core-backed clients; deployed-service and native Desktop acceptance remain open. Explicit demo mode retains local fixtures without creating real accounts, money or delivery. Deployed services and native Windows integration still need acceptance.

## Platforms and delivery

| Stage                  | Target                                                                                        |
| ---------------------- | --------------------------------------------------------------------------------------------- |
| Windows technical MVP  | Real external coding/tools, isolated switching, recovery, usage and native restore.           |
| Early external release | Windows 11 x64 and macOS Apple Silicon, qualified separately.                                 |
| First commercial MVP   | SSO, automatic NewAPI access, real crypto, referrals, support/news and authoritative charges. |
| Payment rails          | Hosted checkout through Core and `pay-new` for Bridge MVP. RUB is optional.                   |

A Windows-only internal candidate is allowed. BYOK has a separate [implementation contract](implementation/BYOK-IMPLEMENTATION-SPEC.md); it and Codex CLI integration are not first-commercial-MVP prerequisites. Other architectures, Linux Desktop and remote injection are unqualified.

On Windows, Bridge automatically starts an ordinary-permission instance when opened as administrator. It uses the interactive Windows account and session, including for Codex activation. If that ordinary user context is unavailable, the startup dialog explains how to recover.

## Inside Codex

The Shtabium button in a visible Codex-backed composer opens the Bridge panel, in both Codex mode and ChatGPT Work on a qualified Desktop build. Attachment preserves the active mode. A second Shtabium entry below the main left navigation buttons opens the same panel, including when the composer is unavailable. It provides model/route selection, input/output/cache prices, 1K/1M units, NewAPI-owned channel failover, balance and chat usage, Settings, Top up, Invite & Earn, Support and notifications. Keyboard navigation, dark/light themes, narrow layouts and reduced motion remain supported design requirements; detailed visual rules belong in the [Bridge architecture](../ARCHITECTURE.md#ux).

The composer button keeps its identity across composer replacement, hides when the Codex editor disappears (including recording/voice mode), and does not attach to the ordinary ChatGPT Chat composer. The navigation entry stays available; without a visible Codex composer, Switch is disabled and the panel explains “Composer unavailable”. Placement uses structural and semantic signals; a missing model-picker attribute alone does not hide Bridge. Discovering the active thread and checking route operations remain separate from displaying account controls.

When opened from the left navigation, Expand fits the view’s content below the button where possible. Taller views use the space above the button as needed, up to the viewport margins. Any remaining overflow scrolls inside the panel.

An acknowledged external route hides the native model selector and shows a compact context/spend pill; returning native restores the controls. Click the pill (or press Enter/Space) to pin its context/spend popup while moving the pointer away. Click again, click outside, or press Escape to close it. Updates retain the pinned popup; changing chats or returning native closes it. Until Codex reports context usage, both the overview and composer pill show a dash, including immediately after a fork; inherited history is not empty context. A positively matched English or Russian exhausted-quota CTA offers an explicit switch; external mode hides its matched quota card and native mode restores it. No broad native permission or send-check bypass is allowed.

Choosing a route sends nothing. A fresh composer creates a chat on the user's first submission, preserving draft, attachments, project and policies. With an external default enabled, the first submission waits for that route and creates the chat with the external provider. If preparation fails, the draft stays available for retry. Existing chats keep their actual route. Default mode preferences apply to new composers in the same account or local connection profile. A new account uses native routing until a route is explicitly selected. The engine’s current provider selection follows the focused window’s active chat. A shared admission guard coordinates requests from other chats/windows and returns selection to the focused chat after a confirmed admission; repeated requests in that chat do not rewrite the provider setting. The selection is scheduling state, not a migration of other chats. Unknown request outcomes require reconciliation without replay. Runtime-dependent behavior is qualified per Desktop build, not from the appearance of a button.

A saved-chat switch requires a Desktop build with an identifiable resume request. If the current response is active, Bridge offers a fork and keeps the original chat. The agent continues by default. When Codex identifies the response, you can explicitly request a stop before creating the fork. The stop may take effect even if the fork fails. Cancelling the dialog leaves the response and route unchanged.

If Codex cannot read the selection, reopen the panel and retry. A pending switch must be checked before another switch or fork can start. Bridge also offers a native fork when the same-chat switch is unsupported. Changing models or providers on an existing Bridge route remains available during a response and applies to subsequent requests.

## Interface language

Bridge supports English, Simplified Chinese, Ukrainian, Russian, German, French and Italian, matching the landing. Choose Language beside Theme in Settings, or use the language selector in the launcher before signing in. Language names appear in their own language. System default uses the first supported language in your operating system’s preference list, with English as the fallback; a manual selection overrides it.

The choice is saved locally and shared by the panel, launcher and tray. Startup errors and native Windows startup dialogs follow this choice, or the system language if no choice is available. Bridge updates its text without a restart, preserving open forms, drafts, selected files and the current operation. Displayed dates, numbers and plural forms follow the chosen language. This implementation still needs the owner’s native build and visual checks.

Bridge does not change Codex’s language, model identifiers, your conversations, support messages or published news. Support buttons and guidance are translated; automatic translation of the conversation itself is outside MVP.

## Models and routes

Initial development model IDs remain gpt-6-astra and gpt-6.1-sol. The managed development route uses https://api.shtabium.com/v1/responses; hosted inference uses the same Shtabium ingress when configured. The scoped Windows Sol smoke result does not qualify Astra, all tools/history, every route or every platform.

In hosted mode NewAPI supplies the complete current-token route catalog, including each route's name, description, model set, capabilities and effective prices. Provider lists all providers with Responses-compatible models in the current token catalog. Model lists that provider’s compatible models across routes. Route lists only routes authorized for the selected provider and model; different models of one provider can have different routes. Selecting another model preserves the current route when supported, otherwise the panel selects a compatible route before an explicit switch. Models available only on another route show that route instead of a price from the current route. Fixed semantic route tiers and discounts remain development fixtures, not production catalog data.

On first use, Bridge preselects OpenAI GPT-6.2 Sol on GPT · Codex when the account catalog offers that pair. When changing providers, Bridge selects that provider’s preferred frontier model available to the account and the route with the lowest known price multiplier for that model.

The panel remembers the last provider, model, route and price unit locally, separately for each hosted account and connection mode. Reopening a native or new chat restores those choices without sending or switching a turn. An existing external chat restores its confirmed binding; saved presentation choices cannot redirect another conversation. Temporarily missing catalog data does not erase the saved selection.

Catalog updates run in the background. The last successfully observed providers, models and routes stay visible during refresh or a temporary connection failure; catalog age alone does not disable Switch. The service checks actual access and current settings when admitting a request. A confirmed withdrawn selection requires an available choice; an unrelated catalog change does not require reselection.

Hosted prices come from the token catalog, including configured token expressions. Simple token tiers display their configured rates; context/time tiers display the range across configured branches. The price tooltip groups input, output and cache rates by tier, states the price unit and shows exact inclusive context thresholds when the expression defines them; for example, up to 272,000 and from 272,001 tokens. The threshold uses the full input context, including cached tokens. Unsupported expressions show Conditional pricing and missing tariffs show Price unavailable. Bundled BYOK reference prices do not replace hosted tariffs. Displayed rates exclude additive tool charges and are not a final charge.

Reasoning/advanced model controls use typed catalog descriptors; changes affect subsequent requests, not already admitted work. Do not silently substitute unsupported models/parameters.

### BYOK profile (implementation candidate)

Bridge itself is completely free to use in BYOK mode. Model requests are billed separately by your provider at its rates.

Launcher chooses BYOK and launches Codex without collecting provider keys. Models shows the bundled OpenAI, Anthropic, Google, DeepSeek, xAI, Qwen, Z.ai and MiniMax catalog, plus OpenRouter/local/custom connections, before setup. Configure endpoints, model prices, limits and supported controls in Models; credentials use the controlled helper/manager vault transport. JSONC contains metadata and credential references, never API key values. The development studio has a separate BYOK surface that reads public metadata from the real local JSONC; keys, tests and routing there are simulated.

The bundled catalog includes GPT-6.2 Astra and Sol, Claude Fable 5.2, and Gemini 4 Carbon, Neon, Hydrogen and Argon. The new presets appear in existing profiles using the official provider connection settings after Bridge restarts or reloads the configuration.

Saving/replacing an API key automatically tests every configured model. Test connection repeats the full list explicitly; only a successful HTTP response, completed provider-native output and exact plain text `Test successful` verify the connection. Probe results are observations, not a permission gate: untested models, temporary errors and HTTP 429 do not lock configured models or substitute Astra. Missing, rejected or revoked keys still require correction. Failed tests create no local usage or cost. Successful probes may incur provider charges; their estimates contribute to Total Spent, separately from chat usage. Test on startup is an optional provider preference, off by default. Autofetch only reads the provider catalog; it cannot validate a connection or enable unconfigured discovered models.

The full test succeeds when at least one model passes and reports available/total below the API key. Each model row has its own test action, progress, result and last-test date; individual tests leave the full-test summary unchanged. Grey means not tested, red means the latest probe failed on this endpoint, and green means verified available. Results and dates are stored in local SQLite and restored for the same connection and model request configuration. Removing a model deletes its test history; re-adding its ID does not restore old results. Model rows display input/output/cache-read prices together.

Selecting another BYOK model/provider while BYOK is active applies that exact selection to subsequent requests in the same conversation, including an armed fresh composer. A saved Bridge-bound chat keeps its thread and engine provider identity; changing its gateway binding does not stop an active response, fork, prepare a summary or restart Desktop. Already admitted requests keep their captured provider, model, credentials and tariff. Selecting a model while native mode is active only stages the choice until Switch to BYOK. Switching a saved native chat to the Bridge adapter creates one native fork, keeps the original chat, and applies the selected adapter to the child; it does not attempt an in-place native resume. Choosing a route never sends a coding turn. Upstream rate limits remain provider responses; Bridge does not silently change models or retry the coding turn.

BYOK responses are normalized to Codex-compatible Responses history before Desktop stores them. Provider-private reasoning/signatures are held separately in protected local SQLite, isolated by installation, host, thread, endpoint, model and credential identity; only the matching destination receives them when the next request is built. Explicit Bridge forks copy that private continuation state with inherited history. Native forks are not blocked because the source used Anthropic or another provider. Existing native history is not rewritten in bulk; previously stored opaque provider artifacts and unsupported media/server-tool protocols remain compatibility limits requiring their own qualification.

External fresh chats and Bridge-created external forks use native code mode with deferred third-party tool discovery. This keeps the native tool registry/executor while avoiding eager inclusion of every connected app's full tool schemas. It does not remove project instructions or conversation content. Scope and exact Desktop measurements are recorded in STATUS.

BYOK context compaction uses the lowest estimated-cost compatible model among enabled configured models of this chat's provider. It considers configured prices/tariff rules and context/body limits, independently of probe history. Comparison uses reported input tokens plus a common 8K output allowance; without input telemetry it compares equal input/output rate weights using the highest applicable rates across each model’s context bands. Missing context telemetry does not exclude configured models with context-dependent tariffs; these ranking rates do not become measured usage or charges. The actual output is capped at the model limit or 8K. Only the compaction request changes model; the chat keeps its selected model. Missing compatible models/prices, incompatible history and provider errors report a specific cause without automatic replay. This is implemented and source-tested for the inspected engine's structured compaction marker; live Desktop/provider compaction remains unverified.

All configured prices and estimates use USD per million tokens. Optional pricing shows a dash when unknown. Captured tariff rules distinguish cache reads/writes and lifetimes, context thresholds, date/schedule and service tier. Input/output counters are sufficient for a local token estimate: missing cache counters or an unavailable cache breakdown use ordinary input pricing for the unclassified tokens, without inventing cache telemetry. The UI explains this approximation; provider billing is authoritative. Missing input/output counters or ambiguous tariff rules stay unknown. Previously unavailable completed BYOK estimates are reconciled at helper startup against their saved counters and frozen tariffs; interrupted requests and hosted receipts are not repriced. One narrow correction also repairs recognized estimates from the former price editor, which discounted base prices but left cache-write, long-context and service-tier components at official rates. It requires an exact match to that legacy tariff shape and, for a known amount, the old estimator; original numerical records are retained atomically. Custom tariffs remain unchanged. Partial cumulative usage frames retain earlier cache counters; counters are replaced rather than summed. Local currency is display-only and shared between Shtabium/BYOK, with editable symbol/multiplier (initially ₽ and 86). Priced BYOK models use the shared model picker, currency and 1K/1M controls; reasoning, temperature (0–2, step 0.1), Standard/Pro and advanced parameters appear only when declared supported. The official-price coefficient scales every tariff component, including cache writes, context bands and service tiers; base-price edits preserve their relative rates. Editing an individual tariff clears the coefficient when prices stop being proportional. The separate bundled official-price reference supplies rounded comparative discounts; it is not a provider billing receipt.

Advanced configuration in BYOK Settings explains the JSONC/schema, reloads external file changes and restores the separate bundled preset after backing up the current file. Restoring retains vault keys but requires testing again. Normal setup does not require editing the file. BYOK hides hosted commerce/notifications and shows Total Spent. Provider response-header timeout defaults to 180 seconds and applies to connection probes and subsequent requests in open chats; changing it preserves active requests and successful connection evidence. After admission, the UI waits up to 60 seconds for a connection-test result, then shows a red timeout error in the usual test feedback. It continues reconciling the original operation without sending another probe. Settings switches profile directly for a signed-in Shtabium account; otherwise it records that sign-in is required and leaves the launcher available from the tray for an explicit open. Profile changes and probes never send a coding turn. Expansion preferences are remembered per profile/view.

With Codex live web search enabled, Bridge translates search to the selected provider’s tool for DeepSeek Flash, DeepSeek V4 Pro and the bundled Google Gemini models. Codex tools remain available in the same request. Gemini sources are returned as citations on the relevant text. A cached-only search policy or provider-specific filters require a destination that can enforce them.

Responses, Chat Completions, Anthropic Messages and Gemini native request/stream adapters are implemented in source. Actual user-key inference, provider-specific tool/history/cache behavior and native Desktop interaction still require live qualification for each provider. Catalog presence and successful source/mock tests do not establish that qualification; macOS protected-file credential storage and session recovery remain separate live checks.

The model dropdown remembers explicit model choices on this device, with the most recently selected model first. Provider options include their icons. Hosted Route options sort by the selected model’s configured price multiplier (largest discount first), with Official last; unknown prices are never treated as zero. Opening a support notification offers a compact Open support chat action that opens the support conversation. Notification details retain their reading position across background observations.

Hosted model controls come from the server catalog cached by the local helper and refreshed every 30 seconds. Missing model metadata is shown as “Model settings are not configured by the service”; it is distinct from a model with no published adjustable controls. Hosted requests use only explicit, catalog-validated settings for that route, preserving provider defaults otherwise instead of inheriting native Codex tuning. Initial reviewed server profiles cover reasoning/output controls and OpenAI verbosity/Standard/Pro where declared. Reasoning-dependent sampling, service-tier pricing, native cache operations and tool-policy overrides need a richer qualified contract; their BYOK controls do not establish hosted support.

Desktop metadata such as chat titles, descriptions and activity summaries uses the native lightweight text generator, separately from the coding chat. These requests try Codex directly even when a quota observation says it is exhausted. The owner-authorized automatic fallback uses the same identified external chat's selected route only after an actual, definite native admission refusal. Empty output, cancellation, timeout, transport failure and an unidentified or changed source never authorize paid fallback. Metadata generation does not switch the coding chat or send a coding turn. Generic text and Git-message helpers remain native-first; a swallowed/ambiguous failure is not proof for retrying them.

## Channels and automatic fallback

Hosted failover uses NewAPI's existing channel priorities, retry settings, affinity and configured auto groups. Bridge has no separate backup-route selector or fallback-price protocol. Explicit route choices keep their authorized group. Production names/model availability and prices come from NewAPI; savings require a comparable Official reference. The injected route surface has no Auto fallback control. The Shtabium API dashboard card opens access, model and usage setup with the same account balance.

NewAPI owns hosted retries and admission. Bridge adds no retry loop or fixed two-attempt limit. Actual stream/tool/affinity safety requires deployment qualification. Bridge never splices partial answers or replays executed tools. Native-to-Shtabium switching always requires user action.

The promised policy is no customer charge for failed/partial/cancelled unfinished inference, across all NewAPI ingress. Earlier successfully completed calls in the same agent task remain paid. Actual interrupted-stream behavior must be qualified in NewAPI before commercial activation; unknown outcomes remain under reconciliation.

## Continuing a conversation

BYOK-to-BYOK selection uses the gateway binding described above. Switch keeps the same chat when the installed engine can confirm its new provider, permissions and history. If the engine cannot change the provider of a saved chat or definitively refuses, Bridge offers to create a fork with the selected route and inherited history. Continue with Shtabium in the Codex quota notice uses the same review. Bridge checks a lost response against the original operation before any new attempt.

Review the destination and choose what happens to the original after creation: keep it in the chat list, archive it, or permanently delete it. Delete has a separate warning and an explicit confirmation label. Bridge remembers the confirmed choice for the next review. You can also set the default in Settings. Cancel leaves the original chat and the saved choice unchanged.

Bridge checks the saved conversation before switching to an external route. In Settings → Conversation continuity, **Automatic** (the default) prepares a bounded local fallback in case the next request contains compressed history, including markers absent from the visible history. The fallback is used only when the gateway needs it. **Manual confirmation** shows the text and the selected destination before switching. Edit missing details or cancel to keep your current route. While preparation or confirmation is pending, the selected chat cannot start a new turn. To recover a saved chat without changing models, choose **Review context** on the current external route. The next user send still verifies compatibility with the actual request. No login, checkout, route selection or fork submits or replays a coding turn. If Codex refuses to create the fork, Bridge reports that failure and keeps the original chat.

## Sign-in and payment

Production flow: browser Keycloak SSO -> one customer/NewAPI user -> automatic user-owned application key -> optional top-up -> confirmed credit -> user's next send. The browser callback shows success only after token exchange, Core identity checks and secure session storage finish. Its result page matches the Shtabium Keycloakify theme and uses the Bridge interface language. After a successful sign-in explicitly initiated in the launcher, Bridge restores that window and attempts to bring it forward while preparing access. The result page says sign-in succeeded and the tab can be closed, then silently attempts to close after seven seconds. Browsers may block scripts from closing tabs opened by another app, so the user may need to close it with browser controls. Failed sign-ins stay open. Application access is prepared separately, with automatic checks of the original provisioning operation before connecting to Codex. If the configured Core origin is unavailable, Bridge keeps the original operation recoverable and reports the affected Core operation instead of silently switching to the NewAPI origin.

After signing in with an updated Bridge, your session can survive closing the app. Bridge renews it with Keycloak when the hosted panel is active. The session expires after seven days without renewal or fourteen days from sign-in. An existing session takes up the new limits at the next sign-in. Web-cabinet sessions keep their own limits. Signing out clears the local session and asks Keycloak to revoke that Bridge session. Financial actions can still require a fresh browser sign-in. A temporary Core outage during account validation keeps renewed credentials available for the next check.

The NewAPI sign-in and registration pages can open the installed Bridge account screen. Continue in browser inside Bridge starts its own sign-in; the website does not pass its session to the app.

MVP login methods: email/password, Telegram and GitHub. Social email is optional; add verified email later. Voluntary TOTP/email-code 2FA and identity recovery use branded Keycloakify flows. Login from Bridge or the NewAPI cabinet must converge without duplicate accounts/grants. Log out clears the local Bridge credentials, detaches its UI and opens Keycloak logout for the current browser session; browser launch does not prove SSO logout has finished. Manage sessions opens the Keycloak account page, where you confirm termination of sessions on other devices. It does not claim that opening the page signs out every device. Key revoke and account suspension remain separate; recovery never trusts Contact alone.

NewAPI owns the shared spendable USD wallet and inference debits. Core owns credit history, grants/referrals, payment orchestration, support and news. Core quotes the top-up amount and USD wallet credit, including configured promotions. Canonical precision is not the UI's two decimals. Display currencies/custom coefficients do not change accounting.

Core and `pay-new` handle top-ups. Choose the available RUB or USDT payment route in the Bridge payment selector. RUB checkout offers card or SBP on the hosted payment page, and USDT uses BEP-20. A country hint or local time zone can suggest a default when both methods are available. The payment page shows the available ways to pay and any asset, network and transfer instructions. History still shows the original amount and currency of past payments. A browser return does not confirm money. Bridge preserves the original checkout operation in its protected helper journal while Core reconciles any uncertain response. Callback completion does not switch chats or send inference.

The default USD preset is 20 USD. Enter a different amount or choose a preset. Presets show the top-up amount and projected USD credit including any bonus. If Core has not supplied preset credit values, the hosted form shows preset top-up amounts. The development preview labels its example credit values. The totals stay in place while Bridge requests an updated quote. The previous credit and bonus are labelled as a previous quote until new values arrive. The exact quoted amount, USD wallet credit and bonus appear on the same screen before consent. An expired quote requires fresh consent. Continue to payment creates the order and opens the browser when the original invoice is ready. The payment deadline appears with the open invoice. A saved open order offers the payment page without opening it on entry. Back to amount returns to the form and leaves the original order available until the payment deadline. Orders next to History shows the count and details of active orders, with a browser action for ready invoices. When no orders are active, the disabled Orders button explains how to create one.

Pay labels the address-only QR, provides separate copy actions for the amount and receiving address, and checks crypto confirmation automatically. Test checkout is identified as a test payment. After payment confirmation, Get me back returns to the web wallet for a browser checkout or opens the original order status in Bridge on Windows 11 and macOS. An explicit web wallet link is available if the app does not open. Bridge monitors the original order after the panel closes while the same signed-in context remains active. It refreshes the balance after confirmed credit. History paginates owned credit records and retains the amount draft.

Core config initially grants USD 0.20 once at registration; zero disables it. The credit works through the shared NewAPI wallet, not only Bridge. Quotes, bonuses and limits come from the server rather than fixture copy.

Referrals attach at registration; self-invited new/multiple accounts are allowed. Defaults: first seven eligible paid+credited top-ups, actual paid basis, 25% before 2027-02-01 00:00 Europe/Moscow and 15% from then. Date/timezone, rates, cap and inclusive thresholds are configurable. Gifts/grants/referral transfers do not earn rewards.

Invite & Earn reads its description and eligibility text from Core's public policy, including before sign-in. Core can publish a single plain-text string or localized variants. After Core activates new copy, reopen Invite & Earn to see it without updating Bridge again. A missing description or rules section is omitted.

Transfer an arbitrary exact amount/Max from USD 1 to the main wallet; request manual USDT/BSC withdrawal from USD 5 through authenticated support. Shtabium pays network fees in addition. Reservations and unknown results cannot be spent again. Current referral fixtures cannot transfer or withdraw real money.

The independent API Core project defines these policies and records its own backend qualification. Backend code does not live in Bridge.

## Support and notifications

Launcher and Desktop offer a HelpDesk chat before and after sign-in. When signed in, Launcher and Desktop show the account conversation. A guest conversation remains with its protected device session. Sign-in opens the account conversation, and signing out returns to the guest conversation. Operators reply in Tools and the widget shows their replies. For signed-in support, Tools receives the verified account email as the contact name if available.

The widget accepts up to ten PNG, JPEG, GIF, WebP, PDF, DOCX or UTF-8 TXT, MD and CSV files per message. The support service sets the current file size limit, up to 150 MiB per file and per message. Messages may contain only an attachment. Staged uploads, file downloads and history are scoped to the current contact. Temporary failures recover using the original submission key. A blocked or failed send has its own visible status and leaves its draft available in the outgoing list. The widget displays why an attachment could not be sent. A rejected file stops immediately, and a transient upload stops after three unsuccessful attempts.

The first message of a new ticket carries an operator-only note with the Bridge build and version, device model and architecture, operating-system name and version, public IP and country code where available. The note is omitted from widget history and notifications. After the cutover, legacy support history is cleared.

If the chat cannot refresh, it keeps visible messages and offers a retry. A download shows its preparation status, then offers a save link or a retry if the file could not be prepared. Messages can be sent while history is loading. The chat displays older messages above new ones. Replies, edits and deletions synchronize in the background. A reply becomes read after it is shown in the focused chat. Account recovery and withdrawal decisions use the existing Core operations.

Service notifications cover credit, referrals and support. Confirmed top-up notifications show the amount credited in USD and the notification time. Open their Top-up history action to see the account’s payment and credit records. Product news comes from announcements authored in our deployed NewAPI admin. IDs/read state persist across devices; opening a notification does not alter funds or mark an entire conversation read. Targeted campaigns and a unified staff/customer portal are future scope. Support replies are grouped into one evolving notification with an unread-reply count. Opening the notification preview leaves its replies unread. Only incoming replies actually exposed in the focused, visible support chat advance that conversation's read cursor; hidden history and a background window do not count as reading. The grouped notification disappears when all its replies have been read, and a later reply creates a new unread notification. Core acknowledges the correlated notifications atomically with the conversation cursor. Account updates use Core's authenticated SSE wakeups followed by fresh history reads; reconnect and periodic reconciliation retain recovery. SSE does not prove that a reply has been shown or read. Opening another individual notification explicitly acknowledges that item, using its original recovery identity if the reply is lost. It never marks support messages read or changes funds. The reference model settings use catalog-authorized Responses parameters, validated again in Rust and frozen per request. Per-invitee paid-top-up counts and earnings require the updated Core projection; older servers show unknown values. Bridge does not expose an Auto fallback control or client fallback planner. Hosted failover remains owned by NewAPI.

The hosted client now reads bounded service notification history and current plain-text news through Core, with account isolation and stale indicators. Explicit read acknowledgements, detail views and paginated history are implemented; the latest grouped-notification/cache changes still require Desktop acceptance. News failure does not hide service notifications. No deployment/delivery acceptance is implied by source tests.

## Understanding cost

| State               | Meaning                                                                                   |
| ------------------- | ----------------------------------------------------------------------------------------- |
| Estimated           | Local calculation from known usage and captured rates; includes developer/BYOK estimates. |
| Pending             | Final server receipt/charge is not yet available.                                         |
| Settled             | Final charge from the authorized NewAPI record.                                           |
| Unknown/unavailable | Missing information, never automatically zero.                                            |
| Stale balance       | Last NewAPI user-wallet observation with time; concurrent devices may change it.          |

After a completed hosted response, known usage and the admission’s captured catalog can supply a local estimate, marked with ~. Supported input/output/cache prices and input-length tiers are evaluated without executing catalog code; unsupported pricing remains pending. The token estimate excludes separately metered server-tool charges. The final owned NewAPI receipt replaces the estimate. A pending receipt does not erase it, and estimates never change the wallet.

Chat totals use durable numerical usage and frozen fork attribution; later source activity does not inflate a child and installation totals deduplicate requests. Input/output/cache semantics are provider-specific; cached input is not counted twice. Local lifetime totals are not automatically an all-device total.

For verified local BYOK/Shtabium routes, native subscription-quota updates refresh the composer gate independently of the native account limit. Model/reasoning changes, same-chat composer replacement, disabled-control changes/insertion, a pointer attempt or Enter refresh the native scoped selector even if native quota is currently available; they do not submit an extra turn or clear other native blockers. Native mode retains its subscription limit.

Unknown Tokens/Spend show dashes. Known partial totals can show + with an explanation that the full total is unknown. Context can show its documented visual-zero fallback until engine telemetry arrives; missing money/usage is not changed to zero internally.

The developer USD 5 wallet belongs to demo mode; hosted mode blocks the developer credential/expense writer and shows only the observed NewAPI wallet or an unavailable/stale state. Read the user wallet, not just key allowance. Never derive a request charge by subtracting two balances or debit again from local counters. A displayed balance is not a server reservation.

Hosted request costs reconcile NewAPI-owned final receipts through Core. Pending or absent receipts stay unknown; local counters never debit the wallet. Routing policy refresh applies to future admissions while each running request keeps its frozen route/model/revision.

## Installation, updates and restore

Get Bridge from [GitHub Releases](https://github.com/shtabium/bridge/releases).
Run the Windows setup EXE or drag Bridge from the macOS DMG into Applications. The
Ubuntu x64 package provides the CLI and local helper. Windows SmartScreen and macOS
Gatekeeper may show a warning where OS code signing is unavailable. If you installed
a preview without an updater, install the current release once to join the update channel.

For local builds, see [BUILD.md](implementation/BUILD.md) and
[manual validation](../scripts/windows/manual-validation.md). Quit an older Bridge
copy from the tray before launching another version; Codex can remain open. An invalid
or oversized injection bundle blocks setup before Desktop windows are changed.

When a release build has a configured HTTPS updater endpoint and matching Tauri verification key, Bridge checks for a newer signed artifact in the background. A compact update item appears in the existing notification list with the version and release notes. Installation creates a protected request and waits for an idle Bridge boundary, with no active turn, tool, approval or recovery operation. Windows exits into the signed installer during installation. macOS requires a later app restart after the bundle swap. A build without updater configuration reports no update availability and does not fabricate a release state.

Launcher preserves existing debug windows and connects Bridge to each supported window. If non-debug windows exist, the confirmation shows exact counts: detected, closing, retained and newly opened. After confirmation it closes only non-debug Desktop instances. With any retained debug instance it opens no replacement; with none it starts one debug window. Auto restart is an explicit launcher preference: when enabled, the reviewed non-debug restart scope is executed without another prompt; when disabled, closing Desktop requires the current confirmation (`Restart all` for all-non-debug windows or the explicitly scoped close action for a mixed set). The active phase and process row say `Restarting Codex…` while this work runs. A changed scope requires a new decision. Other installations/users are excluded. Route switching never implicitly restarts Desktop.

For this MVP, Bridge does not recreate closed windows, which chat each displayed or their positions, and does not preserve unsaved drafts or attachments. Saved conversation history remains in Codex. The confirmation and Auto restart help disclose this before closing. Ordinary new windows opened from a debug instance also support Bridge attachment without another restart. Bridge preserves an existing Codex or ChatGPT Work composer/chat; when a coding composer is absent, it prepares the Codex workspace and never sends a coding turn while connecting. Startup/source checks do not prove live Desktop compatibility or a measured speed improvement.

Bridge starts hidden in the tray; background sign-in, profile and lifecycle work never opens or foregrounds the launcher. The successful completion of a browser sign-in explicitly initiated in the launcher is the exception: it restores that same window and attempts to focus it. Tray left-click opens the launcher; right-click provides Show/Hide and Quit. Actual window state drives Codex-is-closed feedback. Auto-close defaults off; failed focus never triggers restart. Quit remains available during pending operations, bounds cleanup and leaves Codex open. Closing the launcher hides it to the tray.

Logout clears local Shtabium access and detaches UI without altering native auth/history. Restore removes only owned integration, preserves concurrent config edits/current OAuth and reports conflicts. Recovery does not require hosted availability, login or balance. Unknown Desktop builds disable unverified mutations while safe diagnostics/native recovery remain available.

## Data and diagnostics

Secrets remain in OS/server storage. Choosing external inference sends the scoped request/context to that provider; local Bridge does not mean local model execution. Content diagnostics are off by default; explicit exports are previewable/redacted.

| Local data                                                            | Default retention                  |
| --------------------------------------------------------------------- | ---------------------------------- |
| Redacted diagnostics                                                  | 14 days                            |
| Usage detail                                                          | 90 days                            |
| Daily usage aggregates                                                | 365 days                           |
| Private provider continuation fields                                  | Until local Bridge data is removed |
| Numerical lifetime/fork ledger                                        | Until local Bridge data is removed |
| Explicit temporary content diagnostics and abandoned prepared summary | 24 hours unless explicitly saved   |

Unresolved operations/ownership journals remain until safe to clean. Native conversation retention and NewAPI logs/settings are untouched. Hosted Core financial/support retention is separate; account deletion is requested through support.

## What comes next

The current task and the local implementation status file determine work. Windows tools/history/recovery/isolation/native acceptance and macOS qualification remain bounded gates. Hosted integration follows the independent API Core contract and actual deployed service evidence; a paused backend task is not resumed by reading this guide.

## Project documents

- [ARCHITECTURE.md](../ARCHITECTURE.md): local engineering/UX contract and client integration boundaries.
- [AGENTS.md](../AGENTS.md): workflow and verification rules.
- Local implementation status file: current capability/artifact evidence for maintainers.
- [BUILD.md](implementation/BUILD.md): verified commands.
- API Core: hosted account/payment policy is maintained in the separate backend project.
