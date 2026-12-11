#requires -Version 5.1
# Weasel Rust Lab installer for a computer that has no Weasel Lab. Run it from the extracted release in a
# NORMAL (non-administrator) PowerShell window; one UAC prompt installs the machine part:
#   powershell -NoProfile -ExecutionPolicy Bypass -File .\Install.ps1
# ASCII only: Windows PowerShell 5.1 reads a BOM-less file as ANSI.
$ErrorActionPreference = 'Stop'
$program = Join-Path ${env:ProgramW6432} 'WeaselRustLab'
if (Test-Path -LiteralPath $program) {
  throw "Already installed: $program. This installer is for a first install; remove the old one first."
}
Get-ChildItem -LiteralPath $PSScriptRoot -Recurse -File | Unblock-File

& (Join-Path $PSScriptRoot 'installer\Install-WeaselRust.ps1') `
  -PackageRoot (Join-Path $PSScriptRoot 'package') `
  -SharedSource (Join-Path $PSScriptRoot 'shared') `
  -UserSource (Join-Path $PSScriptRoot 'seed\user')

# The shared data ships uncompiled. The running server compiles it, the same as the tray's redeploy.
Write-Output 'Compiling the schemas (about a minute)...'
& (Join-Path $program 'weasel-native-server.exe') --redeploy
if ($LASTEXITCODE -ne 0) { throw "Compiling the schemas failed (exit $LASTEXITCODE); use the tray menu to redeploy." }
Write-Output 'Done. Sign out and back in once, then pick the Weasel Rust keyboard with Win+Space.'
