param([string]$Release, [string]$RimeDll, [string]$Output)
$ErrorActionPreference = 'Stop'
$options = @(
  if ($Release) { '--release', $Release }
  if ($RimeDll) { '--rime-dll', $RimeDll }
  if ($Output) { '--output', $Output }
)
& py.exe -3 (Join-Path $PSScriptRoot 'new_rust_package.py') @options
exit $LASTEXITCODE
