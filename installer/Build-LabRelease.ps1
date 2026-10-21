# Builds the Weasel Lab frontend (Win32 + x64), stages the installer payload
# and compiles installer\weasel-lab.nsi with NSIS. Windows PowerShell 5.1.
#
#   .\installer\Build-LabRelease.ps1 -OutDir <empty dir> -RimeDll <x64 rime.dll> `
#       -SharedData <tested shared data dir> -UserSeed <Lab user data dir> `
#       -BoostRoot <boost> -Deps64 <x64 libs> -Deps32 <x86 libs>
#
# The user seed keeps schemas, dictionaries, Lua and *.custom.yaml settings and
# drops personal learning (*.userdb), build output, sync data and run state.
param(
  [Parameter(Mandatory)][string]$OutDir,
  [Parameter(Mandatory)][string]$RimeDll,
  [Parameter(Mandatory)][string]$SharedData,
  [Parameter(Mandatory)][string]$UserSeed,
  [Parameter(Mandatory)][string]$BoostRoot,
  [Parameter(Mandatory)][string]$Deps64,
  [Parameter(Mandatory)][string]$Deps32,
  [string]$Version = '0.17.4',
  [string]$Build = '1',
  [string]$MakeNsis = 'C:\Program Files (x86)\NSIS\makensis.exe',
  [string]$MSBuild = 'C:\Program Files\Microsoft Visual Studio\2022\BuildTools\MSBuild\Current\Bin\MSBuild.exe'
)
$ErrorActionPreference = 'Stop'
$source = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$OutDir = [IO.Path]::GetFullPath($OutDir)
if ((Test-Path $OutDir) -and (Get-ChildItem $OutDir -Force | Select-Object -First 1)) { throw "OutDir must be empty: $OutDir" }
$marker = '{8089EBCF-BBAD-4B83-B260-6230F9671D2C}'

