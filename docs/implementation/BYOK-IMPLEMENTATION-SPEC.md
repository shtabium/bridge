# BYOK Mode — Production Implementation Specification

This document specifies the target BYOK behavior and acceptance requirements for Shtabium Bridge, preserving official Codex Desktop, native inference, Shtabium mode, recovery and security boundaries. It does not assign a standing implementation task or certify current production readiness.

**Audience:** maintainers implementing or reviewing BYOK. Repository operating rules remain in [AGENTS.md](../../AGENTS.md).

**Document status:** target design specification. Current implementation, verified environments and open limits belong only in the local implementation status file. This document does not assign a new task or claim production readiness.

**Scope decision:** Windows 11 x64 is the first production target. macOS Apple Silicon must pass the same BYOK acceptance gates before a public cross-platform release.

**Protocol decision:** the first BYOK implementation slice supports both OpenAI-compatible Responses and Chat Completions. The production architecture must be protocol-extensible and must cover the major frontier provider families through native adapters or explicit compatibility adapters without requiring a later schema or UI rewrite. Anthropic Messages, Google Gemini, and other adapters may only become enabled presets after their own contracts and live evidence are complete.

This user-approved scope extends the repository's earlier Responses-first/deferred-translation plan for BYOK. It does not change native Codex routing, Shtabium channel semantics, or the rule that an adapter is advertised only after evidence.

**Pricing decision (owner update, 2026-10-25):** prices are optional; an unpriced model shows a dash and its cost stays unknown. Configured tariffs are valid decimal USD amounts per million tokens, including explicit cache lifetime/context/date/tier rules. Display currency never changes stored rates. Probe success requires exact completed assistant text `Test successful`; HTTP success alone is insufficient. Per the owner update on 2026-10-28, probe history does not grant or revoke routing permission: enabled configured models remain selectable with saved credentials after untested, temporary-error and HTTP 429 outcomes. Missing, rejected and revoked keys still require correction. Failed tests create no local usage or cost.

**Provider decision:** production readiness requires live verification of every enabled preset/provider with a user-supplied key. Contract mocks and source checks are necessary but insufficient.

## 1. Product and architectural invariants

The following are hard requirements:

- Native Codex inference remains direct from Codex to its original upstream.
- Native OAuth is never sent to Shtabium, Managed Responses, a BYOK provider, or NewAPI.
- BYOK keys remain in the current user's OS credential store. The config file contains references and metadata, never secret values.
- Injected UI never owns secrets, authoritative charges, or disk mutations.
- Every external request is frozen to an exact `(installation_id, host_id, thread_id, process_generation, provider, model, config_revision, parameter_snapshot)`.
- Unknown or ambiguous request identity is rejected. Active-tab, global-selected-provider, prompt-hash, and `previous_response_id` heuristics are not request identity.
- A provider/model change affects future admissions only. An already admitted request retains its immutable snapshot.
- Switching, provider setup, credential callbacks, and continuation setup never submit or replay a coding turn.
- Existing chats retain their actual route. Global mode preference applies to future route choices and new composers.
- Same-thread behavior remains capability-gated. If the installed engine cannot preserve provider/history/policy semantics, use the existing fork and summary recovery ladder.
- No partial stream is combined with another upstream attempt.
- BYOK automatic fallback is off by default. Any opt-in fallback is explicit, bounded, provider-compatible, and never silently becomes Shtabium fallback.
- Local BYOK cost is an estimate. Missing usage is unknown. Provider-reported usage is preserved with its source and timestamp.
- Native config edits are ownership-aware, atomic, conflict-aware, and restorable. A Bridge failure never overwrites unrelated Codex settings.
- Unknown Desktop builds retain safe diagnostics and native operation, but disable unverified mutations.

These invariants are the safety boundary. They are not reasons to narrow the product surface. BYOK must be broad enough for real users who bring different frontier providers, compatible gateways, local endpoints, pricing schemes, auth styles, model parameters, tools, images, history semantics, and rate limits.

### 1.1 Breadth and depth target

The provider layer must be designed around an adapter registry rather than a single OpenAI-shaped implementation. The production catalog should be able to represent:

| Provider family                                         | Typical adapter                                                | Required capability coverage                                                                                     |
| ------------------------------------------------------- | -------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------- |
| OpenAI                                                  | Responses and Chat Completions                                 | reasoning, tools, structured output, images, streaming, usage, cached input, response/history IDs                |
| Anthropic                                               | Messages                                                       | extended thinking, tool use, prompt caching, streaming, usage, image inputs and provider-specific content blocks |
| Google Gemini                                           | Gemini native adapter and compatible endpoint where applicable | generate/stream, function calling, structured output, multimodal input, usage and safety metadata                |
| DeepSeek                                                | Chat Completions or verified Responses-compatible adapter      | reasoning modes, conditional sampling, tools, structured output, images where supported, usage                   |
| xAI and other OpenAI-compatible providers               | Chat Completions or Responses                                  | model-specific limits, tool behavior, streaming, usage and provider errors                                       |
| OpenRouter, Together, Fireworks and similar aggregators | OpenAI-compatible adapter with provider metadata               | upstream model identity, routing metadata, limits, tool support, usage and cost dimensions                       |
| Local OpenAI-compatible servers                         | Chat Completions or Responses                                  | loopback policy, no-cloud disclosure, model discovery, streaming, cancellation and missing-usage handling        |

The initial Windows product slice may enable only the providers for which exact documentation and live evidence exist, but the contracts, catalog, UI, and storage must not hard-code a two-provider or OpenAI-only ceiling. Adding a verified provider must be a data/catalog and adapter operation, not a rewrite of route identity, model settings, or the Models tab.

