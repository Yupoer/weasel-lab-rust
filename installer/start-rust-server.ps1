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
