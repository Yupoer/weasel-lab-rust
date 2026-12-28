param([string]$X86Sysroot)
$ErrorActionPreference = 'Stop'
$options = @(if ($X86Sysroot) { '--x86-sysroot', $X86Sysroot })
& py.exe -3 (Join-Path $PSScriptRoot 'build_native_rust.py') @options
exit $LASTEXITCODE
