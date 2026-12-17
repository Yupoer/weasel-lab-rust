#requires -Version 5.1
# Assembles the install package that installer\Install-WeaselRust.ps1 consumes, from the output of
# coexistence\Build-NativeRust.ps1 (.audit\native-release) plus a trusted librime 1.17.0 rime.dll.
param([string]$Release, [string]$RimeDll, [string]$Output)
$ErrorActionPreference = 'Stop'
$source = Split-Path -Parent $PSScriptRoot
if (!$Release) { $Release = Join-Path $source '.audit\native-release' }
if (!$Output) { $Output = Join-Path $source '.audit\native-package' }
if (!$RimeDll) {
  $lab = Get-ChildItem -LiteralPath (Join-Path ${env:ProgramW6432} 'WeaselLab') -Directory -Filter 'weasel-lab-*' `
      -ErrorAction SilentlyContinue | Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName 'rime.dll') } |
      Sort-Object Name | Select-Object -Last 1
  if (!$lab) { throw 'Weasel Lab is not installed. Pass -RimeDll <absolute path to a trusted librime 1.17.0 x64 rime.dll with the Lua plugin>.' }
  $RimeDll = Join-Path $lab.FullName 'rime.dll'
}
if (!(Test-Path -LiteralPath $RimeDll)) { throw "rime.dll not found: $RimeDll" }
if (Test-Path -LiteralPath $Output) { throw "Package directory already exists; remove it first: $Output" }
$images = @('.weasel-rust-registration', 'x64\weasel_rust_tip.dll', 'x86\weasel_rust_tip.dll',
    'weasel-native-server.exe', 'weasel-native-register.exe')
New-Item -ItemType Directory -Path $Output, (Join-Path $Output 'x64'), (Join-Path $Output 'x86') | Out-Null
foreach ($name in $images) { Copy-Item -LiteralPath (Join-Path $Release $name) -Destination (Join-Path $Output $name) }
Copy-Item -LiteralPath $RimeDll -Destination (Join-Path $Output 'rime.dll')
# The scripts beside the program: start-rust-server.ps1 starts the server, and the settings window's remove button
# runs uninstall-weasel-rust.ps1, which uses enable-rust-user.ps1 to undo the user's part.
$scripts = @('start-rust-server.ps1', 'enable-rust-user.ps1', 'uninstall-weasel-rust.ps1')
foreach ($name in $scripts) {
  Copy-Item -LiteralPath (Join-Path $source "installer\$name") -Destination (Join-Path $Output $name)
}
$files = $images + @('rime.dll') + $scripts
$manifest = @(foreach ($name in $files) {
  [pscustomobject]@{ Path = $name; Hash = (Get-FileHash -LiteralPath (Join-Path $Output $name)).Hash }
})
$manifest | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Output 'install-manifest.json') -Encoding UTF8
"Package ready: $Output"
$manifest | Format-Table -AutoSize | Out-String
