param([switch]$Force)
$ErrorActionPreference = 'Stop'
$options = @(if ($Force) { '--force' })
& py.exe -3 (Join-Path $PSScriptRoot 'auto_update.py') @options
exit $LASTEXITCODE
