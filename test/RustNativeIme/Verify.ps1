#requires -Version 5.1
[CmdletBinding()]
param(
  [Parameter(Mandatory)] [string]$TipDll,
  [Parameter(Mandatory)] [string]$NativeServer,
  [Parameter(Mandatory)] [string]$RimeDll,
  [ValidateSet('x64', 'x86')] [string]$Architecture = 'x64',
  [ValidateSet('Default', 'Inline', 'AppExternal')] [string]$Preedit = 'Default',
  [switch]$Contend
)

$ErrorActionPreference = 'Stop'
$tip = Get-Item -LiteralPath $TipDll
$serverArtifact = Get-Item -LiteralPath $NativeServer
$rime = Get-Item -LiteralPath $RimeDll
if ($tip.PSIsContainer -or $serverArtifact.PSIsContainer -or $rime.PSIsContainer) {
  throw 'TIP, server and librime inputs must be files.'
}

$pf32 = ${env:ProgramFiles(x86)}
$vs = & (Join-Path $pf32 'Microsoft Visual Studio/Installer/vswhere.exe') `
  -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (-not $vs) { throw 'Visual Studio with C++ desktop tools is required.' }
$toolset = Get-ChildItem -LiteralPath (Join-Path $vs 'VC/Tools/MSVC') -Directory |
  Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName "bin/Hostx64/$Architecture/cl.exe") } |
  Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1
if (-not $toolset) { throw "No $Architecture MSVC compiler found." }

$kits = Join-Path $pf32 'Windows Kits/10'
$sdk = Get-ChildItem -LiteralPath (Join-Path $kits 'Include') -Directory |
  Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName 'winrt/wrl/client.h') } |
  Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1
if (-not $sdk) { throw 'A Windows SDK with WRL headers is required.' }

$run = Join-Path $PSScriptRoot ".runs/$Architecture-$([guid]::NewGuid())"
$data = Join-Path $run 'rime'
$shared = Join-Path $data 'shared'
$user = Join-Path $data 'user'
[void][IO.Directory]::CreateDirectory($shared)
[void][IO.Directory]::CreateDirectory($user)
Write-Output "Evidence: $run"

$exe = Join-Path $run 'weasel_rust_native_ime_host.exe'
$includes = @("/I$($toolset.FullName)/include") + @(
  foreach ($category in 'ucrt', 'shared', 'um', 'winrt') { "/I$($sdk.FullName)/$category" }
)
$libraries = @("/LIBPATH:$($toolset.FullName)/lib/$Architecture") + @(
  foreach ($category in 'ucrt', 'um') { "/LIBPATH:$kits/Lib/$($sdk.Name)/$category/$Architecture" }
)

Push-Location -LiteralPath $run
try {
  & (Join-Path $toolset.FullName "bin/Hostx64/$Architecture/cl.exe") /nologo /std:c++20 /EHsc /O2 /MT /W4 `
    /DUNICODE /D_UNICODE /DNOMINMAX @includes (Join-Path $PSScriptRoot 'host.cpp') "/Fe:$exe" `
    /link @libraries ole32.lib oleaut32.lib uuid.lib advapi32.lib user32.lib
  if ($LASTEXITCODE -ne 0) { throw "Could not build the $Architecture native IME test host." }
} finally {
  Pop-Location
}

Get-FileHash -LiteralPath $tip.FullName,$serverArtifact.FullName,$rime.FullName,$exe |
  ForEach-Object { "$($_.Hash)  $($_.Path)" } | Set-Content -LiteralPath (Join-Path $run 'artifacts.sha256')
$fixtures = Join-Path $PSScriptRoot '../../rust/rime-engine/examples/fixtures'
Set-Content -LiteralPath (Join-Path $data '.weasel-rust-owner') -Value 'weasel-rust-v1'
Set-Content -LiteralPath (Join-Path $shared 'default.yaml') -Value @'
config_version: '1.0'
schema_list:
  - schema: rust_native_probe
'@
# Windows PowerShell defaults to the ANSI code page, so read and write the fixtures as UTF-8 explicitly.
$utf8 = New-Object Text.UTF8Encoding $false
$schema = [IO.File]::ReadAllText((Join-Path $fixtures 'probe.schema.yaml'), $utf8)
$schema = $schema.Replace('SCHEMA_ID', 'rust_native_probe').Replace('SHIFT_STYLE', 'commit_text').
  Replace('Shift_R: noop', "Shift_R: commit_text`n    Caps_Lock: clear").
  Replace('  enable_user_dict: false', "  enable_user_dict: false`n  enable_completion: false")
