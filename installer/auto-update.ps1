#requires -Version 5.1
# Weasel Rust sign-in auto-update. Started by the WeaselRustAutoUpdate scheduled task (signed-in user,
# highest privileges, registered by enable-auto-update.ps1). Fetches the configured branch; when it moved,
# builds, packages, installs with update-rust-machine.ps1, then restarts the server through the
# non-elevated WeaselRustRestart task. Reports through Windows notifications; never asks for input.
param([switch]$Force)
$ErrorActionPreference = 'Stop'
$root = Join-Path $env:LOCALAPPDATA 'WeaselRustLab\auto-update'
$configPath = Join-Path $root 'config.json'
$logDir = Join-Path $root 'logs'
$log = Join-Path $logDir 'auto-update.log'
$program = Join-Path ${env:ProgramW6432} 'WeaselRustLab'
$server = Join-Path $program 'weasel-native-server.exe'
$ps = Join-Path $env:windir 'System32\WindowsPowerShell\v1.0\powershell.exe'
New-Item -ItemType Directory -Path $logDir -Force | Out-Null

function Write-Log([string]$message) {
  Add-Content -LiteralPath $log -Value "$(Get-Date -Format 'yyyy-MM-dd HH:mm:ss') $message" -Encoding UTF8
}
# The settings 維護 page polls this file: "percent<TAB>message", percent -1 = failed.
$statusPath = Join-Path $env:LOCALAPPDATA 'WeaselRustLab\update-status'
function Set-Progress([int]$percent, [string]$text) {
  [IO.File]::WriteAllText($statusPath, "$percent`t$text", [Text.UTF8Encoding]::new($false))
}
$script:notifier = $server
function Send-Notification([string]$text, [switch]$Failure) {
  $kind = if ($Failure) { '--notify-error' } else { '--notify' }
  & $script:notifier $kind $text
}
# Runs one external step, keeps its output in the log and fails on a nonzero exit.
function Invoke-Step([string]$name, [string]$file, [string[]]$arguments) {
  $out = Join-Path $logDir 'step.out'
  $err = Join-Path $logDir 'step.err'
  $quoted = @($arguments | ForEach-Object { '"' + $_ + '"' })
  # Start-Process -Wait also waits for descendants that inherited the redirected output, such as the
  # lingering vctip.exe a build leaves behind; wait for this process alone.
  $process = Start-Process -FilePath $file -ArgumentList $quoted -PassThru -NoNewWindow `
    -RedirectStandardOutput $out -RedirectStandardError $err
  $null = $process.Handle
  $process.WaitForExit()
  $text = (Get-Content -LiteralPath $out -Raw -ErrorAction SilentlyContinue)
  foreach ($stream in $out, $err) {
    Get-Content -LiteralPath $stream -ErrorAction SilentlyContinue | Add-Content -LiteralPath $log -Encoding UTF8
  }
  if ($process.ExitCode -ne 0) { throw "$name failed (exit $($process.ExitCode)); see $log" }
  if ($text) { $text.Trim() } else { '' }
}

$mutex = [Threading.Mutex]::new($false, 'Local\WeaselRustAutoUpdate')
if (!$mutex.WaitOne(0)) { return }
try {
  # The settings 維護 page's 自動更新 box removes this marker; 檢查新版本 leaves a one-shot request that still runs.
  $userRoot = Join-Path $env:LOCALAPPDATA 'WeaselRustLab'
  $requested = Join-Path $userRoot 'check-update-requested'
  $manual = Test-Path -LiteralPath $requested
  Remove-Item -LiteralPath $requested -ErrorAction SilentlyContinue
  if (!$Force -and !$manual -and (Test-Path -LiteralPath (Join-Path $userRoot 'auto-update-disabled'))) {
    Write-Log 'auto-update is turned off; skipped this sign-in'
    return
  }
  Set-Progress 3 '正在檢查更新…'
  $config = Get-Content -LiteralPath $configPath -Raw | ConvertFrom-Json
  $source = $config.Source
  $branch = $config.Branch
  $env:Path = (Join-Path $env:USERPROFILE '.cargo\bin') + ';' + $env:Path
  $env:GIT_TERMINAL_PROMPT = '0'
  $env:GCM_INTERACTIVE = 'never'
  $git = (Get-Command git.exe).Source

  # The network can lag behind sign-in; try for about five minutes before giving up quietly.
  $fetched = $false
  for ($attempt = 1; $attempt -le 10 -and !$fetched; $attempt++) {
    try { Invoke-Step 'git fetch' $git @('-C', $source, 'fetch', '--quiet', 'origin', $branch) | Out-Null; $fetched = $true }
    catch { Write-Log "fetch attempt $attempt failed: $($_.Exception.Message)"; Start-Sleep -Seconds 30 }
  }
  if (!$fetched) {
    Write-Log 'repository unreachable; skipped this sign-in'
    Set-Progress -1 '無法連線到更新來源'
    if ($manual) { Send-Notification '檢查更新失敗：無法連線到更新來源，請檢查網路後再試。' -Failure }
    return
  }
  $remote = Invoke-Step 'git rev-parse' $git @('-C', $source, 'rev-parse', "origin/$branch")
  if (!$Force -and $remote -eq $config.InstalledCommit) {
    Write-Log "up to date at $remote"
    Set-Progress 100 "目前已是最新版（$($remote.Substring(0, 7))）"
    if ($manual) { Send-Notification "目前已是最新版（$($remote.Substring(0, 7))）。" }
    return
  }
  $short = $remote.Substring(0, 7)
  Write-Log "updating to $remote"
  if ($manual) { Send-Notification "發現新版 $short，正在建置並安裝。" }
  Set-Progress 12 "發現新版 $short，取得原始碼…"

  Invoke-Step 'git checkout' $git @('-C', $source, 'checkout', '--quiet', '--force', '-B', $branch, "origin/$branch") | Out-Null
  Invoke-Step 'git clean' $git @('-C', $source, 'clean', '--quiet', '-fd') | Out-Null
  Set-Progress 20 '建置中（約需數分鐘）…'
  Invoke-Step 'build' $ps @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', (Join-Path $source 'coexistence\Build-NativeRust.ps1')) | Out-Null
  # League of Legends refuses to load an unknown unsigned TIP. When this machine trusts a local code-signing
  # certificate (enable-code-signing.ps1), sign the TIPs before packaging so the manifest records signed files.
  $signer = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert |
    Where-Object Subject -eq 'CN=Weasel Rust Local Code Signing' | Sort-Object NotAfter -Descending | Select-Object -First 1
  if ($signer) {
    Set-Progress 60 '簽署中…'
    foreach ($arch in 'x64', 'x86') {
      $dll = Join-Path $source ".audit\native-release\$arch\weasel_rust_tip.dll"
      $signature = Set-AuthenticodeSignature -LiteralPath $dll -Certificate $signer -HashAlgorithm SHA256
      if ($signature.Status -ne 'Valid') { throw "Signing $arch TIP returned $($signature.Status): $($signature.StatusMessage)" }
    }
  }
  Set-Progress 70 '封裝中…'
  $packages = Join-Path $root 'packages'
  $package = Join-Path $packages $short
  if (Test-Path -LiteralPath $package) { Remove-Item -LiteralPath $package -Recurse -Force }
  Invoke-Step 'package' $ps @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', (Join-Path $source 'coexistence\New-RustPackage.ps1'),
    '-Release', (Join-Path $source '.audit\native-release'), '-RimeDll', (Join-Path $program 'rime.dll'), '-Output', $package) | Out-Null
  # Report with the new build: an older installed server may not support --notify yet.
  $script:notifier = Join-Path $package 'weasel-native-server.exe'

  # The installed files themselves are the previous manifest, so no other install record can drift.
  $next = Get-Content -LiteralPath (Join-Path $package 'install-manifest.json') -Raw | ConvertFrom-Json
  $previous = @(foreach ($entry in $next) {
    # A file this release adds is not installed yet and has no hash.
    [pscustomobject]@{ Path = $entry.Path; Hash = (Get-FileHash -LiteralPath (Join-Path $program $entry.Path) -ErrorAction SilentlyContinue).Hash }
  })
  $changed = @($next | Where-Object { $name = $_.Path; $_.Hash -ne ($previous | Where-Object Path -eq $name).Hash })
  if ($changed.Count -eq 0) {
    Write-Log "built $short; installed files already match"
    Set-Progress 100 "目前已是最新版（$short）"
    if ($manual) { Send-Notification "目前已是最新版（$short）。" }
  } else {
    Set-Progress 82 '安裝中…'
    $previousPath = Join-Path $root 'installed-manifest.json'
    $previous | ConvertTo-Json | Set-Content -LiteralPath $previousPath -Encoding UTF8
    Invoke-Step 'install' $ps @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', (Join-Path $source 'installer\update-rust-machine.ps1'),
      '-PackageRoot', $package, '-PreviousManifest', $previousPath) | Out-Null
    Write-Log "installed $short ($(@($changed.Path) -join ', '))"
    # The restart task's own result is conhost's; confirm a new server process instead.
    $running = { @(Get-Process weasel-native-server -ErrorAction SilentlyContinue |
      Where-Object { $_.Path -and $_.Path.StartsWith($program, [StringComparison]::OrdinalIgnoreCase) }) }
    $before = @(& $running | ForEach-Object Id)
    Set-Progress 92 '重新啟動輸入法服務…'
    Invoke-Step 'restart' (Join-Path $env:windir 'System32\schtasks.exe') @('/run', '/tn', 'WeaselRustRestart') | Out-Null
    $restarted = $false
    for ($wait = 0; $wait -lt 30 -and !$restarted; $wait++) {
      Start-Sleep -Seconds 1
      $restarted = @(& $running | Where-Object { $_.Id -notin $before -and $_.Path -ieq $server }).Count -gt 0
    }
    if ($restarted) {
      Write-Log 'server restarted'
      Set-Progress 100 "已更新到 $short"
      Send-Notification "小狼毫 Rust 已自動更新到 $short。重新開啟的程式會使用新版。"
    } else {
      Write-Log 'server did not restart'
      Set-Progress -1 '已安裝，但服務沒有自動重新啟動；請登出再登入'
      Send-Notification "小狼毫 Rust 已安裝 $short，但服務沒有自動重新啟動。請登出再登入。" -Failure
    }
  }
  $config.InstalledCommit = $remote
  $config | ConvertTo-Json | Set-Content -LiteralPath $configPath -Encoding UTF8

  # Keep the three newest packages and rollback copies.
  Get-ChildItem -LiteralPath $packages -Directory | Sort-Object LastWriteTime -Descending | Select-Object -Skip 3 |
    Remove-Item -Recurse -Force
  Get-ChildItem -LiteralPath $program -Directory -Filter 'rollback-*' | Sort-Object Name -Descending | Select-Object -Skip 3 |
    Remove-Item -Recurse -Force -ErrorAction Continue
} catch {
  Write-Log "failed: $($_.Exception.Message)"
  Set-Progress -1 "更新失敗：$($_.Exception.Message)"
  Send-Notification "小狼毫 Rust 自動更新失敗：$($_.Exception.Message)" -Failure
} finally {
  $mutex.ReleaseMutex()
  $mutex.Dispose()
}