The model descriptor must be deep enough to represent provider-specific behavior without exposing unsupported controls. At minimum it must cover reasoning effort/mode, output limits, sampling controls, stop sequences, penalties, logprobs, structured output, tool choice, parallel tools, image detail, cache policy, service tier, region, safety settings, user metadata, provider-specific thinking budgets, and conditional parameter rules. Every field is capability-gated and validated before admission.

## 2. User-visible modes

Bridge exposes two launcher profiles:

### Shtabium mode

Shtabium mode provides the existing account, hosted catalog, Shtabium channels, balance, fallback policy, top up, and support surfaces according to the current product contract.

### BYOK mode

BYOK mode connects to user-configured providers through the local Bridge gateway. It does not require a Shtabium account and does not expose Shtabium balance, top up, notifications, or injected support.

The launcher support action remains available in both profiles. The existing Shtabium account session and BYOK provider configuration are retained when the user changes profile. Changing profile does not silently reroute an existing conversation.

The profile is an installation-level preference. A conversation still has an independent actual route:

```text
Mode preference: Shtabium | BYOK
Conversation route: Native | Shtabium | BYOK
```

If the current conversation is already on a route that differs from the selected launcher profile, the injected UI displays the actual route and offers an explicit user action to change it. It never changes the endpoint merely because the launcher profile changed.

## 3. Launcher requirements

### 3.1 First-run screen

Replace the current Shtabium-only account gate with two equal primary mode cards:

**Shtabium mode**

- action: `Log in to Shtabium`;
- supporting text: hosted models, account balance, channel pricing, fallback, top up and support;
- tooltip: `Use Shtabium-hosted models with account access, balance and paid routing.`

**BYOK mode**

- action: `Configure providers` or `Continue with BYOK`;
- supporting text: provider keys stay on this device and provider charges are direct;
- tooltip: `Connect your own provider keys. Bridge stores only secure references and sends requests to the configured provider.`

Both cards must be keyboard accessible, have visible focus, work in narrow windows, and explain that native Codex remains available without either profile.

### 3.2 BYOK setup

The first BYOK action opens a setup screen with:

- a short privacy explanation;
- a provider preset selector;
- `Add custom provider`;
- API key entry into the OS vault;
- endpoint and protocol review;
- model selection;
- optional USD-per-million price entry;
- `Validate configuration`;
- `Continue to Codex`.

The key field is write-only from the UI. Clear it after submission. Show only masked presence, last four characters if the vault API explicitly permits it, and rotation/removal actions.

If no valid provider/model exists, Bridge may attach to Codex in native mode, but the BYOK model picker must explain disabled controls through custom hover tips explaining the missing/rejected key or incomplete model configuration.

### 3.3 Mode switching

After setup, the launcher always offers `Change mode`.

Switching profile:

- persists the new profile only after a successful local write;
- does not send a turn;
- does not cancel an active request;
- does not delete either profile's credentials or catalog;
- does not modify native OAuth;
- updates future new-composer defaults;
- leaves the current conversation route unchanged;
- reconciles the result after timeout instead of repeating the mutation blindly.

### 3.4 Existing launcher behavior

Retain the current safe restart decision, exact Codex process inventory, target selection, auto-restart preference, auto-close behavior, focus fallback, tray lifecycle, and launcher support entry. BYOK setup must not restart Codex merely to save a key or price.

## 4. Injected BYOK UX

### 4.1 Main view

The BYOK main view contains:

- provider/model picker grouped by provider;
- model display label and upstream model ID in a tooltip;
- `Estimated` price information in the configured provider currency;
- currency display switcher;
- token-unit switcher (`1K`/`1M`);
- context and output limits;
- reasoning control only when supported by the model descriptor;
- advanced model settings gear;
- explicit `Switch to BYOK` / `Switch to Codex` route action;
- visible provider health/configuration state;
- usage and estimate state for this conversation.

The BYOK main view must not render:

- Shtabium balance;
- top up;
- Shtabium channel cards;
- hosted fallback labels;
- notification bell/panel;
- injected Support tab.

The panel footer contains `Settings` and `Models`. The main route action stays separate from utility navigation.

### 4.2 Models tab

Add a first-class `Models` utility view. It must support:

- provider list and provider status;
- protocol and endpoint display;
- secure key presence, rotation and removal;
- preset models;
- custom models;
- model enable/disable;
- optional USD-per-million price editing and separate cache/context/tier rules;
- local spend and throughput guardrails;
- capability and limit editing where the provider contract allows it;
- source documentation URL;
- catalog revision and last validation time;
- `Validate provider`;
- `Discover models` when the adapter supports a safe model-list operation;
- provider usage/quota view only when the provider exposes an authenticated, read-only endpoint;
- `Add provider`;
- `Add custom model`;
- import/export of redacted configuration;
- remove provider with confirmation and affected-thread preview.

Removing or disabling a provider never deletes existing conversation metadata. Existing threads become `provider unavailable` and offer return to native, repair, fork, or summary recovery according to capability.

### 4.3 Settings tab

BYOK Settings retains application settings, appearance, language, continuity, recovery, diagnostics, restore, and local retention. It adds:

- active launcher profile;
- default BYOK provider/model for new composers;
- default display currency;
- manual FX settings if the user chooses a custom currency;
- privacy explanation for local BYOK request forwarding;
- provider validation status;
- config path and schema version;
- an advanced-user configuration section with file/schema guidance, Reload from file and Restore defaults; restoration backs up the previous JSONC and retains vault keys. Ordinary setup remains in Models.

### 4.4 Existing Shtabium design system is the source of truth

BYOK must reuse the existing injected Shtabium UI completely. The BYOK implementation must not introduce a second visual language, replacement spacing scale, alternate navigation, new scrollbar geometry, or a parallel expand/collapse interaction.

The implementation rule is:

1. locate the existing Shtabium component, class, helper, CSS token, or layout behavior;
2. reuse it directly or extract the smallest shared component without changing its rendered Shtabium behavior;
3. add only the minimum BYOK-specific markup/data needed for provider/model content;
4. keep the existing dimensions, typography, colors, borders, radii, transitions, focus treatment, hover states, responsive behavior, and accessibility labels;
5. add new CSS only when the existing system cannot represent the new state, and then use the existing variables and geometry.

