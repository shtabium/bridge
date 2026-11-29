[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
$bridgeManager = Join-Path $PSScriptRoot 'Shtabium Bridge.exe'
$bridgeInjection = Join-Path $PSScriptRoot 'bridge-inject.js'
foreach ($bridgeAsset in @($bridgeManager, $bridgeInjection)) {
  if (-not (Test-Path -LiteralPath $bridgeAsset -PathType Leaf)) { throw "Missing development asset: $bridgeAsset" }
}
Start-Process -FilePath $bridgeManager -WorkingDirectory $PSScriptRoot
Write-Host 'Bridge is starting Codex and connecting its UI automatically. Use the Windows tray for quick actions.'
