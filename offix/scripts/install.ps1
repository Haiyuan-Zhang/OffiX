# ============================================================================
# OffiX - Windows installer (per-user, no admin required)
#
#   powershell -ExecutionPolicy Bypass -File install.ps1 [-Port 25682] [-NoStart]
#
# Installs the agent + add-in bundle under %LOCALAPPDATA%\OffiX, creates
# %USERPROFILE%\.offix\local, starts the loopback agent, registers the WPS
# add-in and rewrites the Office manifest port.
# There is no login step and no cloud dependency.
# ============================================================================
param(
  [int]$Port = 0,
  [switch]$NoStart,
  [string]$Prefix = (Join-Path $env:LOCALAPPDATA "OffiX"),
  [string]$Root = (Join-Path $env:USERPROFILE ".offix\local")
)

$ErrorActionPreference = "Stop"
$RepoDir = Split-Path -Parent $PSScriptRoot
if (-not $RepoDir) { $RepoDir = (Get-Location).Path }

function Fail([string]$message) {
  Write-Host "Error: $message" -ForegroundColor Red
  exit 1
}

# ---- resolve binary: release build first, then bundled bin/ -----------------
$candidates = @(
  (Join-Path $RepoDir "target\release\offix-agent.exe"),
  (Join-Path $RepoDir "bin\offix-agent.exe"),
  (Join-Path $RepoDir "bin\offix-agent-windows-x64.exe"),
  (Join-Path $RepoDir "bin\offix-agent-windows-arm64.exe")
)
$binSrc = $null
foreach ($candidate in $candidates) {
  if (Test-Path $candidate) { $binSrc = $candidate; break }
}
if (-not $binSrc) {
  $glob = Get-ChildItem -Path (Join-Path $RepoDir "bin") -Filter "offix-agent*.exe" -ErrorAction SilentlyContinue
  if ($glob) { $binSrc = $glob[0].FullName }
}
if (-not $binSrc) {
  Fail "offix-agent.exe not found. Run 'cargo build --release' or use a package that contains bin\."
}

# ---- layout -----------------------------------------------------------------
$binDir = Join-Path $Prefix "bin"
$addinsDir = Join-Path $Prefix "addins"
New-Item -ItemType Directory -Force -Path $binDir, $addinsDir, $Root, (Join-Path $Root "gateway") | Out-Null
Copy-Item -Force $binSrc (Join-Path $binDir "offix-agent.exe")

if (Test-Path (Join-Path $RepoDir "addins\wps")) {
  $dest = Join-Path $addinsDir "wps"
  if (Test-Path $dest) { Remove-Item -Recurse -Force $dest }
  Copy-Item -Recurse -Force (Join-Path $RepoDir "addins\wps") $dest
}

# seed example skills on first install
$skillRoot = Join-Path $Root "agent\skills"
New-Item -ItemType Directory -Force -Path $skillRoot | Out-Null
$seedSkills = Join-Path $RepoDir "skills"
if ((Test-Path $seedSkills) -and -not (Get-ChildItem -Path $skillRoot -Force -ErrorAction SilentlyContinue)) {
  Copy-Item -Recurse -Force (Join-Path $seedSkills "*") $skillRoot
}

# ---- gateway.yaml (never overwrite) ----------------------------------------
$gatewayYaml = Join-Path $Root "gateway\gateway.yaml"
if (-not (Test-Path $gatewayYaml)) {
  @'
# OffiX local agent (login-free build)
http:
  bind: "127.0.0.1"
  bodyLimitBytes: 8388608
logging:
  level: info
  retentionDays: 14
  maxSizeMB: 50
  stderr: false
agentLoop:
  maxIterations: 40
privacy:
  localOnly: false
permissions:
  mode: bypassPermissions
'@ | Set-Content -Path $gatewayYaml -Encoding UTF8
  Write-Host "Wrote default gateway.yaml"
}

if ($Port -gt 0) {
  Set-Content -Path (Join-Path $Root "gateway\offix-http-port.dat") -Value "$Port" -Encoding ASCII
}

if ($NoStart) {
  Write-Host "Skipped start (-NoStart). Manual start:"
  Write-Host "  `"$binDir\offix-agent.exe`" --root `"$Root`""
  exit 0
}

# ---- start agent ------------------------------------------------------------
$pidFile = Join-Path $Root "gateway\agent.pid"
$portFile = Join-Path $Root "gateway\gateway.port"
if (Test-Path $pidFile) {
  $oldPid = (Get-Content $pidFile -Raw).Trim()
  if ($oldPid -and (Get-Process -Id $oldPid -ErrorAction SilentlyContinue)) {
    Write-Host "Agent already running (pid $oldPid)"
  }
}
if (-not (Test-Path $pidFile) -or -not (Get-Process -Id (Get-Content $pidFile -Raw).Trim() -ErrorAction SilentlyContinue)) {
  $args = @("--root", "`"$Root`"", "--web-root", "`"$addinsDir\wps`"")
  $proc = Start-Process -FilePath (Join-Path $binDir "offix-agent.exe") -ArgumentList $args -WindowStyle Hidden -PassThru
  Set-Content -Path $pidFile -Value $proc.Id -Encoding ASCII
  $resolved = $false
  for ($i = 0; $i -lt 40; $i++) {
    Start-Sleep -Milliseconds 250
    if ((Test-Path $portFile) -and ((Get-Item $portFile).Length -gt 0)) { $resolved = $true; break }
  }
  if (-not $resolved) { Fail "Agent did not start; see $Root\gateway\agent.stdout.log" }
  Write-Host "Agent started, port $((Get-Content $portFile -Raw).Trim())"
}

$activePort = (Get-Content $portFile -Raw).Trim()

# ---- register WPS add-in ---------------------------------------------------
& (Join-Path $PSScriptRoot "register-wps.ps1") -Port ([int]$activePort)

# ---- rewrite Office manifest port -----------------------------------------
$manifest = Join-Path $addinsDir "wps\office\manifest.xml"
if (Test-Path $manifest) {
  $text = Get-Content $manifest -Raw -Encoding UTF8
  $text = [regex]::Replace($text, "127\.0\.0\.1:\d+", "127.0.0.1:$activePort")
  Set-Content -Path $manifest -Value $text -Encoding UTF8
  Write-Host "Office manifest points at port $activePort"
}

Write-Host ""
Write-Host "Installed OffiX."
Write-Host "  data dir : $Root\agent"
Write-Host "  port     : $activePort"
Write-Host "  add-in   : http://127.0.0.1:$activePort/offix-wps/pages/sidebar/index.html"
Write-Host "  WPS      : ribbon tab 'OffiX' -> right pane"
Write-Host "  Office   : sideload $manifest"
Write-Host "  stop     : powershell -File scripts\uninstall.ps1 -StopOnly"