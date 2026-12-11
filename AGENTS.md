# Agent instructions — Shtabium Bridge

## Start here

Shtabium Bridge extends the **official Codex Desktop** with integrated Shtabium access. This is a fresh implementation, not a CodexPlusPlus fork. The initial baseline contained documentation only. Implementation is now in progress; maintainers may consult their ignored local implementation status file and checkpoint evidence for verified commands and limits. Do not claim an installer, accepted MVP or live capability without evidence.

1. Inspect Git status, the source relevant to the current request and, when present, the maintainer's ignored local status file. Preserve unrelated changes and reuse completed work.
2. Read only the task-relevant [architecture sections](ARCHITECTURE.md). Read the relevant [product guide](docs/DOCS.md) sections when interpreting or changing human-facing behavior. Do not repeat a full documentation audit for routine fixes or builds.
3. Complete the current user request. Delivery gates guide work only when the user has not specified the task; they do not expand a fix or internal build into full MVP qualification.
4. Separate implemented behavior, source/mock checks, compilation, and live verification in reports. Deliver the requested result with remaining qualification stated.

Current user instructions take precedence. This file gives working rules; `ARCHITECTURE.md` governs local Bridge engineering. The independent API Core project governs hosted account/payment policy; do not recreate that backend here. Historical notes and operational evidence stay in the maintainer archive, not in the public Bridge checkout.

## Public repository confidentiality

- Treat branches, commits, pull requests, issues, fixtures, CI logs, screenshots and artifacts here as public. Review the complete outgoing diff and public descriptions before pushing.
- Never publish private provider names or aliases, upstream account, channel or endpoint identifiers, internal hostnames or URLs, customer or employee data, credentials, tokens, cookies, keys, or operational captures. Use synthetic provider names and reserved example domains in fixtures and examples.
- Keep environment files and local credentials outside Git. Only tracked templates with placeholders may be published. Never print real values when inspecting local configuration.
- Preserve the public repository's history. Apply reviewed changes as new commits and keep internal history, remotes, and artifacts out of this checkout.

## Git branch and commit policy

Follow [CONTRIBUTING.md](CONTRIBUTING.md) for Conventional Commit titles, commit
boundaries, pull request history and release tags.

- Work and commit directly on the local `dev` branch. Before committing, verify that the current branch is `dev`; if it is not, move the intended work to `dev` while preserving all unrelated changes.
- Do not create or use feature, task, `codex/*`, or other side branches unless the user explicitly overrides this policy.
- At the end of a substantial task or coherent commit batch, automatically push the completed task commits to the matching remote `dev` branch. Verify the remote branch and commit SHA, then report the commit(s), push result and any remaining qualification limits. Do not pause for separate push approval.
- Automatic push is limited to completed, verified task commits; it never pushes unfinished, unverified or unrelated work and does not authorize merging, funded probes or deployment.
- Stage only the changes authorized for the current commit. Preserve other agents' work, including unrelated hunks in shared files.
- Attempt signed commits first. If signing fails because the SSH agent socket is unavailable, retry the same commit with `git -c commit.gpgsign=false commit` and report that it is unsigned. Keep the configured signing preference for future commits.

## Status and handoff hygiene

- Authority order: current user instruction → `ARCHITECTURE.md` for product/engineering decisions → the maintainer's ignored local status file when available → task-specific evidence for its bounded claim. `SESSION_HANDOFF.md` is only a short resume pointer; it does not override these sources.
- Update `STATUS.md` in the same task whenever implementation state, a verified result, a blocker, or the next delivery gate changes. Replace superseded current-state claims; do not append another competing “latest/current” candidate section.
- Keep one current status per capability: `implemented`, `mock-only`, `verified on <exact environment>`, `not verified`, or `blocked` with the concrete missing prerequisite. A build or source test is not Desktop/live-service acceptance.
- Rewrite `SESSION_HANDOFF.md` when work pauses or resumes. Keep only the active objective, exact next action, current blockers, and links to durable evidence. Remove it when no handoff is needed. Never copy terminal transcripts, repeated check results, old artifact paths, or completed task logs into it.
- Keep sensitive verification captures and operational evidence in the internal backup. Do not copy credentials, customer data, VPS paths or obsolete runnable commands into public documentation.
- Do not create a parallel backlog, wave plan, or worker-status ledger. The active status belongs in the maintainer's local status file, and `SESSION_HANDOFF.md` is local-only when a resumable handoff is needed.
- Do not record transient agent/process states such as `RUNNING`, poll counts, session IDs, or stale “in progress” labels in repository docs. Before marking work paused/completed, check the actual process/tool result once and record only the outcome.

