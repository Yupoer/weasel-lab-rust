#requires -Version 5.1
# Lays out the release zip that Install.ps1 (installer\release) consumes, from the package that
# coexistence\New-RustPackage.ps1 built and a directory of stock Rime shared data. Run by the release
# workflow; PowerShell 7 writes the forward-slash zip paths that Windows PowerShell 5.1 extracts correctly.
param(
  [Parameter(Mandatory)][string]$Version,
  [Parameter(Mandatory)][string]$Package,
  [Parameter(Mandatory)][string]$Shared,
  [Parameter(Mandatory)][string]$OutDir
)
$ErrorActionPreference = 'Stop'
if (!(Test-Path -LiteralPath (Join-Path $Shared 'default.yaml'))) { throw "No default.yaml in $Shared" }
if (!(Test-Path -LiteralPath (Join-Path $Package 'install-manifest.json'))) { throw "Not a package: $Package" }
$name = "weasel-rust-lab-$Version-win64"
$root = Join-Path $OutDir $name
New-Item -ItemType Directory -Path $root, (Join-Path $root 'installer'), (Join-Path $root 'seed\user') | Out-Null
Copy-Item -LiteralPath $Package -Destination (Join-Path $root 'package') -Recurse
Copy-Item -LiteralPath $Shared -Destination (Join-Path $root 'shared') -Recurse
foreach ($script in 'Install-WeaselRust', 'install-rust-machine', 'stage-rust-user-data', 'enable-rust-user') {
  Copy-Item -LiteralPath (Join-Path $PSScriptRoot "$script.ps1") -Destination (Join-Path $root 'installer')
}
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'release\Install.ps1') -Destination $root
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'release\default.custom.yaml') -Destination (Join-Path $root 'seed\user')

Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = Join-Path $OutDir "$name.zip"
[IO.Compression.ZipFile]::CreateFromDirectory($root, $zip, [IO.Compression.CompressionLevel]::Optimal, $true)
"$((Get-FileHash $zip -Algorithm SHA256).Hash.ToLowerInvariant())  $name.zip" | Set-Content "$zip.sha256" -Encoding ASCII
Get-Item $zip
