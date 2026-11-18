#requires -Version 7.0
[CmdletBinding(DefaultParameterSetName = 'Compare')]
param(
  [Parameter(Mandatory, ParameterSetName = 'Compare')]
  [string]$Baseline,
  [Parameter(Mandatory, ParameterSetName = 'Compare')]
  [string]$Rust,
  [Parameter(Mandatory, ParameterSetName = 'Factory')]
  [string]$Dll,
  [Parameter(Mandatory, ParameterSetName = 'Key')]
  [string]$KeyDll,
  [ValidateSet('x64', 'x86')]
  [string]$Architecture = 'x64'
)

$ErrorActionPreference = 'Stop'
$programFilesX86 = ${env:ProgramFiles(x86)}
$vswhere = Join-Path $programFilesX86 'Microsoft Visual Studio/Installer/vswhere.exe'
$vs = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (-not $vs) { throw 'Visual Studio with C++ desktop tools is required' }

$toolsets = Get-ChildItem -LiteralPath (Join-Path $vs 'VC/Tools/MSVC') -Directory |
  Sort-Object { [version]$_.Name } -Descending
$toolset = $toolsets | Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName "bin/Hostx64/$Architecture/cl.exe") } |
  Select-Object -First 1
if (-not $toolset) { throw "No $Architecture MSVC compiler found" }

$kits = Join-Path $programFilesX86 'Windows Kits/10'
$sdk = Get-ChildItem -LiteralPath (Join-Path $kits 'Include') -Directory |
  Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName 'winrt/wrl/client.h') } |
  Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1
if (-not $sdk) { throw 'A Windows SDK with WRL headers is required' }

$build = Join-Path $PSScriptRoot $(if ($KeyDll) { ".build-key-$Architecture" } else { ".build-$Architecture" })
[void][IO.Directory]::CreateDirectory($build)
$exe = Join-Path $build 'weasel_rust_tsf_host.exe'
$includes = @("/I$($toolset.FullName)/include", "/I$PSScriptRoot/../../include") + @(
  foreach ($category in 'ucrt', 'shared', 'um', 'winrt') { "/I$($sdk.FullName)/$category" }
)
$libraries = @("/LIBPATH:$($toolset.FullName)/lib/$Architecture") + @(
  foreach ($category in 'ucrt', 'um') { "/LIBPATH:$kits/Lib/$($sdk.Name)/$category/$Architecture" }
)

Push-Location -LiteralPath $build
try {
  & (Join-Path $toolset.FullName "bin/Hostx64/$Architecture/cl.exe") /nologo /std:c++17 /EHsc /O2 /MT `
    /DUNICODE /D_UNICODE /DNOMINMAX @includes (Join-Path $PSScriptRoot 'host.cpp') "/Fe:$exe" `
    /link @libraries ole32.lib uuid.lib advapi32.lib user32.lib
  if ($LASTEXITCODE -ne 0) { throw "Could not build the $Architecture TSF test host" }
} finally {
  Pop-Location
}

function Invoke-TsfHost([string]$Path, [string]$Mode) {
  $file = Get-Item -LiteralPath $Path
  $info = [Diagnostics.ProcessStartInfo]::new($exe)
  $info.ArgumentList.Add($file.FullName)
  $info.ArgumentList.Add($Mode)
  $info.UseShellExecute = $false
  $info.CreateNoWindow = $true
  $info.RedirectStandardOutput = $true
  $info.RedirectStandardError = $true
  $process = [Diagnostics.Process]::Start($info)
  try {
    $stdout = $process.StandardOutput.ReadToEndAsync()
    $stderr = $process.StandardError.ReadToEndAsync()
    if (-not $process.WaitForExit(15000)) {
      $process.Kill()
      throw "TSF host exceeded its 15 second watchdog for $Mode"
    }
    if ($process.ExitCode -ne 0) {
      throw "TSF host failed for $Mode on $($file.FullName): $($stdout.Result)$($stderr.Result)"
    }
    $stdout.Result.Trim()
  } finally {
    $process.Dispose()
  }
}

if ($PSCmdlet.ParameterSetName -eq 'Factory') {
  Invoke-TsfHost $Dll 'factory'
  return
}

if ($PSCmdlet.ParameterSetName -eq 'Key') {
  Invoke-TsfHost $KeyDll 'key'
  return
}

foreach ($mode in 'activation', 'focus') {
  $before = Invoke-TsfHost $Baseline $mode
  Write-Output "baseline $mode`n$before"
  $after = Invoke-TsfHost $Rust $mode
  Write-Output "rust $mode`n$after"
  if ($before -notmatch 'callback_returned_before_reply=false' -or
      $after -notmatch 'callback_returned_before_reply=true') {
    throw "The $mode callback did not demonstrate the expected change"
  }
}
