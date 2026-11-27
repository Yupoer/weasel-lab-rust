#requires -Version 5.1
$ErrorActionPreference = 'Stop'
$program = Join-Path $PSScriptRoot 'weasel-native-server.exe'
$engine = Join-Path $PSScriptRoot 'rime.dll'
$data = Join-Path $env:LOCALAPPDATA 'WeaselRustLab\runtime'
$logs = Join-Path $env:LOCALAPPDATA 'WeaselRustLab\logs'
$session = [Diagnostics.Process]::GetCurrentProcess().SessionId
if ([IO.File]::ReadAllText((Join-Path $data '.weasel-rust-owner')).Trim() -ne 'weasel-rust-v1') {
  throw 'Unexpected Rust Rime data root.'
}
# Windows runs Run-key entries minutes after sign-in, and until then the IME and its menu fail with
# "os error 2" (no server pipe). A per-user sign-in task starts this script right away. It is registered
# here, without elevation, so existing installs gain it through a normal update; the Run entry stays as
# the fallback and returns early once the task has started the server.
$task = "WeaselRustServer-$env:USERNAME"
if (!(Get-ScheduledTask -TaskName $task -ErrorAction SilentlyContinue)) {
  $user = [Security.Principal.WindowsIdentity]::GetCurrent().Name
  $ps = Join-Path $env:windir 'System32\WindowsPowerShell\v1.0\powershell.exe'
  $action = New-ScheduledTaskAction -Execute (Join-Path $env:windir 'System32\conhost.exe') `
    -Argument "--headless `"$ps`" -NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`""
  $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
    -MultipleInstances IgnoreNew -ExecutionTimeLimit (New-TimeSpan -Minutes 5)
  try {
    Register-ScheduledTask -TaskName $task -Action $action -Trigger (New-ScheduledTaskTrigger -AtLogOn -User $user) `
      -Settings $settings -Principal (New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Limited) `
      -Description 'Starts the Weasel Rust server at sign-in.' | Out-Null
  } catch {
    Write-Warning "Sign-in task not registered; the Run entry still starts the server later: $($_.Exception.Message)"
  }
}
$servers = @(Get-Process weasel-native-server -ErrorAction SilentlyContinue |
    Where-Object { $_.SessionId -eq $session })
if ($servers.Count) {
  if ($servers.Count -ne 1 -or $servers[0].Path -ine $program) { throw 'Unexpected Rust server already running.' }
  return
}
New-Item -ItemType Directory -Path $logs -Force | Out-Null
$out = Join-Path $logs 'server.stdout'
$err = Join-Path $logs 'server.stderr'
$command = '--rime-dll "' + $engine + '" --data-root "' + $data + '"'
$process = Start-Process -FilePath $program -ArgumentList $command -WindowStyle Hidden -WorkingDirectory $PSScriptRoot `
  -RedirectStandardOutput $out -RedirectStandardError $err -PassThru
for ($i = 0; $i -lt 40; $i++) {
  $process.Refresh()
  if ($process.HasExited) { throw "Rust server exited ($($process.ExitCode)); see $err." }
  if ((Get-Content -LiteralPath $out -Raw -ErrorAction SilentlyContinue) -match 'Weasel Rust server ready \(librime 1\.17\.0\)') {
    Write-Output ("Rust server ready, PID " + $process.Id)
    return
  }
  Start-Sleep -Milliseconds 250
}
throw "Rust server has not signaled readiness; see $err."
