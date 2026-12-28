param(
  [Parameter(Mandatory)][string]$PackageRoot,
  [Parameter(Mandatory)][string]$PreviousManifest
)
$ErrorActionPreference = 'Stop'
& py.exe -3 (Join-Path $PSScriptRoot 'update_rust_machine.py') --package-root $PackageRoot --previous-manifest $PreviousManifest
exit $LASTEXITCODE
