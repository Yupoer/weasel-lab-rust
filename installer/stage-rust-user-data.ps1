#requires -Version 5.1
param([switch]$RetryIncomplete)
$ErrorActionPreference = 'Stop'
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$session = [Diagnostics.Process]::GetCurrentProcess().SessionId
if ($session -eq 0 -or $identity.Name -match 'CodexSandbox|\\SYSTEM$') {
  throw 'Run as the signed-in Weasel Lab user.'
}
$legacy = Join-Path ${env:ProgramW6432} 'WeaselLab\weasel-lab-0.17.4-lab1'
$legacyServer = Join-Path $legacy 'WeaselLabServer.exe'
$sourceShared = Join-Path $legacy 'data'
$sourceUser = Join-Path $env:APPDATA 'Rime-WeaselLab'
$root = 'D:\WeaselRustLabData'
$backup = Join-Path $root 'backup-maintenance'
$live = Join-Path $root 'runtime'
$marker = '{8089EBCF-BBAD-4B83-B260-6230F9671D2C}'
foreach ($p in $sourceShared, $sourceUser) {
  if ([IO.File]::ReadAllText((Join-Path $p '.weasel-lab-owner')).Trim() -ne $marker -or
      ((Get-Item -LiteralPath $p).Attributes -band [IO.FileAttributes]::ReparsePoint) -or
      (Get-ChildItem -LiteralPath $p -Force -Recurse -Attributes ReparsePoint | Select-Object -First 1)) {
    throw "Unexpected Weasel Lab data layout at $p"
  }
}
if (([IO.DriveInfo]::new('D:\')).DriveFormat -ne 'NTFS') { throw 'The data drive must use NTFS.' }
$trusted = @($identity.User, [Security.Principal.SecurityIdentifier]::new('S-1-5-18'),
    [Security.Principal.SecurityIdentifier]::new('S-1-5-32-544'))
if (Test-Path -LiteralPath $root) {
  if (!$RetryIncomplete -or ((Get-Item -LiteralPath $root).Attributes -band [IO.FileAttributes]::ReparsePoint) -or
      !(Test-Path -LiteralPath (Join-Path $root 'backup')) -or (Test-Path -LiteralPath $backup) -or
      (Test-Path -LiteralPath $live) -or (Test-Path -LiteralPath (Join-Path $root 'snapshot.json'))) {
    throw 'Unexpected existing Rust data root; inspect it before retrying.'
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

Copy-Tree $sourceShared (Join-Path $backup 'shared')
$sharedCount = Confirm-Copy $sourceShared (Join-Path $backup 'shared')
function Get-LegacyServer {
  Get-Process WeaselLabServer -ErrorAction SilentlyContinue | Where-Object {
    $_.SessionId -eq $session -and $_.Path -ieq $legacyServer
  }
}
$old = @(Get-LegacyServer)
if ($old.Count -ne 1 -or (Get-Process WeaselLabDeployer -ErrorAction SilentlyContinue |
    Where-Object { $_.SessionId -eq $session })) {
  throw 'Expected exactly one signed-in Weasel Lab server and no active deployer.'
}
$old = $old[0]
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
  foreach ($db in Get-ChildItem -LiteralPath $sourceUser -Directory -Filter '*.userdb') {
    $lock = [IO.File]::Open((Join-Path $db.FullName 'LOCK'), 'Open', 'ReadWrite', 'ReadWrite')
    try { $lock.Lock(0, 1); $lock.Unlock(0, 1) } finally { $lock.Dispose() }
  }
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
Copy-Tree (Join-Path $backup 'shared') (Join-Path $live 'shared')
Copy-Tree (Join-Path $backup 'user') (Join-Path $live 'user') @('/XD', (Join-Path $backup 'user\sync'),
    '/XF', 'installation.yaml', '.weasel-lab-owner')
[IO.File]::WriteAllText((Join-Path $live '.weasel-rust-owner'), 'weasel-rust-v1')
$dbCount = @(Get-ChildItem -LiteralPath (Join-Path $live 'user') -Directory -Filter '*.userdb').Count
$receipt = [ordered]@{ User = $identity.Name; LegacyResumed = $true; LegacyPid = $old.Id; SharedFilesVerified = $sharedCount
    UserFilesVerified = $userCount; UserDatabases = $dbCount; Backup = $backup; Runtime = $live }
$receipt | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $root 'snapshot.json') -Encoding UTF8
$receipt | ConvertTo-Json