Specifically, BYOK must reuse:

- the existing `utilityNavigation()` and animated `morph-button` navigation;
- the current main menu footer and route-action layout;
- the existing `settings()` view and its card/group styles;
- `observeExpandable()` and the current Settings/Model settings expand-collapse lifecycle;
- the existing `.support-fullscreen-button.settings-fullscreen-button` expand-height control, icon geometry, title-row placement, and `settings-fullscreen` behavior;
- the current overlay sizing, measured content-hug behavior, flex tracks, gaps, and viewport clamping;
- the existing picker, tooltip, segmented switch, modal, card, status, badge, route button, and focus primitives;
- the current dark/light theme tokens and inherited Codex theme behavior;
- the existing `bridge-scroll-surface` contract and pointer reconciliation.

Every overflowing BYOK surface must use exactly the same scrollbar implementation as the Shtabium main menu. Apply the existing `bridge-scroll-surface` class and its existing CSS variables/pseudo-element rules. Do not create a BYOK-specific scrollbar class or tune a second width, thumb inset, radius, transition, hover state, fade, gutter, cursor, or hide/show rule. The required behavior is the current Shtabium behavior: 8 px hit area, 1-to-3 px visual thumb widening through the existing `scrollbar-engaged` state, the existing color interpolation and timing, the existing lower fade, and the existing bottom-fit reconciliation. A new Models list, provider list, advanced form, discovery result list, or validation history must inherit this exact contract.

Before adding or changing CSS, compare the relevant existing selectors in `packages/bridge-ui/src/styles.ts` and the rendering/helpers in `packages/bridge-ui/src/index.ts`. The acceptance review must include a style-diff check: BYOK selectors may add content-specific layout rules, but they must not alter shared Shtabium selectors or regress main-menu geometry. Visual changes are allowed only when required to fit BYOK data into an existing component.

### 4.5 Currency and estimates

Provider pricing has a canonical billing currency. Display conversion is separate and must include rate source and timestamp. A manually entered FX rate is labelled manual. Historical estimates retain the original price snapshot and do not change when display currency changes.

Use `Estimated`, `Provider usage`, `Usage unavailable`, and `Pending reconciliation` states. Never display a BYOK zero balance or zero cost as authoritative.

## 5. Configuration contract

Create:

- `packages/bridge-contracts/src/byok-config.schema.json` — machine-readable JSON Schema;
- [config.example.jsonc](config.example.jsonc) — repository example; the helper uses its protected `byok-config.jsonc` file;
- a versioned Rust/TypeScript parser and validator;
- a protected ownership journal for Bridge-written configuration edits.

The actual user file is JSONC. Writes must preserve comments and unrelated fields through AST edits or an equivalent comment-preserving writer. Do not rewrite the entire document through a serializer that drops comments.

### 5.1 Top-level JSONC shape

```jsonc
{
  "$schema": "./byok-config.schema.json",
  "version": 1,
  "profile": "byok",
  "display": {
    "currency": "USD",
    "tokenUnit": 1000000,
    "manualFx": {},
  },
  "providers": [],
}
```

`profile` is a preference for future route choices. It is not the current route of every conversation.

### 5.2 Provider definition

```jsonc
{
  "id": "openai",
  "name": "OpenAI",
  "baseUrl": "https://api.openai.com/v1",
  "protocol": "responses",
  "credentialRef": "byok.openai",
  "enabled": true,
  "discovery": {
    "mode": "models_endpoint",
    "refresh": "manual",
  },
  "dataPolicy": {
    "region": "provider_default",
    "retention": "unknown",
    "training": "unknown",
    "termsUrl": "https://provider.example/terms",
    "privacyUrl": "https://provider.example/privacy",
  },
  "transport": {
    "connectTimeoutMs": 15000,
    "streamIdleTimeoutMs": 60000,
    "totalTimeoutMs": 1800000,
    "verifyTls": true,
    "allowInsecureLoopback": false,
  },
  "models": [],
}
```

Protocol IDs are `responses`, `chat_completions`, `anthropic_messages`, `gemini_generate_content`, and `local_native`. The first implementation slice may establish the gateway with `responses` and `chat_completions`, but production-ready BYOK v1 includes the native/compatible adapters required by the enabled OpenAI, Anthropic, Gemini, DeepSeek, xAI, aggregator, and local-provider pack. Each adapter becomes enabled only after its contract and live evidence are complete.

`baseUrl` is normalized to an origin plus version prefix. The gateway constructs the fixed endpoint path (`/responses` or `/chat/completions`) and never accepts a request-supplied upstream URL.

HTTPS is required by default. Plain HTTP requires an explicit loopback-only exception. Public or LAN plaintext is invalid. Cross-origin authenticated redirects are rejected.

Do not support arbitrary query-string credentials in v1. Header authentication is represented by an allowlisted auth style owned by the adapter; secret values remain in the vault.

The provider definition may also declare a non-secret connection profile: organization/project identifier, region/data-residency preference, HTTP proxy reference, custom CA reference, mTLS credential references, and provider-specific request headers whose values are separately vaulted. These fields are optional and adapter-owned. Do not add a generic arbitrary-header escape hatch that can bypass the credential and redaction rules.

### 5.3 Model definition

