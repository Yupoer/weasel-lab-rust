Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
$script:InstallId='{8089EBCF-BBAD-4B83-B260-6230F9671D2C}'
$script:Clsid='{7EC5F598-3354-4E6E-8FB5-2981D6B1EA65}'
$script:Profile='{4B15104A-50FE-4180-869A-73A46F958F28}'
# SOURCE REVIEW GATE. No parameter, environment variable, registry value or receipt
# can turn this on. Leave false until VM install/uninstall validation and the exact
# execution safety approval have been completed and the resulting change reviewed.
$script:ReviewedRuntimeAdapterEnabled=$false
# A real active/default-profile query still requires source implementation and
# VM validation. Even a future general adapter approval cannot bypass this gate.
$script:ReviewedUninstallProfileGuardEnabled=$false

function Get-LabHash([byte[]]$Bytes){
  $sha=[Security.Cryptography.SHA256]::Create()
  try {([BitConverter]::ToString($sha.ComputeHash($Bytes))).Replace('-','').ToLowerInvariant()}finally{$sha.Dispose()}
}
function Get-LabPath([string]$Root,[string]$Relative){
  if([string]::IsNullOrWhiteSpace($Relative) -or $Relative -match '[\\:]|(^|/)\.{1,2}(/|$)|^/|//|[. ](/|$)' -or $Relative -match '[\x00-\x1f]'){throw 'Unsafe manifest relative path'}
  foreach($part in $Relative.Split('/')){if($part -match '^(?i:CON|PRN|AUX|NUL|COM[0-9]|LPT[0-9])(\.|$)'){throw 'Reserved device name'}}
  $canonicalRoot=[IO.Path]::GetFullPath($Root).TrimEnd('\')
  $path=[IO.Path]::GetFullPath([IO.Path]::Combine($canonicalRoot,$Relative.Replace('/','\')))
  if(-not $path.StartsWith($canonicalRoot+'\',[StringComparison]::OrdinalIgnoreCase)){throw 'Manifest escapes root'}
  $path
}
function Assert-LabNoReparse([string]$Path){
  $current=[IO.Path]::GetFullPath($Path)
  while($current){
    if([IO.File]::Exists($current) -or [IO.Directory]::Exists($current)){
      if(([IO.File]::GetAttributes($current) -band [IO.FileAttributes]::ReparsePoint) -ne 0){throw ('Reparse point refused: '+$current)}
    }
    $parent=[IO.Path]::GetDirectoryName($current);if($parent -eq $current){break};$current=$parent
  }
}
function Assert-LabManifest($Manifest){
  if($Manifest.format -ne 1 -or $Manifest.product -cne 'WeaselLab' -or $Manifest.installation_identity -cne $script:InstallId){throw 'Wrong product ownership'}
  if($Manifest.text_service_clsid -cne $script:Clsid -or $Manifest.profile_guid -cne $script:Profile){throw 'Wrong private COM/profile identity'}
  if($Manifest.set_os_default -ne $false -or $Manifest.install_startup -ne $false -or $Manifest.install_service -ne $false -or $Manifest.install_legacy_imm -ne $false){throw 'Unexpected system/default/startup/legacy side effect'}
  if($Manifest.language -notin @('0404','0804')){throw 'Unsupported profile language'}
  $seen=[Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
  $required=@('WeaselLabServer.exe','WeaselLabDeployer.exe','WeaselLabSetup.exe','rime.dll','WinSparkle.dll','start_service.bat','x86/weasellab.dll','x64/weasellabx64.dll','data/.weasel-lab-owner','LabPackage.psm1','Manage-Lab.ps1')
  foreach($file in $Manifest.files){
    $null=Get-LabPath 'C:\LabManifestRoot' $file.path
    if(-not $seen.Add($file.path)){throw 'Duplicate case-insensitive manifest path'}
    if($file.sha256 -cnotmatch '^[0-9a-f]{64}$' -or $file.bytes -lt 0 -or $file.bytes -gt 2147483647){throw 'Invalid file digest/size'}
    if($file.path -notin $required -and $file.path -notmatch '^data/.+' -and $file.path -notin @('x86/weasellab.ime','x64/weasellabx64.ime','x86/WeaselLabServer.exe','x86/WeaselLabDeployer.exe','x86/rime.dll','WinSparkle.dll','LabPackage.psm1','Manage-Lab.ps1')){throw ('Unowned payload filename: '+$file.path)}
  }
  foreach($path in $required){if(-not $seen.Contains($path)){throw ('Required payload absent: '+$path)}}
  if($seen.Contains('data/.weasel-lab-install.json')){throw 'Reserved receipt filename'}
  $true
}
function Assert-LabRuntimeGate {
  if(-not $script:ReviewedRuntimeAdapterEnabled){throw 'BLOCKED: installer runtime adapter has not passed VM validation and exact safety approval'}
}
function Assert-LabUninstallProfileGate {
  if(-not $script:ReviewedUninstallProfileGuardEnabled){throw 'BLOCKED: active/default Lab profile detection is not validated; no automatic profile/default switch is permitted'}
}
function Get-LabManifestDigest($Manifest){
  Get-LabHash ([Text.Encoding]::UTF8.GetBytes(($Manifest|ConvertTo-Json -Depth 12 -Compress)))
}
function Get-LabOwnedReceipt {
  param([Parameter(Mandatory)][string]$Root)
  Assert-LabNoReparse $Root
  $receiptPath=Get-LabPath $Root '.weasel-lab-install.json'
  Assert-LabNoReparse $receiptPath
  if(-not [IO.File]::Exists($receiptPath)){throw 'Installation receipt missing'}
  $receipt=[IO.File]::ReadAllText($receiptPath)|ConvertFrom-Json
  $null=Assert-LabManifest $receipt.manifest
  $digest=Get-LabManifestDigest $receipt.manifest
  if($receipt.installation_identity -cne $script:InstallId -or $receipt.manifest_sha256 -cne $digest){throw 'Installation receipt ownership/digest mismatch'}
  if($receipt.status -notin @('installing','complete','uninstalling')){throw 'Unknown installation receipt status'}
  $pendingPath=Get-LabPath $Root '.weasel-lab-install.next.json'
  Assert-LabNoReparse $pendingPath
  if([IO.File]::Exists($pendingPath)){
    $pending=[IO.File]::ReadAllText($pendingPath)|ConvertFrom-Json
    if($pending.installation_identity -cne $script:InstallId -or $pending.manifest_sha256 -cne $digest -or (Get-LabManifestDigest $pending.manifest) -cne $digest){throw 'Pending receipt ownership/digest mismatch'}
  }
  # This same public preflight is used by the controller and native adapter.
  # Only a validated, explicitly incomplete receipt permits missing owned files.
  $null=Test-LabPayload -Manifest $receipt.manifest -Root $Root -Installed -AllowMissing:($receipt.status -ne 'complete')
  $receipt
}
function Get-LabNativeContext {
  if(-not [Environment]::Is64BitOperatingSystem -or -not [Environment]::Is64BitProcess -or [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString() -ne 'X64' -or $PSVersionTable.PSVersion.Major -lt 7){throw 'Use PowerShell 7 x64 on x64 Windows; other architectures/hosts are not validated'}
  # Known-folder APIs, never a caller-selected original installation/data path.
  @{install_root=[IO.Path]::Combine([Environment]::GetFolderPath('ProgramFiles'),'WeaselLab','weasel-lab-0.17.4-lab1');user_root=[IO.Path]::Combine([Environment]::GetFolderPath('ApplicationData'),'Rime-WeaselLab');registry_root='Software\WeaselLab\Frontend';uninstall_key='Software\Microsoft\Windows\CurrentVersion\Uninstall\WeaselLab'}
}
function New-LabPlan {
  param([Parameter(Mandatory)]$Manifest,[Parameter(Mandatory)]$Context,[ValidateSet('Install','Uninstall')][string]$Action='Install')
  $null=Assert-LabManifest $Manifest
  if($Context.registry_root -cne 'Software\WeaselLab\Frontend' -or $Context.uninstall_key -cne 'Software\Microsoft\Windows\CurrentVersion\Uninstall\WeaselLab'){throw 'Registry context outside Lab ownership'}
  if([IO.Path]::GetFileName($Context.install_root) -cne 'weasel-lab-0.17.4-lab1' -or [IO.Path]::GetFileName([IO.Path]::GetDirectoryName($Context.install_root)) -cne 'WeaselLab' -or [IO.Path]::GetFileName($Context.user_root) -cne 'Rime-WeaselLab'){throw 'Root identity mismatch'}
  $ops=[Collections.Generic.List[object]]::new()
  $programFiles=[IO.Path]::GetDirectoryName([IO.Path]::GetDirectoryName($Context.install_root))
  $controller=[IO.Path]::Combine($programFiles,'PowerShell','7','pwsh.exe')
  $uninstallValues=@{DisplayName='Weasel Lab (Experimental)';InstallLocation=$Context.install_root;InstallationIdentity=$script:InstallId;UninstallString=('"'+$controller+'" -NoProfile -File "'+(Get-LabPath $Context.install_root 'Manage-Lab.ps1')+'" -Action Uninstall')}
  if($Action -eq 'Install'){
    $ops.Add(@{kind='CreateFreshInstallRoot';path=$Context.install_root})
    foreach($file in $Manifest.files){$ops.Add(@{kind='CopyNewFile';relative=$file.path;path=(Get-LabPath $Context.install_root $file.path);sha256=$file.sha256;bytes=$file.bytes})}
    foreach($view in @('Registry32','Registry64')){foreach($name in @('WeaselRoot','ServerExecutable')){$ops.Add(@{kind='SetNewRegistryValue';view=$view;key=$Context.registry_root;name=$name;value=$(if($name -eq 'WeaselRoot'){$Context.install_root}else{'WeaselLabServer.exe'})})}}
    foreach($arch in @('x86','x64')){$ops.Add(@{kind='RegisterLabTsf';architecture=$arch;path=(Get-LabPath $Context.install_root $(if($arch -eq 'x86'){'x86/weasellab.dll'}else{'x64/weasellabx64.dll'}))})}
    $ops.Add(@{kind='EnableOwnProfile';profile=($Manifest.language+':'+$script:Clsid+$script:Profile);flags=0})
    foreach($name in @('DisplayName','InstallLocation','InstallationIdentity','UninstallString')){$ops.Add(@{kind='SetNewRegistryValue';view='Registry64';key=$Context.uninstall_key;name=$name;value=$uninstallValues[$name]})}
    $ops.Add(@{kind='WriteOwnershipReceipt';path=(Get-LabPath $Context.install_root '.weasel-lab-install.json')})
  }else{
    $ops.Add(@{kind='RequireLabStopped';path=(Get-LabPath $Context.install_root 'WeaselLabServer.exe')})
    $ops.Add(@{kind='DisableOwnProfile';profile=($Manifest.language+':'+$script:Clsid+$script:Profile);flags=1})
    foreach($arch in @('x86','x64')){$ops.Add(@{kind='UnregisterLabTsf';architecture=$arch;path=(Get-LabPath $Context.install_root $(if($arch -eq 'x86'){'x86/weasellab.dll'}else{'x64/weasellabx64.dll'}))})}
    foreach($view in @('Registry32','Registry64')){foreach($name in @('WeaselRoot','ServerExecutable')){$ops.Add(@{kind='DeleteOwnedRegistryValue';view=$view;key=$Context.registry_root;name=$name;value=$(if($name -eq 'WeaselRoot'){$Context.install_root}else{'WeaselLabServer.exe'})})}}
    foreach($name in @('DisplayName','InstallLocation','InstallationIdentity','UninstallString')){$ops.Add(@{kind='DeleteOwnedRegistryValue';view='Registry64';key=$Context.uninstall_key;name=$name;value=$uninstallValues[$name]})}
    foreach($view in @('Registry32','Registry64')){$ops.Add(@{kind='DeleteEmptyOwnedKey';view=$view;key=$Context.registry_root})}
    $ops.Add(@{kind='DeleteEmptyOwnedKey';view='Registry64';key=$Context.uninstall_key})
    foreach($file in $Manifest.files){$ops.Add(@{kind='DeleteOwnedFile';relative=$file.path;path=(Get-LabPath $Context.install_root $file.path);sha256=$file.sha256;bytes=$file.bytes})}
    $ops.Add(@{kind='DeleteOwnershipReceipt';path=(Get-LabPath $Context.install_root '.weasel-lab-install.json')})
    $ops.Add(@{kind='RemoveEmptyOwnedDirectories';path=$Context.install_root})
  }
  @{action=$Action;installation_identity=$script:InstallId;install_root=$Context.install_root;preserved_user_data=$Context.user_root;operations=$ops.ToArray();starts_server=$false;stops_server=$false;changes_os_default=$false;recursive_delete=$false;runtime_adapter_enabled=$script:ReviewedRuntimeAdapterEnabled}
}
function Test-LabPayload {
  param([Parameter(Mandatory)]$Manifest,[Parameter(Mandatory)][string]$Root,[switch]$Installed,[switch]$AllowMissing)
  if($AllowMissing -and -not $Installed){throw 'Only receipt-owned partial installations may have missing files'}
  $null=Assert-LabManifest $Manifest;Assert-LabNoReparse $Root
  $expected=[Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
  foreach($file in $Manifest.files){
    $path=Get-LabPath $Root $file.path;Assert-LabNoReparse $path
    $null=$expected.Add([IO.Path]::GetFullPath($path))
    if(-not [IO.File]::Exists($path)){if($AllowMissing){continue};throw ('Missing owned file: '+$file.path)}
    $bytes=[IO.File]::ReadAllBytes($path)
    if($bytes.LongLength -ne $file.bytes -or (Get-LabHash $bytes) -cne $file.sha256){throw ('Owned file modified: '+$file.path)}
  }
  if($Installed){$null=$expected.Add((Get-LabPath $Root '.weasel-lab-install.json'));$null=$expected.Add((Get-LabPath $Root '.weasel-lab-install.next.json'))}
  # Enumerate without following links; reject before entering each directory.
  $queue=[Collections.Generic.Queue[string]]::new();$queue.Enqueue([IO.Path]::GetFullPath($Root))
  while($queue.Count){$dir=$queue.Dequeue();Assert-LabNoReparse $dir;foreach($entry in [IO.Directory]::EnumerateFileSystemEntries($dir)){Assert-LabNoReparse $entry;if([IO.Directory]::Exists($entry)){$queue.Enqueue($entry)}elseif(-not $expected.Contains([IO.Path]::GetFullPath($entry))){throw 'Unmanifested file in payload/install root'}}}
  $marker=Get-LabPath $Root 'data/.weasel-lab-owner'
  if([IO.File]::Exists($marker)){if([IO.File]::ReadAllText($marker).Trim() -cne $script:InstallId){throw 'Shared ownership marker mismatch'}}elseif(-not $AllowMissing){throw 'Shared ownership marker missing'}
  $true
}
function Invoke-LabPlan {
  param([Parameter(Mandatory)]$Manifest,[Parameter(Mandatory)][string]$PayloadRoot,[ValidateSet('Install','Uninstall')][string]$Action='Install')
  # Check gate before any enumeration, compilation, process start or mutation.
  Assert-LabRuntimeGate
  if($Action -eq 'Uninstall'){Assert-LabUninstallProfileGate}
  $context=Get-LabNativeContext
  $plan=New-LabPlan -Manifest $Manifest -Context $context -Action $Action
  Invoke-LabNativeAdapter -Manifest $Manifest -PayloadRoot $PayloadRoot -Plan $plan -Context $context
}

# Kept private and unreachable while the source gate is false. Pure plan tests
# exercise policy; they do not call this native adapter or load any IME code.
function Invoke-LabNativeAdapter($Manifest,[string]$PayloadRoot,$Plan,$Context){
  if(-not $script:ReviewedRuntimeAdapterEnabled){throw 'Runtime adapter disabled'}
  if($Plan.action -eq 'Uninstall'){Assert-LabUninstallProfileGate}
  $principal=[Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
  if(-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)){throw 'Explicitly approved elevated controller required; no implicit UAC relaunch'}
  Assert-LabNoReparse $Context.install_root;Assert-LabNoReparse $Context.user_root
  $manifestHash=Get-LabManifestDigest $Manifest
  $receiptPath=Get-LabPath $Context.install_root '.weasel-lab-install.json'
  $nextReceiptPath=Get-LabPath $Context.install_root '.weasel-lab-install.next.json'
  $receipt=@{installation_identity=$script:InstallId;manifest_sha256=$manifestHash;manifest=$Manifest;status='installing';completed_operations=@();last_error=$null}
  $controller=[IO.Path]::Combine([Environment]::GetFolderPath('ProgramFiles'),'PowerShell','7','pwsh.exe')
  Assert-LabNoReparse $controller
  if(-not [IO.File]::Exists($controller)){throw 'Exact PowerShell 7 x64 uninstall controller prerequisite missing'}
  if($Plan.action -eq 'Install'){
    if([IO.Directory]::Exists($Context.install_root) -or [IO.File]::Exists($Context.install_root)){throw 'Fresh Lab destination required; no upgrades/replacement'}
    $null=Test-LabPayload -Manifest $Manifest -Root $PayloadRoot
    # Seed must have been independently staged/audited from the verified backup.
    # This installer never reads the old live user database or makes its own copy.
    if(-not [IO.File]::Exists((Get-LabPath $Context.user_root '.weasel-lab-owner')) -or [IO.File]::ReadAllText((Get-LabPath $Context.user_root '.weasel-lab-owner')).Trim() -cne $script:InstallId){throw 'Independent, reviewed Lab seed is required before installation'}
  }else{
    $receipt=Get-LabOwnedReceipt -Root $Context.install_root
    if($receipt.manifest_sha256 -cne $manifestHash){throw 'Caller manifest does not match owned receipt'}
  }
  # Refuse duplicate or foreign COM/profile ownership before any copy/write.
  $registered=@{x86=$false;x64=$false}
  foreach($arch in @('x86','x64')){
    $view=if($arch -eq 'x86'){[Microsoft.Win32.RegistryView]::Registry32}else{[Microsoft.Win32.RegistryView]::Registry64}
    foreach($hive in @([Microsoft.Win32.RegistryHive]::LocalMachine,[Microsoft.Win32.RegistryHive]::CurrentUser)){
      $base=[Microsoft.Win32.RegistryKey]::OpenBaseKey($hive,$view)
      try{
      $clsidKey=$base.OpenSubKey('Software\Classes\CLSID\'+$script:Clsid)
      if($null -ne $clsidKey){
        try{
          if($hive -eq [Microsoft.Win32.RegistryHive]::CurrentUser){throw 'Unexpected per-user merged COM registration; refuse machine install/uninstall through HKCR'}
          if($Plan.action -eq 'Install'){throw 'Lab COM identity already registered; no upgrade/overwrite'}
          $serverKey=$clsidKey.OpenSubKey('InprocServer32')
          if($null -eq $serverKey){throw 'COM ownership has no module path'}
          try{$expected=Get-LabPath $Context.install_root $(if($arch -eq 'x86'){'x86/weasellab.dll'}else{'x64/weasellabx64.dll'});if($serverKey.GetValue('') -ine $expected){throw 'COM registration points outside owned Lab installation'};if(-not [IO.File]::Exists($expected)){throw 'Registered owned module is missing; restore its exact manifest hash before cleanup'};$registered[$arch]=$true}finally{$serverKey.Dispose()}
        }finally{$clsidKey.Dispose()}
      }
      $mergedTipKey=$base.OpenSubKey('Software\Classes\Software\Microsoft\CTF\TIP\'+$script:Clsid)
      if($null -ne $mergedTipKey){$mergedTipKey.Dispose();throw 'Unexpected merged Classes TIP key; ownership cannot be established'}
      if($Plan.action -eq 'Install'){
        $tipKey=$base.OpenSubKey('Software\Microsoft\CTF\TIP\'+$script:Clsid)
        if($null -ne $tipKey){$tipKey.Dispose();throw 'Lab TIP identity already present'}
      }
      }finally{$base.Dispose()}
    }
  }
  # Preflight both private frontend registry views before the first mutation.
  foreach($op in $Plan.operations|Where-Object {$_.kind -in @('SetNewRegistryValue','DeleteOwnedRegistryValue')}){
    $base=[Microsoft.Win32.RegistryKey]::OpenBaseKey([Microsoft.Win32.RegistryHive]::LocalMachine,[Microsoft.Win32.RegistryView]$op.view)
    try{$key=$base.OpenSubKey($op.key);if($null -ne $key){try{$value=$key.GetValue($op.name,$null,[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames);if($Plan.action -eq 'Install' -and $null -ne $value){throw 'Existing Lab registry value; refuse overwrite'};if($Plan.action -eq 'Uninstall' -and $null -ne $value -and $value -cne $op.value){throw 'Registry ownership mismatch'}}finally{$key.Dispose()}}}finally{$base.Dispose()}
  }
  # No kill, restart, deployment, synchronization, service/default/startup change.
  # Any failure stops with explicit partial state. No automatic broad rollback.
  $receipt.status=if($Plan.action -eq 'Install'){'installing'}else{'uninstalling'}
  function Save-LabProgress {
    Assert-LabNoReparse $receiptPath;Assert-LabNoReparse $nextReceiptPath
    [IO.File]::WriteAllText($nextReceiptPath,($receipt|ConvertTo-Json -Depth 16),[Text.UTF8Encoding]::new($false))
    [IO.File]::Move($nextReceiptPath,$receiptPath,$true)
  }
  foreach($op in $Plan.operations){
    try {switch($op.kind){
      'CreateFreshInstallRoot' {[IO.Directory]::CreateDirectory($op.path)|Out-Null;Save-LabProgress}
      'CopyNewFile' {Assert-LabNoReparse $op.path;[IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($op.path))|Out-Null;[IO.File]::Copy((Get-LabPath $PayloadRoot $op.relative),$op.path,$false);if((Get-LabHash ([IO.File]::ReadAllBytes($op.path))) -cne $op.sha256){throw 'Copied file changed after preflight'}}
      'RequireLabStopped' {foreach($process in [Diagnostics.Process]::GetProcessesByName('WeaselLabServer')){try{if($process.MainModule.FileName -ieq $op.path){throw 'Stop Lab manually before uninstall; no process is stopped by this tool'}}finally{$process.Dispose()}}}
      {$_ -in @('SetNewRegistryValue','DeleteOwnedRegistryValue')} {
        $base=[Microsoft.Win32.RegistryKey]::OpenBaseKey([Microsoft.Win32.RegistryHive]::LocalMachine,[Microsoft.Win32.RegistryView]$op.view)
        try{if($op.kind -eq 'SetNewRegistryValue'){$key=$base.CreateSubKey($op.key);try{$key.SetValue($op.name,$op.value,[Microsoft.Win32.RegistryValueKind]::String)}finally{$key.Dispose()}}else{$key=$base.OpenSubKey($op.key,$true);if($null -ne $key){try{$key.DeleteValue($op.name,$false)}finally{$key.Dispose()}}}}finally{$base.Dispose()}
      }
      'DeleteEmptyOwnedKey' {
        $base=[Microsoft.Win32.RegistryKey]::OpenBaseKey([Microsoft.Win32.RegistryHive]::LocalMachine,[Microsoft.Win32.RegistryView]$op.view)
        try{$key=$base.OpenSubKey($op.key);$empty=$false;if($null -ne $key){try{$empty=($key.ValueCount -eq 0 -and $key.SubKeyCount -eq 0)}finally{$key.Dispose()}};if($empty){$base.DeleteSubKey($op.key,$false)}}finally{$base.Dispose()}
      }
      {$_ -in @('RegisterLabTsf','UnregisterLabTsf')} {
        if($op.kind -eq 'UnregisterLabTsf' -and -not $registered[$op.architecture]){break}
        $tool=[IO.Path]::Combine([Environment]::GetFolderPath('Windows'),$(if($op.architecture -eq 'x86'){'SysWOW64'}else{'System32'}),'regsvr32.exe')
        $psi=[Diagnostics.ProcessStartInfo]::new($tool);$psi.UseShellExecute=$false;$psi.CreateNoWindow=$true;$psi.WindowStyle=[Diagnostics.ProcessWindowStyle]::Hidden
        $psi.ArgumentList.Add('/s');if($op.kind -eq 'UnregisterLabTsf'){$psi.ArgumentList.Add('/u')};$psi.ArgumentList.Add($op.path)
        $child=[Diagnostics.Process]::Start($psi);$child.WaitForExit();try{if($child.ExitCode -ne 0){throw ('Lab registration failed, exit '+$child.ExitCode)}}finally{$child.Dispose()}
      }
      {$_ -in @('EnableOwnProfile','DisableOwnProfile')} {
        if(-not ('WeaselLab.InstallApi' -as [type])){Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; namespace WeaselLab { public static class InstallApi { [DllImport("input.dll", CharSet=CharSet.Unicode, SetLastError=true)] public static extern bool InstallLayoutOrTip(string profile, uint flags); } }'}
        if(-not [WeaselLab.InstallApi]::InstallLayoutOrTip($op.profile,[uint32]$op.flags)){throw 'Own profile operation failed; no default-selection fallback'}
      }
      'WriteOwnershipReceipt' {$receipt.status='complete';Save-LabProgress}
      'DeleteOwnedFile' {Assert-LabNoReparse $op.path;if([IO.File]::Exists($op.path)){$bytes=[IO.File]::ReadAllBytes($op.path);if((Get-LabHash $bytes) -cne $op.sha256){throw 'File changed after preflight'};[IO.File]::Delete($op.path)}}
      'DeleteOwnershipReceipt' {if([IO.File]::Exists($nextReceiptPath)){[IO.File]::Delete($nextReceiptPath)};[IO.File]::Delete($op.path)}
      'RemoveEmptyOwnedDirectories' {
        # Root checked and every payload file manifest-owned; never recursive delete.
        $dirs=@([IO.Directory]::EnumerateDirectories($op.path,'*',[IO.SearchOption]::AllDirectories)|Sort-Object Length -Descending)
        foreach($dir in $dirs){Assert-LabNoReparse $dir;[IO.Directory]::Delete($dir,$false)}
        [IO.Directory]::Delete($op.path,$false)
      }
      default {throw ('Unknown plan operation: '+$op.kind)}
    }
      $receipt.completed_operations+=@{kind=$op.kind;utc=[DateTime]::UtcNow.ToString('o')}
      if([IO.File]::Exists($receiptPath)){Save-LabProgress}
    }catch{
      $receipt.last_error=$_.Exception.Message
      if([IO.File]::Exists($receiptPath)){Save-LabProgress}
      throw
    }
  }
}
Export-ModuleMember -Function Get-LabHash,Get-LabPath,Assert-LabNoReparse,Assert-LabManifest,Assert-LabRuntimeGate,Assert-LabUninstallProfileGate,Get-LabManifestDigest,Get-LabOwnedReceipt,Get-LabNativeContext,New-LabPlan,Test-LabPayload,Invoke-LabPlan
