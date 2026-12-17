#requires -Version 5.1
param(
  [Parameter(Mandatory)][string]$PackageRoot,
  [Parameter(Mandatory)][string]$PreviousManifest
)
$ErrorActionPreference = 'Stop'
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
if (![Security.Principal.WindowsPrincipal]::new($identity).IsInRole(
      [Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'This step requires Administrator.' }
$package = (Resolve-Path -LiteralPath $PackageRoot).Path
$dest = Join-Path ${env:ProgramW6432} 'WeaselRustLab'
$backup = Join-Path $dest ('rollback-' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
$log = Join-Path $package 'machine-update.log'
$updatable = @('x64\weasel_rust_tip.dll', 'x86\weasel_rust_tip.dll',
    'weasel-native-server.exe', 'weasel-native-register.exe', 'start-rust-server.ps1',
    'enable-rust-user.ps1', 'uninstall-weasel-rust.ps1')
$files = $updatable + @('.weasel-rust-registration', 'rime.dll')
$next = Get-Content -LiteralPath (Join-Path $package 'install-manifest.json') -Raw | ConvertFrom-Json
$previous = Get-Content -LiteralPath $PreviousManifest -Raw | ConvertFrom-Json
$replacements = @($updatable | Where-Object { $name = $_; ($next | Where-Object Path -eq $name).Hash -ne ($previous | Where-Object Path -eq $name).Hash })

function Confirm-File($path, $entry, $name) {
  if (@($entry).Count -ne 1 -or (Get-FileHash -LiteralPath $path).Hash -ne $entry.Hash) {
    throw "Package hash mismatch: $name ($path)"
  }
}

try {
  foreach ($name in $files) {
    $entry = $next | Where-Object Path -eq $name
    Confirm-File (Join-Path $package $name) $entry $name
    # A file this release adds has no installed copy and no previous hash yet.
    if (($previous | Where-Object Path -eq $name).Hash) {
      Confirm-File (Join-Path $dest $name) ($previous | Where-Object Path -eq $name) $name
    }
    if ($name -notin $replacements) { Confirm-File (Join-Path $dest $name) $entry $name }
    if (Test-Path -LiteralPath (Join-Path $dest "$name.update-new")) {
      throw "A previous update left a staged file: $name"
    }
  }
  New-Item -ItemType Directory -Path $backup,(Join-Path $backup 'x64'),(Join-Path $backup 'x86') | Out-Null
  $saved = [System.Collections.Generic.List[string]]::new()
  try {
    foreach ($name in $replacements) {
      Copy-Item -LiteralPath (Join-Path $package $name) -Destination (Join-Path $dest "$name.update-new")
      Confirm-File (Join-Path $dest "$name.update-new") ($next | Where-Object Path -eq $name) $name
    }
    foreach ($name in $replacements) {
      $current = Join-Path $dest $name
      if (Test-Path -LiteralPath $current) { Move-Item -LiteralPath $current -Destination (Join-Path $backup $name) }
      $saved.Add($name)
      Move-Item -LiteralPath (Join-Path $dest "$name.update-new") -Destination $current
    }
    foreach ($name in $files) {
      Confirm-File (Join-Path $dest $name) ($next | Where-Object Path -eq $name) $name
    }
    $reg = Join-Path $dest 'weasel-native-register.exe'
    & $reg update-tray-vm | Tee-Object -FilePath $log
    if ($LASTEXITCODE -ne 0) { throw "Rust tray registration returned exit $LASTEXITCODE." }
    "Installed verified update. Previous binaries: $backup" | Tee-Object -FilePath $log -Append
  } catch {
    for ($i = $saved.Count - 1; $i -ge 0; $i--) {
      $name = $saved[$i]
      $current = Join-Path $dest $name
      if (Test-Path -LiteralPath $current) {
        Move-Item -LiteralPath $current -Destination (Join-Path $backup "$name.failed")
      }
      if (Test-Path -LiteralPath (Join-Path $backup $name)) { Move-Item -LiteralPath (Join-Path $backup $name) -Destination $current }
    }
    foreach ($name in $replacements) {
      $staged = Join-Path $dest "$name.update-new"
      if (Test-Path -LiteralPath $staged) {
        Move-Item -LiteralPath $staged -Destination (Join-Path $backup "$name.update-new")
      }
    }
    throw
  }
} catch {
  $_ | Out-String | Add-Content -LiteralPath $log
  throw
}