```jsonc
{
  "id": "gpt-6.1-sol",
  "label": "GPT-6.1 Sol",
  "kind": "text_generation",
  "enabled": true,
  "lifecycle": "active",
  "aliases": [],
  "sourceUrl": "https://developers.openai.com/api/docs/models/gpt-6.1-sol",
  "catalogRevision": "provider-preset-2026-10-20",
  "capabilities": {
    "streaming": true,
    "tools": true,
    "functionCalling": true,
    "structuredOutputs": true,
    "vision": true,
    "previousResponseId": true,
  },
  "limits": {
    "contextTokens": 1050000,
    "maxOutputTokens": 128000,
    "requestBodyBytes": 512000000,
  },
  "reasoning": {
    "levels": ["low", "medium", "high", "xhigh", "max"],
    "default": "medium",
  },
  "parameters": [],
  "pricing": {
    "currency": "USD",
    "inputPer1M": "2.00",
    "cachedInputPer1M": "0.10",
    "cacheWritePer1M": "2.50",
    "outputPer1M": "10.00",
    "dimensions": [
      { "kind": "tool_call", "unit": "call", "price": "0" },
      { "kind": "image_input", "unit": "token", "price": "0" },
    ],
    "conditions": [
      { "when": { "contextTokensAtLeast": 272000 }, "multiplier": "2" },
      { "when": { "serviceTier": "fast" }, "multiplier": "2" },
    ],
    "effectiveAt": "2026-10-20T00:00:00Z",
    "source": "official-provider-documentation",
  },
}
```

The preset catalog must include the curated initial frontier list in Section 11, subject to product-owner approval of the final provider links and price snapshots. Every preset must carry its provider, model ID, source URL, protocol, capability descriptor, limits, price snapshot, revision, and verification state. A preset with stale or missing documentation is disabled until reviewed.

The catalog must support arbitrary custom model IDs without requiring a Rust enum change for each model. Built-in Shtabium/managed Shtabium model IDs remain backward-compatible with existing serialized operations.

BYOK v1 model kinds are `text_generation`, `reasoning`, and `multimodal_text_generation`; vision/image inputs are supported when the selected text model advertises them. Pure embedding, rerank, image-generation, speech, transcription, video, and audio-output models are outside the BYOK v1 catalog and route UI. They may be added in a future catalog version without changing provider identity. Lifecycle values include `active`, `preview`, `latest_alias`, `experimental`, `legacy`, `deprecated`, `retired`, and `unverified`.

### 5.4 Required price validation

For a model to become `enabled`:

- currency is a valid ISO-like uppercase three-letter code;
- every required price is a decimal string with explicit scale and rounding;
- input and output prices exist;
- cached input exists when the provider bills it separately;
- cache-write and tool-call rates exist when the provider exposes those charges;
- token unit is `1000` or `1000000`;
- price version and effective time exist;
- the model source is recorded.

If a provider cannot report a rate for a charge category, the model is disabled until the user explicitly enters a documented estimate for that category. The UI must state that it is a local estimate.

Pricing is a conditional schedule, not a single input/output pair. The schema must represent cached input, cache writes, reasoning tokens, image/audio tokens, tool/search calls, long-context thresholds, regional uplifts, peak/off-peak windows, service tiers, batch/priority modes, and aggregator fees. Each condition is evaluated against the frozen request snapshot before an estimate is displayed.

### 5.5 Local spend and throughput controls

BYOK is direct provider billing, so the configuration must support local guardrails in addition to price display:

- maximum estimated cost per request;
- maximum estimated cost per conversation;
- optional daily and monthly local estimate limits;
- maximum input and output tokens;
- maximum images/files and total request bytes;
- concurrency limit;
- provider RPM/TPM limits when known;
- provider retry budget;
- a confirmation threshold for requests above a configured estimate.

These are local admission controls and estimates. They do not claim to be the provider's balance, quota, or billing authority. Unknown usage after a provider response moves the request into an explicit reconciliation state.

## 6. Secure credential lifecycle

The vault reference is the only credential identity sent through management contracts. The secret bytes exist only in the controlled manager/helper path and the upstream transport call.

Required operations:

- `credential.put(provider_id, secret)`;
- `credential.status(provider_id)`;
- `credential.rotate(provider_id, secret)`;
- `credential.remove(provider_id)`;
- `credential.test(provider_id)` when the adapter has a safe non-billable probe.

Credential operations require the current installation and expected config revision. They have stable operation IDs and reconcile after timeout.

The renderer receives only:

```text
missing | present | invalid | checking | valid | revoked | unknown
```

No API key, bearer value, native OAuth token, or secret header may appear in renderer state, DOM attributes, localStorage, SQLite, logs, screenshots, or diagnostics.

## 7. Routing and request flow

### 7.1 Route types

Add `Route::Byok` while preserving serialized compatibility for existing routes. Add an opaque provider/model reference to `Destination` without breaking existing Shtabium managed fixtures.

Recommended logical shape:

```text
Destination {
  route: native | development | shtabium | byok,
  provider_id: optional string,
  model_ref: optional { provider_id, model_id },
  policy: optional channel policy,
  reasoning_effort: optional enum,
  model_parameters: map
}
```

The Rust validator must require provider and model references for BYOK and reject unknown catalog entries, invalid config revisions, unsupported parameters, invalid limits, and invalid configured prices.

BYOK routing policy is separate from Shtabium `ChannelPolicy`. It contains an ordered provider/model chain, fallback enabled state, maximum attempts, retryable error classes, maximum estimated fallback rate, and budget behavior. The UI labels the actual provider and adapter for every attempt. The policy never mutates an account-wide native or hosted provider group.

### 7.2 Frozen binding

Extend the existing `ThreadBinding` with:

- provider ID;
- provider config revision/hash;
- protocol;
- normalized endpoint identity;
- model reference;
- credential reference;
- model parameter snapshot;
- reasoning snapshot;
- price snapshot;
- capability snapshot.

The binding is created only after explicit user route selection and exact-build validation. Issuing a new binding revokes older credentials for that exact compound thread and process generation.

### 7.3 Provider config in native Codex

Continue using a Bridge-owned thread-scoped local provider entry in native `config.toml`, pointing to the loopback gateway. The native provider ID remains Bridge-owned and does not encode arbitrary upstream provider IDs. The gateway binding carries the actual BYOK provider.

