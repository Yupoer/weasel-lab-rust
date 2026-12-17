#requires -Version 5.1
param([Parameter(Mandatory)][string]$PackageRoot)
$ErrorActionPreference = 'Stop'
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
if (![Security.Principal.WindowsPrincipal]::new($identity).IsInRole(
      [Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'This step requires Administrator.' }
$source = (Resolve-Path -LiteralPath $PackageRoot).Path
$dest = Join-Path ${env:ProgramW6432} 'WeaselRustLab'
if (Test-Path -LiteralPath $dest) { throw "Existing destination; verify it before retrying: $dest" }
$files = @('.weasel-rust-registration', 'x64\weasel_rust_tip.dll', 'x86\weasel_rust_tip.dll',
    'weasel-native-server.exe', 'weasel-native-register.exe', 'rime.dll', 'start-rust-server.ps1',
    'enable-rust-user.ps1', 'uninstall-weasel-rust.ps1')
$manifest = Get-Content -LiteralPath (Join-Path $source 'install-manifest.json') -Raw | ConvertFrom-Json
function Test-Package([string]$directory) {
  foreach ($name in $files) {
    $entry = @($manifest | Where-Object Path -eq $name)
    if ($entry.Count -ne 1 -or (Get-FileHash -LiteralPath (Join-Path $directory $name)).Hash -ne $entry[0].Hash) {
      throw "Package does not match its manifest: $name"
    }
  }
}
Test-Package $source
$logger = Join-Path $source 'machine-install.log'
try {
  New-Item -ItemType Directory -Path $dest, (Join-Path $dest 'x64'), (Join-Path $dest 'x86') | Out-Null
  foreach ($name in $files) {
    Copy-Item -LiteralPath (Join-Path $source $name) -Destination (Join-Path $dest $name)
  }
  Test-Package $dest
  $reg = Join-Path $dest 'weasel-native-register.exe'
  & $reg register-vm | Tee-Object -FilePath $logger
  if ($LASTEXITCODE -ne 0) { throw "Rust registration returned exit $LASTEXITCODE." }
  'Machine registration completed without choosing a default.' | Add-Content -LiteralPath $logger
} catch {
  $_ | Out-String | Add-Content -LiteralPath $logger
  throw
}
