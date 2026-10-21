# Packages the binaries currently installed on this machine into a release zip.
# Windows PowerShell 5.1.   .\installer\New-LabRelease.ps1 -OutDir <new empty dir>
# Personal data is excluded: no *.userdb, no %APPDATA% content, no *.custom.yaml.
param(
  [Parameter(Mandatory)][string]$OutDir,
  [string]$InstallRoot = 'C:\Program Files\WeaselLab\weasel-lab-0.17.4-lab1',
  [string]$X86Root = 'C:\Program Files (x86)\WeaselLab\weasel-lab-0.17.4-lab1',
  [string]$Version = '0.17.4-lab1'
)
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$OutDir = [IO.Path]::GetFullPath($OutDir)
if ((Test-Path $OutDir) -and (Get-ChildItem $OutDir -Force | Select-Object -First 1)) { throw "OutDir must be empty: $OutDir" }
$pkg = Join-Path $OutDir "weasel-lab-$Version"
$payload = Join-Path $pkg 'payload'
New-Item -ItemType Directory -Force (Join-Path $payload 'program\x64'), (Join-Path $payload 'x86') | Out-Null

$pairs = @(
  @("$InstallRoot\WeaselLabServer.exe", 'program\WeaselLabServer.exe'),
  @("$InstallRoot\WeaselLabDeployer.exe", 'program\WeaselLabDeployer.exe'),
  @("$InstallRoot\rime.dll", 'program\rime.dll'),
  @("$InstallRoot\WinSparkle.dll", 'program\WinSparkle.dll'),
  @("$InstallRoot\start_service.bat", 'program\start_service.bat'),
  @("$InstallRoot\x64\weasellabx64.dll", 'program\x64\weasellabx64.dll'),
  @("$X86Root\x86\weasellab.dll", 'x86\weasellab.dll'))
foreach ($p in $pairs) { Copy-Item -LiteralPath $p[0] -Destination (Join-Path $payload $p[1]) }
& robocopy "$InstallRoot\data" (Join-Path $payload 'program\data') /E /XJ /XF .weasel-lab-owner /R:0 /W:0 /NFL /NDL /NJH /NJS | Out-Null
if ($LASTEXITCODE -ge 8) { throw 'copying shared data failed' }

# sanity: PE architectures, no personal data
function Machine([string]$path) { $b = [IO.File]::ReadAllBytes($path); [BitConverter]::ToUInt16($b, [BitConverter]::ToInt32($b, 60) + 4) }
foreach ($f in 'program\WeaselLabServer.exe', 'program\WeaselLabDeployer.exe', 'program\rime.dll', 'program\x64\weasellabx64.dll') {
  if ((Machine (Join-Path $payload $f)) -ne 0x8664) { throw "not x64: $f" }
}
if ((Machine (Join-Path $payload 'x86\weasellab.dll')) -ne 0x14c) { throw 'not x86: weasellab.dll' }
$bad = Get-ChildItem $payload -Recurse -Force | Where-Object { $_.Name -like '*.userdb*' -or $_.Name -like '*.custom.yaml' -or ($_.Attributes -band [IO.FileAttributes]::ReparsePoint) }
if ($bad) { throw "unexpected personal/link file: $($bad[0].FullName)" }

foreach ($s in 'install.ps1', 'machine-install.ps1', 'uninstall.ps1', 'machine-uninstall.ps1') { Copy-Item (Join-Path $here $s) $pkg }
$rows = foreach ($f in Get-ChildItem $payload -Recurse -File) {
  [ordered]@{ path = $f.FullName.Substring($payload.Length + 1); bytes = $f.Length
              sha256 = (Get-FileHash -LiteralPath $f.FullName -Algorithm SHA256).Hash.ToLowerInvariant() }
}
ConvertTo-Json -InputObject @($rows) -Depth 3 | Set-Content (Join-Path $pkg 'MANIFEST.json') -Encoding UTF8

Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = Join-Path $OutDir "weasel-lab-$Version-win64.zip"
[IO.Compression.ZipFile]::CreateFromDirectory($pkg, $zip, [IO.Compression.CompressionLevel]::Optimal, $true)
$h = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLowerInvariant()
"$h  $(Split-Path $zip -Leaf)" | Set-Content "$zip.sha256" -Encoding ASCII
Get-Item $zip | Select-Object Name, @{ n = 'MB'; e = { [math]::Round($_.Length / 1MB, 1) } }
$h