This preserves the existing config ownership and restore model and prevents user provider IDs from colliding with Codex built-ins.

### 7.4 Gateway admission

The local gateway must:

1. authenticate the scoped local bearer;
2. resolve the frozen thread binding;
3. verify process generation and config revision;
4. verify the provider definition still exists and is enabled;
5. verify the model and parameters against the frozen catalog;
6. obtain the secret from the vault by credential reference;
7. strip incoming native authorization and irrelevant headers;
8. serialize only supported provider-specific fields;
9. forward once to the fixed adapter endpoint;
10. stream or return the response while preserving item/tool/call identifiers;
11. record usage and lifecycle metadata;
12. release or reconcile estimate state.

The gateway must reject requests if correlation is missing or the provider configuration changed after admission. A request already admitted keeps its frozen endpoint and price snapshot even if the user edits the model configuration during output.

## 8. Protocol adapters

Adapters are statically shipped, versioned Bridge code. The user config selects an adapter ID and supplies data; it cannot download executable adapter code. Every adapter implements the same boundary:

```text
validate_definition
build_request
parse_nonstream
parse_stream
normalize_usage
classify_error
cancel
capability_matrix
```

The adapter registry must support provider-specific content blocks and usage dimensions while preserving a common Bridge request envelope. Unsupported features are rejected or visibly marked as degraded before a route is committed.

### 8.1 Responses adapter

The Responses adapter is the reference path. It must preserve:

- input item structure;
- instructions;
- tools and tool outputs;
- function call IDs and pairing;
- response/item IDs;
- phase fields where supported;
- streaming SSE events;
- usage counters;
- error classification;
- cancellation propagation;
- provider history identifiers only when the provider contract supports them.

For `gpt-6.1-sol`, the preset must use Responses for tool calling. Its supported reasoning values are `low`, `medium`, `high`, `xhigh`, and `max`; `none` and `minimal` are rejected. The adapter must omit unsupported sampling fields when reasoning is enabled.

### 8.2 Chat Completions adapter

The Chat Completions adapter is a separate explicit protocol implementation. It must:

- convert only supported request fields;
- preserve tool-call pairing where the provider supports it;
- mark degraded history/reasoning continuity when the protocol is stateless;
- classify unsupported Responses features before upstream admission;
- never silently claim parity with Responses;
- expose capability warnings in the Models tab;
- maintain a distinct request/attempt record.

For `gpt-6.1-sol`, Chat Completions is allowed only for requests that do not require tool calling. Tool-enabled `gpt-6.1-sol` routes must use Responses.

### 8.3 Anthropic Messages and Gemini adapters

The production provider architecture must reserve first-class adapters for Anthropic Messages and Google Gemini. Their request/response shapes must not be forced through a lossy Chat Completions conversion when a native adapter is available. Native adapters must preserve provider content blocks, tool IDs, thinking/reasoning metadata that the provider exposes, image parts, streaming events, usage dimensions, safety/error metadata, and cancellation semantics.

These adapters become enabled catalog entries only after their official endpoint contracts, parameter descriptors, pricing, and live tests are recorded. Until then they may exist as disabled adapter capabilities or development fixtures, but the schema and Models tab must already be able to represent them.

### 8.4 Retry and fallback

The local gateway performs no paid cross-provider retry loop. A provider attempt is forwarded once. Retry behavior is owned by the adapter only when the provider contract and request identity make a bounded retry safe.

BYOK supports an explicit provider/model fallback chain while keeping fallback off by default. When a user enables it, it must require:

- explicit user policy;
- ordered providers/models;
- maximum two attempts initially;
- pre-output retry boundary;
- no partial output;
- no active tool execution;
- request-level deduplication or an explicit unknown-outcome state;
- visible actual provider and estimated rate;
- tests for reverse direction, off, timeout, partial stream and cancellation.

## 9. Storage and migrations

Extend Bridge SQLite with versioned migrations. Do not store secrets or conversation content.

Minimum new metadata:

- `byok_profile` — selected launcher profile and revision;
- `byok_provider` — provider identity, config hash, enabled state, protocol;
- `byok_model` — provider/model identity, catalog revision, validation state, price snapshot;
- `byok_credential` — vault reference and status only;
- `byok_config_journal` — protected preimage, written fields, current hash, restore state;
- `byok_validation` — provider/model checks, capability results, timestamps and safe errors;
- `byok_thread_binding` — exact frozen binding metadata;
- `byok_attempt` — request, attempt, provider, model, protocol, usage, lifecycle and estimate state.

Migration rules:

- back up the database before an incompatible migration;
- preserve existing Shtabium managed records;
- keep unresolved operations until reconciliation;
- never infer a provider from active UI state;
- never delete existing route metadata merely because a provider is disabled;
- make config restore field-aware and conflict-aware;
- preserve native OAuth and unrelated native configuration.

## 10. Management contracts

Add typed management commands and generated contracts for:

```text
profile.get
profile.set
byok.config.get
byok.config.validate
byok.config.reload
byok.provider.list
byok.provider.create
byok.provider.update
byok.provider.remove
byok.provider.validate
byok.provider.discover
byok.credential.put
byok.credential.status
byok.credential.rotate
byok.credential.remove
byok.model.create
byok.model.update
byok.model.remove
byok.model.validate
byok.policy.get
byok.policy.set
byok.budget.get
byok.budget.set
route.prepare
route.commit
route.returnNative
fork.prepare
fork.commit
operation.get
usage.get
diagnostics.preview
diagnostics.export
restore.preview
restore.commit
```

Every mutation envelope includes the existing API version, operation ID, installation/host/thread context, expected revision, and payload. Results include state, revision, safe error, recovery options, and a snapshot when appropriate.

New safe error codes should distinguish:

