#requires -Version 5.1
# One-command install or upgrade of Weasel Rust for the signed-in user. Run from a NORMAL (non-administrator) PowerShell:
#   powershell -NoProfile -ExecutionPolicy Bypass -File .\installer\Install-WeaselRust.ps1 -PackageRoot <package>
# Build the package first: coexistence\Build-NativeRust.ps1, then coexistence\New-RustPackage.ps1.
#
# 1. Machine step: copies the package to Program Files\WeaselRustLab and registers the TIP (one UAC prompt). When it is
#    already installed, the installed files are compared with the package: identical files need no elevation,
#    different ones are replaced by update-rust-machine.ps1 (with rollback).
# 2. Data step: stages the user's Rime data under %LOCALAPPDATA%\WeaselRustLab (from Weasel Lab, or -SharedSource).
#    When it already exists, files are only added where missing; nothing the user has is overwritten.
# 3. User step: adds the keyboard to the current user's list without changing the default, starts the server at
#    sign-in and now. Running it again repairs a missing keyboard, startup entry or server.
# Nothing is removed: the existing input method stays available as a fallback.
# -Step runs one of the three (the Setup.exe progress bar does that); -ModelSource is a directory holding
# weasel-tw.gram, grammar.yaml and its notice, added to the shared data when absent.
param(
  [Parameter(Mandatory)][string]$PackageRoot,
  [string]$SharedSource,
  [string]$UserSource,
  [string]$ModelSource,
  [ValidateSet('All', 'Machine', 'Data', 'User')][string]$Step = 'All',
  [switch]$NoStartup
)
$ErrorActionPreference = 'Stop'
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
if ([Security.Principal.WindowsPrincipal]::new($identity).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
  throw 'Run this as a normal (non-administrator) user; the machine step asks for elevation itself.'
}
$package = (Resolve-Path -LiteralPath $PackageRoot).Path
$dest = Join-Path ${env:ProgramW6432} 'WeaselRustLab'
$runtime = Join-Path $env:LOCALAPPDATA 'WeaselRustLab\runtime'
$ps = Join-Path $env:windir 'System32\WindowsPowerShell\v1.0\powershell.exe'

function Invoke-Elevated([string]$script, [string[]]$arguments, [string]$log) {
  $process = Start-Process -FilePath $ps -Verb RunAs -Wait -PassThru -ArgumentList (@(
    '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$(Join-Path $PSScriptRoot $script)`"") + $arguments)
  if ($process.ExitCode -ne 0) { throw "Machine step failed (exit $($process.ExitCode)); see $(Join-Path $package $log)." }
}
# Copies only what the destination lacks (robocopy /XC /XN /XO skips files that exist, whatever their content).
function Add-MissingFiles([string]$from, [string]$to) {
  & (Join-Path $env:windir 'System32\robocopy.exe') $from $to /E /XJ /XC /XN /XO /COPY:DAT /DCOPY:DAT /R:0 /W:0 /NFL /NDL /NJH /NJS /NP
  if ($LASTEXITCODE -ge 8) { throw "Robocopy failed ($LASTEXITCODE): $from" }
}

if ($Step -in 'All', 'Machine') {
  if (!(Test-Path -LiteralPath $dest)) {
    Write-Output 'Machine step: approve the UAC prompt.'
    Invoke-Elevated 'install-rust-machine.ps1' @('-PackageRoot', "`"$package`"") 'machine-install.log'
  } else {
    # The installed files themselves are the previous manifest, the same as auto-update.ps1 builds it.
    $next = Get-Content -LiteralPath (Join-Path $package 'install-manifest.json') -Raw | ConvertFrom-Json
    $previous = @(foreach ($entry in $next) {
      [pscustomobject]@{ Path = $entry.Path; Hash = (Get-FileHash -LiteralPath (Join-Path $dest $entry.Path) -ErrorAction SilentlyContinue).Hash }
    })
    if (@($next | Where-Object { $name = $_.Path; $_.Hash -ne ($previous | Where-Object Path -eq $name).Hash }).Count) {
      Write-Output 'Machine step: the installed files differ from this package; approve the UAC prompt.'
      $previousPath = Join-Path $package 'installed-manifest.json'
      $previous | ConvertTo-Json | Set-Content -LiteralPath $previousPath -Encoding UTF8
      Invoke-Elevated 'update-rust-machine.ps1' @('-PackageRoot', "`"$package`"", '-PreviousManifest', "`"$previousPath`"") 'machine-update.log'
    } else {
      Write-Output "Machine step skipped: $dest already matches this package."
    }
  }
}

if ($Step -in 'All', 'Data') {
  if (Test-Path -LiteralPath (Join-Path $runtime '.weasel-rust-owner')) {
    Write-Output "Data step: $runtime exists; adding only the files it lacks."
    if ($SharedSource) { Add-MissingFiles $SharedSource (Join-Path $runtime 'shared') }
    if ($UserSource) { Add-MissingFiles $UserSource (Join-Path $runtime 'user') }
  } else {
    $stage = @{}
    if ($SharedSource) { $stage.SharedSource = $SharedSource }
    if ($UserSource) { $stage.UserSource = $UserSource }
    & (Join-Path $PSScriptRoot 'stage-rust-user-data.ps1') @stage
  }
  if ($ModelSource) { Add-MissingFiles $ModelSource (Join-Path $runtime 'shared') }
}

if ($Step -in 'All', 'User') {
  # A server that update-rust-machine.ps1 just replaced still runs from its rollback copy; restart it on the new files.
  $server = Join-Path $dest 'weasel-native-server.exe'
  $session = [Diagnostics.Process]::GetCurrentProcess().SessionId
  if (@(Get-Process weasel-native-server -ErrorAction SilentlyContinue |
      Where-Object { $_.SessionId -eq $session -and $_.Path -ine $server }).Count) {
    $restart = Start-Process -FilePath $server -ArgumentList '--restart' -WindowStyle Hidden -Wait -PassThru
    if ($restart.ExitCode -ne 0) { throw "Restarting the Rust server failed (exit $($restart.ExitCode))." }
  }
  & (Join-Path $PSScriptRoot 'enable-rust-user.ps1') -Action Enable
  if (!$NoStartup) { & (Join-Path $PSScriptRoot 'enable-rust-user.ps1') -Action Persist }
  Write-Output 'Done. Press Win+Space and choose the Weasel Rust keyboard. To remove it: enable-rust-user.ps1 -Action Undo.'
}
