#requires -Version 5.1
# Removes Weasel Rust from this PC. The settings window's maintenance page runs it from Program Files\WeaselRustLab, which is why
# this file is ASCII only: the Chinese texts live in the settings window, which reads the exit code. Run it from a NORMAL
# PowerShell of the signed-in user:
#   powershell -NoProfile -ExecutionPolicy Bypass -File uninstall-weasel-rust.ps1
# 1. User step: startup entry, sign-in task and keyboard entry (enable-rust-user.ps1 -Action Undo), stops the server.
# 2. Machine step (-Machine, one UAC prompt): auto-update tasks, TIP registration, Program Files folder.
# Everything under %LOCALAPPDATA%\WeaselRustLab is kept: dictionaries, settings, logs (this script's log goes there)
# and the auto-update clone, which an elevated recursive delete must not follow out of a user-writable folder.
# Exit code: 0 removed, 3010 removed but a restart finishes deleting files that programs still have loaded,
# 1223 the permission prompt was declined, else failed.
param([switch]$Machine)
$ErrorActionPreference = 'Stop'
$program = Join-Path ${env:ProgramW6432} 'WeaselRustLab'
$userRoot = Join-Path $env:LOCALAPPDATA 'WeaselRustLab'
$logs = Join-Path $userRoot 'logs'
$log = Join-Path $logs 'uninstall.log'
$ps = Join-Path $env:windir 'System32\WindowsPowerShell\v1.0\powershell.exe'
function Write-Log([string]$message) {
  Add-Content -LiteralPath $log -Value "$(Get-Date -Format 'yyyy-MM-dd HH:mm:ss') $message" -Encoding UTF8
}
New-Item -ItemType Directory -Path $logs -Force | Out-Null

try {
  if (!$Machine) {
    Write-Log 'user step'
    # Undo removes the startup entry, the sign-in task and the keyboard entry. Its closing check compares the language
    # list with the one recorded at the first install and throws when the user changed languages since, or when the
    # receipt is gone; by then the keyboard is removed. unregister-vm below refuses while the keyboard is still enabled.
    try { & (Join-Path $PSScriptRoot 'enable-rust-user.ps1') -Action Undo | ForEach-Object { Write-Log $_ } }
    catch { Write-Log "Undo: $($_.Exception.Message)" }
    Start-Process -FilePath (Join-Path $program 'weasel-native-server.exe') -ArgumentList '--exit' -WindowStyle Hidden -Wait
    try {
      $elevated = Start-Process -FilePath $ps -Verb RunAs -Wait -PassThru -WindowStyle Hidden -ArgumentList @(
        '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$PSCommandPath`"", '-Machine')
    } catch {
      Write-Log "elevation: $($_.Exception.Message)"
      exit 1223 # ERROR_CANCELLED: the permission prompt was declined; running this again finishes the removal
    }
    Write-Log "machine step exit $($elevated.ExitCode)"
    # The receipt describes the list before the first install; a later install records a fresh one.
    if ($elevated.ExitCode -in 0, 3010) { Remove-Item -LiteralPath (Join-Path $userRoot 'user-input-before.json') -ErrorAction SilentlyContinue }
    exit $elevated.ExitCode
  }

  Write-Log 'machine step'
  if (![Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(
        [Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'The machine step requires Administrator.' }
  foreach ($name in 'WeaselRustAutoUpdate', 'WeaselRustRestart') {
    Unregister-ScheduledTask -TaskName $name -Confirm:$false -ErrorAction SilentlyContinue
  }
  # A first attempt that stopped after unregistering must not block the retry.
  if (Test-Path -LiteralPath 'HKLM:\SOFTWARE\Classes\CLSID\{60D6A742-DE98-458D-979A-DCEFF2207B8D}') {
    $unregister = cmd.exe /c ("`"" + (Join-Path $program 'weasel-native-register.exe') + "`" unregister-vm 2>&1")
    Write-Log ($unregister | Out-String)
    if ($LASTEXITCODE -ne 0) { throw "unregister-vm returned exit $LASTEXITCODE." }
  }

  # Programs that loaded the TIP DLL, and the settings window itself, keep their files from being deleted but not from
  # being renamed. Those move to a sibling folder, so Program Files\WeaselRustLab is gone and a reinstall starts clean,
  # and Windows deletes the moved files at the next restart.
  $leftover = "$program.delete-$(Get-Date -Format 'yyyyMMddHHmmss')"
  $moved = [System.Collections.Generic.List[string]]::new()
  foreach ($file in @(Get-ChildItem -LiteralPath $program -Recurse -File -Force)) {
    try { Remove-Item -LiteralPath $file.FullName -Force }
    catch {
      New-Item -ItemType Directory -Path $leftover -Force | Out-Null
      $aside = Join-Path $leftover "$($moved.Count)-$($file.Name)"
      Move-Item -LiteralPath $file.FullName -Destination $aside
      $moved.Add($aside)
      Write-Log "in use, deletes at restart: $($file.FullName)"
    }
  }
  Remove-Item -LiteralPath $program -Recurse -Force
  if ($moved.Count -eq 0) { Write-Log 'removed'; exit 0 }
  Add-Type -Namespace WeaselRustLab -Name Restart -MemberDefinition @'
[DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
public static extern bool MoveFileEx(string from, string to, int flags);
'@
  # Pending deletions run in order: the files first, the folder once it is empty.
  foreach ($path in @($moved) + $leftover) {
    if (![WeaselRustLab.Restart]::MoveFileEx($path, $null, 4)) {
      throw "Could not schedule deleting $path at restart (error $([Runtime.InteropServices.Marshal]::GetLastWin32Error()))."
    }
  }
  Write-Log "removed; $($moved.Count) files delete at restart"
  exit 3010
} catch {
  Write-Log "failed: $($_ | Out-String)"
  exit 1
}