- `BYOK_CONFIG_INVALID`;
- `BYOK_PROVIDER_UNAVAILABLE`;
- `BYOK_CREDENTIAL_MISSING`;
- `BYOK_CREDENTIAL_REJECTED`;
- `BYOK_MODEL_UNPRICED`;
- `BYOK_PROTOCOL_UNSUPPORTED`;
- `BYOK_CAPABILITY_UNVERIFIED`;
- `BYOK_ENDPOINT_INVALID`;
- `BYOK_USAGE_UNAVAILABLE`.

## 11. Provider presets and verification

Ship a curated initial frontier preset catalog with both pinned presets and dynamic-discovery providers. A preset is a reviewed convenience entry; dynamic discovery is the source of truth for providers whose model list and pricing change frequently.

| Provider preset                               | Initial model IDs                                                           | Initial protocol surface                                                                      | Release rule                                                                                      |
| --------------------------------------------- | --------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------- |
| OpenAI                                        | `gpt-6-astra`, `gpt-6.1-sol`, `gpt-6-luna`                                  | Responses; Chat Completions where the model page permits it                                   | Enable after live key verification and current official price/capability review                   |
| Anthropic                                     | `claude-opus-5`, `claude-sonnet-5`, `claude-fable-5`                        | Native Messages; compatibility endpoints only when explicitly verified                        | Enable after Messages adapter, lifecycle review, live key test and pricing review                 |
| Google Gemini                                 | `gemini-3.8-flash`, `gemini-3.1-pro-preview` plus discovered current models | Native Gemini `generateContent`/streaming; compatibility only when verified                   | Enable after native adapter, model lifecycle review, live key test and pricing review             |
| DeepSeek                                      | `deepseek-flash`, `deepseek-v4-pro`                                         | OpenAI-compatible Chat Completions, Responses and Anthropic endpoints as documented per model | Enable after exact endpoint, reasoning, usage, price-window and live tests                        |
| xAI                                           | models discovered from `/v1/language-models`; optional pinned IDs           | Responses and Chat Completions                                                                | Dynamic catalog first; pin only after price/tool/region verification                              |
| OpenRouter                                    | models discovered from the provider model API; optional pinned IDs          | OpenAI-compatible Responses/Chat Completions                                                  | Preserve aggregator routing, provider, region, fee and fallback metadata                          |
| Together/Fireworks and similar aggregators    | models discovered from each provider catalog                                | OpenAI-compatible adapter or native provider adapter                                          | Enable per provider after exact API and live verification                                         |
| LM Studio/Ollama/vLLM and other local servers | models discovered from local `/models` or provider-native list endpoint     | Local Responses/Chat Completions/compatible adapter                                           | Explicit local endpoint consent, explicit price/cost mode, capability probe and cancellation test |
| OpenAI-compatible custom                      | no bundled model IDs                                                        | Responses or Chat Completions selected per provider                                           | User-configured; no model is enabled without a complete descriptor and price                      |

The catalog must not guess model IDs that are absent from the provider's current official catalog. Pinned presets are convenience entries; dynamic discovery, deprecation state, current price, and provider capability metadata remain authoritative. Anthropic, Gemini, xAI, aggregator, and local entries are part of the supported breadth target, but each model/provider is individually disabled until its adapter and live evidence are complete.

Research findings that affect the schema:

- OpenAI exposes separate short/long-context rates, cache-read/write rates, regional/service-tier uplifts and tool-specific charges. `gpt-6.1-sol` supports `low` through `max`, has 1.05M context and 128K output limits, and requires Responses for tool calling.
- Anthropic has active/legacy/deprecated/retired lifecycle states, native Messages semantics, prompt caching, vision, tools and model-specific thinking. Current Anthropic documentation also shows parameter deprecations for newer models, so the descriptor must support “omit/unsupported” rules rather than assume generic sampling controls.
- Gemini exposes stable, preview, latest and experimental model versions, native `generateContent` and streaming endpoints, multimodal inputs, thinking settings, model discovery and API-key header authentication. Aliases and preview models need lifecycle badges.
- DeepSeek exposes OpenAI and Anthropic-compatible endpoints, Responses support, thinking/non-thinking modes, 1M context, large output limits, cache-hit/miss pricing, peak/off-peak pricing, concurrency limits and model aliases that may be retired while still accepted. These are separate price and compatibility dimensions.
- xAI exposes authenticated model discovery with per-model modalities and price dimensions, and bills token usage together with server-side tool invocations. Dynamic discovery is safer than hard-coding an unstable model list.
- OpenRouter aggregates hundreds of models/providers, exposes provider/region/routing metadata, may apply platform/BYOK fees, and can perform its own fallback. Bridge must display it as an aggregator route and must not duplicate or misrepresent its internal fallback/fee policy.
- Local servers can expose different degrees of native versus translated tool calling. LM Studio, for example, supports Responses, Chat Completions, Anthropic-compatible endpoints, streaming and model discovery, but tool quality can be native or default-translated per model. The catalog must expose this distinction.

Every preset must carry its provider, model ID, source URL, protocol, capability descriptor, limits, price snapshot, revision, and verification state. A preset with stale or missing documentation is disabled until reviewed.

Each preset must record:

- official provider documentation URL;
- model ID;
- endpoint protocol;
- authentication style;
- context and output limits;
- streaming behavior;
- tools/function calling;
- structured outputs;
- image inputs;
- history/response ID behavior;
- usage fields;
- pricing fields;
- data residency or region constraints when relevant;
- verification date and exact provider build/API revision.

The preset list is data, not scattered UI constants. A provider change creates a new catalog revision. Existing request price snapshots remain immutable.

## 12. Live provider validation

Production readiness for a provider/model requires a live test with a user-supplied key and the exact shipped configuration. The test must cover, where advertised:

