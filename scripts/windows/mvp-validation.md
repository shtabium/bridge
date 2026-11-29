# Windows technical and hosted acceptance

This is a scoped acceptance map, not a new build request or a declaration that the MVP passed. the local implementation status file owns current capability evidence. [BUILD.md](../../docs/implementation/BUILD.md) is the single source for commands, prerequisites, one-owner serialized checks and native builds.

The normal package is one executable with the helper linked inside. Keep its adjacent injection bundle. Build a standalone helper CLI only for an explicitly requested, source-qualified probe after the normal build has finished; it is not a second package component.

## Technical Windows acceptance

| Area            | Required observation                                                                                                                                             |
| --------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Launcher/tray   | Follow [manual validation](manual-validation.md): correct target, explicit restart, Show/Hide/Quit, native preservation and no coding send.                      |
| Credentials     | Controlled Models/Settings vault path; no secrets in shared UI/logs/export; truthful missing/revoked state.                                                      |
| Inference       | A useful coding workflow per advertised model with tools, approvals, stream/cancel/history/compaction and provider semantics. Text-only success is insufficient. |
| Route isolation | Independent threads/windows, frozen in-flight settings, safe boundary updates and no account-wide group switch.                                                  |
| Continuity      | Same-thread only when qualified; explicit fork; explicit summary/new-chat recovery with editable initial draft and no auto-send.                                 |
| Usage           | Exact request attribution, partial-known versus unknown counters, captured prices, numerical persistence and frozen fork inheritance.                            |
| Lifecycle       | UI close, helper failure, restart/reconnect and lost mutation replies retain original operation/context rather than duplicate work.                              |
| Native/restore  | Native remains direct and usable independently; ownership-aware restore preserves current OAuth, project/history and concurrent config.                          |

Developer login, USD 5 wallet, fixed three-tier prices, referral values and notifications are fixtures. They grant no production entitlement. Existing source/browser tests and native compilation do not replace these Desktop observations. A missing prerequisite blocks that check, not unrelated candidate delivery.

## Continuation and recovery limits

Qualify exact Desktop/engine schema and source/destination thread identities. Summary generation uses explicitly chosen scoped context, known-secret redaction and disclosed destination/price. Prepare a new editable draft; the user sends. A fail-closed or unsupported operation is not successful continuation. Lost creation replies reconcile the same operation; preserve source and partial child evidence.

Restore is local and ownership-aware. Preview current changes/conflicts before applying, drain external work and retain unresolved journals/backups. If an offline recovery probe is requested, use the helper's current source-qualified interface and BUILD prerequisites; do not copy historical CLI paths/build recipes blindly.

Never replace current OAuth with an old backup or delete native conversations, skills, MCP/plugin data, projects or unrelated provider settings. Configuration restore does not prove native quota/network availability.

## Hosted commercial acceptance

Backend responsibilities and gates are defined once in the independent API Core project. Bridge tests its client boundary:

- Keycloak SSO -> one user-owned NewAPI access -> real crypto through Core/Crypto Pay -> one confirmed wallet credit -> explicit user inference.
- Token-aware route names, different per-route model sets/prices, stock NewAPI channel failover, independent simultaneous chats.
- NewAPI wallet observations/owned receipts, no duplicate local debit, missing usage/unknown charge states and no-charge failed/partial/cancelled unfinished requests.
- Config-driven grant, referral schedule/thresholds/promotions, transfer/manual payout request and reservation states.
- Launcher manual Contact reply versus authenticated support chat, private attachments, authorized Telegram sender moderation, durable service/news notifications/read state.
- Duplicate/out-of-order events, paid-but-credit-pending, lost replies, refresh/restart and key revocation.

RUB is an isolated mock in the first commercial MVP. Real SBP through separate shtab.pay is a later phase; voluntary refunds and presence indicators are not MVP acceptance requirements. Never use a browser return, screenshot, mock receipt or mainnet pilot as full production evidence.

Live funded inference, payments/payouts, destructive recovery and customer-impacting probes require their explicit task authorization. This checklist alone grants none. macOS, signing/installers/updates and public release have separate gates.

## Evidence

Record exact command/source/candidate, OS/Desktop/engine versions, duration/result, affected capability and safe operation/request references. Distinguish source checks, compilation, mocks, testnet and actual live runs. Keep raw sensitive captures outside Git. Retain dated evidence with current-status links; never promote an old passing run into a new capability claim.