[IO.File]::WriteAllText((Join-Path $shared 'rust_native_probe.schema.yaml'),
  $schema + "`neditor:`n  bindings:`n    Return: commit_composition`n", $utf8)
$dictionary = Join-Path $shared 'rust_probe.dict.yaml'
Copy-Item -LiteralPath (Join-Path $fixtures 'rust_probe.dict.yaml') -Destination $dictionary
$longPhrase = -join ([char[]](0x9577, 0x53e5, 0x6e2c, 0x8a66))
[IO.File]::AppendAllText($dictionary, "$longPhrase`t$('18' * 24)`t100`n", $utf8)
Copy-Item -LiteralPath (Join-Path $fixtures 'rime.lua') -Destination $user
if ($Preedit -ne 'Default') {
  Set-Content -LiteralPath (Join-Path $shared 'weasel.yaml') -Value @'
config_version: '1.0'
style:
  inline_preedit: true
'@
}
if ($Preedit -eq 'AppExternal') {
  Set-Content -LiteralPath (Join-Path $user 'weasel.custom.yaml') -Value @'
patch:
  'app_options/weasel_rust_native_ime_host.exe/inline_preedit': false
'@
}

$pipeSuffix = 'verify-' + [guid]::NewGuid().ToString('N')
function Start-ProbeProcess([string]$File, [string[]]$Arguments) {
  $info = [Diagnostics.ProcessStartInfo]::new($File)
  $info.WorkingDirectory = $run
  $info.Arguments = ($Arguments | ForEach-Object { '"' + $_ + '"' }) -join ' '
  # A private pipe keeps the test server and host apart from the signed-in user's IME.
  $info.EnvironmentVariables['WEASEL_RUST_PIPE_SUFFIX'] = $pipeSuffix
  $info.UseShellExecute = $false
  $info.CreateNoWindow = $true
  $info.RedirectStandardOutput = $true
  $info.RedirectStandardError = $true
  [Diagnostics.Process]::Start($info)
}

$server = Start-ProbeProcess $serverArtifact.FullName @('--rime-dll', $rime.FullName, '--data-root', $data, '--deploy')
$serverErrors = $server.StandardError.ReadToEndAsync()
$ready = $server.StandardOutput.ReadLineAsync()
try {
  if (-not $ready.Wait(15000)) { throw 'Timed out waiting for the native server. See its logs in the evidence directory.' }
  if ($ready.Result -cne 'Weasel Rust server ready (librime 1.17.0)') {
    throw "Expected librime 1.17.0 from the native server. Read '$($ready.Result)'. See its logs in the evidence directory."
  }
  Write-Output $ready.Result

  $expectedPreedit = if ($Preedit -eq 'Inline') { 'inline' } else { 'external' }
  $hostArguments = @($tip.FullName, [string]$server.Id, $expectedPreedit)
  if ($Contend) {
    $available = [Diagnostics.Process]::GetCurrentProcess().ProcessorAffinity.ToInt64()
    $oneCpu = $available -band (-$available)
    $server.ProcessorAffinity = [IntPtr]::new($oneCpu)
    if ($server.ProcessorAffinity.ToInt64() -ne $oneCpu) { throw 'Could not pin the test server to the selected CPU.' }
    $hostArguments += [string]$oneCpu
  }
  $hostProcess = Start-ProbeProcess $exe $hostArguments
  $hostOutput = $hostProcess.StandardOutput.ReadToEndAsync()
  $hostErrors = $hostProcess.StandardError.ReadToEndAsync()
  try {
    if (-not $hostProcess.WaitForExit(15000)) { throw 'Native IME host timed out.' }
    if ($hostProcess.ExitCode -ne 0) { throw "Native IME host exited with $($hostProcess.ExitCode). $($hostErrors.Result.Trim())" }
    Write-Output $hostOutput.Result.Trim()
  } finally {
    if (-not $hostProcess.HasExited) { $hostProcess.Kill(); $hostProcess.WaitForExit() }
    Set-Content -LiteralPath (Join-Path $run 'host.stdout') -Value $hostOutput.Result
    Set-Content -LiteralPath (Join-Path $run 'host.stderr') -Value $hostErrors.Result
    $hostProcess.Dispose()
  }
} finally {
  if (-not $server.HasExited) { $server.Kill(); $server.WaitForExit() }
  $ready.Result + "`n" + $server.StandardOutput.ReadToEnd() | Set-Content -LiteralPath (Join-Path $run 'server.stdout')
  Set-Content -LiteralPath (Join-Path $run 'server.stderr') -Value $serverErrors.Result
  $server.Dispose()
}
