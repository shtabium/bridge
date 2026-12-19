# Changelog

Release notes follow the changes shipped in each public version.

## Unreleased

- Disable native provider switching while a saved chat is busy, with a tooltip explaining
  how to make the switch available.
- Use the selected external route on the first send in a fresh chat, including when
  Codex recreates its editor.
- Coordinate provider changes with sending and reconnecting across Desktop windows.

## 0.1.0

**Keep using Codex Desktop after your quota dies.**

This is the first public release of Shtabium Bridge. We built it to make the Codex workflow we use every day a little better, and we’re sharing it so anyone can use it and help shape what comes next.

- Bring your own API keys or connect a local model. You don’t need a Shtabium account to use BYOK. Shtabium API is optional.
- Switch providers from the Codex composer or sidebar. Keep the current chat where supported, fork it, or start a new one with an editable summary. Bridge never sends a turn for you when you switch.
- See context and estimated BYOK spend in the composer when usage data is available. Keep using Codex tools, sandbox and approvals.

Windows 11 x64 and macOS Apple Silicon have installers and signed Bridge updates. Updates appear in Bridge notifications for you to install when ready. The Ubuntu x64 package contains the command line helper. Desktop compatibility depends on the installed Codex version, and macOS integration is still being verified.
