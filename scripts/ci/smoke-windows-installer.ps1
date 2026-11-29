$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$installer = Join-Path $root 'release-files/Shtabium-Bridge-windows-x64-setup.exe'
$registry = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Shtabium Bridge'
$protocol = 'HKCU:\Software\Classes\shtabium\shell\open\command'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Shtabium\Shtabium Bridge.lnk'
if (Test-Path -LiteralPath $registry) { throw 'Installer smoke needs a clean Windows runner.' }

$result = Start-Process -FilePath $installer -ArgumentList '/S' -Wait -PassThru
if ($result.ExitCode -ne 0) { throw "Silent install failed with exit code $($result.ExitCode)." }
$entry = Get-ItemProperty -LiteralPath $registry
$uninstaller = $entry.UninstallString.Trim('"')
$installDir = Split-Path -Parent $uninstaller
$binary = Join-Path $installDir 'bridge-manager.exe'
$asset = Join-Path $installDir 'bridge-inject.js'

try {
  $version = node -p "require('./package.json').version"
  if ($entry.DisplayName -ne 'Shtabium Bridge' -or $entry.DisplayVersion -ne $version) {
    throw 'Installed apps registration does not match the release.'
  }
  foreach ($path in @($binary, $asset, $shortcut)) {
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { throw "Installed file missing: $path" }
  }
  $expectedAsset = Join-Path $root 'packages/bridge-inject/dist/bridge-inject.js'
  if ((Get-FileHash -LiteralPath $expectedAsset).Hash -ne (Get-FileHash -LiteralPath $asset).Hash) {
    throw 'Installed Codex injection differs from the built asset.'
  }
  if ((Get-Item -LiteralPath $protocol).GetValue('') -ne ('"{0}" --shtabium-link "%1"' -f $binary)) {
    throw 'Browser callback protocol does not point to the installed app.'
  }
} finally {
  $result = Start-Process -FilePath $uninstaller -ArgumentList '/S' -Wait -PassThru
  if ($result.ExitCode -ne 0) { throw "Silent uninstall failed with exit code $($result.ExitCode)." }
}
foreach ($path in @($registry, $protocol, $binary, $asset, $shortcut)) {
  if (Test-Path -LiteralPath $path) { throw "Uninstall left behind $path." }
}