## Language and translation

- `AGENTS.md`, `ARCHITECTURE.md`, and `docs/DOCS.md` are English-only. Bridge-owned UI supports the seven landing languages through the shared i18n package; English remains the canonical source language. Do not change Codex's own locale.
- Human-facing repository documentation is English-only. Bridge-owned UI translations remain in the shared i18n package and follow its canonical English source files.
- Update the product guide when the human-facing contract changes. Restoring already-documented behavior, internal engineering changes and packaging do not require unrelated human-doc rewrites.

## Delivery priorities

1. Windows 11 x64: fresh UI/UX injection into real Codex, with important states exercised through typed mocks.
2. Wire the smallest real backend slice: the managed Shtabium Responses route and an existing-conversation provider switch where supported.
3. Implement recovery: same thread → explicitly offered fork → explicitly offered new chat with automatically prepared and inserted summary.
4. Finish the Windows technical MVP, then validate macOS Apple Silicon before the early cross-platform release. A Windows-only internal MVP is allowed; a Windows-only early public release is not.
5. Integrate the independent Core/NewAPI contract and real Crypto Pay for first commercial MVP; RUB stays MOCK until separate Shtab Pay/SBP phase two. Clearly marked auth/payment/provisioning stubs are allowed in technical MVP; they must never create production entitlements or fake settled charges.

UI-first is delivery order, not permission to present mocked routing as working. Do not wait for payments or a configured NewAPI to build the injected UI and first real request. BYOK and Codex CLI integration are optional after v1.

## Invariants

- Native inference remains direct from Codex to its original upstream. Never proxy native inference or forward native OAuth to Shtabium or NewAPI.
- Preserve Codex tools, sandbox, approvals, project/cwd, and original conversations. No `approvalPolicy=never` shortcut, silent source deletion, or bulk/live native database rewrite.
- Same-thread is preferred, not universally promised. Fork and summary continuation are visibly different recovery paths; neither preserves the original thread ID.
- Switching, auth/payment callbacks, and continuation setup must not send/replay a coding turn. Automatically insert the summary in the new chat's initial editable draft; the user sends it.
- Freeze each in-flight request's routing. Change thread settings at safe boundaries. Never use a global last-selected provider for an unidentified request.
- Native → Shtabium requires user action. Hosted channel selection/retries use stock NewAPI configuration. Do not add a separate fallback planner, backup/price headers or attempt budget to Bridge/Core.
- Never replay partial output or executed tools. Only the server routing owner may perform bounded, compatible, pre-output channel fallback under accepted policy.
- Never implement per-thread switching by changing an account-wide NewAPI group. Validate group/channel/key behavior against the actual checkout first.
- Secrets remain in OS or server secure storage; no upstream keys or native OAuth in injected renderer state. Do not log prompts, responses, or tool arguments by default. Read/display conversation content only for the scoped UI/continuation operation that needs it; avoid persistent content caches in Bridge's renderer.
- Shtabium charges are server-authoritative; local calculations are estimates. Missing usage is unknown, not zero. Cancellation is not proof of no charge. Failed channel attempts are paid by Shtabium, not the customer.
- Restore is local and ownership-aware; never overwrite current OAuth with an old backup.
- Unknown Desktop builds disable unverified mutations while retaining safe diagnostics/recovery.
- Do not modify NewAPI's own logs/settings as part of Bridge's local retention policy.

## References and dependencies

