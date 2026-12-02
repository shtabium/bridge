# Build Guide

This file is the source of truth for build commands. It distinguishes the serial source checks from the native Windows compilation; neither alone proves real Desktop behavior.

## Toolchain

- Native Windows 11 x64 checkout on a local drive. Keep the repository path ASCII and at or below 80 characters; use `C:\src\bridge`. UNC paths, `\\wsl$`, and `\\wsl.localhost` are rejected because the MSVC linker must not build from WSL filesystems.
- Visual Studio 2022 Build Tools with the **Desktop development with C++** workload and a Windows 10/11 SDK. Run commands from **Developer PowerShell for VS 2022, x64** so `cl.exe`, `link.exe`, `rc.exe`, `mt.exe`, and the SDK environment are active.
- Node `24.21.0` and npm `11.19.0`, matching the checked-in build workflow.
- Rust `1.90.0`, pinned by `rust-toolchain.toml`. The build script installs `x86_64-pc-windows-msvc` for that active toolchain when missing.
- WebView2 Runtime is needed to launch the manager, not to compile it. Windows 11 normally includes it.

Install system tools from an elevated PowerShell:

```powershell
winget install --id Microsoft.VisualStudio.2022.BuildTools --exact --source winget --accept-source-agreements --accept-package-agreements --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended --norestart"
winget install --id OpenJS.NodeJS --version 24.21.0 --exact --source winget --accept-source-agreements --accept-package-agreements
winget install --id Rustlang.Rustup --exact --source winget --accept-source-agreements --accept-package-agreements
```

Close that terminal, open a new **Developer PowerShell for VS 2022, x64**, and install the pinned package manager and Rust toolchain:

```powershell
npm install --global npm@11.19.0
rustup toolchain install 1.90.0 --profile minimal --component rustfmt --component clippy
rustup target add --toolchain 1.90.0 x86_64-pc-windows-msvc
```

The Visual Studio installer is large and may require a restart. Reopen the Developer PowerShell after installing it so the MSVC and Windows SDK variables are populated. The repository build script fails early with the missing prerequisite when this environment is incomplete.

## Live Frontend Preview

From the repository root, with Node 24 and dependencies installed in the same OS:

```bash
npm ci # First setup only; do not repeat on every start.
npm run dev
```

Open **http://localhost:5173/** for Development Studio: one browser workbench with
**Launcher**, **Tray**, **Injected UI**, **Checkout**, and **BYOK** navigation. All controls
and status live in a collapsible left sidebar. Its custom comboboxes use keyboard navigation,
wrap long fixture names in a scrollable menu, and open above/below their trigger
within the viewport. Menus are rendered outside sidebar overflow. Only the preview canvas scrolls; the sidebar stays
in place, with its own overflow on short screens. Light window corners reveal
the studio canvas rather than an iframe background. **Open separately** retains
the selected fixture, theme and dimensions and provides **Back to studio** at the
top left. The terminal prints all
addresses, source locations, verification hints and build errors in English.
The companion landing site is maintained separately. Its development server uses port 5174
and reads shared UI packages from this checkout when the two projects are available locally.

Use `npm run dev -- --port 5176` when the default port is occupied. Stop with
**Ctrl+C**, or run this from another terminal in the same checkout and OS:

```bash
npm run dev:stop
# For a custom port:
npm run dev:stop -- --port 5176
```

The stop command checks this workspace/server identity and a local shutdown token.
It never kills an arbitrary process on the port. Ownership records live in the
ignored `.bridge-dev/` directory and are removed after shutdown. Already-stopped
servers are handled without error; older servers without a record need Ctrl+C
in their original terminal. Reload the page after restarting the server.
In PyCharm, use an npm Run Configuration with script `dev` and the
repository root as its package directory.

For this repository under `/home/...` in WSL, use the WSL Node interpreter and
Ubuntu terminal. If Node is managed by nvm, select Node 24 (`nvm use 24`). For a
Windows-local checkout, use Windows Node and `npm.cmd run dev`. Never reuse Linux
`node_modules` with Windows Node, or the reverse; esbuild has an OS-specific binary.
The native Windows build path restrictions below do not apply to browser preview.

