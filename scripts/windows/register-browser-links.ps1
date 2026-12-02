param([switch]$Remove)
$ErrorActionPreference = 'Stop'
$bridgeExecutable = Join-Path $PSScriptRoot 'Shtabium Bridge.exe'
$bridgeKey = 'HKCU:\Software\Classes\shtabium'
$bridgeOpen = Join-Path $bridgeKey 'shell\open\command'
$bridgeHandler = '"{0}" --shtabium-link "%1"' -f $bridgeExecutable
$current = if (Test-Path -LiteralPath $bridgeOpen) { (Get-Item -LiteralPath $bridgeOpen).GetValue('') }
if ($Remove) {
  if ($current -eq $bridgeHandler) {
    Remove-Item -LiteralPath $bridgeKey -Recurse
    Write-Host 'Removed browser links for this Bridge copy.'
  }
} else {
  if (-not (Test-Path -LiteralPath $bridgeExecutable -PathType Leaf)) { throw 'Extract the full Bridge ZIP first.' }
  if ($current -and $current -ne $bridgeHandler) { throw 'A different app or Bridge copy owns this protocol. Remove that registration first.' }
  New-Item -Path $bridgeKey -Force | Out-Null
  Set-Item -LiteralPath $bridgeKey -Value 'URL:Shtabium Bridge'
  New-ItemProperty -LiteralPath $bridgeKey -Name 'URL Protocol' -Value '' -Force | Out-Null
  # Create the hierarchy on a fresh Windows user profile.
  foreach ($bridgeSubkey in @('shell', 'shell\open', 'shell\open\command')) {
    New-Item -Path (Join-Path $bridgeKey $bridgeSubkey) -Force | Out-Null
  }
  Set-Item -LiteralPath $bridgeOpen -Value $bridgeHandler
  Write-Host 'Registered browser links for this Bridge copy.'
}