- CodexPlusPlus is an external reference for launch, CDP and injection techniques. Implement Bridge-owned components. Review the provenance and license of any third-party code or assets before including them.
- Shtabium managed Responses base: `https://api.shtabium.com/v1`; inference: `/responses`. Initial IDs: `gpt-6-astra`, `gpt-6.1-sol`. Preserve them; do not silently substitute models. Compatibility is owner-reported until live verification.
- Hosted target base: `https://api.shtabium.com/v1`. Do not assume it is ready. The development route is a managed Shtabium adapter, not public BYOK scope or a credential embedded in a distributed client.
- Pinned upstream NewAPI research is archived; the actual deployment, Core contract and Keycloak still need qualification. Resolve [client integration gates](ARCHITECTURE.md#research) and the independent Core evidence before privileged calls. NewAPI owns the spendable wallet, inference debits/retries and token-aware catalogs; Core owns credit history/referrals/support. Do not invent endpoints or a second wallet.
- Use official Codex documentation and the exact installed engine's schema. A standalone CLI app-server is not proof of Desktop engine compatibility.

## Engineering

- Stack: Rust core/helper/gateway, Tauri manager, TypeScript injection, local SQLite. See [components](ARCHITECTURE.md#components). Do not build unrelated hosted services here.
- Share typed contracts between mock/live clients; validate privileged requests again in Rust.
- Mutations need stable operation IDs and appropriate expected revision/context. Timeout leads to reconciliation, not blind repetition.
- Before native config changes, create a protected backup and ownership journal. Preserve unrelated fields/concurrent edits; verify the affected restore behavior.

## Verification: smallest sufficient check

Choose only the basic checks needed for the concrete change. Reuse passing results for unchanged inputs and the same relevant environment; do not repeat package audits, smoke checks or suites because another commit, documentation edit or image tag changed. A real failure or changed runtime boundary justifies only the affected recheck.

Local hooks must not silently launch application suites. Documentation-only changes must not trigger application checks in CI. Aggregate runs need an explicit owner request, an applicable release gate or a concrete cross-cutting gap that focused checks cannot cover; availability and “extra confidence” are not reasons.

**Do not run `npm run check` by default. There is no mandatory check/test/build sequence for a routine task.** Select verification from the changed behavior and the requested deliverable, not from the number of available commands.

| Change                                         | Default verification                                                                                                                                                                                   |
| ---------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Documentation/instructions                     | Format changed Markdown and check changed links/diff. No application tests or build.                                                                                                                   |
| Copy, CSS, spacing, icons                      | Relevant formatting/type/build check only if needed. Detailed visual acceptance belongs to the owner. No new behavior tests or browser matrix.                                                         |
| Launcher, tray or injected interaction         | Existing focused tests for that interaction; add a small regression only for the actual bug. Do not run unrelated UI, commerce or support suites.                                                      |
| Rust behavior                                  | Focused tests for the affected crate/module and relevant compilation. Do not compile/test every workspace automatically.                                                                               |
| Shared contracts                               | Regenerate/check affected contracts and their direct consumers. This alone does not require every frontend test.                                                                                       |
| Windows-specific code or requested Windows ZIP | Native Windows compilation/packaging and checks of the actual packaged assets relevant to the failure. Linux compilation is not a substitute; a separate Linux build is not an automatic prerequisite. |

- Add tests only when they reproduce a meaningful failure or protect a changed invariant. Prefer existing tests and compact cases. Do not add tests for reversible visual/copy changes, implementation-mirroring assertions, or hypothetical unrelated risks.
- For routing, restore, deduplication, security or financial changes, cover the affected boundary and failure modes with focused checks. Those topics do not automatically authorize a full unrelated suite or live/paid probe.
- Use `npm run check` only when the user requests the aggregate run, an applicable release gate requires it, or a concrete cross-cutting coverage gap cannot be addressed with focused checks. Identify that gap briefly; do not use "extra confidence" or the availability of the script as justification.
- Run the selected checks once after implementation. After a failure/change, repeat only the failed or affected check. A Windows-only import fix does not justify repeating frontend tests; a documentation edit does not invalidate a passing application check.
- Reuse results for unchanged code and the same relevant environment. Do not run a focused suite and then the aggregate suite by habit. Do not add a portable workspace build before a requested native build merely to complete a checklist.
- Prefer a relevant runtime/package smoke check over additional unrelated source tests. Check what will actually be delivered: for example, the packaged injection must be a nonempty UTF-8 asset accepted by the loader. Compilation and archive integrity do not prove Desktop behavior.
- Deliver the requested candidate immediately after the relevant checks and packaging pass. State remaining qualification; do not hold an internal ZIP for unrelated MVP/public-release gates. Run broad acceptance or detailed browser matrices only when explicitly requested or concretely required by the changed behavior.
- Keep verification reporting brief: changed behavior, checks actually run, result and material limit. A routine fix needs a short `STATUS.md` update, not a new test plan, exhaustive report or command transcript. Create dated evidence only when it adds durable value, such as artifact provenance or a nontrivial live/platform result.
- Report paid inference, payment, signing, installation or Desktop acceptance only if it actually ran. Missing credentials/hardware/services block that specific check, not independent work.

## Build ownership and completion

- [BUILD.md](docs/implementation/BUILD.md) owns command syntax, toolchains and native Windows prerequisites. `npm run check` is the optional aggregate source check; `npm run build:windows` is the native Windows x64 Development build. On this verified WSL host, use `bash scripts/windows/build-from-wsl.sh` for the native cached Release ZIP. Never use WSL Cargo for the MSVC target.
- Exactly one owner may run Cargo, dependency installation, checks or builds for a shared target directory. Do not delegate, parallelize, start another agent, or run standalone Cargo/npm checks while that owner holds the build. Focused commands are allowed under the same serial ownership rule. Aggregate/native wrappers retain their target-scoped OS lock; do not bypass a busy lock or start a duplicate command.
- **Start a Windows build once, keep its original terminal attached, and suspend work until that command has definitively exited. Resume validation, edits, packaging inspection or another command only after the final exit code.** Responding to explicit user steering is the only exception; it must not start overlapping build work.
- **Do not repeatedly poll the Windows build.** Use the original command's completion notification or a long await. A session ID, short tool timeout, partial output or "still running" response is not completion: remain waiting. If the tool requires resumption, await the same execution for a long interval; do not turn this into frequent status calls, a hidden polling loop, repeated commentary on silence, process-table queries or a separate watcher.
- The original terminal's final output/exit code is authoritative. If it is genuinely lost, check once whether the process exited before deciding to retry. If a lock is busy, wait for its owner's completion; do not retry on a timer.
- Freeze implementation while the build owns its source snapshot. Preserve Windows `node_modules` and Cargo caches; stage source only. Do not build/package a separate `bridge-helper.exe` unless an explicitly scoped CLI probe needs it.
- Record one concise result in `STATUS.md`: exact command, environment, elapsed duration and outcome. Repeat a build only after a relevant fix, a real failure or an explicit user request. A native build proves compilation/packaging, not real Desktop or live-service acceptance.

## Task routing

| Task                              | Read                                                                                                                       |
| --------------------------------- | -------------------------------------------------------------------------------------------------------------------------- |
| Injected UI, mocks, accessibility | [UX](ARCHITECTURE.md#ux), [components](ARCHITECTURE.md#components)                                                         |
| Discovery, attach, launch         | [Desktop](ARCHITECTURE.md#desktop), [compatibility](ARCHITECTURE.md#compatibility)                                         |
| Switch, fork, summary             | [continuity](ARCHITECTURE.md#continuity), [contracts](ARCHITECTURE.md#contracts)                                           |
| Managed route, stream, retry      | [gateway](ARCHITECTURE.md#gateway), [channels](ARCHITECTURE.md#channels)                                                   |
| Core/NewAPI                       | [hosted](ARCHITECTURE.md#hosted), [research](ARCHITECTURE.md#research)                                                     |
| SSO and payments                  | [commerce](ARCHITECTURE.md#commerce), [accounting](ARCHITECTURE.md#accounting)                                             |
| Persistence and recovery          | [data](ARCHITECTURE.md#data), [security](ARCHITECTURE.md#security), [restore](ARCHITECTURE.md#restore)                     |
| Release/scope                     | [decisions](ARCHITECTURE.md#decisions), [delivery](ARCHITECTURE.md#delivery), [verification](ARCHITECTURE.md#verification) |

## Release ownership

Bridge's GitHub Actions workflows publish only desktop artifacts and updater metadata. Hosted backend images, deployment commands, production credentials and server operations belong to their separate repositories and are outside this checkout.
