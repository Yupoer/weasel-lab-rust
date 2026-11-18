param(
  [ValidateSet('x64', 'Win32')][string]$Platform = 'x64',
  [Parameter(Mandatory)][string]$BoostRoot,
  [string]$WindowsSdkVersion = '10.0.26100.0',
  [string]$RustSysroot,
  [switch]$WithServer
)

$ErrorActionPreference = 'Stop'
$source = Split-Path -Parent $PSScriptRoot
$boost = (Resolve-Path -LiteralPath $BoostRoot).Path
$sdk = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits/10'
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
$vs = & $vswhere -latest -products '*' -requires Microsoft.Component.MSBuild -property installationPath
if ($LASTEXITCODE -ne 0 -or !$vs) { throw 'Visual Studio Build Tools are required.' }
$msbuild = Join-Path $vs 'MSBuild/Current/Bin/amd64/MSBuild.exe'
$target = if ($Platform -eq 'Win32') { 'i686-pc-windows-msvc' } else { 'x86_64-pc-windows-msvc' }
$output = Join-Path $source $(if ($Platform -eq 'Win32') { '.audit/build-rust-x86' } else { '.audit/build-rust' })
$tempDirectory = Join-Path $output 'temp'
New-Item -Path $tempDirectory -ItemType Directory -Force | Out-Null

$flags = @('-C', 'target-feature=+crt-static')
if ($RustSysroot) { $flags += @('--sysroot', (Resolve-Path -LiteralPath $RustSysroot).Path) }
$priorFlags = $env:CARGO_ENCODED_RUSTFLAGS
$priorTmp = $env:TMP
$priorTemp = $env:TEMP
Push-Location $source
try {
  $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
  $env:TMP = $env:TEMP = $tempDirectory
  cargo build --offline --locked --release --target $target -p weasel-tsf-transport
  if ($LASTEXITCODE -ne 0) { throw "Rust build failed for $target." }
  $rustLib = Join-Path $source "target/$target/release/weasel_tsf_transport.lib"
  $project = if ($WithServer) {
    if ($Platform -ne 'x64') { throw 'Build the shared server with -Platform x64.' }
    'WeaselTSF;WeaselServer'
  } else { 'WeaselTSF' }
  & $msbuild (Join-Path $source 'weasel.sln') "/t:$project" '/nologo' '/m:2' '/nr:false' '/v:minimal' `
    '/p:Configuration=Release' "/p:Platform=$Platform" '/p:PLATFORM_TOOLSET=v143' `
    "/p:WindowsTargetPlatformVersion=$WindowsSdkVersion" "/p:_LatestWindowsTargetPlatformVersion=$WindowsSdkVersion" `
    "/p:TargetPlatformSdkPath=$sdk/" '/p:TargetPlatformDisplayName=Windows' `
    "/p:WeaselRustLib=$rustLib" "/p:OutDir=$output/" "/p:UserRootDir=$tempDirectory/" "/p:BOOST_ROOT=$boost" `
    ('/p:ForceImportBeforeCppTargets=' + (Join-Path $PSScriptRoot 'CompileOnly.props')) `
    '/p:LabCapsOsPassThrough=true' '/p:ImportDirectoryBuildProps=false' '/p:ImportDirectoryBuildTargets=false' `
    '/p:PreBuildEventUseInBuild=false' '/p:PreLinkEventUseInBuild=false' '/p:PostBuildEventUseInBuild=false'
  if ($LASTEXITCODE -ne 0) { throw "MSBuild failed for $Platform." }
  $dll = if ($Platform -eq 'Win32') { 'weasellab.dll' } else { 'weasellabx64.dll' }
  Get-FileHash -LiteralPath (Join-Path $output $dll)
  if ($WithServer) { Get-FileHash -LiteralPath (Join-Path $output 'WeaselLabServer.exe') }
} finally {
  $env:CARGO_ENCODED_RUSTFLAGS = $priorFlags
  $env:TMP = $priorTmp
  $env:TEMP = $priorTemp
  Pop-Location
}
