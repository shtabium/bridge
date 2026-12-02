# Shared provider adaptation — research and implementation sequence

Research date: 2026-11-08. Source inspection is not provider or Desktop acceptance.
No vendor implementation is imported. The following pinned sources inform a Bridge-owned implementation.

## Inspected implementations

- [router-for-me/CLIProxyAPI](https://github.com/router-for-me/CLIProxyAPI/blob/91e0dee827abf476f9f86246f68c500a112f7155/internal/translator/gemini/openai/responses/gemini_openai-responses_request.go): `internal/translator/gemini/openai/responses/gemini_openai-responses_request.go`.
- [router-for-me/CLIProxyAPI](https://github.com/router-for-me/CLIProxyAPI/blob/91e0dee827abf476f9f86246f68c500a112f7155/internal/translator/gemini/openai/responses/gemini_openai-responses_response.go): `internal/translator/gemini/openai/responses/gemini_openai-responses_response.go`.
- [router-for-me/CLIProxyAPI](https://github.com/router-for-me/CLIProxyAPI/blob/91e0dee827abf476f9f86246f68c500a112f7155/internal/translator/claude/openai/responses/claude_openai-responses_request.go): `internal/translator/claude/openai/responses/claude_openai-responses_request.go`.
- [BerriAI/litellm](https://github.com/BerriAI/litellm/blob/b603e84c020cbfb554d4857dd81bde0a0572e0dc/litellm/llms/vertex_ai/gemini/vertex_and_google_ai_studio_gemini.py): `litellm/llms/vertex_ai/gemini/vertex_and_google_ai_studio_gemini.py`.
- [BerriAI/litellm](https://github.com/BerriAI/litellm/blob/b603e84c020cbfb554d4857dd81bde0a0572e0dc/litellm/llms/xai/chat/transformation.py): `litellm/llms/xai/chat/transformation.py`.
- [BerriAI/litellm](https://github.com/BerriAI/litellm/blob/b603e84c020cbfb554d4857dd81bde0a0572e0dc/litellm/llms/deepseek/chat/transformation.py): `litellm/llms/deepseek/chat/transformation.py`.
- [BerriAI/litellm](https://github.com/BerriAI/litellm/blob/b603e84c020cbfb554d4857dd81bde0a0572e0dc/litellm/llms/moonshot/chat/transformation.py): `litellm/llms/moonshot/chat/transformation.py`.
- [BerriAI/litellm](https://github.com/BerriAI/litellm/blob/b603e84c020cbfb554d4857dd81bde0a0572e0dc/litellm/llms/anthropic/chat/transformation.py): `litellm/llms/anthropic/chat/transformation.py`.

- [opencodex adapter contract](https://github.com/lidge-jun/opencodex/blob/36aa9e8f7933807dc2c873bb93051c7c9c00f4e6/docs-site/src/content/docs/reference/adapters.md), [Google compiler](https://github.com/lidge-jun/opencodex/blob/36aa9e8f7933807dc2c873bb93051c7c9c00f4e6/src/adapters/google-wire-compiler.ts): useful separation of transport and compilation; the inspected compiler only accepts function declarations, so it is not evidence for built-in tools.

CLIProxyAPI directly compiles Responses to Gemini, including the mixed built-in/function flag, tool aliases and signature carriers. LiteLLM explicitly applies context circulation before mapping tools; server tool invocations are paired and retained for replay, rather than exposed as client functions. Its Moonshot adapter retains multimodal content and maps max_completion_tokens. Its missing-reasoning placeholder is not adopted: Bridge must preserve original reasoning, never manufacture it. These implementations demonstrate patterns, not universal compatibility.

## Primary provider contracts

- [Gemini function calling](https://ai.google.dev/gemini-api/docs/function-calling), [thought signatures](https://ai.google.dev/gemini-api/docs/thought-signatures), [Google SDK types](https://github.com/googleapis/js-genai/blob/main/src/types.ts). Mixed hosted tools and functions require includeServerSideToolInvocations on qualified Google AI endpoints. Vertex compatibility must be qualified separately. toolCall/toolResponse are already executed server operations; preserve their order and signatures.
- [xAI reasoning](https://docs.x.ai/developers/model-capabilities/text/reasoning): retain native Responses and encrypted reasoning for the same origin; a universal Chat conversion loses semantics.
- [DeepSeek Responses](https://api-docs.deepseek.com/guides/responses_api/), [thinking](https://api-docs.deepseek.com/guides/thinking_mode/): tool/reasoning replay is protocol specific. Non-native custom tools need wrappers. Preserve reasoning_content in Chat workflows.
- [Kimi Responses](https://platform.kimi.ai/docs/api/responses), [Codex integration](https://platform.kimi.ai/docs/guide/codex-kimi), [thinking models](https://platform.kimi.ai/docs/guide/use-thinking-models), [tool choice](https://platform.kimi.ai/docs/guide/use-tool-choice): the current native Responses endpoint supports K3/K3.1 and automatic tool choice only. Its declared tools include functions, apply_patch custom tools, namespaces and web search. Bridge uses portable function wrappers for arbitrary Codex custom tools. Chat retains the exact reasoning_content on each tool loop; forced function choice requires thinking disabled. K2.7 retains prior thinking; K2.6's keep-all option is distinct. Do not infer the same protocol/control contract from every Kimi model name. Bundled Chat presets remain Chat until individually qualified; hosted Responses is an explicit descriptor. The older platform.moonshot.ai documentation redirects to platform.kimi.ai. [Moonshot tool guidance source](https://github.com/MoonshotAI/Kimi-K2/blob/main/docs/tool_call_guidance.md) remains useful historical context, not the current K3 Responses contract.
- [Anthropic thinking](https://platform.claude.com/docs/en/build-with-claude/extended-thinking), [fine-grained tool streaming](https://platform.claude.com/docs/en/agents-and-tools/tool-use/fine-grained-tool-streaming): signed thinking/redacted blocks retain exact bytes and order, including empty thinking followed by a signature; arguments become executable only after completion.

## Architecture

Codex Responses ingress → frozen authorization/settings → origin-scoped history hydration → shared provider request compiler → transport → shared provider stream decoder → protected continuation extraction → canonical Responses SSE.

BYOK and hosted differ only in admission, credentials, authorized endpoint, settings and pricing authority. Provider adaptation is selected by an explicit provider/protocol descriptor. Hosted descriptors are qualified in NewAPI route/model metadata and projected through Core; no model-name guessing, renderer URLs or physical channel selection. NewAPI retains billing/authorization/retries and receives a provider-native request. Legacy catalog entries remain Responses-compatible until a descriptor is qualified; do not claim native adaptation for those entries.

The compiler owns function/custom/namespace/discovery identities, schema and tool-choice conversion, multimodal content, reasoning and provider controls. The stream decoder owns incremental arguments, original tool identities, terminal errors and usage normalization. Native Responses decoding preserves provider IDs, phase fields, opaque reasoning and server events while restoring callable identities; it does not reconstruct a reduced response from text deltas. The shared protected history sidecar owns signatures/encrypted context and prevents cross-provider/model/endpoint/key replay. Transport owns headers/SSE and never retries a coding turn. Unsupported semantics fail before HTTP rather than silently dropping tools or content.

## Sequential implementation and acceptance roadmap

1. Preserve the reproduced failure and inspect final outbound request boundaries, not only conversion helpers.
2. Introduce a strict optional hosted adapter descriptor; validate provider/protocol combinations and admitted protocol availability. Extend Core projection and generated contracts compatibly.
3. Extract shared request/stream modules and a neutral compiler target, keeping BYOK configuration/pricing separate. Both modes call the same compiler and decoder.
4. Resolve hosted native paths only under the trusted credential origin. Preserve route/revision headers, bearer authentication, Gemini SSE and Anthropic version. Cover rejected foreign origins and malformed paths.
5. Enable protected continuation hydration/extraction for both modes and preserve exact frozen origin identities across requests. Cover private-state isolation and persistence failure.
6. Verify Gemini mixed tools and server invocation/signature round trips; preserve custom tools, namespaces, discovered tools, multimodal results and disabled-tool policy.
7. Verify xAI Responses private reasoning, DeepSeek Responses/custom wrapping and Chat reasoning, Kimi Responses opaque state and Chat interleaved reasoning/controls, and Anthropic signed/fragmented streams. Explicitly qualify unsupported hosted tools, schemas, forced policies and opaque compaction.
8. Capture final request bodies for both admission modes with the same synthetic input. Cover fragmented streams, follow-up tool results, cancellation, error terminals and unknown usage at the changed boundary.
9. Run focused contracts/services/gateway/helper checks, review diffs and update the single STATUS.md with evidence and concrete remaining gaps.
10. Build the native Windows candidate once source checks pass. Verify its packaged source/assets, then qualify the debug Desktop with bounded tool/result/final turns for configured providers. No source check substitutes for this gate.
11. Publish changed backend images only after relevant checks and authorization. Supply one rollback-preserving operator command using development; wait for VPS evidence. Qualify final deployed/native behavior before closing the incident.

## Qualification limits

No universal claim that every Codex built-in exists on every provider. Preserve semantic equivalents and refuse unsupported requests explicitly. No fallback to another protocol after partial output, no forged signatures/reasoning, no tool execution in Bridge, and no native database rewrite. Real provider calls, deployed catalog descriptors and installed Desktop acceptance remain separate gates.

## Route activation and exact compatibility limits

Before activation, observe the deployed metadata and route protocol inventory. Add descriptors only for the actual provider behind that exact route/model. Preserve manual policy, route IDs and pricing. Native wirePaths must match the final serialized body: Gemini thinkingLevel keeps the catalog’s lowercase enum values, following Google examples and the pinned LiteLLM mapping; Anthropic requires an admitted max_tokens range covering the compiler default or an explicit selected output limit. Canonical and native metadata values must describe the same selection; a canonical path alone does not qualify the native control. Activate NewAPI and Core contract readers before descriptors, then attach the matching Windows Bridge. Record a bounded real tool/result/final turn against each configured provider and both modes; missing credentials qualify no upstream.

No protocol migration is attempted after an error or partial output. Forced custom/namespace policies are mapped to the declared wrapper identity; undeclared tools and unsupported allowed-tools policies fail locally. Kimi Responses refuses non-auto policy. Unsupported server built-ins, opaque compaction and unavailable media semantics are explicit limits, not silent omissions or success claims. Google AI tool combination defaults to VALIDATED with includeServerSideToolInvocations; AUTO is unsupported. This is not Vertex qualification. [Current Google tool-combination contract](https://ai.google.dev/gemini-api/docs/generate-content/tool-combination).

The local portability harness currently cannot register its ephemeral synthetic provider through the installed Desktop’s managed provider admission. Its attempted run was refused before inference, and is not a passed Desktop regression. Do not disable that admission guard to make the harness pass. Reuse the registered Bridge fresh-thread route for live acceptance after deployed catalog activation.

The operator inventory confirmed that every deployed parameter currently has only a Responses path. The first native activation must add exact native paths while retaining the existing values. Gemini 2.5 requires thinkingBudget rather than thinkingLevel and remains outside the first level-based activation; do not attach a level-based descriptor to it. Other unqualified model/version/route combinations retain their existing configuration until their native control contract is established.
