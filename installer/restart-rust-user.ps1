#requires -Version 5.1
param([ValidateSet('Pause', 'Check', 'Restart')][string]$Action = 'Check')
$ErrorActionPreference = 'Stop'
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$session = [Diagnostics.Process]::GetCurrentProcess().SessionId
if ($session -eq 0 -or $identity.Name -match 'CodexSandbox|\\SYSTEM$') { throw 'Use the signed-in account.' }
$programRoot = Join-Path ${env:ProgramW6432} 'WeaselRustLab'
$userDir = Join-Path $env:LOCALAPPDATA 'WeaselRustLab\runtime\user'

if ($Action -eq 'Pause') {
  Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
[ComImport, Guid("71c6e74c-0f28-11d8-a82a-00065b84435c"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface RustUpgradeProfiles {
  [PreserveSig] int ActivateProfile(uint type, ushort language, [In] ref Guid clsid, [In] ref Guid profile, IntPtr layout, uint flags);
  [PreserveSig] int DeactivateProfile(uint type, ushort language, [In] ref Guid clsid, [In] ref Guid profile, IntPtr layout, uint flags);
}
public static class RustUpgrade {
  public static void Pause() {
    var clsid = new Guid("60d6a742-de98-458d-979a-dceff2207b8d");
    var profile = new Guid("588ffc69-1e4c-4e11-9142-82c6594d1051");
    var profiles = Activator.CreateInstance(Type.GetTypeFromCLSID(new Guid("33c53a50-f456-4884-b049-85fd643ecfed")));
    try {
      int result = ((RustUpgradeProfiles)profiles).DeactivateProfile(1, 0x0404, ref clsid, ref profile, IntPtr.Zero, 0x20000000);
      Marshal.ThrowExceptionForHR(result);
    } finally { Marshal.FinalReleaseComObject(profiles); }
  }
}
'@
  [RustUpgrade]::Pause()
  'Requested temporary Rust deactivation; keyboard registration and default were untouched.'
  return
}

if ([IO.File]::ReadAllText((Join-Path (Split-Path $userDir -Parent) '.weasel-rust-owner')).Trim() -ne 'weasel-rust-v1') {
  throw 'Unexpected Rust Rime data root.'
}
$locks = New-Object 'System.Collections.Generic.List[System.IO.FileStream]'
try {
  foreach ($dir in (Get-ChildItem -LiteralPath $userDir -Filter '*.userdb' -Directory)) {
    $path = Join-Path $dir.FullName 'LOCK'
    $stream = [IO.File]::Open($path, [IO.FileMode]::Open, [IO.FileAccess]::ReadWrite, [IO.FileShare]::ReadWrite)
    $locks.Add($stream)
    $stream.Lock(0, 1)
  }
  "Acquired all $($locks.Count) Rust dictionary locks."
  if ($Action -eq 'Restart') {
    $servers = @(Get-Process weasel-native-server -ErrorAction SilentlyContinue | Where-Object { $_.SessionId -eq $session })
    if ($servers.Count -gt 1) { throw 'Unexpected multiple Rust server processes.' }
    if ($servers.Count) {
      $server = $servers[0]
      $homeOfImage = Split-Path $server.Path -Parent
      if ($homeOfImage -ine $programRoot -and
          ((Split-Path $homeOfImage -Parent) -ine $programRoot -or (Split-Path $homeOfImage -Leaf) -notmatch '^rollback-\d{8}-\d{6}$')) {
        throw 'Unexpected active Rust server path.'
      }
      Stop-Process -InputObject $server -ErrorAction Stop
      if (!$server.WaitForExit(5000)) { throw 'The old Rust server did not stop.' }
    }
  }
} finally {
  foreach ($stream in $locks) { $stream.Dispose() }
}
if ($Action -eq 'Restart') { & (Join-Path $programRoot 'start-rust-server.ps1') }
