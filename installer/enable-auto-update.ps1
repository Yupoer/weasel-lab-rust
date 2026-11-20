#requires -Version 5.1
# One-time setup for unattended Weasel Rust updates. Run in an ADMINISTRATOR PowerShell of the signed-in user:
#   powershell -NoProfile -ExecutionPolicy Bypass -File installer\enable-auto-update.ps1 [-Repository <url>] [-Branch <name>]
# Creates an update clone that only administrators can change, then registers two tasks:
#   WeaselRustAutoUpdate  at sign-in (+1 min), highest privileges: fetch, build, install (auto-update.ps1)
#   WeaselRustRestart     on demand, normal privileges: restarts the server after an install
# Remove with -Remove (the clone, packages and logs are kept).
param([string]$Repository, [string]$Branch, [switch]$Remove)
$ErrorActionPreference = 'Stop'
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
if (![Security.Principal.WindowsPrincipal]::new($identity).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
  throw 'Run this in an administrator PowerShell window.'
}
if ([Diagnostics.Process]::GetCurrentProcess().SessionId -eq 0) { throw 'Run this from the signed-in user''s desktop.' }
$user = $identity.Name
$tasks = 'WeaselRustAutoUpdate', 'WeaselRustRestart'
if ($Remove) {
  foreach ($name in $tasks) { Unregister-ScheduledTask -TaskName $name -Confirm:$false -ErrorAction SilentlyContinue }
  'Auto-update tasks removed.'
  return
}
$program = Join-Path ${env:ProgramW6432} 'WeaselRustLab'
if (!(Test-Path -LiteralPath (Join-Path $program 'weasel-native-server.exe'))) { throw "Weasel Rust is not installed at $program." }
$checkout = Split-Path -Parent $PSScriptRoot
if (!$Repository) { $Repository = git -C $checkout remote get-url origin 2>$null }
if (!$Branch) { $Branch = git -C $checkout rev-parse --abbrev-ref HEAD 2>$null }
if (!$Repository -or !$Branch -or $Branch -eq 'HEAD') {
  throw 'Pass -Repository <git URL> and -Branch <name>; they cannot be read from this copy of the scripts.'
}

$root = Join-Path $env:LOCALAPPDATA 'WeaselRustLab\auto-update'
$source = Join-Path $root 'src'
if (!(Test-Path -LiteralPath $root)) {
  New-Item -ItemType Directory -Path $root | Out-Null
  # The elevated task runs scripts from here: administrators and SYSTEM change it, the user only reads it.
  $acl = [Security.AccessControl.DirectorySecurity]::new()
  $acl.SetAccessRuleProtection($true, $false)
  $inherit = [Security.AccessControl.InheritanceFlags]'ContainerInherit,ObjectInherit'
  foreach ($rule in @(
      @([Security.Principal.SecurityIdentifier]::new('S-1-5-32-544'), 'FullControl'),
      @([Security.Principal.SecurityIdentifier]::new('S-1-5-18'), 'FullControl'),
      @($identity.User, 'ReadAndExecute'))) {
    $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new($rule[0], $rule[1], $inherit, 'None', 'Allow'))
  }
  $acl.SetOwner([Security.Principal.SecurityIdentifier]::new('S-1-5-32-544'))
  Set-Acl -LiteralPath $root -AclObject $acl
}
$env:GIT_TERMINAL_PROMPT = '0'
if (!(Test-Path -LiteralPath (Join-Path $source '.git'))) {
  git clone --quiet --branch $Branch $Repository $source
  if ($LASTEXITCODE -ne 0) { throw "git clone failed for $Repository ($Branch)." }
}
$configPath = Join-Path $root 'config.json'
$installed = if (Test-Path -LiteralPath $configPath) { (Get-Content -LiteralPath $configPath -Raw | ConvertFrom-Json).InstalledCommit } else { '' }
[pscustomobject]@{ Repository = $Repository; Branch = $Branch; Source = $source; InstalledCommit = $installed } |
  ConvertTo-Json | Set-Content -LiteralPath $configPath -Encoding UTF8

$conhost = Join-Path $env:windir 'System32\conhost.exe'
$ps = Join-Path $env:windir 'System32\WindowsPowerShell\v1.0\powershell.exe'
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable `
  -MultipleInstances IgnoreNew -ExecutionTimeLimit (New-TimeSpan -Hours 1)
$update = New-ScheduledTaskAction -Execute $conhost `
  -Argument "--headless `"$ps`" -NoProfile -ExecutionPolicy Bypass -File `"$(Join-Path $source 'installer\auto-update.ps1')`""
$signIn = New-ScheduledTaskTrigger -AtLogOn -User $user
$signIn.Delay = 'PT1M'
Register-ScheduledTask -TaskName 'WeaselRustAutoUpdate' -Action $update -Trigger $signIn -Settings $settings -Force `
  -Principal (New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Highest) `
  -Description 'Updates Weasel Rust from its git repository at sign-in.' | Out-Null
$restart = New-ScheduledTaskAction -Execute $conhost -Argument "--headless `"$(Join-Path $program 'weasel-native-server.exe')`" --restart"
Register-ScheduledTask -TaskName 'WeaselRustRestart' -Action $restart -Settings $settings -Force `
  -Principal (New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Limited) `
  -Description 'Restarts the Weasel Rust server after an update.' | Out-Null
"Auto-update enabled for $user from $Repository ($Branch). Source: $source"
'It runs one minute after each sign-in; run it now with: schtasks /run /tn WeaselRustAutoUpdate'
