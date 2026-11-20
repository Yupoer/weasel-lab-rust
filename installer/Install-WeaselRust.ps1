#requires -Version 5.1
# One-command install of Weasel Rust for the signed-in user. Run from a NORMAL (non-administrator) PowerShell:
#   powershell -NoProfile -ExecutionPolicy Bypass -File .\installer\Install-WeaselRust.ps1 -PackageRoot <package>
# Build the package first: coexistence\Build-NativeRust.ps1, then coexistence\New-RustPackage.ps1.
#
# 1. Machine step (one UAC prompt): copies the package to Program Files\WeaselRustLab and registers the TIP.
# 2. Stages the user's Rime data under %LOCALAPPDATA%\WeaselRustLab (from Weasel Lab, or -SharedSource).
# 3. Adds the keyboard to the current user's list without changing the default, and starts the server at sign-in.
# Nothing is removed: the existing input method stays available as a fallback.
param(
  [Parameter(Mandatory)][string]$PackageRoot,
  [string]$SharedSource,
  [string]$UserSource,
  [switch]$NoStartup
)
$ErrorActionPreference = 'Stop'
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
if ([Security.Principal.WindowsPrincipal]::new($identity).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
  throw 'Run this from a normal (non-administrator) PowerShell window; the machine step asks for elevation itself.'
}
$package = (Resolve-Path -LiteralPath $PackageRoot).Path
$dest = Join-Path ${env:ProgramW6432} 'WeaselRustLab'
$runtime = Join-Path $env:LOCALAPPDATA 'WeaselRustLab\runtime'
$ps = Join-Path $env:windir 'System32\WindowsPowerShell\v1.0\powershell.exe'

if (Test-Path -LiteralPath $dest) {
  Write-Output "Machine step skipped: $dest already exists (use update-rust-machine.ps1 to upgrade)."
} else {
  Write-Output 'Machine step: approve the UAC prompt.'
  $machine = Join-Path $PSScriptRoot 'install-rust-machine.ps1'
  $process = Start-Process -FilePath $ps -Verb RunAs -Wait -PassThru -ArgumentList @(
    '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$machine`"", '-PackageRoot', "`"$package`"")
  if ($process.ExitCode -ne 0 -or !(Test-Path -LiteralPath (Join-Path $dest 'weasel-native-server.exe'))) {
    throw "Machine step failed (exit $($process.ExitCode)); see $(Join-Path $package 'machine-install.log')."
  }
}

if (Test-Path -LiteralPath (Join-Path $runtime '.weasel-rust-owner')) {
  Write-Output "Data step skipped: $runtime already exists."
} else {
  $stage = @{}
  if ($SharedSource) { $stage.SharedSource = $SharedSource }
  if ($UserSource) { $stage.UserSource = $UserSource }
  & (Join-Path $PSScriptRoot 'stage-rust-user-data.ps1') @stage
}

& (Join-Path $PSScriptRoot 'enable-rust-user.ps1') -Action Enable
if (!$NoStartup) { & (Join-Path $PSScriptRoot 'enable-rust-user.ps1') -Action Persist }
Write-Output 'Done. Press Win+Space and choose the Weasel Rust keyboard. To remove it: enable-rust-user.ps1 -Action Undo.'
