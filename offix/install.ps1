# OffiX - Windows install entry (package root).
#   powershell -ExecutionPolicy Bypass -File install.ps1 [-Port 25682] [-NoStart]
$dir = Split-Path -Parent $MyInvocation.MyCommand.Path
& (Join-Path $dir "scripts\install.ps1") @args
exit $LASTEXITCODE