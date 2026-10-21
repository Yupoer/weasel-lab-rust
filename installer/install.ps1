# Weasel Lab installer for the current user. Run from the extracted package:
#   powershell -ExecutionPolicy Bypass -File .\install.ps1
# One UAC prompt installs the machine part; everything else runs as you.
# Windows PowerShell 5.1, ASCII only.
param([switch]$NoDefault, [switch]$NoStart, [switch]$SkipMachine, [switch]$SkipProfile, [switch]$DryRun)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
$name = 'weasel-lab-0.17.4-lab1'
$installRoot = Join-Path ([Environment]::GetFolderPath('ProgramFiles')) "WeaselLab\$name"
$user = Join-Path $env:APPDATA 'Rime-WeaselLab'
$clsid = '{7EC5F598-3354-4E6E-8FB5-2981D6B1EA65}'
$profile = '{4B15104A-50FE-4180-869A-73A46F958F28}'
$tip = "0404:$clsid$profile"
$marker = '{8089EBCF-BBAD-4B83-B260-6230F9671D2C}'

if ([Security.Principal.WindowsIdentity]::GetCurrent().User.Value -eq 'S-1-5-18') { throw 'Run as the signed-in user, not SYSTEM' }
$elevated = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if ($elevated -and -not $SkipMachine) {
  Write-Warning 'Running elevated: the per-user part will use the elevated account profile. Prefer a normal (non-elevated) window.'
}

# ---- 1. machine part (one UAC prompt)
if (-not $SkipMachine) {
  $args2 = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$root\machine-install.ps1`"", '-PackageRoot', "`"$root`"")
  if ($DryRun) { $args2 += '-DryRun' }
  Write-Host 'Installing program files and registering the input method (approve the UAC prompt)...'
  $p = Start-Process powershell.exe -Verb RunAs -ArgumentList $args2 -Wait -PassThru
  if ($p.ExitCode -ne 0) { throw "Machine install failed (exit $($p.ExitCode)). Log: $env:TEMP\weasel-lab-install.log" }
}
if ($DryRun) { Write-Host 'Dry run finished.'; return }

# Start-Process has dropped arguments for these GUI programs; use CreateProcess.
function Invoke-Exe([string]$exe, [string]$arguments, [switch]$Wait) {
  $psi = New-Object Diagnostics.ProcessStartInfo $exe, $arguments
  $psi.UseShellExecute = $false
  $psi.WorkingDirectory = $installRoot
  $p = [Diagnostics.Process]::Start($psi)
  if ($Wait) { $p.WaitForExit(); return $p.ExitCode }
}

# ---- 2. user data folder (an existing folder and its learning data are kept)
$fresh = $false
if (Test-Path -LiteralPath $user) {
  if (-not (Test-Path -LiteralPath (Join-Path $user '.weasel-lab-owner'))) { throw "Not Weasel Lab user data: $user" }
  Write-Host "Keeping existing user data: $user"
} else {
  New-Item -ItemType Directory -Path $user | Out-Null
  [IO.File]::WriteAllText((Join-Path $user '.weasel-lab-owner'), $marker, (New-Object Text.ASCIIEncoding))
  $fresh = $true
  Write-Host "Created user data folder: $user"
}

# ---- 3. enable the input method for this user
if (-not $SkipProfile) {
  Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; namespace WeaselLab { public static class InstallApi { [DefaultDllImportSearchPaths(DllImportSearchPath.System32)] [DllImport("input.dll", CharSet=CharSet.Unicode, SetLastError=true)] public static extern bool InstallLayoutOrTip(string profile, uint flags); } }'
  if (-not [WeaselLab.InstallApi]::InstallLayoutOrTip($tip, 0)) { throw 'Could not add the input method to this user' }
  Write-Host 'Added to the keyboard list'
  if (-not $NoDefault) {
    Set-WinDefaultInputMethodOverride -InputTip $tip
    Write-Host 'Set as the default input method'
  }
}

# ---- 4. compile the schemas on first run
if ($fresh) {
  Write-Host 'Deploying schemas (about a minute on first run)...'
  $code = Invoke-Exe (Join-Path $installRoot 'WeaselLabDeployer.exe') '/deploy' -Wait
  if ($code -ne 0) { throw "Deployment failed (exit $code)" }
}
if (-not $NoStart) { Invoke-Exe (Join-Path $installRoot 'WeaselLabServer.exe') '' }
Write-Host 'Done. Sign out and back in once, then pick the input method with Win+Space.'
