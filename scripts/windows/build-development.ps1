[CmdletBinding()]
param(
  [ValidateSet('Development', 'Release')][string]$Configuration = 'Development',
  [string]$OutputDirectory,
  [ValidateRange(0, 6)][int]$BuildJobs = 0
)

$ErrorActionPreference = 'Stop'
$bridgeRoot = [IO.Path]::GetFullPath((Resolve-Path (Join-Path $PSScriptRoot '../..')).Path)

if (-not [Environment]::Is64BitOperatingSystem -or $env:OS -ne 'Windows_NT' -or [Environment]::OSVersion.Version.Build -lt 22000) {
  throw 'Run this build from native Windows 11 x64, not WSL.'
}
if ($bridgeRoot.StartsWith('\\') -or $bridgeRoot.Length -gt 80 -or $bridgeRoot -match '[^\x20-\x7e]') {
  throw "Use a short ASCII Windows-local checkout path such as C:\src\bridge (80 characters maximum). Current path: $bridgeRoot"
}
$bridgeRootDrive = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($bridgeRoot))
if ($bridgeRootDrive.DriveType -eq [IO.DriveType]::Network) {
  throw "The checkout must be on a local Windows drive, not a mapped network drive: $bridgeRoot"
}

$bridgeCargoTarget = if ([string]::IsNullOrWhiteSpace($env:CARGO_TARGET_DIR)) { 'target' } else { $env:CARGO_TARGET_DIR }
if ([IO.Path]::IsPathRooted($bridgeCargoTarget)) {
  $bridgeTargetDirectory = [IO.Path]::GetFullPath($bridgeCargoTarget)
} else {
  $bridgeTargetDirectory = [IO.Path]::GetFullPath((Join-Path $bridgeRoot $bridgeCargoTarget))
}
$bridgeTargetRoot = [IO.Path]::GetPathRoot($bridgeTargetDirectory)
if ($bridgeTargetDirectory.Length -gt $bridgeTargetRoot.Length) {
  $bridgeTargetDirectory = $bridgeTargetDirectory.TrimEnd([IO.Path]::DirectorySeparatorChar, [IO.Path]::AltDirectorySeparatorChar)
}
if ($bridgeTargetDirectory.StartsWith('\\') -or $bridgeTargetDirectory.Length -gt 100 -or $bridgeTargetDirectory -match '[^\x20-\x7e]') {
  throw "Use a short ASCII local Cargo target path (100 characters maximum), for example C:\src\bridge\target. Current path: $bridgeTargetDirectory"
}
$bridgeTargetDrive = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($bridgeTargetDirectory))
if ($bridgeTargetDrive.DriveType -eq [IO.DriveType]::Network) {
  throw "The Cargo target must be on a local Windows drive, not a mapped network drive: $bridgeTargetDirectory"
}
$bridgeHashAlgorithm = [Security.Cryptography.SHA256]::Create()
try {
  $bridgeTargetHash = [BitConverter]::ToString($bridgeHashAlgorithm.ComputeHash([Text.Encoding]::UTF8.GetBytes($bridgeTargetDirectory.ToLowerInvariant()))).Replace('-', '').Substring(0, 16).ToLowerInvariant()
} finally {
  $bridgeHashAlgorithm.Dispose()
}

