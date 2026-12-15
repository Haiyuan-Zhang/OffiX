# OffiX - Windows uninstall entry (package root).
#   powershell -ExecutionPolicy Bypass -File uninstall.ps1 [-StopOnly] [-PurgeData]
$dir = Split-Path -Parent $MyInvocation.MyCommand.Path
& (Join-Path $dir "scripts\uninstall.ps1") @args
exit $LASTEXITCODE