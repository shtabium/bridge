# Shtabium Bridge

[![License](https://img.shields.io/badge/license-Apache--2.0-5b2b82.svg)](LICENSE)
[![GitHub stars](https://img.shields.io/github/stars/shtabium/bridge?style=social)](https://github.com/shtabium/bridge/stargazers)

**Keep using Codex Desktop after your quota dies.**

Bridge adds provider switching to the official Codex Desktop app. Use Claude, Gemini, DeepSeek, local models, or a custom endpoint in your existing Codex workflow, with its tools, sandbox, and approvals.

Native Codex requests still go directly to their original upstream. BYOK requires no Shtabium account; you pay your provider directly if it charges for usage.

**[Releases](https://github.com/shtabium/bridge/releases)** · **[Interactive demo](https://shtabium.com/#demo)** · **[Architecture](ARCHITECTURE.md)** · **[Report bugs](https://github.com/shtabium/bridge/issues)**

![Switching providers in Codex Desktop with BYOK](docs/media/demo-byok.gif)

---

## What it adds to Codex

- **Provider switching** — Open Bridge from the composer or sidebar. On supported Codex builds, Bridge offers a switch when it detects an exhausted quota. Switching never sends or replays a turn.
- **Conversation recovery** — Stay in the same chat where supported, fork with inherited history, or start a new chat with an editable summary.
- **Per-chat spend & context** — See context usage and cost in the composer when usage data is available. BYOK costs are estimates.
- **Multi-provider BYOK engine** — Adapters for OpenAI Responses, Chat Completions, Anthropic Messages, and Google Gemini. See the [product docs](docs/DOCS.md) for model, tool, and web search compatibility.
- **Native stays native** — Standard Codex sessions connect straight to their original upstream; Bridge never touches your native OAuth or resets subscription quota.
- **Localized UI** — Supports English, Simplified Chinese, Ukrainian, Russian, German, French, and Italian without changing Codex or your chat content.

---

## How it works

- **Desktop integration:** A Rust/Tauri tray launcher and local helper attach an injection bundle to supported Codex Desktop debug instance without modifying native conversation history or auth.
- **Normalized history:** External responses are normalized into Codex-compatible Responses history before Desktop stores them. Provider-private reasoning and signature state stay isolated in protected local SQLite per installation, thread, endpoint, model, and credential.
- **Credential isolation:** The local helper handles API keys. JSONC config files keep only metadata and credential references.
- **Safe recovery:** Use **Restore** to remove Bridge's own changes while preserving current native sign-in, saved chats, and unrelated config edits.

---

## Providers & Modes

### 1. BYOK — Bring Your Own Keys _(No Shtabium account required)_

Use bundled presets or custom endpoints across **OpenAI, Anthropic, Google Gemini, DeepSeek, xAI, Qwen, Z.ai, MiniMax, OpenRouter**, or local runners (**Ollama, LM Studio**). Bridge can test configured models and estimate costs locally. Compatibility depends on the model, endpoint, and Codex features you use.

### 2. Shtabium API _(Optional, funds development)_

Use one Shtabium account for metered access to multiple models. If you'd rather use your own provider keys, BYOK works independently.

![Using the optional Shtabium API in Codex Desktop](docs/media/demo-shtabium.gif)

---

## Quickstart & Platform Status

> [!NOTE]
> Check [GitHub Releases](https://github.com/shtabium/bridge/releases) for available downloads. Bridge relies on Codex Desktop internals, so compatibility can vary by Codex version. See the [build guide](docs/implementation/BUILD.md) for platform requirements.

| Platform            | Package                                 | How to install                                                                                        |
| ------------------- | --------------------------------------- | ----------------------------------------------------------------------------------------------------- |
| Windows 11 x64      | `Shtabium-Bridge-windows-x64-setup.exe` | Run setup, then open Shtabium Bridge from the Start menu.                                             |
| macOS Apple Silicon | `Shtabium-Bridge-macos-arm64.dmg`       | Open the DMG and drag Bridge to Applications. Integration with Codex Desktop is still being verified. |
| Ubuntu x64          | `Shtabium-Bridge-linux-x64.deb`         | Run `sudo apt install ./Shtabium-Bridge-linux-x64.deb`. Includes the CLI and local helper only.       |

Windows and macOS releases check for signed updates in the background and show release notes in Bridge notifications. Choose **Install update** when you're ready. If you installed a build from before `0.1.0`, install the current release once to join the update channel.

For a native desktop build, follow the [platform build instructions](docs/implementation/BUILD.md). Launch the installed Bridge, then use its panel in the Codex composer or sidebar.

### Preview the UI locally

```bash
git clone https://github.com/shtabium/bridge
cd bridge
npm ci
npm run dev
```

Use Node.js 24, then open the [Development Studio](http://localhost:5173/) in your browser. The preview uses fixtures and does not attach to Codex Desktop.

---

## Security & Privacy

- **Local credential storage:** BYOK keys stay out of the renderer and config files. Bridge uses Windows Credential Manager or protected local storage on macOS.
- **No content logging by default:** Bridge does not log prompts, responses, or tool arguments by default. BYOK requests go to the configured provider.
- **Native isolation:** Native mode bypasses Bridge routing completely.
- **Auditable source:** Licensed under [Apache License 2.0](LICENSE) — inspect the codebase by yourself.

---

## Docs & Community

We build the workflow improvements we want to see in Codex Desktop and share them with everyone.

- [Product docs](docs/DOCS.md)
- [Architecture](ARCHITECTURE.md)
- [Build guide](docs/implementation/BUILD.md)
- [Report a vulnerability](SECURITY.md)
- [Contributing](CONTRIBUTING.md)
- [Issues & bug reports](https://github.com/shtabium/bridge/issues)

---

**[Try the Web Demo](https://shtabium.com/#demo)** · **[Star this repo](https://github.com/shtabium/bridge/stargazers)** · **[Report an issue](https://github.com/shtabium/bridge/issues)**
