#requires -Version 5.1
# Copies Rime data into the per-user Weasel Rust data root (%LOCALAPPDATA%\WeaselRustLab).
#  - Default: seed from an installed Weasel Lab (shared data + the user's learned dictionaries).
#  - No Weasel Lab on this computer: pass -SharedSource <dir with default.yaml + schemas>; the user dir starts empty
#    unless -UserSource is also given.
param([switch]$RetryIncomplete, [string]$SharedSource, [string]$UserSource)
$ErrorActionPreference = 'Stop'
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$session = [Diagnostics.Process]::GetCurrentProcess().SessionId
if ($session -eq 0 -or $identity.Name -match 'CodexSandbox|\\SYSTEM$') {
  throw 'Run as the signed-in user.'
}
$marker = '{8089EBCF-BBAD-4B83-B260-6230F9671D2C}'
$legacy = Get-ChildItem -LiteralPath (Join-Path ${env:ProgramW6432} 'WeaselLab') -Directory -Filter 'weasel-lab-*' `
    -ErrorAction SilentlyContinue | Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName 'WeaselLabServer.exe') } |
    Sort-Object Name | Select-Object -Last 1
$legacyServer = if ($legacy) { Join-Path $legacy.FullName 'WeaselLabServer.exe' }
$fromLab = !$SharedSource -and $legacy
if ($fromLab) {
  $SharedSource = Join-Path $legacy.FullName 'data'
  if (!$UserSource) { $UserSource = Join-Path $env:APPDATA 'Rime-WeaselLab' }
}
if (!$SharedSource) { throw 'Weasel Lab is not installed. Pass -SharedSource <directory with default.yaml and the schemas>.' }
$sourceShared = (Resolve-Path -LiteralPath $SharedSource).Path
if (!(Test-Path -LiteralPath (Join-Path $sourceShared 'default.yaml'))) { throw "No default.yaml in $sourceShared" }
$sourceUser = if ($UserSource -and (Test-Path -LiteralPath $UserSource)) { (Resolve-Path -LiteralPath $UserSource).Path }
$sources = @($sourceShared) + @($sourceUser | Where-Object { $_ })
foreach ($p in $sources) {
  if ((((Get-Item -LiteralPath $p).Attributes -band [IO.FileAttributes]::ReparsePoint)) -or
      (Get-ChildItem -LiteralPath $p -Force -Recurse -Attributes ReparsePoint | Select-Object -First 1)) {
    throw "Reparse point in the data source: $p"
  }
  if ($fromLab -and [IO.File]::ReadAllText((Join-Path $p '.weasel-lab-owner')).Trim() -ne $marker) {
    throw "Unexpected Weasel Lab data layout at $p"
  }
}
$root = Join-Path $env:LOCALAPPDATA 'WeaselRustLab'
$backup = Join-Path $root 'backup-maintenance'
$live = Join-Path $root 'runtime'
if (([IO.DriveInfo]::new([IO.Path]::GetPathRoot($root))).DriveFormat -ne 'NTFS') { throw 'The data drive must use NTFS.' }
$trusted = @($identity.User, [Security.Principal.SecurityIdentifier]::new('S-1-5-18'),
    [Security.Principal.SecurityIdentifier]::new('S-1-5-32-544'))
if (Test-Path -LiteralPath $root) {
  if (!$RetryIncomplete -or ((Get-Item -LiteralPath $root).Attributes -band [IO.FileAttributes]::ReparsePoint) -or
      (Test-Path -LiteralPath $backup) -or (Test-Path -LiteralPath $live) -or
      (Test-Path -LiteralPath (Join-Path $root 'snapshot.json'))) {
    throw "Unexpected existing Rust data root; inspect it before retrying: $root"
  }
} else {
  New-Item -ItemType Directory -Path $root | Out-Null
  $acl = [Security.AccessControl.DirectorySecurity]::new()
  $acl.SetAccessRuleProtection($true, $false)
  foreach ($trustee in $trusted) {
    $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new($trustee,
      'FullControl', 'ContainerInherit,ObjectInherit', 'None', 'Allow'))
  }
  Set-Acl -LiteralPath $root -AclObject $acl
}
$seen = Get-Acl -LiteralPath $root
$allowed = @($seen.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier]))
if (!$seen.AreAccessRulesProtected -or $allowed.Count -ne 3 -or
    @($allowed | Where-Object { $_.IdentityReference.Value -notin $trusted.Value }).Count) {
  throw 'Could not confirm a private ACL for the Rime copies.'
}

function Copy-Tree([string]$from, [string]$to, [string[]]$exclude = @()) {
  & (Join-Path $env:windir 'System32\robocopy.exe') $from $to /E /XJ /COPY:DAT /DCOPY:DAT /R:0 /W:0 /NFL /NDL /NJH /NJS /NP @exclude
  if ($LASTEXITCODE -ge 8) { throw "Robocopy failed ($LASTEXITCODE): $from" }
}

function Confirm-Copy([string]$from, [string]$to) {
  $files = @(Get-ChildItem -LiteralPath $from -File -Recurse -Force)
  if ($files.Count -ne @(Get-ChildItem -LiteralPath $to -File -Recurse -Force).Count) {
    throw "Backup file count mismatch: $from"
  }
  foreach ($file in $files) {
    $relative = $file.FullName.Substring($from.Length + 1)
    if ((Get-FileHash -LiteralPath $file.FullName).Hash -ne (Get-FileHash -LiteralPath (Join-Path $to $relative)).Hash) {
      throw "Backup content mismatch under $from"
    }
  }
  $files.Count
}

function Assert-DatabasesUnlocked {
  foreach ($db in Get-ChildItem -LiteralPath $sourceUser -Directory -Filter '*.userdb') {
    $lockFile = Join-Path $db.FullName 'LOCK'
    if (!(Test-Path -LiteralPath $lockFile)) { continue }
    $lock = [IO.File]::Open($lockFile, 'Open', 'ReadWrite', 'ReadWrite')
    try { $lock.Lock(0, 1); $lock.Unlock(0, 1) } finally { $lock.Dispose() }
  }
}

Copy-Tree $sourceShared (Join-Path $backup 'shared')
$sharedCount = Confirm-Copy $sourceShared (Join-Path $backup 'shared')
$userCount = 0
$oldId = $null

if ($sourceUser) {
  function Get-LegacyServer {
    if (!$legacyServer) { return }
    Get-Process WeaselLabServer -ErrorAction SilentlyContinue | Where-Object {
      $_.SessionId -eq $session -and $_.Path -ieq $legacyServer
    }
  }
  $old = @(Get-LegacyServer)
  if ($old.Count -gt 1 -or (Get-Process WeaselLabDeployer -ErrorAction SilentlyContinue |
      Where-Object { $_.SessionId -eq $session })) {
    throw 'Expected at most one signed-in Weasel Lab server and no active deployer.'
  }
  if ($old.Count -eq 0) {
    # Nothing owns the learned dictionaries, so they are quiescent. Prove it by taking each database lock.
    Assert-DatabasesUnlocked
    Copy-Tree $sourceUser (Join-Path $backup 'user')
    $userCount = Confirm-Copy $sourceUser (Join-Path $backup 'user')
  } else {
    $old = $old[0]
    $oldId = $old.Id
    Add-Type -TypeDefinition @'
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;
namespace WeaselRustLab {
    public static class LegacyPipe {
        [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
        [DllImport("kernel32.dll", SetLastError = true)]
        public static extern bool GetNamedPipeServerProcessId(SafePipeHandle pipe, out uint pid);
    }
}
'@
    function Invoke-LegacyMaintenance([uint32]$command) {
      $name = [Environment]::UserName + '\WeaselLabNamedPipe'
      $pipe = [IO.Pipes.NamedPipeClientStream]::new('.', $name, [IO.Pipes.PipeDirection]::InOut,
        [IO.Pipes.PipeOptions]::Asynchronous, [Security.Principal.TokenImpersonationLevel]::Identification)
      try {
        $pipe.Connect(3000)
        $serverId = [uint32]0
        if (![WeaselRustLab.LegacyPipe]::GetNamedPipeServerProcessId($pipe.SafePipeHandle, [ref]$serverId) -or
            $serverId -ne $old.Id) { throw 'The pipe does not belong to the verified legacy server.' }
        $pipe.ReadMode = [IO.Pipes.PipeTransmissionMode]::Message
        $packet = New-Object byte[] 12
        [BitConverter]::GetBytes($command).CopyTo($packet, 0)
        $pipe.Write($packet, 0, $packet.Length)
        $reply = New-Object byte[] 4
        $read = $pipe.ReadAsync($reply, 0, $reply.Length)
        if (!$read.Wait(15000) -or $read.Result -ne 4 -or !$pipe.IsMessageComplete) {
          throw 'The legacy server did not acknowledge the maintenance request.'
        }
      } finally { $pipe.Dispose() }
    }

    $created = $false
    $deployMutex = [Threading.Mutex]::new($true, 'WeaselLabDeployerMutex', [ref]$created)
    if (!$created) { $deployMutex.Dispose(); throw 'There is already a legacy deployment in progress.' }
    try {
      Invoke-LegacyMaintenance 0x8009
      Assert-DatabasesUnlocked
      Write-Output 'Legacy maintenance acknowledged and user database locks released.'
      Copy-Tree $sourceUser (Join-Path $backup 'user')
      $userCount = Confirm-Copy $sourceUser (Join-Path $backup 'user')
      if ((Get-LegacyServer).Id -ne $old.Id) { throw 'Legacy server identity changed during the snapshot.' }
    } finally {
      $deployMutex.ReleaseMutex()
      $deployMutex.Dispose()
      Invoke-LegacyMaintenance 0x800a
    }
    if ((Get-LegacyServer).Id -ne $old.Id) {
      throw 'Legacy server identity could not be confirmed after maintenance.'
    }
  }
} else {
  New-Item -ItemType Directory -Path (Join-Path $backup 'user') -Force | Out-Null
}

Copy-Tree (Join-Path $backup 'shared') (Join-Path $live 'shared')
Copy-Tree (Join-Path $backup 'user') (Join-Path $live 'user') @('/XD', (Join-Path $backup 'user\sync'),
    '/XF', 'installation.yaml', '.weasel-lab-owner')
New-Item -ItemType Directory -Path (Join-Path $live 'user') -Force | Out-Null
[IO.File]::WriteAllText((Join-Path $live '.weasel-rust-owner'), 'weasel-rust-v1')
$dbCount = @(Get-ChildItem -LiteralPath (Join-Path $live 'user') -Directory -Filter '*.userdb').Count
$receipt = [ordered]@{ User = $identity.Name; LegacyPid = $oldId; SharedFilesVerified = $sharedCount
    UserFilesVerified = $userCount; UserDatabases = $dbCount; Backup = $backup; Runtime = $live }
$receipt | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $root 'snapshot.json') -Encoding UTF8
$receipt | ConvertTo-Json
