#requires -Version 5.1
# Lays out the files that Install.ps1 (installer\release) consumes and wraps them in one Setup.exe, from the
# package that coexistence\New-RustPackage.ps1 built, a directory of stock Rime shared data and the weasel-tw.gram model. Run by the
# release workflow; needs Inno Setup 6.
param(
  [Parameter(Mandatory)][string]$Version,
  [Parameter(Mandatory)][string]$Package,
  [Parameter(Mandatory)][string]$Shared,
  [Parameter(Mandatory)][string]$OutDir,
  [Parameter(Mandatory)][string]$Model
)
$ErrorActionPreference = 'Stop'
if (!(Test-Path -LiteralPath (Join-Path $Shared 'default.yaml'))) { throw "No default.yaml in $Shared" }
if (!(Test-Path -LiteralPath (Join-Path $Package 'install-manifest.json'))) { throw "Not a package: $Package" }
$name = "weasel-rust-lab-$Version-win64"
$root = Join-Path $OutDir $name
New-Item -ItemType Directory -Path $root, (Join-Path $root 'installer'), (Join-Path $root 'seed\user') | Out-Null
Copy-Item -LiteralPath $Package -Destination (Join-Path $root 'package') -Recurse
Copy-Item -LiteralPath $Shared -Destination (Join-Path $root 'shared') -Recurse
# The language model goes beside the shared schemas; grammar.yaml points every grammar:/hant schema at it.
Copy-Item -LiteralPath $Model -Destination (Join-Path $root 'shared\weasel-tw.gram')
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'release\grammar.yaml') -Destination (Join-Path $root 'shared')
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'release\NOTICE-weasel-tw.md') -Destination (Join-Path $root 'shared')
foreach ($script in 'Install-WeaselRust', 'install-rust-machine', 'stage-rust-user-data', 'enable-rust-user') {
  Copy-Item -LiteralPath (Join-Path $PSScriptRoot "$script.ps1") -Destination (Join-Path $root 'installer')
}
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'release\Install.ps1') -Destination $root
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'release\default.custom.yaml') -Destination (Join-Path $root 'seed\user')

$iscc = @("${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe") |
  Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
if (!$iscc) { throw 'Inno Setup 6 (ISCC.exe) is not installed.' }
& $iscc /Qp "/DVersion=$Version" "/DSource=$root" "/DOutDir=$OutDir" (Join-Path $PSScriptRoot 'release\setup.iss')
if ($LASTEXITCODE -ne 0) { throw "ISCC failed (exit $LASTEXITCODE)" }
$exe = Join-Path $OutDir "weasel-rust-lab-$Version-setup.exe"
"$((Get-FileHash $exe -Algorithm SHA256).Hash.ToLowerInvariant())  $(Split-Path $exe -Leaf)" | Set-Content "$exe.sha256" -Encoding ASCII
Get-Item $exe