The [Checkout studio](http://localhost:5173/?surface=checkout) groups fixtures
for orders and history, payment, closed orders and support, and availability.
Its controls select the language and viewport. Top-up fixtures also open directly with [no active orders](http://localhost:5173/injected/?view=topup&orders=zero),
[one active order](http://localhost:5173/injected/?view=topup&orders=one), or
[several active orders](http://localhost:5173/injected/?view=topup&orders=many).
Add `&lang=ru` or another supported locale. The payment action opens a local sample page.

The workbench serves the actual frontend HTML, CSS and TypeScript. It provides
light/dark appearance, viewport widths, content-fitting window heights, launcher
fixtures (chooser, ready, progress, error, restart) and tray fixtures (shown,
hidden, closed, unknown usage, unavailable runtime). Click **Get started** in the
launcher to inspect login/register; the fixture account is `login` / `password`.
Injected UI offers **Viewport mode → Like in Codex** on Windows / WSL. It reads
only the visible main window client dimensions of the installed official Codex
package, converts them to logical pixels using the window DPI, and prefers the
foreground eligible window (otherwise the largest visible main window). Click
**Refresh size** after resizing Codex; returning focus to the studio also refreshes
this mode. A closed/minimized window or unsupported OS reports unavailable and
keeps the previous preview dimensions. No default size is guessed. This does not
read conversation content, attach to CDP or measure Codex page zoom; use default
app zoom for the closest comparison. Manual size remains available without Codex.

Injected UI exposes its scenario picker in the left sidebar and remembers
the selected scenario across live reloads. Development labels and synthetic
captions are omitted inside the product surface for faithful layout; the studio
shell and terminal retain the fixture disclosure. Production rendering defaults
and development-client safety boundaries are unchanged. **Reset preview** resets transient interactions and
returns Injected UI to its initial fixture. Each surface also opens separately.

Saving frontend TypeScript, CSS or HTML automatically rebuilds all three browser
bundles in memory, including shared UI/contract changes, and reloads every open
preview. Changes are detected by content polling at 350 ms intervals, including
atomic PyCharm saves and WSL filesystem shares. Browser status uses short HTTP
polls every 500 ms in visible top-level pages (2 seconds when hidden). Iframes
reuse their parent feed through same-origin messages and open no update sockets.
This avoids HTTP/1.1 EventSource connection exhaustion when opening separate tabs.
Only selected surfaces are loaded initially. Size notifications are coalesced
and deduplicated. After three failed status polls, retries stop until page reload.
When upgrading an older running server, use `npm run dev:stop`, close old preview
tabs, then `npm run dev` and reopen the studio. This is full-page live reload;
transient form input, scroll and open subviews reset. Viewport, theme and selected
fixture controls persist. Syntax errors retain the last successful bundles and
show an error overlay; saving a fix resumes updates. The workbench itself also
reloads when edited. Server implementation changes require restarting the command.

The dev server binds only to `127.0.0.1`, uses isolated fixtures and never launches
Codex, reads real credentials or runs Cargo. It adds no runtime dependency and
writes no packaged `dist` assets. Run `npm run test:dev` for the isolated server integration test (HTTP routes,
reload events, HTML/CSS/TypeScript/shared changes, error recovery and shutdown).
The aggregate check includes this test and typechecks preview fixtures.
Esbuild performs incremental frontend bundling
without full typechecking; `npm run check` remains the serialized source check.
Desktop transparency, focus, tray placement and native window behavior still need
real Windows acceptance. Browser frames use logical CSS pixels; use browser zoom
100%. Injected UI uses a simulated composer, not the exact installed Codex layout.

Production packaging is unchanged: follow **Native Windows Build** below, or the
**Verified Windows host / WSL entrypoint** for this owner's WSL checkout. Preview
fixtures and Development Studio are separate entrypoints and are not packaged.

## Verification scope

Follow [AGENTS.md](../../AGENTS.md#verification-smallest-sufficient-check): select the smallest existing test/type/compilation command covering the change. Documentation needs only relevant Markdown/diff/link checks. UI logic needs its focused regression; unrelated UI/commerce suites are not prerequisites. A requested native build need not be preceded by a portable workspace build. Keep Cargo/build work serial under one owner.

### Optional aggregate source check

Use this only for an explicitly requested full run, an applicable release gate, or a concrete cross-cutting coverage gap. It is not the default for routine fixes or internal ZIPs.

From the repository root:

```powershell
npm.cmd ci # Initial setup or a changed lockfile only; reuse a valid installation.
npm.cmd run check
```

`npm run check` runs formatting/generated contracts, strict Clippy, both Cargo workspace checks, all typechecks/tests and portable builds in sequence. It includes unrelated frontend suites for many small fixes; do not select it merely because it is convenient. It takes an OS-managed lock beside the Cargo target directory, shared with the native Windows build. The OS releases the lock when the process exits; a remaining lock file is harmless. Do not launch another Cargo command while it runs.

## Native Windows Build

From the same root in x64 Developer PowerShell:

```powershell
npm.cmd run build:windows
```

This runs the `Development` profile and writes the runnable internal candidate to `dist\windows-development`. It builds the injection bundle, manager frontend, and one Tauri executable. The standalone UI preview is not a packaging dependency; both frontends bundle the shared UI source directly. The production injection is minified. Build and runtime loading require a nonempty UTF-8 asset; there is no arbitrary bundle-size ceiling. Build output reports its size for diagnostics. Invalid assets fail before Desktop setup. `bridge-helper` is linked into the manager as a library; a separate `bridge-helper.exe` is not part of this candidate. The injection bundle must stay beside `Shtabium Bridge.exe`.

The script defaults to the repository-level `target\` directory for both Cargo workspaces. If `CARGO_TARGET_DIR` is set, the build, artifact lookup, and shared Windows-session mutex all use that exact directory. Keep an override on a local drive, ASCII, and at most 100 characters long. It runs one Cargo invocation, with a job count bounded by available memory (maximum six, minimum one), and shares a mutex scoped to that target directory with `npm run check` so those commands cannot compete for the same target. Pass `-BuildJobs 1` to the script for a memory-constrained machine. Do not run the root and manager Cargo workspaces concurrently.

The first build downloads dependencies and compiles the graph. Later builds reuse Cargo's target cache and skip `npm ci` while `package-lock.json` still matches the dependency marker in `node_modules`. If the lockfile changes or the install is incomplete, the script runs `npm ci` again. Do not delete `target\` between ordinary source changes; that removes the largest compile cache.

For the slower optimized candidate and ZIP:

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/windows/build-development.ps1 -Configuration Release
```

The release ZIP is written next to `dist\windows-release`. It remains an unsigned internal candidate, not an installer or release. To build the standalone helper CLI for a specific manual probe, wait until the packaged build is finished, then run one separate command:

```powershell
cargo.exe build --locked --jobs 1 --target x86_64-pc-windows-msvc -p bridge-helper
```

Do not build that CLI as part of the normal package path.

Public Windows packaging is a separate CI profile. Set `BRIDGE_PUBLIC_RELEASE=1`,
`BRIDGE_UPDATE_ENDPOINT`, `BRIDGE_UPDATE_PUBLIC_KEY` and the protected
`TAURI_SIGNING_PRIVATE_KEY` before invoking `scripts/ci/build-windows.ps1`. The public
profile produces the NSIS installer and its Tauri updater signature. Authenticode variables
are optional: when absent, the installer is intentionally unsigned and Windows SmartScreen
may require an explicit user override. The ordinary development and internal CI profiles never
require these values.

## Paths and Process Ownership

Use a short, Windows-local checkout such as `C:\src\bridge`; the build script rejects UNC/WSL paths and roots longer than 80 characters before starting. This keeps generated Cargo, Tauri, npm, and MSVC paths below common Windows tool limits. PowerShell arguments are passed as native argument arrays and the script calls `npm.cmd`/`.exe` explicitly, so a path with spaces is handled; short ASCII paths avoid third-party linker edge cases.

Only one agent/process owns a build for the shared Cargo target. Start once, keep the original terminal attached, and wait for its definitive completion using a completion notification or long await. Do not resume edits, artifact checks or another command on a session ID, intermediate output or short tool timeout. Remain waiting until the final exit code; explicit user steering may interrupt the wait without starting overlapping build work. Do not poll the build on a timer, create a hidden polling loop, spawn a watcher, query `ps`, run a second check/build or retry while the original process is alive. If the terminal is genuinely lost, verify once that the command exited before retrying. The aggregate source check uses `flock` on Linux, `lockf` on macOS, and a Windows named mutex. Focused Cargo checks must also remain serial and must not overlap an existing owner.

## Continuous Integration

The [GitHub Actions workflow](../../.github/workflows/check.yml) runs dependency audits,
Rust checks and npm tests on source changes in `main` and pull requests targeting
`main`. The separate [Dev Checks workflow](../../.github/workflows/dev-check.yml) runs
the same three base checks on every push to `dev`, with an audit report and no release. Use
**Actions → Bridge CI → Run workflow** to verify a branch on demand. Main builds, manual
workflows, and version tags produce these packages:

| Platform            | Package                               | CI verification                                                                                                 |
| ------------------- | ------------------------------------- | --------------------------------------------------------------------------------------------------------------- |
| Windows x64         | Per-user NSIS setup EXE               | Silent install, Installed apps entry, Start menu shortcut, callback registration, injection asset and uninstall |
| macOS Apple Silicon | DMG with drag-to-Applications install | Read-only mount, app signature, Applications link and injection asset                                           |
| Ubuntu x64          | `.deb` for the CLI and local helper   | Install and removal on Ubuntu 24.04, plus helper IPC tests                                                      |

Only a successful source push to `main` publishes an unsigned candidate as a GitHub
prerelease. It has checksums and the source commit in its build manifest. Install the
Linux package with `sudo apt install ./Shtabium-Bridge-linux-x64.deb`. The graphical
manager and Codex Desktop integration are available with the Windows and macOS packages.

For a stable release:

1. Set up the GitHub `release` environment with deployment restricted to tags matching
   `v*`. Store the variables below as environment secrets.
2. Bump the synchronized version and add a matching version section to
   [CHANGELOG.md](../../CHANGELOG.md). Land both on `main` and verify the candidate
   from that commit on real Codex Desktop.
3. Push the matching stable SemVer tag `v<version>` from that commit. The workflow checks
   that the tag points into `main`, builds the installers and Tauri-signed updater
   artifacts, and publishes the artifacts and `latest.json` after the platform jobs pass.

The release environment uses `BRIDGE_UPDATE_PUBLIC_KEY` and
`TAURI_SIGNING_PRIVATE_KEY`, plus `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` for an encrypted
updater key. Keep the same updater key across releases and back it up offline.
Windows Authenticode variables (`WINDOWS_SIGNING_CERTIFICATE_BASE64` and
`WINDOWS_SIGNING_CERTIFICATE_PASSWORD`) are optional. macOS Developer ID and notarization
variables (`APPLE_SIGNING_IDENTITY`, `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`,
`APPLE_ID`, `APPLE_PASSWORD` and `APPLE_TEAM_ID`) are also optional; without them the DMG
uses ad-hoc signing and Gatekeeper may require `Open Anyway`.

Stable Windows and macOS builds check
`https://github.com/shtabium/bridge/releases/latest/download/latest.json`.
The manifest links to immutable version tags and carries the same notes as the release.
This endpoint becomes available without authentication when the repository is public and
a stable release exists. While the repository is private, use authenticated GitHub to
download packages manually. To exercise the updater before public launch, use a test build
with a separate HTTPS feed, an isolated updater key and two successive test versions.
Do not ship GitHub credentials in the application.
See [manual validation](../../scripts/windows/manual-validation.md) for Desktop acceptance.

## Internal macOS Apple Silicon candidate

Use macOS on Apple Silicon with Xcode Command Line Tools, Node `24.21.0`, npm `11.19.0`, and the repository's pinned Rust `1.90.0` toolchain. From the repository root:

```sh
bash scripts/macos/build-development.sh
```

The script holds the same Cargo-target-scoped `lockf` build lock as `npm run check`, installs the lockfile dependencies, builds the shared UI and injection bundle once, packages the injection asset as a Tauri resource, and builds ad hoc signed `.app` and `.dmg` files under `target/release/bundle/`. It does not stop or restart Codex. Do not run it concurrently with a source check or another Cargo build. The `.app` and `.dmg` are internal artifacts; public distribution requires a Developer ID signature and notarization.

For the public profile, set `BRIDGE_PUBLIC_RELEASE=1`, `BRIDGE_UPDATE_ENDPOINT`,
`BRIDGE_UPDATE_PUBLIC_KEY`, `TAURI_SIGNING_PRIVATE_KEY`, and the Apple signing/notarization
environment described by the Tauri CLI. The script then uses
`tauri.public-macos.conf.json` and stages the `.app.tar.gz` updater bundle with its signature
beside the DMG. The public Apple identity is supplied through `APPLE_SIGNING_IDENTITY` or
`APPLE_CERTIFICATE`; notarization uses the corresponding Apple credentials. Never put any of
these values in the repository or a release asset.

The macOS manager uses the official installed `com.openai.codex` bundle with the observed OpenAI signing team, refuses to stop a running Codex process, and asks the user to quit Codex before a managed debug-mode launch. Live attach, reconnect, UI cleanup, and native/external routing must be verified against the exact installed Desktop build before claiming macOS support. An `.app`/`.dmg` build or a launcher window alone does not meet that gate. Record the live results in the local implementation status file.

The native route adapter probes the installed Desktop and enables routing only when its runtime anchors are discovered. A discovered anchor still requires a real external request and native return on the exact Desktop build before macOS routing is qualified; a successful attach alone does not establish support.

The ready launcher offers the managed **Shtabium API** development route. Its managed access key is stored in the OS vault. The selection is persisted locally and applies when a new development chat is prepared; already prepared and saved chats keep their captured route. The shared route contract uses `development`. Only the fixed, allowlisted Shtabium `/v1/responses` endpoint is used. Complete a real routed turn and native return before qualifying this route. No key belongs in shell commands or logs.

## Verified Windows host / WSL entrypoint

On WSL, run `bash scripts/windows/build-from-wsl.sh` with the native Windows prerequisites installed. The wrapper stages source inside `ShtabiumBridge-build-cache` under the Windows user profile. Set `BRIDGE_WINDOWS_CACHE` to select an existing Windows-local cache from WSL. The wrapper reuses dependencies, looks up Visual Studio's x64 tools, and passes `BRIDGE_BUILD_JOBS` to the native build. Use `BRIDGE_BUILD_JOBS=1` when memory is constrained.

The native cache retains Windows dependencies and the existing MSVC target. The source manifest removes stale previously staged sources without deleting dependency/build caches. Never stage while a build owns that directory. Native `cmd.exe` starts from a Windows-local directory, avoiding the WSL UNC working-directory warning.

Native frontend builds reuse output only when production-source/toolchain fingerprints and every output hash match. Changed or missing inputs/outputs trigger rebuilding; identical output bytes preserve timestamps to avoid unnecessary Rust asset recompilation. Failed builds are not cached as successful. The native cache retains dependencies and Cargo artifacts. `build-metadata.json` records Cargo jobs and frontend/Cargo durations; Cargo also writes `cargo-timings/cargo-timing.html` under the selected target directory for diagnosing compilation costs.

Release packaging uses a fresh timestamped assets directory so a running previous EXE cannot lock its destination. A pending ZIP replaces the stable ZIP only after assembly. `build-metadata.json` records EXE/bundle hashes and the staged-source manifest hash. An incremental native build on Windows 11 build 26200 reused dependencies and completed Cargo in 23.57 seconds on 2026-10-12; the earlier changed-Rust build took 2m 50s. These are measured runs, not a guaranteed duration. Compilation and packaging do not certify live features.

## Container publication

Hosted backend images and deployment are owned by a separate repository. This document covers Bridge's local and native desktop builds. Native Windows/macOS compilation and Desktop acceptance remain separate release gates.
