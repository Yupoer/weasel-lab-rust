#requires -Version 7.5
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
$script:InstallId='{8089EBCF-BBAD-4B83-B260-6230F9671D2C}'
$script:Clsid='{7EC5F598-3354-4E6E-8FB5-2981D6B1EA65}'
$script:Profile='{4B15104A-50FE-4180-869A-73A46F958F28}'
# Default closed. Invoke-LabPlan opens only this invocation after validating the
# separately reviewed, hash-pinned exact action specification. A specification is
# not evidence of human approval by itself: the invoking operator must obtain the
# platform's exact action-time safety approval for its SHA256 and effects first.
$script:ReviewedRuntimeAdapterEnabled=$false
$script:ValidatedActionSpec=$null
$script:ValidatedActionSpecFileSha256=$null
$script:TrialTargetSid='S-1-5-21-507921405-1647877149-1801674531-43308'
$script:TrialTargetUserRoot='C:\Users\alex.shen\AppData\Roaming\Rime-WeaselLab'
$script:TrialHost='ALEX-SHEN'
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
  if(-not $script:ReviewedRuntimeAdapterEnabled -or $null -eq $script:ValidatedActionSpec){throw 'BLOCKED: supply a separately reviewed exact action specification and its approved SHA256; no generic runtime switch exists'}
}
function Assert-LabUninstallProfileGate {
  if(-not $script:ReviewedUninstallProfileGuardEnabled){throw 'BLOCKED: active/default Lab profile detection is not validated; no automatic profile/default switch is permitted'}
}
function Get-LabManifestDigest($Manifest){
  Get-LabHash ([Text.Encoding]::UTF8.GetBytes(($Manifest|ConvertTo-Json -Depth 12 -Compress)))
}
function ConvertTo-LabCanonicalValue($Value){
  if($null -eq $Value){return $null}
  if($Value -is [Collections.IDictionary]){
    $ordered=[ordered]@{}
    foreach($key in @($Value.Keys|Sort-Object -CaseSensitive)){$ordered[[string]$key]=ConvertTo-LabCanonicalValue $Value[$key]}
    return $ordered
  }
  if($Value -is [pscustomobject]){
    $ordered=[ordered]@{}
    foreach($key in @($Value.PSObject.Properties.Name|Sort-Object -CaseSensitive)){$ordered[$key]=ConvertTo-LabCanonicalValue $Value.$key}
    return $ordered
  }
  if($Value -is [Collections.IEnumerable] -and $Value -isnot [string]){
    $array=[Collections.Generic.List[object]]::new()
    foreach($item in $Value){$array.Add((ConvertTo-LabCanonicalValue $item))}
    return ,$array.ToArray()
  }
  $Value
}
function Get-LabPlanDigest($Plan){
  Get-LabHash ([Text.Encoding]::UTF8.GetBytes(((ConvertTo-LabCanonicalValue $Plan)|ConvertTo-Json -Depth 24 -Compress)))
}
function New-LabActionSpec {
  param([Parameter(Mandatory)]$Manifest,[Parameter(Mandatory)]$Context,
    [ValidateSet('Install','Uninstall')][string]$Action='Install',
    [Parameter(Mandatory)][string]$TargetUserSid,[Parameter(Mandatory)][string]$ComputerName,
    [Parameter(Mandatory)][string]$ExpiresUtc,[Parameter(Mandatory)][string]$ReviewReference,[string]$SeedDescriptorSha256='')
  if($TargetUserSid -cnotmatch '^S-1-5-21-(\d+-){3}\d+$' -or [string]::IsNullOrWhiteSpace($ComputerName) -or [string]::IsNullOrWhiteSpace($ReviewReference)){throw 'Explicit target user, host and review reference required'}
  $expiry=[DateTimeOffset]::Parse($ExpiresUtc,[Globalization.CultureInfo]::InvariantCulture)
  if($expiry.Offset -ne [TimeSpan]::Zero){throw 'Action expiry must include UTC timezone'}
  if($Action -eq 'Install' -and $SeedDescriptorSha256 -cnotmatch '^[0-9a-f]{64}$'){throw 'Install review must pin its separate candidate seed descriptor SHA256'}
  $plan=New-LabPlan -Manifest $Manifest -Context $Context -Action $Action
  $code=[ordered]@{}
  foreach($name in @('LabPackage.psm1','Manage-Lab.ps1')){
    $row=@($Manifest.files|Where-Object {$_.path -ceq $name})
    if($row.Count -ne 1){throw 'Exact controller/module manifest rows required'}
    $code[$name]=$row[0].sha256
  }
  @{format=1;product='WeaselLab';action=$Action;installation_identity=$script:InstallId;
    target_user_sid=$TargetUserSid;computer_name=$ComputerName;expires_utc=$expiry.ToString('o');review_reference=$ReviewReference;
    install_root=$Context.install_root;user_root=$Context.user_root;
    manifest_sha256=(Get-LabManifestDigest $Manifest);plan_sha256=(Get-LabPlanDigest $plan);code_sha256=$code;
    seed_descriptor_sha256=$SeedDescriptorSha256;
    starts_server=$false;changes_os_default=$false;touches_original=$false;copies_live_userdb=$false;
    scope='independent manual trial only; not production qualification';
    notice='This file alone does not grant consent. Obtain exact action-time approval for this specification SHA256 before invoking it.'}
}
function Assert-LabActionSpec {
  param([Parameter(Mandatory)]$Spec,[Parameter(Mandatory)]$Manifest,[Parameter(Mandatory)]$Context,
    [ValidateSet('Install','Uninstall')][string]$Action='Install',
    [Parameter(Mandatory)][string]$TargetUserSid,[Parameter(Mandatory)][string]$ComputerName,
    [Parameter(Mandatory)]$CodeHashes,[DateTimeOffset]$Now=[DateTimeOffset]::UtcNow)
  if($Spec.format -ne 1 -or $Spec.product -cne 'WeaselLab' -or $Spec.action -cne $Action -or $Spec.installation_identity -cne $script:InstallId){throw 'Exact action/product mismatch'}
  if($Spec.target_user_sid -cne $TargetUserSid -or $Spec.computer_name -cne $ComputerName){throw 'Action target user/host mismatch'}
  if($Spec.install_root -cne $Context.install_root -or $Spec.user_root -cne $Context.user_root){throw 'Action fixed-root mismatch'}
  $expiry=[DateTimeOffset]::Parse($Spec.expires_utc,[Globalization.CultureInfo]::InvariantCulture)
  if($expiry.Offset -ne [TimeSpan]::Zero -or $expiry -le $Now -or $expiry -gt $Now.AddHours(24)){throw 'Action specification expired or exceeds 24-hour review window'}
  if([string]::IsNullOrWhiteSpace($Spec.review_reference) -or $Spec.starts_server -ne $false -or $Spec.changes_os_default -ne $false -or $Spec.touches_original -ne $false -or $Spec.copies_live_userdb -ne $false){throw 'Unexpected or unreviewed action effects'}
  $expected=New-LabActionSpec -Manifest $Manifest -Context $Context -Action $Action -TargetUserSid $TargetUserSid -ComputerName $ComputerName -ExpiresUtc $Spec.expires_utc -ReviewReference $Spec.review_reference -SeedDescriptorSha256 $Spec.seed_descriptor_sha256
  if($Spec.manifest_sha256 -cne $expected.manifest_sha256 -or $Spec.plan_sha256 -cne $expected.plan_sha256){throw 'Action manifest/operation-plan changed'}
  foreach($name in @('LabPackage.psm1','Manage-Lab.ps1')){
    if($Spec.code_sha256.$name -cne $expected.code_sha256[$name] -or $CodeHashes[$name] -cne $expected.code_sha256[$name]){throw 'Action controller/module bytes changed'}
  }
  $true
}
function Test-LabTrialSeed {
  param([Parameter(Mandatory)]$Descriptor,[Parameter(Mandatory)][string]$Root,[Parameter(Mandatory)]$Context,[switch]$Source,[switch]$PhaseReceipt)
  if($Source -and $PhaseReceipt){throw 'Immutable seed source cannot contain runtime phase receipts'}
  $d=$Descriptor
  if($d.format -ne 1 -or $d.product -cne 'WeaselLab' -or $d.owner_marker.name -cne '.weasel-lab-owner' -or $d.owner_marker.utf8_no_bom_no_newline -cne $script:InstallId){throw 'Trial seed ownership mismatch'}
  $expectedRoot=if($Source){$d.source_root}else{$Context.user_root}
  if($Root -cne $expectedRoot -or $d.intended_root -cne $Context.user_root -or $d.sync_dir -cne ([IO.Path]::Combine($Context.user_root,'sync'))){throw 'Trial seed fixed user/sync root mismatch'}
  if($d.source_root -ieq $Context.user_root -or [IO.Path]::GetFileName($d.source_root) -cne 'user'){throw 'A separate immutable candidate user source is required'}
  if($d.installation_id -cnotmatch '^weasellab-[a-zA-Z0-9-]+$' -or $d.syncback -ne $false -or $d.original_ime_fallback -ne $false -or $d.automatic_sync_or_migration -ne $false){throw 'Trial seed sync isolation mismatch'}
  if($d.file_count -ne 336 -or $d.files.Count -ne 336 -or $d.database_count -ne 9 -or $d.database_bytes_equal_to_snapshot -ne $true -or $d.fresh_regular_copy -ne $true -or $d.no_hardlinks_created -ne $true){throw 'Trial seed initial database/copy evidence missing'}
  if($d.snapshot_manifest_sha256 -cnotmatch '^[0-9a-f]{64}$' -or $d.logical_snapshot_evidence_sha256 -cnotmatch '^[0-9a-f]{64}$'){throw 'Trial seed snapshot evidence missing'}
  foreach($base in @($Root,$d.source_root,$d.sync_dir)){
    if(-not [IO.Path]::IsPathFullyQualified($base) -or $base.StartsWith('\\') -or $base.Contains('%')){throw 'Trial seed local absolute root required'}
    Assert-LabNoReparse $base
  }
  $seen=[Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
  foreach($row in $d.files){
    $relative=([string]$row.relative_path).Replace('\','/')
    if(-not $seen.Add($relative) -or $row.sha256 -cnotmatch '^[0-9a-f]{64}$' -or $row.bytes -lt 0){throw 'Trial seed duplicate/invalid file row'}
    if((Get-LabPath $d.source_root $relative) -cne $row.source_absolute){throw 'Trial seed source path escaped reviewed source root'}
    $path=Get-LabPath $Root $relative;Assert-LabNoReparse $path
    if(-not [IO.File]::Exists($path)){throw 'Trial seed file missing'}
    $bytes=[IO.File]::ReadAllBytes($path)
    if($bytes.LongLength -ne $row.bytes -or (Get-LabHash $bytes) -cne $row.sha256){throw 'Trial seed file differs from exact reviewed candidate'}
  }
  if(-not $seen.Contains('.weasel-lab-owner') -or -not $seen.Contains('installation.yaml')){throw 'Trial seed ownership/installation config missing'}
  if([IO.File]::ReadAllText((Get-LabPath $Root '.weasel-lab-owner')) -cne $script:InstallId){throw 'Trial seed owner bytes changed'}
  $queue=[Collections.Generic.Queue[string]]::new();$queue.Enqueue($Root);$count=0
  while($queue.Count){$dir=$queue.Dequeue();Assert-LabNoReparse $dir;foreach($entry in [IO.Directory]::EnumerateFileSystemEntries($dir)){Assert-LabNoReparse $entry;if([IO.Directory]::Exists($entry)){$queue.Enqueue($entry)}else{$relative=[IO.Path]::GetRelativePath($Root,$entry).Replace('\','/');if($PhaseReceipt -and $relative -in @('.weasel-lab-phase.json','.weasel-lab-phase.next.json')){continue};$count++;if(-not $seen.Contains($relative)){throw 'Unreviewed extra file in initial trial seed'}}}}
  if($count -ne 336){throw 'Trial seed actual inventory mismatch'}
  $cfg=[IO.File]::ReadAllText((Get-LabPath $Root 'installation.yaml'))
  foreach($key in @('installation_id','sync_dir')){
    $rows=@([regex]::Matches($cfg,('(?m)^'+$key+'\s*:\s*(?<value>[^\r\n]*)')))
    if($rows.Count -ne 1){throw 'Ambiguous trial installation scalar'}
    $value=$rows[0].Groups['value'].Value|ConvertFrom-Json
    if($value -cne $d.$key){throw 'Trial installation scalar does not match reviewed identity/path'}
  }
  $true
}
function Get-LabMachineFilePath($Context,[string]$Relative){
  $root=$Context.install_root
  if($Context.ContainsKey('install_x86_root') -and ($Relative.StartsWith('x86/') -or $Relative -ceq 'WeaselLabSetup.exe')){$root=$Context.install_x86_root}
  Get-LabPath $root $Relative
}
function Get-LabOwnedReceipt {
  param([Parameter(Mandatory)][string]$Root,$Context=$null)
  if($null -ne $Context -and $Context.install_root -cne $Root){throw 'Receipt root/context mismatch'}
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
  $null=Test-LabPayload -Manifest $receipt.manifest -Root $Root -Installed -AllowMissing:($receipt.status -ne 'complete') -Context $Context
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
  # No persistent elevated uninstall command: this host has no durable PS7
  # controller, only an ephemeral user-cache tool runtime. Keep honest metadata
  # and receipts while removal remains failclosed on active/default uncertainty.
  $uninstallValues=@{DisplayName='Weasel Lab (Experimental)';InstallLocation=$Context.install_root;InstallationIdentity=$script:InstallId}
  if($Action -eq 'Install'){
    $ops.Add(@{kind='CreateFreshInstallRoot';path=$Context.install_root})
    foreach($file in $Manifest.files){$ops.Add(@{kind='CopyNewFile';relative=$file.path;path=(Get-LabPath $Context.install_root $file.path);sha256=$file.sha256;bytes=$file.bytes})}
    $ops.Add(@{kind='ImportIndependentSnapshotSeed';path=$Context.user_root;policy='fresh byte copies only; exact separately reviewed descriptor; no live source or sync'})
    foreach($view in @('Registry32','Registry64')){foreach($name in @('WeaselRoot','ServerExecutable')){$ops.Add(@{kind='SetNewRegistryValue';view=$view;key=$Context.registry_root;name=$name;value=$(if($name -eq 'WeaselRoot'){$Context.install_root}else{'WeaselLabServer.exe'})})}}
    foreach($arch in @('x86','x64')){$ops.Add(@{kind='RegisterLabTsf';architecture=$arch;path=(Get-LabPath $Context.install_root $(if($arch -eq 'x86'){'x86/weasellab.dll'}else{'x64/weasellabx64.dll'}))})}
    $ops.Add(@{kind='EnableOwnProfile';profile=($Manifest.language+':'+$script:Clsid+$script:Profile);flags=0})
    foreach($name in @('DisplayName','InstallLocation','InstallationIdentity')){$ops.Add(@{kind='SetNewRegistryValue';view='Registry64';key=$Context.uninstall_key;name=$name;value=$uninstallValues[$name]})}
    $ops.Add(@{kind='WriteOwnershipReceipt';path=(Get-LabPath $Context.install_root '.weasel-lab-install.json')})
  }else{
    $ops.Add(@{kind='RequireLabStopped';path=(Get-LabPath $Context.install_root 'WeaselLabServer.exe')})
    $ops.Add(@{kind='DisableOwnProfile';profile=($Manifest.language+':'+$script:Clsid+$script:Profile);flags=1})
    foreach($arch in @('x86','x64')){$ops.Add(@{kind='UnregisterLabTsf';architecture=$arch;path=(Get-LabPath $Context.install_root $(if($arch -eq 'x86'){'x86/weasellab.dll'}else{'x64/weasellabx64.dll'}))})}
    foreach($view in @('Registry32','Registry64')){foreach($name in @('WeaselRoot','ServerExecutable')){$ops.Add(@{kind='DeleteOwnedRegistryValue';view=$view;key=$Context.registry_root;name=$name;value=$(if($name -eq 'WeaselRoot'){$Context.install_root}else{'WeaselLabServer.exe'})})}}
    foreach($name in @('DisplayName','InstallLocation','InstallationIdentity')){$ops.Add(@{kind='DeleteOwnedRegistryValue';view='Registry64';key=$Context.uninstall_key;name=$name;value=$uninstallValues[$name]})}
    foreach($view in @('Registry32','Registry64')){$ops.Add(@{kind='DeleteEmptyOwnedKey';view=$view;key=$Context.registry_root})}
    $ops.Add(@{kind='DeleteEmptyOwnedKey';view='Registry64';key=$Context.uninstall_key})
    foreach($file in $Manifest.files){$ops.Add(@{kind='DeleteOwnedFile';relative=$file.path;path=(Get-LabPath $Context.install_root $file.path);sha256=$file.sha256;bytes=$file.bytes})}
    $ops.Add(@{kind='DeleteOwnershipReceipt';path=(Get-LabPath $Context.install_root '.weasel-lab-install.json')})
    $ops.Add(@{kind='RemoveEmptyOwnedDirectories';path=$Context.install_root})
  }
  @{action=$Action;installation_identity=$script:InstallId;install_root=$Context.install_root;preserved_user_data=$Context.user_root;operations=$ops.ToArray();starts_server=$false;stops_server=$false;changes_os_default=$false;recursive_delete=$false;runtime_adapter_enabled=$script:ReviewedRuntimeAdapterEnabled}
}
function Test-LabPayload {
  param([Parameter(Mandatory)]$Manifest,[Parameter(Mandatory)][string]$Root,[switch]$Installed,[switch]$AllowMissing,$Context=$null)
  if($null -ne $Context -and (-not $Installed -or $Context.install_root -cne $Root)){throw 'Distributed installed payload context mismatch'}
  if($AllowMissing -and -not $Installed){throw 'Only receipt-owned partial installations may have missing files'}
  $null=Assert-LabManifest $Manifest;Assert-LabNoReparse $Root
  $expected=[Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
  foreach($file in $Manifest.files){
    $path=if($null -ne $Context){Get-LabMachineFilePath $Context $file.path}else{Get-LabPath $Root $file.path};Assert-LabNoReparse $path
    $null=$expected.Add([IO.Path]::GetFullPath($path))
    if(-not [IO.File]::Exists($path)){if($AllowMissing){continue};throw ('Missing owned file: '+$file.path)}
    $bytes=[IO.File]::ReadAllBytes($path)
    if($bytes.LongLength -ne $file.bytes -or (Get-LabHash $bytes) -cne $file.sha256){throw ('Owned file modified: '+$file.path)}
  }
  if($Installed){$null=$expected.Add((Get-LabPath $Root '.weasel-lab-install.json'));$null=$expected.Add((Get-LabPath $Root '.weasel-lab-install.next.json'))}
  # Enumerate without following links; reject before entering each directory.
  $queue=[Collections.Generic.Queue[string]]::new();$queue.Enqueue([IO.Path]::GetFullPath($Root))
  if($null -ne $Context){Assert-LabNoReparse $Context.install_x86_root;if([IO.Directory]::Exists($Context.install_x86_root)){$queue.Enqueue($Context.install_x86_root)}elseif(-not $AllowMissing){throw 'Owned x86 install root missing'}}
  while($queue.Count){$dir=$queue.Dequeue();Assert-LabNoReparse $dir;foreach($entry in [IO.Directory]::EnumerateFileSystemEntries($dir)){Assert-LabNoReparse $entry;if([IO.Directory]::Exists($entry)){$queue.Enqueue($entry)}elseif(-not $expected.Contains([IO.Path]::GetFullPath($entry))){throw 'Unmanifested file in payload/install root'}}}
  $marker=Get-LabPath $Root 'data/.weasel-lab-owner'
  if([IO.File]::Exists($marker)){if([IO.File]::ReadAllText($marker).Trim() -cne $script:InstallId){throw 'Shared ownership marker mismatch'}}elseif(-not $AllowMissing){throw 'Shared ownership marker missing'}
  $true
}
function Invoke-LabPlan {
  param([Parameter(Mandatory)]$Manifest,[Parameter(Mandatory)][string]$PayloadRoot,[ValidateSet('Install','Uninstall')][string]$Action='Install',
    [string]$ActionSpecPath,[string]$ExpectedActionSpecSha256,[string]$SeedDescriptorPath)
  if($Action -eq 'Install'){throw 'v2 trial requires separate Seed, Machine and Enable phase actions; legacy combined installation is disabled'}
  # No generic enable flag. An absent or changed action specification fails before
  # target enumeration, compilation, process start or mutation. Exact approval is
  # obtained externally by the operator; this digest binds that reviewed action.
  if([string]::IsNullOrWhiteSpace($ActionSpecPath) -or $ExpectedActionSpecSha256 -cnotmatch '^[0-9a-f]{64}$'){Assert-LabRuntimeGate}
  Assert-LabNoReparse $ActionSpecPath
  $bytes=[IO.File]::ReadAllBytes($ActionSpecPath)
  if((Get-LabHash $bytes) -cne $ExpectedActionSpecSha256){throw 'Reviewed action specification bytes changed'}
  $spec=[Text.Encoding]::UTF8.GetString($bytes)|ConvertFrom-Json -DateKind String
  $context=Get-LabNativeContext
  $sid=[Security.Principal.WindowsIdentity]::GetCurrent().User.Value
  $code=@{}
  foreach($name in @('LabPackage.psm1','Manage-Lab.ps1')){$code[$name]=Get-LabHash ([IO.File]::ReadAllBytes([IO.Path]::Combine($PSScriptRoot,$name)))}
  $null=Assert-LabActionSpec -Spec $spec -Manifest $Manifest -Context $context -Action $Action -TargetUserSid $sid -ComputerName ([Environment]::MachineName) -CodeHashes $code
  if($Action -eq 'Uninstall'){Assert-LabUninstallProfileGate}
  $seed=$null
  if($Action -eq 'Install'){
    if([string]::IsNullOrWhiteSpace($SeedDescriptorPath)){throw 'Separate exact candidate seed descriptor required'}
    Assert-LabNoReparse $SeedDescriptorPath;$seedBytes=[IO.File]::ReadAllBytes($SeedDescriptorPath)
    if((Get-LabHash $seedBytes) -cne $spec.seed_descriptor_sha256){throw 'Reviewed seed descriptor bytes changed'}
    $seed=[Text.Encoding]::UTF8.GetString($seedBytes)|ConvertFrom-Json
    $null=Test-LabTrialSeed -Descriptor $seed -Root $seed.source_root -Context $context -Source
  }
  $plan=New-LabPlan -Manifest $Manifest -Context $context -Action $Action
  try{
    $script:ValidatedActionSpec=$spec;$script:ReviewedRuntimeAdapterEnabled=$true
    Invoke-LabNativeAdapter -Manifest $Manifest -PayloadRoot $PayloadRoot -Plan $plan -Context $context -Seed $seed
  }finally{$script:ReviewedRuntimeAdapterEnabled=$false;$script:ValidatedActionSpec=$null}
}

# Kept private and unreachable while the source gate is false. Pure plan tests
# exercise policy; they do not call this native adapter or load any IME code.
function Invoke-LabNativeAdapter($Manifest,[string]$PayloadRoot,$Plan,$Context,$Seed){
  Assert-LabRuntimeGate
  if($Plan.action -eq 'Uninstall'){Assert-LabUninstallProfileGate}
  $principal=[Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
  if(-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)){throw 'Explicitly approved elevated controller required; no implicit UAC relaunch'}
  $machinePhase=$Plan.ContainsKey('phase') -and $Plan.phase -eq 'Machine'
  Assert-LabNoReparse $Context.install_root
  if(-not $machinePhase){Assert-LabNoReparse $Context.user_root}
  $manifestHash=Get-LabManifestDigest $Manifest
  $receiptPath=Get-LabPath $Context.install_root '.weasel-lab-install.json'
  $nextReceiptPath=Get-LabPath $Context.install_root '.weasel-lab-install.next.json'
  $receipt=@{installation_identity=$script:InstallId;manifest_sha256=$manifestHash;manifest=$Manifest;status='installing';completed_operations=@();completed_seed_files=@();last_error=$null}
  if($machinePhase){$receipt.phase='Machine';$receipt.transaction_id=$script:ValidatedActionSpec.transaction_id;$receipt.target_user_sid=$script:TrialTargetSid;$receipt.target_user_root=$script:TrialTargetUserRoot;$receipt.install_x86_root=$Context.install_x86_root;$receipt.actor_sid=[Security.Principal.WindowsIdentity]::GetCurrent().User.Value;$receipt.action_spec_sha256=$script:ValidatedActionSpecFileSha256;$receipt.seed_action_spec_sha256=$script:ValidatedActionSpec.seed_action_spec_sha256}
  if($Plan.action -eq 'Install'){
    if([IO.Directory]::Exists($Context.install_root) -or [IO.File]::Exists($Context.install_root)){throw 'Fresh Lab destination required; no upgrades/replacement'}
    if($machinePhase){Assert-LabNoReparse $Context.install_x86_root;if([IO.Directory]::Exists($Context.install_x86_root) -or [IO.File]::Exists($Context.install_x86_root)){throw 'Fresh x86 Lab destination required; no upgrades/replacement'}}
    $null=Test-LabPayload -Manifest $Manifest -Root $PayloadRoot
    if(-not $machinePhase){
      if([IO.Directory]::Exists($Context.user_root) -or [IO.File]::Exists($Context.user_root)){throw 'Fresh independent Lab user destination required; preserve existing/partial seed for explicit recovery'}
      $null=Test-LabTrialSeed -Descriptor $Seed -Root $Seed.source_root -Context $Context -Source
    }
    $receipt.seed_descriptor_sha256=$script:ValidatedActionSpec.seed_descriptor_sha256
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
          try{$expected=Get-LabMachineFilePath $Context $(if($arch -eq 'x86'){'x86/weasellab.dll'}else{'x64/weasellabx64.dll'});if($serverKey.GetValue('') -ine $expected){throw 'COM registration points outside owned Lab installation'};if(-not [IO.File]::Exists($expected)){throw 'Registered owned module is missing; restore its exact manifest hash before cleanup'};$registered[$arch]=$true}finally{$serverKey.Dispose()}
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
    if($machinePhase){Protect-NewLabMachineFile $nextReceiptPath}
    [IO.File]::Move($nextReceiptPath,$receiptPath,$true)
  }
  foreach($op in $Plan.operations){
    try {switch($op.kind){
      'CreateFreshInstallRoot' {[IO.Directory]::CreateDirectory($op.path)|Out-Null;Save-LabProgress}
      'CreateProtectedInstallRoot' {New-LabProtectedInstallRoot $op.path;Save-LabProgress}
      'CreateProtectedX86InstallRoot' {New-LabProtectedInstallRoot $op.path}
      'CopyNewFile' {
        Assert-LabNoReparse $op.path;[IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($op.path))|Out-Null
        if($machinePhase){
          $data=[IO.File]::ReadAllBytes((Get-LabPath $PayloadRoot $op.relative));if((Get-LabHash $data) -cne $op.sha256){throw 'Machine source changed after preflight'}
          $stream=[IO.File]::Open($op.path,[IO.FileMode]::CreateNew,[IO.FileAccess]::Write,[IO.FileShare]::None)
          try{$stream.Write($data,0,$data.Length);$stream.Flush($true)}finally{$stream.Dispose()}
          Protect-NewLabMachineFile $op.path
        }else{[IO.File]::Copy((Get-LabPath $PayloadRoot $op.relative),$op.path,$false)}
        if((Get-LabHash ([IO.File]::ReadAllBytes($op.path))) -cne $op.sha256){throw 'Copied file changed after preflight'}
      }
      'ImportIndependentSnapshotSeed' {
        Assert-LabNoReparse $op.path
        if([IO.Directory]::Exists($op.path) -or [IO.File]::Exists($op.path)){throw 'Trial seed destination appeared after preflight'}
        [IO.Directory]::CreateDirectory($op.path)|Out-Null
        # Ownership marker is copied last: a partial seed is never marked ready.
        foreach($row in @($Seed.files|Sort-Object @{Expression={if($_.relative_path -eq '.weasel-lab-owner'){1}else{0}}},relative_path)){
          $relative=([string]$row.relative_path).Replace('\','/')
          $source=Get-LabPath $Seed.source_root $relative;$target=Get-LabPath $Context.user_root $relative
          Assert-LabNoReparse $source;Assert-LabNoReparse $target
          $bytes=[IO.File]::ReadAllBytes($source)
          if($bytes.LongLength -ne $row.bytes -or (Get-LabHash $bytes) -cne $row.sha256){throw 'Trial seed source changed after preflight'}
          [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($target))|Out-Null
          $stream=[IO.File]::Open($target,[IO.FileMode]::CreateNew,[IO.FileAccess]::Write,[IO.FileShare]::None)
          try{$stream.Write($bytes,0,$bytes.Length);$stream.Flush($true)}finally{$stream.Dispose()}
          if((Get-LabHash ([IO.File]::ReadAllBytes($target))) -cne $row.sha256){throw 'Trial seed target changed during import'}
          $receipt.completed_seed_files+=@{relative_path=$relative;sha256=$row.sha256}
          Save-LabProgress
        }
        $null=Test-LabTrialSeed -Descriptor $Seed -Root $Context.user_root -Context $Context
      }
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
        if($machinePhase){Assert-LabProtectedInstallRoot $Context.install_root;Assert-LabProtectedInstallRoot $Context.install_x86_root;Assert-LabProtectedMachineFile $op.path}
        if($op.kind -eq 'UnregisterLabTsf' -and -not $registered[$op.architecture]){break}
        $tool=[IO.Path]::Combine([Environment]::GetFolderPath('Windows'),$(if($op.architecture -eq 'x86'){'SysWOW64'}else{'System32'}),'regsvr32.exe')
        $psi=[Diagnostics.ProcessStartInfo]::new($tool);$psi.UseShellExecute=$false;$psi.CreateNoWindow=$true;$psi.WindowStyle=[Diagnostics.ProcessWindowStyle]::Hidden
        $psi.ArgumentList.Add('/s');if($op.kind -eq 'UnregisterLabTsf'){$psi.ArgumentList.Add('/u')};$psi.ArgumentList.Add($op.path)
        $child=[Diagnostics.Process]::Start($psi);$child.WaitForExit();try{if($child.ExitCode -ne 0){throw ('Lab registration failed, exit '+$child.ExitCode)}}finally{$child.Dispose()}
      }
      {$_ -in @('EnableOwnProfile','DisableOwnProfile')} {
        if(-not ('WeaselLab.InstallApi' -as [type])){Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; namespace WeaselLab { public static class InstallApi { [DefaultDllImportSearchPaths(DllImportSearchPath.System32)] [DllImport("input.dll", CharSet=CharSet.Unicode, SetLastError=true)] public static extern bool InstallLayoutOrTip(string profile, uint flags); } }'}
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
function Protect-NewLabMachineFile([string]$Path){
  Assert-LabNoReparse $Path
  $acl=[Security.AccessControl.FileSecurity]::new()
  $acl.SetSecurityDescriptorSddlForm('O:BAG:BAD:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FRFX;;;AU)(A;;FRFX;;;S-1-15-2-1)(A;;FRFX;;;S-1-15-2-2)')
  [IO.FileSystemAclExtensions]::SetAccessControl([IO.FileInfo]::new($Path),$acl)
  Assert-LabProtectedMachineFile $Path
}
function Assert-LabProtectedMachineFile([string]$Path){
  Assert-LabNoReparse $Path
  $acl=[IO.FileSystemAclExtensions]::GetAccessControl([IO.FileInfo]::new($Path))
  if(-not $acl.AreAccessRulesProtected -or $acl.GetOwner([Security.Principal.SecurityIdentifier]).Value -cne 'S-1-5-32-544'){throw 'Machine file must be protected and administrator-owned'}
  $expected=@{'S-1-5-18'=2032127;'S-1-5-32-544'=2032127;'S-1-5-11'=1179817;'S-1-15-2-1'=1179817;'S-1-15-2-2'=1179817};$rules=@($acl.GetAccessRules($true,$true,[Security.Principal.SecurityIdentifier]))
  if($rules.Count -ne 5){throw 'Unexpected protected machine-file ACL rule count'}
  foreach($rule in $rules){$sid=$rule.IdentityReference.Value;if(-not $expected.ContainsKey($sid) -or $rule.AccessControlType -ne [Security.AccessControl.AccessControlType]::Allow -or [int]$rule.FileSystemRights -ne $expected[$sid] -or [int]$rule.InheritanceFlags -ne 0 -or [int]$rule.PropagationFlags -ne 0 -or $rule.IsInherited){throw 'Protected machine-file ACL differs from reviewed policy'};$expected.Remove($sid)}
}
function Assert-LabSafeInstallParent([string]$Path){
  Assert-LabNoReparse $Path
  $acl=[IO.FileSystemAclExtensions]::GetAccessControl([IO.DirectoryInfo]::new($Path))
  $trusted=@('S-1-5-18','S-1-5-32-544')
  if($acl.GetOwner([Security.Principal.SecurityIdentifier]).Value -notin $trusted){throw 'Existing Lab family parent is not administratively owned; no ACL changes allowed'}
  $write=[Security.AccessControl.FileSystemRights]::Write -bor [Security.AccessControl.FileSystemRights]::Delete -bor [Security.AccessControl.FileSystemRights]::DeleteSubdirectoriesAndFiles -bor [Security.AccessControl.FileSystemRights]::ChangePermissions -bor [Security.AccessControl.FileSystemRights]::TakeOwnership
  foreach($rule in $acl.GetAccessRules($true,$true,[Security.Principal.SecurityIdentifier])){
    if($rule.AccessControlType -eq [Security.AccessControl.AccessControlType]::Allow -and $rule.IdentityReference.Value -notin $trusted -and ($rule.FileSystemRights -band $write) -ne 0 -and ($rule.PropagationFlags -band [Security.AccessControl.PropagationFlags]::InheritOnly) -eq 0){throw 'Existing Lab family parent permits nonadministrator replacement; leave its ACL untouched'}
  }
}
function Assert-LabProtectedInstallRoot([string]$Path){
  Assert-LabNoReparse $Path;Assert-LabSafeInstallParent ([IO.Path]::GetDirectoryName($Path))
  $acl=[IO.FileSystemAclExtensions]::GetAccessControl([IO.DirectoryInfo]::new($Path))
  if(-not $acl.AreAccessRulesProtected -or $acl.GetOwner([Security.Principal.SecurityIdentifier]).Value -cne 'S-1-5-32-544'){throw 'Machine Lab root must have protected administrator-owned ACL'}
  $expected=@{'S-1-5-18'=2032127;'S-1-5-32-544'=2032127;'S-1-5-11'=1179817;'S-1-15-2-1'=1179817;'S-1-15-2-2'=1179817}
  $rules=@($acl.GetAccessRules($true,$true,[Security.Principal.SecurityIdentifier]))
  if($rules.Count -ne 5){throw 'Unexpected machine Lab root ACL rule count'}
  foreach($rule in $rules){$sid=$rule.IdentityReference.Value;if(-not $expected.ContainsKey($sid) -or $rule.AccessControlType -ne [Security.AccessControl.AccessControlType]::Allow -or [int]$rule.FileSystemRights -ne $expected[$sid] -or [int]$rule.InheritanceFlags -ne 3 -or [int]$rule.PropagationFlags -ne 0 -or $rule.IsInherited){throw 'Machine Lab root ACL differs from reviewed protected policy'};$expected.Remove($sid)}
}
function New-LabProtectedInstallRoot([string]$Path){
  Assert-LabNoReparse $Path
  if([IO.Path]::GetFileName($Path) -cne 'weasel-lab-0.17.4-lab1' -or [IO.Path]::GetFileName([IO.Path]::GetDirectoryName($Path)) -cne 'WeaselLab'){throw 'Protected creation outside fixed Lab version root refused'}
  if(-not ('WeaselLab.ProtectedDirectory' -as [type])){
    Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
namespace WeaselLab {
 public static class ProtectedDirectory {
  [StructLayout(LayoutKind.Sequential)] struct SA { public int nLength; public IntPtr descriptor; [MarshalAs(UnmanagedType.Bool)] public bool inherit; }
  [DefaultDllImportSearchPaths(DllImportSearchPath.System32)] [DllImport("advapi32.dll", CharSet=CharSet.Unicode, SetLastError=true)] static extern bool ConvertStringSecurityDescriptorToSecurityDescriptor(string text,uint revision,out IntPtr descriptor,out uint size);
  [DefaultDllImportSearchPaths(DllImportSearchPath.System32)] [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)] static extern bool CreateDirectory(string path,ref SA attributes);
  [DefaultDllImportSearchPaths(DllImportSearchPath.System32)] [DllImport("kernel32.dll")] static extern IntPtr LocalFree(IntPtr value);
  public static void Create(string path) {
   IntPtr descriptor; uint size;
   if(!ConvertStringSecurityDescriptorToSecurityDescriptor("O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FRFX;;;AU)(A;OICI;FRFX;;;S-1-15-2-1)(A;OICI;FRFX;;;S-1-15-2-2)",1,out descriptor,out size)) throw new Win32Exception(Marshal.GetLastWin32Error());
   try { var attributes=new SA {nLength=Marshal.SizeOf<SA>(),descriptor=descriptor,inherit=false}; if(!CreateDirectory(path,ref attributes)) throw new Win32Exception(Marshal.GetLastWin32Error()); }
   finally {LocalFree(descriptor);}
  }
 }
}
'@
  }
  $parent=[IO.Path]::GetDirectoryName($Path)
  # Create only the missing NEW Lab family parent; never modify an existing ACL.
  if(-not [IO.Directory]::Exists($parent)){[WeaselLab.ProtectedDirectory]::Create($parent)}
  Assert-LabSafeInstallParent $parent
  [WeaselLab.ProtectedDirectory]::Create($Path) # atomic fresh creation + protected DACL
  Assert-LabProtectedInstallRoot $Path
}
function Get-LabPhaseContext([ValidateSet('Seed','Machine','Enable')][string]$Phase){
  if($Phase -eq 'Machine'){
    if(-not [Environment]::Is64BitOperatingSystem -or -not [Environment]::Is64BitProcess -or $PSVersionTable.PSVersion.Major -lt 7 -or [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString() -ne 'X64'){throw 'PowerShell 7 x64 on x64 Windows required'}
    # Deliberately never resolve or use the administrator's AppData.
    return @{install_root=[IO.Path]::Combine([Environment]::GetFolderPath('ProgramFiles'),'WeaselLab','weasel-lab-0.17.4-lab1');install_x86_root=[IO.Path]::Combine([Environment]::GetFolderPath('ProgramFilesX86'),'WeaselLab','weasel-lab-0.17.4-lab1');user_root=$script:TrialTargetUserRoot;registry_root='Software\WeaselLab\Frontend';uninstall_key='Software\Microsoft\Windows\CurrentVersion\Uninstall\WeaselLab'}
  }
  $context=Get-LabNativeContext
  $context.install_x86_root=[IO.Path]::Combine([Environment]::GetFolderPath('ProgramFilesX86'),'WeaselLab','weasel-lab-0.17.4-lab1')
  if($context.user_root -cne $script:TrialTargetUserRoot){throw 'Target user KnownFolder does not match reviewed alex root'}
  $context
}
function New-LabPhasePlan {
  param([Parameter(Mandatory)]$Manifest,[Parameter(Mandatory)]$Context,[Parameter(Mandatory)]$Seed,[ValidateSet('Seed','Machine','Enable')][string]$Phase)
  if($Context.user_root -cne $script:TrialTargetUserRoot -or $Seed.intended_root -cne $Context.user_root -or $Manifest.language -cne '0404' -or -not $Context.ContainsKey('install_x86_root') -or $Context.install_x86_root -ceq $Context.install_root -or [IO.Path]::GetFileName($Context.install_x86_root) -cne 'weasel-lab-0.17.4-lab1' -or [IO.Path]::GetFileName([IO.Path]::GetDirectoryName($Context.install_x86_root)) -cne 'WeaselLab'){throw 'Exact trial user/two architecture roots and 0404 profile required'}
  $full=New-LabPlan -Manifest $Manifest -Context $Context -Action Install
  $ops=[Collections.Generic.List[object]]::new()
  if($Phase -eq 'Machine'){
    foreach($op in $full.operations){
      if($op.kind -in @('ImportIndependentSnapshotSeed','EnableOwnProfile')){continue}
      if($op.kind -eq 'CreateFreshInstallRoot'){$op.kind='CreateProtectedInstallRoot';$op.sddl='O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FRFX;;;AU)(A;OICI;FRFX;;;S-1-15-2-1)(A;OICI;FRFX;;;S-1-15-2-2)';$op.create_missing_family_parent_only=$true;$ops.Add($op);$ops.Add(@{kind='CreateProtectedX86InstallRoot';path=$Context.install_x86_root;sddl=$op.sddl;create_missing_family_parent_only=$true});continue}
      if($op.kind -in @('CopyNewFile','RegisterLabTsf')){$relative=if($op.kind -eq 'CopyNewFile'){$op.relative}elseif($op.architecture -eq 'x86'){'x86/weasellab.dll'}else{'x64/weasellabx64.dll'};$op.path=Get-LabMachineFilePath $Context $relative}
      if($op.kind -eq 'RegisterLabTsf'){$op.registration_languages=@('0804','0404','0c04','1404','1004');$op.initially_enabled=$false;$op.category_count=16}
      $ops.Add($op)
    }
  }elseif($Phase -eq 'Seed'){
    if($Seed.files.Count -ne 336){throw 'Exact 336-file descriptor required'}
    $ops.Add(@{kind='CreateFreshUserSeedRoot';path=$Context.user_root})
    foreach($row in @($Seed.files|Sort-Object @{Expression={if($_.relative_path -eq '.weasel-lab-owner'){1}else{0}}},relative_path)){
      $relative=([string]$row.relative_path).Replace('\','/')
      if((Get-LabPath $Seed.source_root $relative) -cne $row.source_absolute){throw 'Seed source escapes descriptor root'}
      $ops.Add(@{kind='CopyNewSeedFile';relative=$relative;source=$row.source_absolute;path=(Get-LabPath $Context.user_root $relative);sha256=$row.sha256;bytes=$row.bytes})
    }
    $ops.Add(@{kind='WriteUserPhaseReceipt';path=(Get-LabPath $Context.user_root '.weasel-lab-phase.json')})
  }else{
    $ops.Add(@{kind='VerifyCompleteMachineAndSeedReceipts';machine_root=$Context.install_root;user_root=$Context.user_root})
    $ops.Add(@{kind='EnableOwnProfile';profile=('0404:'+$script:Clsid+$script:Profile);flags=0})
    $ops.Add(@{kind='WriteUserPhaseReceipt';path=(Get-LabPath $Context.user_root '.weasel-lab-phase.json')})
  }
  @{action='Install';phase=$Phase;installation_identity=$script:InstallId;target_user_sid=$script:TrialTargetSid;install_root=$Context.install_root;install_x86_root=$Context.install_x86_root;user_root=$Context.user_root;operations=$ops.ToArray();operator_role=$(if($Phase -eq 'Machine'){'elevated administrator'}else{'alex standard user'});writes_machine=($Phase -eq 'Machine');writes_user=($Phase -ne 'Machine');starts_server=$false;stops_server=$false;changes_os_default=$false;sync=$false;recursive_delete=$false}
}
function New-LabPhaseSpec {
  param([Parameter(Mandatory)]$Manifest,[Parameter(Mandatory)]$Context,[Parameter(Mandatory)]$Seed,[ValidateSet('Seed','Machine','Enable')][string]$Phase,
    [Parameter(Mandatory)][string]$TransactionId,[Parameter(Mandatory)][string]$TargetUserSid,[Parameter(Mandatory)][string]$ComputerName,
    [Parameter(Mandatory)][string]$ExpiresUtc,[Parameter(Mandatory)][string]$ReviewReference,[Parameter(Mandatory)][string]$SeedDescriptorSha256,
    [string]$SeedActionSpecSha256='',[string]$MachineActionSpecSha256='')
  if($TargetUserSid -cne $script:TrialTargetSid -or $ComputerName -cne $script:TrialHost){throw 'Phase target must be reviewed alex SID on ALEX-SHEN'}
  $null=[Guid]::ParseExact($TransactionId,'D')
  if($Phase -in @('Machine','Enable') -and $SeedActionSpecSha256 -cnotmatch '^[0-9a-f]{64}$'){throw 'Phase must bind exact Seed action specification'}
  if($Phase -eq 'Enable' -and $MachineActionSpecSha256 -cnotmatch '^[0-9a-f]{64}$'){throw 'Enable must bind exact Machine action specification'}
  if($Phase -eq 'Seed' -and ($SeedActionSpecSha256 -or $MachineActionSpecSha256)){throw 'Seed cannot inherit another phase action'}
  if($Phase -eq 'Machine' -and $MachineActionSpecSha256){throw 'Machine cannot authorize Enable'}
  $spec=New-LabActionSpec -Manifest $Manifest -Context $Context -Action Install -TargetUserSid $TargetUserSid -ComputerName $ComputerName -ExpiresUtc $ExpiresUtc -ReviewReference $ReviewReference -SeedDescriptorSha256 $SeedDescriptorSha256
  $plan=New-LabPhasePlan -Manifest $Manifest -Context $Context -Seed $Seed -Phase $Phase
  $spec.format=2;$spec.purpose='InstallPhase';$spec.phase=$Phase;$spec.transaction_id=$TransactionId;$spec.operator_role=$plan.operator_role;$spec.plan_sha256=Get-LabPlanDigest $plan
  $spec.seed_action_spec_sha256=$SeedActionSpecSha256;$spec.machine_action_spec_sha256=$MachineActionSpecSha256
  $spec.install_x86_root=$Context.install_x86_root
  $spec
}
function Assert-LabPhaseSpec {
  param([Parameter(Mandatory)]$Spec,[Parameter(Mandatory)]$Manifest,[Parameter(Mandatory)]$Context,[Parameter(Mandatory)]$Seed,
    [ValidateSet('Seed','Machine','Enable')][string]$Phase,[Parameter(Mandatory)][string]$ActorSid,[Parameter(Mandatory)][bool]$IsAdmin,
    [Parameter(Mandatory)][string]$ComputerName,[Parameter(Mandatory)]$CodeHashes,[DateTimeOffset]$Now=[DateTimeOffset]::UtcNow)
  if($Spec.format -ne 2 -or $Spec.purpose -cne 'InstallPhase' -or $Spec.phase -cne $Phase){throw 'Phase specification cannot cross phase boundaries'}
  if($Phase -eq 'Machine'){if(-not $IsAdmin){throw 'Machine phase requires explicitly approved elevated administrator'}}
  elseif($ActorSid -cne $script:TrialTargetSid -or $IsAdmin){throw 'Seed/Enable require alex standard-user token; another or elevated user is refused'}
  $expiry=[DateTimeOffset]::Parse($Spec.expires_utc,[Globalization.CultureInfo]::InvariantCulture)
  if($expiry.Offset -ne [TimeSpan]::Zero -or $expiry -le $Now -or $expiry -gt $Now.AddHours(24)){throw 'Phase specification expired or exceeds 24-hour review window'}
  $expected=New-LabPhaseSpec -Manifest $Manifest -Context $Context -Seed $Seed -Phase $Phase -TransactionId $Spec.transaction_id -TargetUserSid $script:TrialTargetSid -ComputerName $ComputerName -ExpiresUtc $Spec.expires_utc -ReviewReference $Spec.review_reference -SeedDescriptorSha256 $Spec.seed_descriptor_sha256 -SeedActionSpecSha256 $Spec.seed_action_spec_sha256 -MachineActionSpecSha256 $Spec.machine_action_spec_sha256
  if((Get-LabPlanDigest $Spec) -cne (Get-LabPlanDigest $expected)){throw 'Exact phase specification fields/target/code/operation plan changed'}
  foreach($name in @('LabPackage.psm1','Manage-Lab.ps1')){if($CodeHashes[$name] -cne $expected.code_sha256[$name]){throw 'Loaded phase controller/module differs from reviewed manifest'}}
  $true
}
function Save-LabUserPhaseReceipt($Receipt,[string]$Root){
  $path=Get-LabPath $Root '.weasel-lab-phase.json';$next=Get-LabPath $Root '.weasel-lab-phase.next.json'
  Assert-LabNoReparse $path;Assert-LabNoReparse $next
  [IO.File]::WriteAllText($next,($Receipt|ConvertTo-Json -Depth 16),[Text.UTF8Encoding]::new($false));[IO.File]::Move($next,$path,$true)
}
function Get-LabUserPhaseReceipt($Manifest,$Context,$Seed,$Spec){
  $path=Get-LabPath $Context.user_root '.weasel-lab-phase.json';$next=Get-LabPath $Context.user_root '.weasel-lab-phase.next.json'
  Assert-LabNoReparse $path;Assert-LabNoReparse $next
  if([IO.File]::Exists($next)){throw 'Pending user-phase journal requires explicit recovery'}
  $r=[IO.File]::ReadAllText($path)|ConvertFrom-Json
  if($r.installation_identity -cne $script:InstallId -or $r.transaction_id -cne $Spec.transaction_id -or $r.target_user_sid -cne $script:TrialTargetSid -or $r.user_root -cne $Context.user_root -or $r.manifest_sha256 -cne (Get-LabManifestDigest $Manifest) -or $r.seed_descriptor_sha256 -cne $Spec.seed_descriptor_sha256){throw 'User-phase receipt ownership/transaction mismatch'}
  if($r.phase -cne 'Seed' -or $r.status -cne 'complete' -or $r.action_spec_sha256 -cne $Spec.seed_action_spec_sha256 -or $r.completed_seed_files.Count -ne 336){throw 'Exact Seed phase is incomplete, already enabled or belongs to another action'}
  $null=Test-LabTrialSeed -Descriptor $Seed -Root $Context.user_root -Context $Context -PhaseReceipt
  $r
}
function Assert-LabUserComIsolation {
  foreach($view in @([Microsoft.Win32.RegistryView]::Registry32,[Microsoft.Win32.RegistryView]::Registry64)){
    $base=[Microsoft.Win32.RegistryKey]::OpenBaseKey([Microsoft.Win32.RegistryHive]::CurrentUser,$view)
    try{foreach($keyPath in @(('Software\Classes\CLSID\'+$script:Clsid),('Software\Classes\Software\Microsoft\CTF\TIP\'+$script:Clsid))){$key=$base.OpenSubKey($keyPath);if($null -ne $key){$key.Dispose();throw 'Unexpected per-user merged Lab COM/TIP shadow; refuse Enable'}}}finally{$base.Dispose()}
  }
}
function Assert-LabMachinePhaseReceipt($Manifest,$Context,$Spec){
  Assert-LabProtectedInstallRoot $Context.install_root;Assert-LabProtectedInstallRoot $Context.install_x86_root
  if([IO.File]::Exists((Get-LabPath $Context.install_root '.weasel-lab-install.next.json'))){throw 'Pending Machine journal requires explicit recovery'}
  Assert-LabProtectedMachineFile (Get-LabPath $Context.install_root '.weasel-lab-install.json')
  $r=Get-LabOwnedReceipt -Root $Context.install_root -Context $Context
  if($r.status -cne 'complete' -or $r.phase -cne 'Machine' -or $r.transaction_id -cne $Spec.transaction_id -or $r.target_user_sid -cne $script:TrialTargetSid -or $r.target_user_root -cne $Context.user_root -or $r.install_x86_root -cne $Context.install_x86_root -or $r.manifest_sha256 -cne (Get-LabManifestDigest $Manifest) -or $r.action_spec_sha256 -cne $Spec.machine_action_spec_sha256 -or $r.seed_action_spec_sha256 -cne $Spec.seed_action_spec_sha256 -or $r.seed_descriptor_sha256 -cne $Spec.seed_descriptor_sha256 -or [string]::IsNullOrWhiteSpace($r.actor_sid) -or $r.completed_operations.Count -ne ($Manifest.files.Count+12)){throw 'Exact protected Machine receipt is incomplete or belongs to another transaction/action'}
  foreach($arch in @('x86','x64')){
    $view=if($arch -eq 'x86'){[Microsoft.Win32.RegistryView]::Registry32}else{[Microsoft.Win32.RegistryView]::Registry64}
    $base=[Microsoft.Win32.RegistryKey]::OpenBaseKey([Microsoft.Win32.RegistryHive]::LocalMachine,$view)
    try{
      $key=$base.OpenSubKey('Software\Classes\CLSID\'+$script:Clsid+'\InprocServer32')
      if($null -eq $key){throw 'Machine Lab COM module missing'}
      try{$expected=Get-LabMachineFilePath $Context $(if($arch -eq 'x86'){'x86/weasellab.dll'}else{'x64/weasellabx64.dll'});Assert-LabProtectedMachineFile $expected;if($key.GetValue('') -cne $expected){throw 'Machine Lab COM module ownership changed'}}finally{$key.Dispose()}
      $key=$base.OpenSubKey($Context.registry_root);if($null -eq $key){throw 'Machine Lab frontend registry missing'}
      try{if($key.GetValue('WeaselRoot') -cne $Context.install_root -or $key.GetValue('ServerExecutable') -cne 'WeaselLabServer.exe'){throw 'Machine Lab frontend registry ownership changed'}}finally{$key.Dispose()}
    }finally{$base.Dispose()}
  }
  $true
}
function Invoke-LabPhase {
  param([Parameter(Mandatory)]$Manifest,[Parameter(Mandatory)][string]$PayloadRoot,[ValidateSet('Seed','Machine','Enable')][string]$Phase,
    [Parameter(Mandatory)][string]$ActionSpecPath,[Parameter(Mandatory)][string]$ExpectedActionSpecSha256,[Parameter(Mandatory)][string]$SeedDescriptorPath)
  if($ExpectedActionSpecSha256 -cnotmatch '^[0-9a-f]{64}$'){throw 'Exact externally approved phase specification SHA256 required'}
  Assert-LabNoReparse $ActionSpecPath;$bytes=[IO.File]::ReadAllBytes($ActionSpecPath)
  if((Get-LabHash $bytes) -cne $ExpectedActionSpecSha256){throw 'Reviewed phase specification bytes changed'}
  $spec=[Text.Encoding]::UTF8.GetString($bytes)|ConvertFrom-Json -DateKind String
  Assert-LabNoReparse $SeedDescriptorPath;$seedBytes=[IO.File]::ReadAllBytes($SeedDescriptorPath)
  if((Get-LabHash $seedBytes) -cne $spec.seed_descriptor_sha256){throw 'Exact phase seed descriptor bytes changed'}
  $seed=[Text.Encoding]::UTF8.GetString($seedBytes)|ConvertFrom-Json;$context=Get-LabPhaseContext $Phase
  $identity=[Security.Principal.WindowsIdentity]::GetCurrent();$actor=$identity.User.Value;$principal=[Security.Principal.WindowsPrincipal]::new($identity);$admin=$principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
  $code=@{};foreach($name in @('LabPackage.psm1','Manage-Lab.ps1')){$code[$name]=Get-LabHash ([IO.File]::ReadAllBytes([IO.Path]::Combine($PSScriptRoot,$name)))}
  $null=Assert-LabPhaseSpec -Spec $spec -Manifest $Manifest -Context $context -Seed $seed -Phase $Phase -ActorSid $actor -IsAdmin $admin -ComputerName ([Environment]::MachineName) -CodeHashes $code
  $null=Test-LabPayload -Manifest $Manifest -Root $PayloadRoot
  $plan=New-LabPhasePlan -Manifest $Manifest -Context $context -Seed $seed -Phase $Phase
  if($Phase -eq 'Machine'){
    # No seed target reads/writes, no user profile enablement in this phase.
    foreach($op in $plan.operations){if($op.kind -notin @('CreateProtectedInstallRoot','CreateProtectedX86InstallRoot','CopyNewFile','SetNewRegistryValue','RegisterLabTsf','WriteOwnershipReceipt')){throw 'Machine phase contains a user/unknown operation'}}
    try{$script:ValidatedActionSpec=$spec;$script:ValidatedActionSpecFileSha256=$ExpectedActionSpecSha256;$script:ReviewedRuntimeAdapterEnabled=$true;Invoke-LabNativeAdapter -Manifest $Manifest -PayloadRoot $PayloadRoot -Plan $plan -Context $context -Seed $null}
    finally{$script:ReviewedRuntimeAdapterEnabled=$false;$script:ValidatedActionSpec=$null;$script:ValidatedActionSpecFileSha256=$null}
    return
  }
  Assert-LabUserComIsolation
  if($Phase -eq 'Seed'){
    Assert-LabNoReparse $context.user_root
    if([IO.Directory]::Exists($context.user_root) -or [IO.File]::Exists($context.user_root)){throw 'Fresh user seed root required; no replacement/partial retry'}
    $null=Test-LabTrialSeed -Descriptor $seed -Root $seed.source_root -Context $context -Source
    $r=@{installation_identity=$script:InstallId;transaction_id=$spec.transaction_id;target_user_sid=$script:TrialTargetSid;actor_sid=$actor;user_root=$context.user_root;manifest_sha256=(Get-LabManifestDigest $Manifest);seed_descriptor_sha256=$spec.seed_descriptor_sha256;action_spec_sha256=$ExpectedActionSpecSha256;phase='Seed';status='preparing';completed_seed_files=@();last_error=$null}
    [IO.Directory]::CreateDirectory($context.user_root)|Out-Null;Save-LabUserPhaseReceipt $r $context.user_root
    try{
      foreach($op in $plan.operations|Where-Object kind -eq 'CopyNewSeedFile'){
        Assert-LabNoReparse $op.source;Assert-LabNoReparse $op.path;$data=[IO.File]::ReadAllBytes($op.source)
        if($data.LongLength -ne $op.bytes -or (Get-LabHash $data) -cne $op.sha256){throw 'Seed source changed after preflight'}
        [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($op.path))|Out-Null
        $stream=[IO.File]::Open($op.path,[IO.FileMode]::CreateNew,[IO.FileAccess]::Write,[IO.FileShare]::None)
        try{$stream.Write($data,0,$data.Length);$stream.Flush($true)}finally{$stream.Dispose()}
        if((Get-LabHash ([IO.File]::ReadAllBytes($op.path))) -cne $op.sha256){throw 'Seed byte copy changed'}
        $r.completed_seed_files+=@{relative_path=$op.relative;sha256=$op.sha256};Save-LabUserPhaseReceipt $r $context.user_root
      }
      $null=Test-LabTrialSeed -Descriptor $seed -Root $context.user_root -Context $context -PhaseReceipt
      $r.status='complete';Save-LabUserPhaseReceipt $r $context.user_root
    }catch{$r.last_error=$_.Exception.Message;Save-LabUserPhaseReceipt $r $context.user_root;throw}
  }else{
    $r=Get-LabUserPhaseReceipt -Manifest $Manifest -Context $context -Seed $seed -Spec $spec
    $null=Assert-LabMachinePhaseReceipt -Manifest $Manifest -Context $context -Spec $spec
    $r.phase='Enable';$r.status='enabling';$r|Add-Member -NotePropertyName enable_action_spec_sha256 -NotePropertyValue $ExpectedActionSpecSha256
    Save-LabUserPhaseReceipt $r $context.user_root
    try{
      if(-not ('WeaselLab.InstallApi' -as [type])){Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; namespace WeaselLab { public static class InstallApi { [DefaultDllImportSearchPaths(DllImportSearchPath.System32)] [DllImport("input.dll", CharSet=CharSet.Unicode, SetLastError=true)] public static extern bool InstallLayoutOrTip(string profile, uint flags); } }'}
      if(-not [WeaselLab.InstallApi]::InstallLayoutOrTip(('0404:'+$script:Clsid+$script:Profile),0)){throw 'alex Lab profile enablement failed; no fallback/default action'}
      $r.status='complete';Save-LabUserPhaseReceipt $r $context.user_root
    }catch{$r.last_error=$_.Exception.Message;Save-LabUserPhaseReceipt $r $context.user_root;throw}
  }
}
Export-ModuleMember -Function Get-LabHash,Get-LabPath,Assert-LabNoReparse,Assert-LabManifest,Assert-LabRuntimeGate,Assert-LabUninstallProfileGate,Get-LabManifestDigest,Get-LabPlanDigest,New-LabActionSpec,Assert-LabActionSpec,Test-LabTrialSeed,Get-LabOwnedReceipt,Get-LabNativeContext,New-LabPlan,Test-LabPayload,Invoke-LabPlan,Get-LabPhaseContext,New-LabPhasePlan,New-LabPhaseSpec,Assert-LabPhaseSpec,Invoke-LabPhase,Get-LabMachineFilePath