$bridgeMutex = [Threading.Mutex]::new($false, "Local\ShtabiumBridgeWorkspaceBuild_$bridgeTargetHash")
$bridgeOwnsMutex = $false
try {
  try {
    $bridgeOwnsMutex = $bridgeMutex.WaitOne(0)
  } catch [Threading.AbandonedMutexException] {
    $bridgeOwnsMutex = $true
  }
  if (-not $bridgeOwnsMutex) { throw 'Another source check or Windows build owns this Cargo target. Wait for its terminal to finish; do not start a duplicate.' }

  foreach ($bridgeTool in @('node.exe', 'npm.cmd', 'cargo.exe', 'rustc.exe', 'rustup.exe', 'cl.exe', 'link.exe', 'rc.exe', 'mt.exe')) {
    if (-not (Get-Command $bridgeTool -ErrorAction SilentlyContinue)) { throw "Missing build prerequisite: $bridgeTool. Open an x64 Visual Studio 2022 Developer PowerShell." }
  }
  if ([string]::IsNullOrWhiteSpace($env:WindowsSdkDir)) { throw 'Windows SDK environment is missing. Open an x64 Visual Studio 2022 Developer PowerShell.' }

  $bridgeNodeVersion = (& node.exe --version).Trim()
  if ($LASTEXITCODE -ne 0 -or $bridgeNodeVersion -ne 'v24.21.0') { throw "Node 24.21.0 is required; found $bridgeNodeVersion." }
  $bridgeNpmVersion = (& npm.cmd --version).Trim()
  if ($LASTEXITCODE -ne 0 -or $bridgeNpmVersion -ne '11.19.0') { throw "npm 11.19.0 is required; found $bridgeNpmVersion. Run: npm install --global npm@11.19.0" }
  $bridgeRustVersion = (& rustc.exe --version).Trim()
  if ($LASTEXITCODE -ne 0 -or $bridgeRustVersion -notmatch '^rustc 1\.90\.0 ') { throw "Rust 1.90.0 is required; found $bridgeRustVersion. rust-toolchain.toml pins this version." }
  if ($env:VSCMD_ARG_HOST_ARCH -ne 'x64' -or $env:VSCMD_ARG_TGT_ARCH -ne 'x64') {
    throw 'Open Developer PowerShell for Visual Studio 2022 with both host and target architecture set to x64.'
  }

  $bridgeTargets = & rustup.exe target list --installed
  if ($LASTEXITCODE -ne 0) { throw 'Could not read installed Rust targets.' }
  if ($bridgeTargets -notcontains 'x86_64-pc-windows-msvc') {
    & rustup.exe target add x86_64-pc-windows-msvc
    if ($LASTEXITCODE -ne 0) { throw 'Could not install the Rust x86_64-pc-windows-msvc target.' }
  }

  if (-not $OutputDirectory) {
    $bridgeOutputName = if ($Configuration -eq 'Release') { 'windows-release' } else { 'windows-development' }
    $OutputDirectory = Join-Path $bridgeRoot "dist/$bridgeOutputName"
  } elseif (-not [IO.Path]::IsPathRooted($OutputDirectory)) {
    $OutputDirectory = Join-Path $bridgeRoot $OutputDirectory
  }
  $OutputDirectory = [IO.Path]::GetFullPath($OutputDirectory)

  if ($BuildJobs -eq 0) {
    try {
      $bridgeFreeMemory = (Get-CimInstance Win32_OperatingSystem -ErrorAction Stop).FreePhysicalMemory * 1KB
      $bridgeMemoryJobs = [Math]::Max(1, [Math]::Floor($bridgeFreeMemory / 3GB))
      $bridgeBuildJobs = [Math]::Min([Math]::Min([Environment]::ProcessorCount, 6), $bridgeMemoryJobs)
    } catch {
      $bridgeBuildJobs = 1
    }
  } else {
    $bridgeBuildJobs = $BuildJobs
  }

  Push-Location $bridgeRoot
  try {
    $env:CARGO_TARGET_DIR = $bridgeTargetDirectory
    # The staged WSL build source has a content manifest instead of a Git checkout.
    if (-not $env:BRIDGE_BUILD_ID -and (Test-Path '.bridge-source-manifest.json')) {
      $env:BRIDGE_BUILD_ID = (Get-FileHash -Algorithm SHA256 -LiteralPath '.bridge-source-manifest.json').Hash.ToLowerInvariant()
    }
    Write-Host "Windows $Configuration build; Cargo jobs: $bridgeBuildJobs; checkout: $bridgeRoot"

    $bridgeLockHash = (Get-FileHash -Algorithm SHA256 -LiteralPath 'package-lock.json').Hash
    $bridgeInstallMarker = Join-Path (Join-Path $bridgeRoot 'node_modules') '.bridge-package-lock.sha256'
    $bridgeEsbuildInstalled = (Test-Path 'node_modules/.bin/esbuild.cmd') -or (Test-Path 'node_modules/.bin/esbuild')
    $bridgeInstallCurrent = $bridgeEsbuildInstalled -and (Test-Path $bridgeInstallMarker) -and ((Get-Content -Raw $bridgeInstallMarker).Trim() -eq $bridgeLockHash)
    if (-not $bridgeInstallCurrent) {
      & npm.cmd ci --no-audit --no-fund
      if ($LASTEXITCODE -ne 0) { throw 'npm ci failed' }
      Set-Content -LiteralPath $bridgeInstallMarker -Value $bridgeLockHash -NoNewline -Encoding ASCII
    } else {
      Write-Host 'package-lock.json matches node_modules; skipping npm ci.'
    }

    $bridgeFrontendClock = [Diagnostics.Stopwatch]::StartNew()
    & node.exe scripts/windows/build-frontends.mjs (Join-Path $bridgeTargetDirectory '.bridge-native-frontends.json')
    if ($LASTEXITCODE -ne 0) { throw 'Native frontend build/cache validation failed' }
    $bridgeFrontendClock.Stop()

    $bridgeCargoArgs = @('build', '--locked', '--timings', '--jobs', "$bridgeBuildJobs", '--manifest-path', 'apps/bridge-manager/src-tauri/Cargo.toml', '--target', 'x86_64-pc-windows-msvc')
    if ($Configuration -eq 'Release') { $bridgeCargoArgs += '--release' }
    $bridgeCargoClock = [Diagnostics.Stopwatch]::StartNew()
    & cargo.exe @bridgeCargoArgs
    $bridgeCargoClock.Stop()
    if ($LASTEXITCODE -ne 0) { throw "Tauri manager Windows $Configuration build failed" }

    Write-Host "Build timings: frontend $([Math]::Round($bridgeFrontendClock.Elapsed.TotalSeconds, 2))s; Cargo $([Math]::Round($bridgeCargoClock.Elapsed.TotalSeconds, 2))s. Cargo report: $(Join-Path $bridgeTargetDirectory 'cargo-timings/cargo-timing.html')"
    $bridgeProfile = if ($Configuration -eq 'Release') { 'release' } else { 'debug' }
    $bridgeExecutable = Join-Path $bridgeTargetDirectory "x86_64-pc-windows-msvc/$bridgeProfile/bridge-manager.exe"
    # Never overwrite a running Windows executable. Package into a fresh directory;
    # the stable ZIP is replaced only after every asset has been assembled.
    $bridgeZip = "$OutputDirectory.zip"
    if ($Configuration -eq 'Release') {
      $OutputDirectory = "$OutputDirectory-assets-$([DateTime]::UtcNow.ToString('yyyyMMdd-HHmmss-fff'))"
    }
    New-Item -ItemType Directory -Force -Path $OutputDirectory | Out-Null
    Copy-Item -LiteralPath $bridgeExecutable -Destination (Join-Path $OutputDirectory 'Shtabium Bridge.exe') -Force
    Copy-Item -LiteralPath (Join-Path $bridgeRoot 'packages/bridge-inject/dist/bridge-inject.js') -Destination $OutputDirectory -Force
    Copy-Item -LiteralPath (Join-Path $bridgeRoot 'scripts/windows/run-development.ps1') -Destination $OutputDirectory -Force
    Copy-Item -LiteralPath (Join-Path $bridgeRoot 'scripts/windows/register-browser-links.ps1') -Destination $OutputDirectory -Force
    Copy-Item -LiteralPath (Join-Path $bridgeRoot 'scripts/windows/manual-validation.md') -Destination $OutputDirectory -Force

    $bridgeReadme = @'
Extract all files into a new folder, then double-click Shtabium Bridge.exe. No separate helper or script startup is needed. Quit an older Bridge from its tray first; Codex can stay open. A different or unverifiable running launcher build blocks this copy with an explicit startup message.
Bridge keeps trusted debug instances and connects its UI to each supported window. Closing non-debug instances always needs fresh explicit confirmation. Old Auto-restart settings are ignored. The prompt counts windows and discloses closing, retained and new windows. With any retained debug instance, no replacement opens; otherwise Bridge starts one debug window. Bridge does not recreate closed windows, their selected chats or positions, and does not preserve unsaved drafts. Saved conversation history remains in Codex. Active work or unsaved drafts may be lost. New ordinary windows opened from a debug instance are connected separately.
Bridge stays in the Windows notification area (tray). If Windows hides the icon, open the overflow arrow. The tray offers Show/Hide Shtabium in Codex and Quit Bridge. Closing the launcher keeps Bridge running. Go to Shtabium opens/focuses Codex and hides the launcher after the handoff succeeds. Quit leaves Codex open.
Browser links are optional for this portable ZIP: from PowerShell in the extracted folder run powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\register-browser-links.ps1. Run the same command with -Remove before moving or deleting the folder. The installed edition registers the protocol automatically.
Unsigned internal developer candidate; Desktop compatibility is not certified by compilation. When Codex cannot change the provider of a saved conversation in place, Bridge offers a native fork. Review the destination and choose whether to keep, archive, or delete the original after the fork is created. Configure your own Shtabium access key through the developer setup; no upstream key is bundled. No paid-inference acceptance is claimed. New-chat routing, route recovery after restart, and permanent source deletion are not qualified. WebView2 Runtime is required. No administrator privileges needed.
'@
    Set-Content -LiteralPath (Join-Path $OutputDirectory 'READ-ME-FIRST.txt') -Value $bridgeReadme -Encoding UTF8
    $bridgeMetadata = [ordered]@{
      created_utc = [DateTime]::UtcNow.ToString('o')
      configuration = $Configuration
      build_jobs = $bridgeBuildJobs
      frontend_seconds = [Math]::Round($bridgeFrontendClock.Elapsed.TotalSeconds, 3)
      cargo_seconds = [Math]::Round($bridgeCargoClock.Elapsed.TotalSeconds, 3)
      historical_desktop_package = '26.1007.2314.0'
      desktop_compatibility_verified = $false
      executable_sha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $OutputDirectory 'Shtabium Bridge.exe')).Hash
      injection_sha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $OutputDirectory 'bridge-inject.js')).Hash
      source_manifest_sha256 = if (Test-Path '.bridge-source-manifest.json') { (Get-FileHash -Algorithm SHA256 -LiteralPath '.bridge-source-manifest.json').Hash } else { $null }
      paid_inference_verified = $false
    }
    $bridgeMetadata | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $OutputDirectory 'build-metadata.json') -Encoding UTF8
    Write-Host "Unsigned $Configuration development assets prepared at $OutputDirectory"

    if ($Configuration -eq 'Release') {
      $bridgePackageFiles = @(
        (Join-Path $OutputDirectory 'Shtabium Bridge.exe'),
        (Join-Path $OutputDirectory 'bridge-inject.js'),
        (Join-Path $OutputDirectory 'run-development.ps1'),
        (Join-Path $OutputDirectory 'register-browser-links.ps1'),
        (Join-Path $OutputDirectory 'manual-validation.md'),
        (Join-Path $OutputDirectory 'READ-ME-FIRST.txt'),
        (Join-Path $OutputDirectory 'build-metadata.json')
      )
      $bridgePendingZip = "$bridgeZip.pending.zip"
      Compress-Archive -Path $bridgePackageFiles -DestinationPath $bridgePendingZip -Force
      Move-Item -LiteralPath $bridgePendingZip -Destination $bridgeZip -Force
      Get-FileHash -Algorithm SHA256 -LiteralPath $bridgeZip
      Write-Host "Test ZIP: $bridgeZip"
      Write-Host 'No installer, signing, Desktop compatibility, or paid inference is verified by this build.'
    } else {
      Write-Host "Run the candidate with: $OutputDirectory/run-development.ps1"
    }
  } finally {
    Pop-Location
  }
} finally {
  if ($bridgeOwnsMutex) { $bridgeMutex.ReleaseMutex() }
  $bridgeMutex.Dispose()
}
