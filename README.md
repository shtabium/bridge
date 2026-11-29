# Shtabium Bridge

[![License](https://img.shields.io/badge/license-AGPL--3.0--or--later-5b2b82.svg)](LICENSE)
[![Status](https://img.shields.io/badge/status-active%20development-d97706.svg)](docs/DOCS.md#platforms-and-delivery)
[![Platforms](https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux%20helper-2563eb.svg)](docs/DOCS.md#platforms-and-delivery)

Shtabium Bridge is an open-source desktop companion for the official Codex Desktop. It adds a route-aware Bridge UI, optional managed Shtabium inference, and BYOK provider connections while keeping the native Codex path available.

> **Project status**
> Bridge is under active development. Internal Windows candidates and source-level verification exist today. Public signed installers, the updater service, complete macOS acceptance, and the full live-service journey are still being qualified.

## Why this project exists

Bridge starts with a focused set of problems around model access, continuity, recovery, and everyday desktop ergonomics. This is only the beginning. The long-term goal is to build an open, user-controlled layer that addresses practical gaps around Codex Desktop, improves reliability and accessibility, and makes useful workflows available to more people as the product evolves.

Bridge complements the official application. Native Codex remains available, native credentials stay on their original path, and every added capability must be explicit, recoverable, and respectful of the user's data and control.

## Choose how you connect

Bridge keeps the connection choice visible and explicit.

| Route            | What you need                                    | Where requests go                     | Best for                                                      |
| ---------------- | ------------------------------------------------ | ------------------------------------- | ------------------------------------------------------------- |
| **Native Codex** | Your existing Codex account                      | Codex's original upstream             | Keeping the native experience and subscription flow           |
| **Shtabium API** | An optional Shtabium account and prepaid credits | Shtabium's managed API                | A ready-to-use route without configuring provider keys        |
| **BYOK**         | A key for a supported provider                   | The provider endpoint selected by you | Direct control over credentials, billing, and provider choice |

BYOK does not require a Shtabium account. The hosted Shtabium API is a separate convenience service. Its usage revenue helps fund Bridge development and the infrastructure required to operate the service.

Native inference and native OAuth remain direct. Bridge does not send native credentials through Shtabium. Provider keys are kept in the operating system's secure storage, and content logging is disabled by default.

## What Bridge adds

- A Bridge panel inside the supported Codex Desktop surfaces.
- Explicit route and model selection with frozen routing for each in-flight request.
- Recovery paths that preserve the original conversation and require user action before a fork or new-chat continuation.
- Local gateway, launcher, tray controls, protected credentials, and restart recovery.
- BYOK protocol adapters and a managed Shtabium Responses route behind shared typed contracts.
- Account, usage, notification, support, and top-up surfaces for the hosted product path.

Availability depends on the installed Codex Desktop build and the release channel. The current implementation state and evidence are maintained separately from this overview.

## Demos

The public README will include short recordings of the real Bridge flow. The slots below are intentionally reserved for the final captures.

<!-- GIF SLOT: hosted Shtabium API flow. Add the final asset at docs/media/demo-hosted-api.gif. -->
<!-- GIF SLOT: BYOK setup and provider request flow. Add the final asset at docs/media/demo-byok.gif. -->

<p align="center"><em>Demo recordings will be added before the first public release.</em></p>

## Installation

Public installers will be published through [GitHub Releases](https://github.com/shtabium/bridge/releases) when the signed release pipeline is ready. The release page will contain the platform-specific installer, checksums, release notes, and updater metadata where supported.

Until then, use the build instructions for your platform:

- [Build guide](docs/implementation/BUILD.md)
- [Windows manual validation](scripts/windows/manual-validation.md)
- [Product guide](docs/DOCS.md)

The frontend development studio is available with:

```bash
npm ci
npm run dev
```

This starts the local frontend preview studio. It does not install the native desktop manager or qualify a live Codex Desktop session.

## Privacy and security

- Native Codex traffic and native OAuth stay on their original path.
- BYOK credentials are stored through the platform vault and are never embedded in renderer state.
- Shtabium API requests are visibly separate from Native Codex requests.
- Bridge avoids prompt, response, and tool-argument logging by default.
- Hosted charges and balances are server-authoritative. Local prices and usage displays are estimates until the server receipt is available.
- Unknown or unsupported Desktop builds disable unverified mutations while retaining safe diagnostics and recovery.

Read [SECURITY.md](SECURITY.md) for vulnerability reporting and [ARCHITECTURE.md](ARCHITECTURE.md) for the full security and routing invariants.

## Current boundaries

- Bridge depends on the changing internal contracts of Codex Desktop. Support is qualified per Desktop build.
- Native same-thread provider switching depends on what the installed engine accepts. Explicit fork and new-chat recovery remain separate user actions.
- The public release must use signed Windows and macOS artifacts with a configured updater endpoint and verification key.
- Hosted account, payment, wallet, and inference services are operated in the separate Shtabium backend projects.
- Source checks, mocks, compilation, package creation, Desktop acceptance, and live service acceptance are separate verification claims.

## Development

The repository uses Rust, Tauri, TypeScript, SQLite, and shared generated contracts.

```bash
npm ci
npm run check
```

Read [AGENTS.md](AGENTS.md) before making changes. It defines repository workflow, invariants, verification scope, and commit policy. Use the focused sections of [ARCHITECTURE.md](ARCHITECTURE.md) and the [build guide](docs/implementation/BUILD.md) for the task at hand.

## Documentation

| File                                                         | Purpose                                                   |
| ------------------------------------------------------------ | --------------------------------------------------------- |
| [docs/DOCS.md](docs/DOCS.md)                                 | Human-facing product guide                                |
| [ARCHITECTURE.md](ARCHITECTURE.md)                           | Architecture, contracts, boundaries, and acceptance gates |
| [docs/implementation/BUILD.md](docs/implementation/BUILD.md) | Toolchains, checks, packaging, and native builds          |
| [CONTRIBUTING.md](CONTRIBUTING.md)                           | Contributions, commits, pull requests, and releases       |
| [SECURITY.md](SECURITY.md)                                   | Security reporting policy                                 |

The hosted account and payment contract is maintained in the separate API Core project.

## Contributing

Bug reports, focused fixes, documentation improvements, and provider-compatibility reports are welcome. Please include the Bridge version, operating system, Codex Desktop build, reproduction steps, and sanitized logs. Never include API keys, OAuth data, prompts, customer data, or private service paths.

See [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request.

## License

Bridge-owned source is licensed under the [GNU Affero General Public License, version 3 or any later version](LICENSE). Third-party code, assets, and vendored components retain their own licenses and notices. This license does not grant rights to Codex Desktop, OpenAI, or other third-party trademarks and proprietary materials.
