# ============================================================================
# OffiX - register / unregister the WPS JS add-in on Windows.
#
#   powershell -ExecutionPolicy Bypass -File scripts\register-wps.ps1 -Port 25682
#   powershell -ExecutionPolicy Bypass -File scripts\register-wps.ps1 -Unregister
#
# Writes only per-user locations (no admin required):
#   %APPDATA%\kingsoft\wps\jsaddons\publish.xml
#   %LOCALAPPDATA%\Kingsoft\WPS Office\jsaddons\publish.xml
#   %USERPROFILE%\.kingsoft\wps\jsaddons\publish.xml
# ============================================================================
param(
  [int]$Port = 0,
  [switch]$Unregister,
  [string]$Name = "offix",
  [string]$EtName = "offix-et"
)

$ErrorActionPreference = "Stop"

function Get-JsAddonsDir {
  $candidates = @(
    (Join-Path $env:APPDATA "kingsoft\wps\jsaddons"),
    (Join-Path $env:LOCALAPPDATA "Kingsoft\WPS Office\jsaddons"),
    (Join-Path $env:USERPROFILE ".kingsoft\wps\jsaddons")
  )
  foreach ($dir in $candidates) {
    if (Test-Path $dir) { return $dir }
  }
  return $candidates[0]
}

if (-not $Unregister) {
  if ($Port -lt 1 -or $Port -gt 65535) {
    Write-Error "Port must be 1..65535 (got $Port)"
    exit 1
  }
}

$jsaddons = Get-JsAddonsDir
$publishXml = Join-Path $jsaddons "publish.xml"
New-Item -ItemType Directory -Force -Path $jsaddons | Out-Null

if (-not (Test-Path $publishXml)) {
  @'
<?xml version="1.0" encoding="UTF-8"?>
<jsplugins>
</jsplugins>
'@ | Set-Content -Path $publishXml -Encoding UTF8
  Write-Host "Created $publishXml"
}

[xml]$doc = Get-Content -Path $publishXml -Raw -Encoding UTF8
if (-not $doc.jsplugins) {
  $root = $doc.CreateElement("jsplugins")
  $doc.AppendChild($root) | Out-Null
}

# Remove existing entries with our names (idempotent re-register).
foreach ($node in @($doc.jsplugins.jspluginonline)) {
  if ($node -and ($node.name -eq $Name -or $node.name -eq $EtName)) {
    $doc.jsplugins.RemoveChild($node) | Out-Null
  }
}

if (-not $Unregister) {
  $url = "http://127.0.0.1:$Port/offix-wps/pages/plugin/"
  foreach ($pluginName in @($Name, $EtName)) {
    $entry = $doc.CreateElement("jspluginonline")
    $entry.SetAttribute("name", $pluginName)
    $entry.SetAttribute("type", "wps")
    $entry.SetAttribute("url", $url)
    $entry.SetAttribute("enable", "enable")
    $entry.SetAttribute("install", "null")
    $doc.jsplugins.AppendChild($entry) | Out-Null
  }
  Write-Host "Registered WPS add-in: $Name -> $url"
} else {
  Write-Host "Removed WPS add-in entries: $Name"
}

$settings = New-Object System.Xml.XmlWriterSettings
$settings.Encoding = New-Object System.Text.UTF8Encoding($false)
$settings.Indent = $true
$writer = [System.Xml.XmlWriter]::Create($publishXml, $settings)
$doc.Save($writer)
$writer.Close()

Write-Host "publish.xml: $publishXml"