function Invoke-Build([string]$Platform, [string[]]$Projects, [string]$Deps) {
  $bin = Join-Path $OutDir "bin\$Platform"
  $props = Join-Path $OutDir 'empty-userprops'
  New-Item -ItemType Directory -Force $bin, $props | Out-Null
  foreach ($p in $Projects) {
    $log = Join-Path $OutDir "build-$Platform-$p.log"
    $msbuildArgs = @(
      "`"$source\$p\$p.vcxproj`"", '/nologo', '/m:1', '/nr:false', '/v:minimal', '/t:Build',
      '/p:Configuration=Release', "/p:Platform=$Platform", '/p:PlatformToolset=v143',
      '/p:PLATFORM_TOOLSET=v143', '/p:WindowsTargetPlatformVersion=10.0.26100.0',
      "`"/p:SolutionDir=$source\\`"", "`"/p:OutDir=$bin\\`"", "`"/p:BOOST_ROOT=$BoostRoot`"",
      "`"/p:LabDependencyDir=$Deps`"", "`"/p:ForceImportBeforeCppTargets=$source\coexistence\CompileOnly.props`"",
      '/p:LabCapsOsPassThrough=true', '/p:LabValidatedInstaller=true',
      '/p:BuildProjectReferences=false', '/p:ImportDirectoryBuildProps=false',
      '/p:ImportDirectoryBuildTargets=false', '/p:PreBuildEventUseInBuild=false',
      '/p:PreLinkEventUseInBuild=false', '/p:PostBuildEventUseInBuild=false',
      "`"/p:UserRootDir=$props\\`"")
    $proc = Start-Process -FilePath $MSBuild -ArgumentList $msbuildArgs -NoNewWindow -Wait -PassThru `
      -RedirectStandardOutput $log -RedirectStandardError "$log.err"
    if ($proc.ExitCode -ne 0) { throw "MSBuild $Platform $p failed; see $log" }
    Write-Host "built $Platform $p"
  }
  return $bin
}

$bin32 = Invoke-Build 'Win32' @('WeaselIPC', 'WeaselUI', 'WeaselTSF', 'WeaselSetup') $Deps32
$bin64 = Invoke-Build 'x64' @('WeaselIPC', 'WeaselIPCServer', 'RimeWithWeasel', 'WeaselUI',
                              'WeaselTSF', 'WeaselServer', 'WeaselDeployer') $Deps64

# ---- payload
$payload = Join-Path $OutDir 'payload'
New-Item -ItemType Directory -Force $payload | Out-Null
$copies = @(
  @("$bin64\WeaselLabServer.exe", 'WeaselLabServer.exe'),
  @("$bin64\WeaselLabDeployer.exe", 'WeaselLabDeployer.exe'),
  @("$bin64\weasellabx64.dll", 'weasellabx64.dll'),
  @("$bin32\weasellab.dll", 'weasellab.dll'),
  @("$bin32\WeaselLabSetup.exe", 'WeaselLabSetup.exe'),
  @($RimeDll, 'rime.dll'),
  @("$source\output\WinSparkle.dll", 'WinSparkle.dll'),
  @("$source\output\start_service.bat", 'start_service.bat'),
  @("$source\output\stop_service.bat", 'stop_service.bat'),
  @("$source\LICENSE.txt", 'LICENSE.txt'),
  @("$PSScriptRoot\README.txt", 'README.txt'),
  @("$PSScriptRoot\init-user.ps1", 'init-user.ps1'))
foreach ($c in $copies) { Copy-Item -LiteralPath $c[0] -Destination (Join-Path $payload $c[1]) }

& robocopy $SharedData (Join-Path $payload 'data') /E /XJ /R:0 /W:0 /NFL /NDL /NJH /NJS | Out-Null
if ($LASTEXITCODE -ge 8) { throw 'copying shared data failed' }
[IO.File]::WriteAllText((Join-Path $payload 'data\.weasel-lab-owner'), $marker, (New-Object Text.ASCIIEncoding))

$seed = Join-Path $payload 'seed'
& robocopy $UserSeed $seed /E /XJ /R:0 /W:0 /NFL /NDL /NJH /NJS `
  /XD build trash sync '*.userdb' /XF '*.userdb.txt' installation.yaml user.yaml '.weasel-lab-*' | Out-Null
if ($LASTEXITCODE -ge 8) { throw 'copying user seed failed' }
if (Get-ChildItem $seed -Recurse -Force | Where-Object { $_.Name -like '*.userdb*' }) { throw 'personal learning data leaked into the seed' }

foreach ($f in Get-ChildItem $payload -Recurse -File) {
  if ($f.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "reparse point in payload: $($f.FullName)" }
}

# ---- installer
$archives = Join-Path $OutDir 'archives'
New-Item -ItemType Directory -Force $archives | Out-Null
$nsisLog = Join-Path $OutDir 'makensis.log'
$proc = Start-Process -FilePath $MakeNsis -NoNewWindow -Wait -PassThru -RedirectStandardOutput $nsisLog `
  -ArgumentList @('/V3', '/INPUTCHARSET', 'UTF8', "/DWEASEL_VERSION=$Version", "/DWEASEL_BUILD=$Build",
                  "`"/DPAYLOAD=$payload`"", "`"/DOUTFILE=$archives\weasel-lab-$Version-lab$Build-installer.exe`"",
                  "`"$PSScriptRoot\weasel-lab.nsi`"")
if ($proc.ExitCode -ne 0) { throw "makensis failed; see $nsisLog" }

$rows = foreach ($f in Get-ChildItem $payload, $archives -Recurse -File) {
  [ordered]@{ path = $f.FullName.Substring($OutDir.Length + 1); bytes = $f.Length
              sha256 = (Get-FileHash -LiteralPath $f.FullName -Algorithm SHA256).Hash.ToLowerInvariant() }
}
$rows | ConvertTo-Json -Depth 3 | Set-Content (Join-Path $OutDir 'MANIFEST.json') -Encoding UTF8
Get-ChildItem $archives | Select-Object Name, Length
