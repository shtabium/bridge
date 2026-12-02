$ErrorActionPreference = 'Stop'
$bridgeRoot = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
Set-Location $bridgeRoot
$env:CARGO_TARGET_DIR = Join-Path $bridgeRoot 'target'
$env:BRIDGE_BUILD_ID = $env:GITHUB_SHA
$bridgePublicRelease = $env:BRIDGE_PUBLIC_RELEASE -eq '1'
$bridgeWindowsCertificate = -not [string]::IsNullOrWhiteSpace($env:WINDOWS_SIGNING_CERTIFICATE_BASE64)
$bridgeWindowsCertificatePassword = -not [string]::IsNullOrWhiteSpace($env:WINDOWS_SIGNING_CERTIFICATE_PASSWORD)
if ($bridgeWindowsCertificate -xor $bridgeWindowsCertificatePassword) {
  throw 'Windows Authenticode signing requires both certificate and password, or neither.'
}
if ($bridgePublicRelease) {
  foreach ($bridgeRequired in @('BRIDGE_UPDATE_ENDPOINT', 'BRIDGE_UPDATE_PUBLIC_KEY', 'TAURI_SIGNING_PRIVATE_KEY')) {
    if ([string]::IsNullOrWhiteSpace((Get-Item "Env:$bridgeRequired" -ErrorAction SilentlyContinue).Value)) {
      throw "Public Windows release requires $bridgeRequired."
    }
  }
  if (-not $bridgeWindowsCertificate) {
    Write-Warning 'Building without Authenticode. The installer will trigger Windows SmartScreen for some users.'
  }
}

if ($env:VSCMD_ARG_HOST_ARCH -ne 'x64' -or $env:VSCMD_ARG_TGT_ARCH -ne 'x64') {
  $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
  $visualStudio = & $vswhere -latest -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
  if ($LASTEXITCODE -ne 0 -or -not $visualStudio) {
    throw 'Visual Studio x64 build tools are required.'
  }
  Import-Module (Join-Path $visualStudio 'Common7/Tools/Microsoft.VisualStudio.DevShell.dll')
  Enter-VsDevShell -VsInstallPath $visualStudio -SkipAutomaticLocation -DevCmdArguments '-arch=x64 -host_arch=x64'
}

& cargo.exe test --locked --target x86_64-pc-windows-msvc -p bridge-platform
if ($LASTEXITCODE -ne 0) { throw 'Windows platform tests failed.' }

& ./scripts/windows/build-development.ps1 -Configuration Release -OutputDirectory 'dist/ci-windows'
if (-not (Test-Path -LiteralPath 'dist/ci-windows.zip')) { throw 'Windows Release build is missing.' }

$resource = 'apps/bridge-manager/src-tauri/resources'
New-Item -ItemType Directory -Force -Path $resource | Out-Null
Copy-Item -LiteralPath 'packages/bridge-inject/dist/bridge-inject.js' -Destination $resource -Force
$bridgeUpdaterConfig = $null
Push-Location apps/bridge-manager
try {
  # Bundle the already compiled binary. The resource map places the injection next to it.
  $bridgeBundleConfig = if ($bridgePublicRelease) { 'src-tauri/tauri.public-windows.conf.json' } else { 'src-tauri/tauri.ci-windows.conf.json' }
  $bridgeBundleArgs = @('bundle', '--ci', '--target', 'x86_64-pc-windows-msvc', '--bundles', 'nsis', '--config', $bridgeBundleConfig)
  if ($bridgePublicRelease) {
    $bridgeUpdaterConfig = Join-Path $env:TEMP "bridge-updater-$PID.json"
    @{ plugins = @{ updater = @{ pubkey = $env:BRIDGE_UPDATE_PUBLIC_KEY } } } |
      ConvertTo-Json -Depth 4 -Compress |
      Set-Content -LiteralPath $bridgeUpdaterConfig -Encoding utf8NoBOM
    $bridgeBundleArgs += @('--config', $bridgeUpdaterConfig)
  }
  & ../../node_modules/.bin/tauri.cmd @bridgeBundleArgs
  if ($LASTEXITCODE -ne 0) { throw 'Windows NSIS packaging failed.' }
} finally {
  if ($bridgeUpdaterConfig) { Remove-Item -LiteralPath $bridgeUpdaterConfig -ErrorAction SilentlyContinue }
  Pop-Location
}

$installers = @(Get-ChildItem -File "$env:CARGO_TARGET_DIR/x86_64-pc-windows-msvc/release/bundle/nsis" -Filter '*.exe')
if ($installers.Count -ne 1 -or $installers[0].Length -eq 0) {
  throw 'Expected exactly one nonempty Windows installer.'
}
New-Item -ItemType Directory -Force -Path 'release-files' | Out-Null
if ($bridgePublicRelease) {
  $bridgeSignature = "$($installers[0].FullName).sig"
  if (-not (Test-Path -LiteralPath $bridgeSignature)) { throw 'Public Windows updater signature is missing.' }

  if ($bridgeWindowsCertificate) {
    $certificatePath = Join-Path $env:TEMP "shtabium-bridge-$PID.pfx"
    try {
    [IO.File]::WriteAllBytes($certificatePath, [Convert]::FromBase64String($env:WINDOWS_SIGNING_CERTIFICATE_BASE64))
    $signTool = Get-ChildItem -Path (Join-Path ${env:ProgramFiles(x86)} 'Windows Kits/10/bin') -Filter signtool.exe -Recurse -ErrorAction SilentlyContinue |
      Where-Object { $_.FullName -match '/x64/' -or $_.FullName -match '\\x64\\' } |
      Sort-Object FullName -Descending |
      Select-Object -First 1
    if (-not $signTool) { throw 'Windows SDK signtool.exe was not found.' }
    $timestampUrl = if ([string]::IsNullOrWhiteSpace($env:WINDOWS_SIGNING_TIMESTAMP_URL)) { 'http://timestamp.digicert.com' } else { $env:WINDOWS_SIGNING_TIMESTAMP_URL }
    & $signTool.FullName sign /fd SHA256 /f $certificatePath /p $env:WINDOWS_SIGNING_CERTIFICATE_PASSWORD /tr $timestampUrl /td SHA256 $installers[0].FullName
    if ($LASTEXITCODE -ne 0) { throw 'Authenticode signing failed.' }
    & $signTool.FullName verify /pa /all $installers[0].FullName
    if ($LASTEXITCODE -ne 0) { throw 'Authenticode verification failed.' }

    # Authenticode changes the installer bytes, so regenerate the Tauri updater signature.
    Remove-Item -LiteralPath $bridgeSignature -Force -ErrorAction SilentlyContinue
    $version = node -p "require('./package.json').version"
    & ./node_modules/.bin/tauri.cmd signer sign --app-version $version $installers[0].FullName
    if ($LASTEXITCODE -ne 0) { throw 'Tauri updater signature regeneration failed.' }
    } finally {
      Remove-Item -LiteralPath $certificatePath -Force -ErrorAction SilentlyContinue
    }
  }
  if (-not (Test-Path -LiteralPath $bridgeSignature)) { throw 'Windows updater signature is missing.' }
  Copy-Item -LiteralPath $bridgeSignature -Destination 'release-files/Shtabium-Bridge-windows-x64-setup.exe.sig' -Force
}
Copy-Item -LiteralPath $installers[0].FullName -Destination 'release-files/Shtabium-Bridge-windows-x64-setup.exe' -Force
