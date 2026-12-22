# Changelog

Release notes follow the changes shipped in each public version.

## 0.1.4

### Chat switching

- Bridge prepares recovered context before switching a saved conversation to an external provider. Automatic preparation is the default and uses a bounded local reconstruction without sending an inference request.
- In **Settings → Conversation continuity**, choose **Manual confirmation** to review and edit the recovered text before switching. Cancel preserves the original conversation and route.
- Context preparation shows progress, keeps recovery available from the current chat, and localizes the review and recovery messages in all seven Bridge languages.
- Changing the provider of an already Bridge-bound chat uses the existing gateway binding, including during an active response or after a failed turn. Interrupted preparations can be reconciled and retried without leaving the switch button stuck.

### Top-ups

- The payment method selector now matches the Bridge interface in light and dark themes. It supports keyboard navigation and compact windows, preserves the current choice if a pending checkout prevents changes, and respects the payment methods available for your account.

Context recovery still depends on the history available from the installed Codex Desktop build. Browser and source-level checks cover this change; live Desktop inference and payment acceptance require platform verification.

## 0.1.3

### Chat switching

- Bridge keeps private conversation data scoped to its original route and model. When a saved chat contains compressed history, you can review and edit recovered text before switching. Cancel keeps the current route.
- Choose **Review context** to recover a saved chat on its current route after a restart. Confirming starts a fresh continuation without sending a message.
- The review can omit earlier messages, attachments and tool results. The feature depends on Desktop exposing saved turns and compaction markers.

### Top-ups

- When both methods are enabled, choose card or SBP in RUB for Russia, or USDT on BEP-20 internationally. You can override the suggested method before confirming an order.
- If Bridge loses contact while waiting for a payment link, check the existing order again without starting another payment.

## 0.1.2

### Hotfix

- **Saved chats.** Bridge can find the selected chat in updated Codex Desktop builds and read its provider from the same chat’s metadata when the next-turn settings omit it. This fixes false “chat changed” errors when switching an idle chat.
- **New chats and forks.** Fixed a provider check that could fail before Codex received the request. A confirmed fork failure now has its own message. Bridge limits how long it retries switch preparation and stops retrying if you select another chat.
- **Active responses.** You can continue in a fork while the original response runs. When Bridge can identify the response, you can also choose to stop it. The original chat is kept, and checking a previous fork never stops a newer response.
- **macOS startup.** Bridge again prompts you to restart Codex when the running app cannot accept a connection.
- **Stability.** Limited background work and queued local requests to keep Bridge responsive during repeated switches and reconnects.

## 0.1.1

### Major fixes

- **First message in a new chat.** When Shtabium or BYOK is the selected default, the first send waits for the external route to be ready and creates the chat with that provider, even if Codex recreates its editor. If route preparation fails, the draft remains available for retry.
- **Saved-chat provider switching.** Native route switching now requires an idle chat. Bridge no longer interrupts an active response automatically when switching. Sending, reconnecting and provider changes are coordinated across Codex windows to prevent conflicting operations on the same thread.
- Preserve pending switch reservations through adapter disposal and reattachment, and reconcile uncertain operations before allowing another switch or send. Bind resume permission to the exact switch RPC so an automatic reconnect cannot intercept it. Older renderer paths without an identifiable resume boundary offer a native fork.
- **Windows startup.** Bridge automatically relaunches with ordinary user permissions when opened as administrator, using the interactive Windows account and session. This fixes elevation-related startup and Codex connection problems. Trusted listener discovery works independently of the launcher's elevation.
- Recover the launcher from stale startup failures when a connection becomes ready again, including during background reconciliation.

### Minor fixes

- Preserve the selected default route for each account or connection profile. A new account starts with native routing until it explicitly chooses a provider. Previously saved scoped preferences are retained.
- Keep the matching native quota warning suppressed for fresh composers using an external default.
- Refresh saved-chat switch availability as the turn settles, and add an accessible help icon explaining how to stop the current turn before switching.
- Keep the existing Bridge route's model and provider controls available during responses, with changes applied to subsequent requests.
- Keep specific recovery guidance when Codex is still opening, waiting for a dialog, or denying foreground focus.
- Clear outdated launcher errors when a new startup decision supersedes them.

### Updates and improvements

- Localize startup, connection, account, support and tray errors in all seven supported languages (English, Simplified Chinese, Ukrainian, Russian, German, French and Italian). Visible error and support status text updates when the Bridge language changes.
- Add localized Windows startup dialogs and actionable recovery guidance for invalid or incomplete packages, inaccessible data directories, duplicate launchers, unavailable ordinary-user sessions and process lifetime failures.
- Improve connection failure messages for missing Codex installations, untrusted listeners, incomplete window attachment, pending cleanup, runtime conflicts and updates blocked by active responses. Preserve startup diagnostic details in local logs.

### Security updates

- Update `serde_json` to 1.0.157 in both Rust lockfiles to address three RustSec advisories.

### Internal updates

- Add shared switch-readiness metadata and request tracking across the UI, helper, Codex adapter and gateway.
- Add regression coverage for first-send routing, cross-window switch admission, adapter disposal, switch availability, launcher recovery and localized errors.
- Update product and architecture documentation for routing and Windows startup, and document public-repository confidentiality requirements for contributors.

Desktop integration remains dependent on the installed Codex build. The startup relaunch fix applies to Windows.

## 0.1.0

**Keep using Codex Desktop after your quota dies.**

This is the first public release of Shtabium Bridge. We built it to make the Codex workflow we use every day a little better, and we’re sharing it so anyone can use it and help shape what comes next.

- Bring your own API keys or connect a local model. You don’t need a Shtabium account to use BYOK. Shtabium API is optional.
- Switch providers from the Codex composer or sidebar. Keep the current chat where supported, fork it, or start a new one with an editable summary. Bridge never sends a turn for you when you switch.
- See context and estimated BYOK spend in the composer when usage data is available. Keep using Codex tools, sandbox and approvals.

Windows 11 x64 and macOS Apple Silicon have installers and signed Bridge updates. Updates appear in Bridge notifications for you to install when ready. The Ubuntu x64 package contains the command line helper. Desktop compatibility depends on the installed Codex version, and macOS integration is still being verified.
