# ============================================================================
# OffiX - Windows uninstaller
#
#   powershell -ExecutionPolicy Bypass -File uninstall.ps1 -StopOnly   # stop only
#   powershell -ExecutionPolicy Bypass -File uninstall.ps1             # stop + remove program
#   ... -PurgeData                                                     # also delete user data
# ============================================================================
param(
  [switch]$StopOnly,
  [switch]$PurgeData,
  [string]$Prefix = (Join-Path $env:LOCALAPPDATA "OffiX"),
  [string]$Root = (Join-Path $env:USERPROFILE ".offix\local")
)

$ErrorActionPreference = "Stop"

$pidFile = Join-Path $Root "gateway\agent.pid"
if (Test-Path $pidFile) {
  $agentPid = (Get-Content $pidFile -Raw).Trim()
  if ($agentPid) {
    $proc = Get-Process -Id $agentPid -ErrorAction SilentlyContinue
    if ($proc) {
      Stop-Process -Id $agentPid -Force -ErrorAction SilentlyContinue
      Write-Host "Stopped agent (pid $agentPid)"
    }
  }
  Remove-Item -Force $pidFile -ErrorAction SilentlyContinue
}
Get-Process -Name "offix-agent" -ErrorAction SilentlyContinue |
  Where-Object { $_.Path -and $_.Path.StartsWith($Prefix) } |
  Stop-Process -Force -ErrorAction SilentlyContinue

if ($StopOnly) {
  Write-Host "Stopped. Data kept at $Root"
  exit 0
}

$register = Join-Path $PSScriptRoot "register-wps.ps1"
if (Test-Path $register) {
  & $register -Unregister
}

if (Test-Path $Prefix) {
  Remove-Item -Recurse -Force $Prefix
  Write-Host "Removed $Prefix"
}

if ($PurgeData) {
  if (Test-Path $Root) {
    Remove-Item -Recurse -Force $Root
    Write-Host "Removed $Root"
  }
} else {
  Write-Host "User data kept at $Root (pass -PurgeData to delete)"
}

Write-Host "Uninstalled OffiX."