- authentication;
- model discovery or configured model admission;
- nonstream response;
- stream response;
- usage counters;
- cancellation;
- malformed request errors;
- context and output limits;
- structured outputs;
- tool calls and tool outputs;
- image input;
- provider history/response IDs;
- Chat Completions translation if enabled;
- restart and credential recovery;
- two simultaneous threads;
- provider outage and return to native.

A provider may be enabled for local development after contract tests, but the UI must label it `Unverified` and the release report must keep it outside the production-supported matrix.

## 13. Recovery and lifecycle

BYOK uses the existing recovery ladder:

```text
same-thread when verified
  → explicit fork
  → prepared summary/new chat
```

The source conversation is preserved on failure or indeterminate state. No failed request is replayed automatically. A summary is editable before send and contains no imported executable tool instruction.

Provider removal, vault loss, config corruption, helper crash, gateway restart, Codex restart, and Desktop renderer replacement must all reconcile through durable operation records. A lost response is not proof that a mutation failed.

On helper restart:

- restore the retained gateway port when safe;
- reload valid provider definitions;
- restore exact saved bindings from SQLite and ownership journals;
- issue new scoped local credentials;
- invalidate old process-generation bindings;
- leave native Codex and OAuth untouched;
- mark unresolved requests unknown until reconciled.

## 14. Diagnostics and privacy

Diagnostics preview must show redacted metadata before export. It may include provider ID, protocol, model ID, config revision, capability state, timestamps, safe error codes, and hashed endpoint identity. It must exclude API keys, native OAuth, prompts, responses, tool arguments, full URLs with secrets, and conversation content by default.

BYOK content is sent to the selected provider because that is the purpose of the route. The UI must explain the destination before route commitment. A local gateway does not mean local inference.

The local retention policy remains bounded and separate from provider-side retention. Bridge does not modify a provider's own logs or retention settings.

## 15. File and component plan

Expected implementation areas:

| Area                            | Expected work                                                                                                               |
| ------------------------------- | --------------------------------------------------------------------------------------------------------------------------- |
| `crates/bridge-core`            | mode, BYOK route, provider/model references, catalog contracts, errors, validation                                          |
| `packages/bridge-contracts`     | generated schemas, commands, snapshots, fixtures, mock scenarios                                                            |
| `crates/bridge-storage`         | migrations, provider metadata, config journal, validation records                                                           |
| `crates/bridge-platform`        | generic vault references, platform credential implementation, secure paths                                                  |
| `crates/bridge-codex`           | Bridge-owned thread provider projection and restore integration                                                             |
| `crates/bridge-gateway`         | generic frozen binding, protocol dispatch, endpoint/auth guards, stream/cancel                                              |
| `crates/bridge-services`        | adapter registry, Responses/Chat Completions transports, future native provider adapters, usage normalization, catalog data |
| `apps/bridge-helper`            | provider lifecycle, route preparation/commit, restart recovery, diagnostics                                                 |
| `apps/bridge-manager`           | launcher mode selection, BYOK setup, secure key entry, provider management commands                                         |
| `packages/bridge-ui`            | BYOK main view, Models tab, conditional utility navigation, estimates                                                       |
| `packages/bridge-inject`        | route/profile state, renderer subscriptions, safe mode transitions                                                          |
| the ignored local implementation status file | current capability state and exact evidence                                                                                 |
| Maintainer-local verification records | source, mock, native and live qualification captures kept outside the public checkout                         |

Do not create empty abstractions merely to fill this table. Keep a boundary only when the code path needs it.

## 16. Verification after product delivery

The delivery rule is **product development and feature delivery first, verification after the product slice exists**. Do not block implementation behind a large speculative test suite or use tests as a substitute for building the user-visible path. A test is required when it protects a meaningful invariant, catches a regression in changed behavior, or qualifies a release gate.

For each vertical product slice:

1. implement the user-visible flow and its owning contract;
2. connect the real helper/gateway path where the slice requires it;
3. run the smallest relevant source/contract or UI check after the feature is coherent;
4. fix failures caused by the slice;
5. continue to the next product slice;
6. run the serialized repository check and requested native build once after the final relevant changes.

Do not add tests that merely mirror implementation details, repeat unchanged coverage, or require broad provider matrices before a provider is enabled. Use the following risk-based verification set after the corresponding product behavior is delivered.

### 16.1 Contract and security verification

Cover the changed contract and the following high-risk boundaries:

- JSONC schema/version migration and comment-preserving write;
- provider/model identity and required price validation;
- endpoint/auth/redirect rejection;
- credential reference allowlisting and no native Authorization forwarding;
- frozen binding and config-revision isolation;
- Responses/Chat Completions preservation or explicit capability loss;
- missing usage and estimate states;
- operation timeout/reconciliation;
- provider removal/restore conflict;
- routing isolation for two threads.

### 16.2 Product UI verification

Cover the delivered flows:

- launcher mode selection, remembered profile, and mode switching;
- BYOK setup, masked key states, priced model admission, and custom model entry;
- provider/model grouping and Models tab lifecycle;
- conditional removal of Top up, Support, and Notifications in BYOK;
- existing Shtabium navigation, expand controls, overlay geometry and `bridge-scroll-surface` scrollbar behavior are reused exactly;
- estimate/unknown-usage states;
- current-route preservation after launcher profile change;
- keyboard/focus/narrow-window behavior for the changed surfaces;
- renderer reload and provider failure recovery when those paths are delivered.

### 16.3 Windows production verification

On Windows 11 x64 and the exact supported Codex build, qualify the shipped candidate after product delivery:

- launcher mode choice and BYOK setup without unnecessary Codex restart;
- native route remains direct;
- fresh composer BYOK selection and first user send;
- saved-chat BYOK fork, return to native, and summary recovery;
- two windows/two threads and helper/Codex restart recovery;
- key rotation/removal and config restore;
- provider stream, advertised tool path, cancellation, usage and error state;
- no secret in renderer or diagnostics.

### 16.4 Provider verification

