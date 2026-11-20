#requires -Version 5.1
param([string]$X86Sysroot)

$ErrorActionPreference = 'Stop'
$source = Split-Path -Parent $PSScriptRoot
$output = Join-Path $source '.audit/native-release'
New-Item -ItemType Directory -Force -Path @($output, (Join-Path $output 'x64'), (Join-Path $output 'x86')) | Out-Null

$toolchain = rustc -vV
if ($LASTEXITCODE -ne 0 -or $toolchain -notcontains 'host: x86_64-pc-windows-msvc') {
  throw 'Build this package with the x64 Windows MSVC Rust toolchain.'
}
$priorTarget = $env:CARGO_TARGET_DIR
$priorFlags = $env:CARGO_ENCODED_RUSTFLAGS
try {
  $targets = @(
    @{ Package = 'native-server'; Image = 'weasel-native-server.exe'; Artifact = 'weasel-native-server.exe' },
    @{ Package = 'native-tip'; Image = 'weasel_rust_tip.dll'; Artifact = 'x64/weasel_rust_tip.dll' },
    @{ Package = 'native-register'; Image = 'weasel-native-register.exe'; Artifact = 'weasel-native-register.exe'; Features = @('--features', 'disposable-vm') }
  )
  foreach ($entry in $targets) {
    $packageRoot = Join-Path $source "rust/$($entry.Package)"
    $env:CARGO_TARGET_DIR = Join-Path $packageRoot 'target'
    cargo build --locked --release @($entry.Features) --manifest-path (Join-Path $packageRoot 'Cargo.toml')
    if ($LASTEXITCODE -ne 0) { throw "Release build failed for $($entry.Package)." }
    Copy-Item -LiteralPath (Join-Path $env:CARGO_TARGET_DIR "release/$($entry.Image)") `
      -Destination (Join-Path $output $entry.Artifact)
  }
  if ($X86Sysroot) {
    $sysroot = (Resolve-Path -LiteralPath $X86Sysroot).Path
    $env:CARGO_ENCODED_RUSTFLAGS = @('--sysroot', $sysroot) -join [char]31
  }
  $env:CARGO_TARGET_DIR = Join-Path $source 'rust/native-tip/target'
  cargo build --locked --release --target i686-pc-windows-msvc `
    --manifest-path (Join-Path $source 'rust/native-tip/Cargo.toml')
  if ($LASTEXITCODE -ne 0) { throw '32-bit Release build failed for native-tip.' }
  Copy-Item -LiteralPath (Join-Path $env:CARGO_TARGET_DIR 'i686-pc-windows-msvc/release/weasel_rust_tip.dll') `
    -Destination (Join-Path $output 'x86/weasel_rust_tip.dll')

  'weasel-rust-registration-v1' | Set-Content -LiteralPath (Join-Path $output '.weasel-rust-registration') -Encoding Ascii -NoNewline
  $images = $targets.Artifact + 'x86/weasel_rust_tip.dll'
  $receipt = @(foreach ($name in $images) { Get-FileHash -LiteralPath (Join-Path $output $name) })
  $receipt | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $output 'hashes.json')
  $receipt
} finally {
  $env:CARGO_TARGET_DIR = $priorTarget
  $env:CARGO_ENCODED_RUSTFLAGS = $priorFlags
}
