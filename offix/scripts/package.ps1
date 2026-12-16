# ============================================================================
# OffiX - package the current build for Windows.
#
#   powershell -ExecutionPolicy Bypass -File scripts\package.ps1
#
# Produces dist\OffiX-<version>-windows-<arch>.zip containing:
#   install.ps1, uninstall.ps1, VERSION, README.md, bin\offix-agent.exe,
#   addins\, skills\, docs\, scripts\register-wps.ps1
# ============================================================================
param(
  [string]$Version = "",
  [string]$Dist = "dist"
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
  if (-not $Version) {
    $line = (Get-Content VERSION | Where-Object { $_ -match '^version=' } | Select-Object -First 1)
    if ($line) { $Version = ($line -replace '^version=', '').Trim() }
  }
  if (-not $Version) { $Version = "0.1.0" }

  $arch = switch ($env:PROCESSOR_ARCHITECTURE) {
    "ARM64" { "arm64" }
    default { "x64" }
  }

  # README lives at the repository root (one level above the project dir).
  $readme = Join-Path $root "README.md"
  if (-not (Test-Path $readme)) {
    $readme = Join-Path (Split-Path -Parent $root) "README.md"
  }
  if (-not (Test-Path $readme)) {
    throw "README.md not found"
  }

  $bin = "target\release\offix-agent.exe"
  if (-not (Test-Path $bin)) {
    $candidate = Get-ChildItem -Path "bin" -Filter "offix-agent*.exe" -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($candidate) { $bin = $candidate.FullName }
  }
  if (-not (Test-Path $bin)) {
    throw "offix-agent.exe not found; run 'cargo build --release' first"
  }

  $name = "OffiX-$Version-windows-$arch"
  $stage = Join-Path $Dist $name
  if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
  New-Item -ItemType Directory -Force -Path (Join-Path $stage "bin") | Out-Null
  New-Item -ItemType Directory -Force -Path (Join-Path $stage "scripts") | Out-Null
  New-Item -ItemType Directory -Force -Path (Join-Path $stage "skills") | Out-Null

  Copy-Item $bin (Join-Path $stage "bin\offix-agent.exe")
  Copy-Item install.ps1, uninstall.ps1, VERSION $stage
  Copy-Item $readme (Join-Path $stage "README.md")
  $license = Join-Path $root "LICENSE"
  if (-not (Test-Path $license)) {
    $license = Join-Path (Split-Path -Parent $root) "LICENSE"
  }
  if (Test-Path $license) {
    Copy-Item $license (Join-Path $stage "LICENSE")
  }
  Copy-Item -Recurse addins (Join-Path $stage "addins")
  Copy-Item -Recurse docs (Join-Path $stage "docs")
  Copy-Item -Recurse (Join-Path "skills" "*") (Join-Path $stage "skills")
  Copy-Item scripts\register-wps.ps1 (Join-Path $stage "scripts")
  Copy-Item scripts\install.ps1 (Join-Path $stage "scripts")
  Copy-Item scripts\uninstall.ps1 (Join-Path $stage "scripts")

  $zip = Join-Path $Dist "$name.zip"
  if (Test-Path $zip) { Remove-Item -Force $zip }
  Compress-Archive -Path $stage -DestinationPath $zip
  Write-Output $zip
} finally {
  Pop-Location
}