For each provider/model actually enabled in the release, run the advertised feature matrix with a user-supplied key. Do not test unenabled catalog entries merely to inflate coverage. A provider that lacks evidence stays disabled or visibly unverified.

### 16.5 macOS verification

Before public cross-platform release, repeat the product and provider paths on Apple Silicon with Keychain storage, native discovery/CDP lifecycle, configuration ownership, restore, injection cleanup, and the capabilities advertised for each enabled provider.

## 17. Product-first delivery and acceptance gates

Implement the product in vertical slices in this order:

1. launcher profile choice and BYOK onboarding shell;
2. provider/model management, vault entry, JSONC config, required prices, and local guardrails;
3. local gateway admission and the first verified Responses/Chat Completions provider paths;
4. fresh/saved conversation routing, recovery, restart, restore, and usage estimates;
5. provider-family breadth, native adapter coverage, advanced parameters, import/export, and production polish.

Verification gates below run after the corresponding product slice is implemented. They do not require a full test suite before feature delivery and do not expand the requested product into unrelated work.

### Gate B0 — Contracts and schema

- Generated contracts pass.
- JSON Schema validates valid and invalid fixtures.
- Existing Shtabium managed fixtures still round-trip.
- Migration preserves unrelated metadata and native OAuth.

### Gate B1 — Launcher and profile UX

- Both profiles are selectable, remembered, and switchable.
- BYOK can launch without Shtabium login.
- Shtabium login behavior remains intact.
- Launcher support remains available.
- Mode switching never sends or replays a turn.

### Gate B2 — Local provider lifecycle

- Provider/model/key setup works through the manager.
- Keys are present only in the OS vault.
- Config writes preserve comments and unrelated fields.
- Invalid/stale config is rejected with actionable errors.
- Local spend, request-size, concurrency and throughput guardrails are usable.
- Restore and rotation work after helper restart.

### Gate B3 — External request path

- Every adapter used by an enabled provider passes its contract checks; the initial gateway path includes Responses and Chat Completions, and the production pack covers the enabled Anthropic, Gemini, DeepSeek, xAI, aggregator, and local adapters.
- Provider and model are frozen per admitted request.
- Native Authorization is never forwarded.
- Streaming, cancellation, usage and error states are correct.
- Requests cannot be routed through another thread's selection.

### Gate B4 — Integrated Windows production candidate

- Fresh and saved-chat BYOK routes pass exact-build Desktop checks.
- Native route remains independent while BYOK is unavailable.
- Fork and summary recovery preserve source conversation.
- Two-thread and restart tests pass.
- Every enabled preset has live user-key verification.
- BYOK style changes are limited to required provider/model content; shared Shtabium selectors and main-menu geometry are unchanged.
- `npm run check` passes once after the final relevant changes.
- Native Windows packaging passes once after the final relevant changes.

### Gate B5 — Public cross-platform release

- Windows and macOS acceptance evidence exists.
- Signed installers, restore/uninstall, update rollback, and privacy docs are complete.
- Provider matrix, known limitations, and support ownership are published.
- No unverified provider is advertised as production-ready.

## 18. Documentation updates

When implementation changes the human-facing product contract, update `docs/DOCS.md`. The implementation specification itself is English-only.

Update the ignored local implementation status file whenever capability state or evidence changes. Keep sensitive dated captures outside the public checkout and never commit prompts, responses, credentials, customer data or operational paths.

Documentation must distinguish:

- configured provider;
- source-tested provider;
- mock-verified provider;
- live-verified provider;
- production-supported provider;
- blocked provider and the exact missing prerequisite.

## 19. Definition of done

BYOK is production-ready only when all of the following are true:

- a user can select BYOK in the launcher without Shtabium login;
- the user can configure a preset or custom provider and model;
- the key is stored only in OS secure storage;
- required model prices are validated before use;
- Responses and Chat Completions routes behave according to their declared capability matrix;
- the injected UI exposes Models and Settings and hides Shtabium-only surfaces in BYOK;
- the adapter registry can add verified frontier provider families without changing route identity or the Models UI;
- native Codex remains independent;
- requests are frozen and isolated per thread;
- usage/estimate states are truthful;
- provider failures recover through the supported ladder;
- config, key, helper, Desktop and renderer restarts reconcile safely;
- Windows 11 x64 evidence is complete;
- macOS Apple Silicon evidence is complete before public release;
- every advertised provider/model has live verification;
- documentation, diagnostics, restore, signing and release evidence are complete.

## 20. References

- Repository engineering authority: `AGENTS.md` and `ARCHITECTURE.md`.
- Current implementation evidence: the ignored local implementation status file.
- Current product guide: `docs/DOCS.md`.
- [GPT-6.1 Sol model page](https://developers.openai.com/api/docs/models/gpt-6.1-sol).
- [Anthropic model lifecycle and deprecations](https://docs.anthropic.com/en/docs/about-claude/model-deprecations).
- [Google Gemini model catalog](https://ai.google.dev/gemini-api/docs/models).
- [Google Gemini API reference](https://ai.google.dev/api).
- [DeepSeek models and pricing](https://api-docs.deepseek.com/quick_start/pricing/).
- [DeepSeek Chat Completions API](https://api-docs.deepseek.com/api/create-chat-completion/).
- [xAI model discovery](https://docs.x.ai/developers/rest-api-reference/inference/models).
- [xAI pricing](https://docs.x.ai/developers/pricing).
- [OpenRouter providers and model routing](https://openrouter.ai/providers).
- [OpenRouter pricing and BYOK behavior](https://openrouter.ai/pricing).
- [LM Studio compatibility endpoints](https://lmstudio.ai/docs/developer/openai-compat).

Community observations are non-authoritative inputs for eval design only. Examples reviewed during preparation include mixed reports about instruction adherence, patch size, speed, usage variability, and cost/performance. They do not establish a production guarantee.
