param([Parameter(Mandatory)][string]$EvidenceDirectory)
# Pure plans plus synthetic files only; no native runtime adapter, COM/registry,
# process discovery, IME code, user data, installation or registration is used.
$ErrorActionPreference='Stop'
Import-Module ([IO.Path]::Combine($PSScriptRoot,'LabPackage.psm1')) -Force
$workspace=[IO.Path]::GetFullPath([IO.Path]::Combine($PSScriptRoot,'..','..','..'))
$out=[IO.Path]::GetFullPath($EvidenceDirectory)
if(-not $out.StartsWith($workspace+'\',[StringComparison]::OrdinalIgnoreCase) -or [IO.Directory]::Exists($out)){throw 'Fresh task evidence directory required'}
[IO.Directory]::CreateDirectory($out)|Out-Null
$results=[Collections.Generic.List[object]]::new()
function Check([string]$Name,[bool]$Passed){$results.Add(@{name=$Name;passed=$Passed});if(-not $Passed){throw $Name}}
function Reject([string]$Name,[scriptblock]$Code){$rejected=$false;try{& $Code|Out-Null}catch{$rejected=$true};Check $Name $rejected}
function Clone($Object){$Object|ConvertTo-Json -Depth 12|ConvertFrom-Json}
$context=@{install_root='C:\Program Files\WeaselLab\weasel-lab-0.17.4-lab1';user_root='C:\Users\Synthetic\AppData\Roaming\Rime-WeaselLab';registry_root='Software\WeaselLab\Frontend';uninstall_key='Software\Microsoft\Windows\CurrentVersion\Uninstall\WeaselLab'}
$files=@(foreach($path in @('WeaselLabServer.exe','WeaselLabDeployer.exe','WeaselLabSetup.exe','rime.dll','WinSparkle.dll','start_service.bat','x86/weasellab.dll','x64/weasellabx64.dll','data/.weasel-lab-owner','LabPackage.psm1','Manage-Lab.ps1')){@{path=$path;bytes=0;sha256=('0'*64)}})
$manifest=@{format=1;product='WeaselLab';installation_identity='{8089EBCF-BBAD-4B83-B260-6230F9671D2C}';text_service_clsid='{7EC5F598-3354-4E6E-8FB5-2981D6B1EA65}';profile_guid='{4B15104A-50FE-4180-869A-73A46F958F28}';language='0404';set_os_default=$false;install_startup=$false;install_service=$false;install_legacy_imm=$false;files=$files}
Check 'valid manifest accepted' (Assert-LabManifest $manifest)
foreach($path in @('../Rime/a','a/../../b','C:/Rime/a','/Rime/a','a\\b','data/x:stream','data/foo.','data/foo /x','data/CON.txt','data/LPT1','a//b')){Reject ('reject '+$path) {Get-LabPath $context.install_root $path}}
foreach($property in @('set_os_default','install_startup','install_service','install_legacy_imm')){$bad=Clone $manifest;$bad.$property=$true;Reject ('forbid '+$property) {Assert-LabManifest $bad}}
$bad=Clone $manifest;$bad.files+=@{path='weaselx64.dll';bytes=0;sha256=('0'*64)};Reject 'old module basename refused' {Assert-LabManifest $bad}
$bad=Clone $manifest;$bad.files+=@{path='WEASELLABSERVER.EXE';bytes=0;sha256=('0'*64)};Reject 'case-insensitive duplicate refused' {Assert-LabManifest $bad}
$bad=Clone $manifest;$bad.text_service_clsid='{A3F4CDED-B1E9-41EE-9CA6-7B4D0DE6CB0A}';Reject 'old CLSID refused' {Assert-LabManifest $bad}
$badContext=Clone $context;$badContext.registry_root='Software\Rime';Reject 'old registry context refused' {New-LabPlan $manifest $badContext}
$badContext=Clone $context;$badContext.install_root='C:\Program Files\Rime\weasel-0.17.4';Reject 'old install root refused' {New-LabPlan $manifest $badContext}
$badContext=Clone $context;$badContext.user_root='C:\Users\Synthetic\AppData\Roaming\Rime';Reject 'old user data root refused' {New-LabPlan $manifest $badContext}
$install=New-LabPlan -Manifest $manifest -Context $context -Action Install
$uninstall=New-LabPlan -Manifest $manifest -Context $context -Action Uninstall
Check 'two architecture registration operations' (@($install.operations|Where-Object {$_.kind -eq 'RegisterLabTsf'}).Count -eq 2)
Check 'two private registry views' (@($install.operations|Where-Object {$_.kind -eq 'SetNewRegistryValue' -and $_.key -eq $context.registry_root}).Count -eq 4)
Check 'own uninstall metadata only' (@($install.operations|Where-Object {$_.kind -eq 'SetNewRegistryValue' -and $_.key -eq $context.uninstall_key}).Count -eq 3)
Check 'no nonexistent or ephemeral elevated uninstall command' (@($install.operations|Where-Object {$_.kind -eq 'SetNewRegistryValue' -and $_.name -eq 'UninstallString'}).Count -eq 0)
Check 'uninstall does not delete shared registry parent' (@($uninstall.operations|Where-Object {$_.kind -eq 'DeleteEmptyOwnedKey' -and $_.key -in @('Software\\Rime','Software\\WeaselLab')}).Count -eq 0)
Check 'enable own profile uses flags zero' (@($install.operations|Where-Object {$_.kind -eq 'EnableOwnProfile' -and $_.flags -eq 0 -and $_.profile.Contains($manifest.text_service_clsid)}).Count -eq 1)
Check 'uninstall refuses running Lab before operations' ($uninstall.operations[0].kind -eq 'RequireLabStopped')
Check 'uninstall exact manifest-owned files only' (@($uninstall.operations|Where-Object {$_.kind -eq 'DeleteOwnedFile'}).Count -eq $manifest.files.Count)
Check 'no user data delete or sync operation' (-not (($uninstall.operations|ConvertTo-Json -Depth 8).Contains($context.user_root)))
foreach($plan in @($install,$uninstall)){Check ($plan.action+' never starts/stops server or default or recursive deletion') (-not $plan.starts_server -and -not $plan.stops_server -and -not $plan.changes_os_default -and -not $plan.recursive_delete -and -not $plan.runtime_adapter_enabled)}
Reject 'runtime install adapter remains blocked' {Invoke-LabPlan -Manifest $manifest -PayloadRoot $out -Action Install}
Reject 'runtime uninstall adapter remains blocked' {Invoke-LabPlan -Manifest $manifest -PayloadRoot $out -Action Uninstall}
# End-to-end hash/ownership validation of synthetic data, not PE execution.
$payload=[IO.Path]::Combine($out,'synthetic-payload');[IO.Directory]::CreateDirectory($payload)|Out-Null
$real=Clone $manifest
foreach($file in $real.files){$path=Get-LabPath $payload $file.path;[IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($path))|Out-Null;$text=if($file.path -eq 'data/.weasel-lab-owner'){$manifest.installation_identity}else{'synthetic inert file '+$file.path};$bytes=[Text.Encoding]::UTF8.GetBytes($text);[IO.File]::WriteAllBytes($path,$bytes);$file.bytes=$bytes.Length;$file.sha256=Get-LabHash $bytes}
Check 'synthetic complete payload hashes pass' (Test-LabPayload -Manifest $real -Root $payload)
[IO.File]::WriteAllText((Get-LabPath $payload 'unowned.txt'),'foreign')
Reject 'unmanifested file prevents uninstall preflight' {Test-LabPayload -Manifest $real -Root $payload}
[IO.File]::Delete((Get-LabPath $payload 'unowned.txt'))
[IO.File]::WriteAllText((Get-LabPath $payload 'WeaselLabServer.exe'),'tampered')
Reject 'modified binary prevents ownership preflight' {Test-LabPayload -Manifest $real -Root $payload}
[IO.File]::Delete((Get-LabPath $payload 'WeaselLabServer.exe'))
Reject 'complete payload refuses missing binary' {Test-LabPayload -Manifest $real -Root $payload}
Check 'receipt-owned partial cleanup may enumerate missing files' (Test-LabPayload -Manifest $real -Root $payload -Installed -AllowMissing)
Reject 'missing-file tolerance cannot apply to source payload' {Test-LabPayload -Manifest $real -Root $payload -AllowMissing}
$receiptPath=Get-LabPath $payload '.weasel-lab-install.json'
$receipt=@{installation_identity=$real.installation_identity;manifest_sha256=(Get-LabManifestDigest $real);manifest=$real;status='complete';completed_operations=@();last_error=$null}
function Save-TestReceipt {[IO.File]::WriteAllText($receiptPath,($receipt|ConvertTo-Json -Depth 16))}
Save-TestReceipt
Reject 'public complete receipt preflight rejects missing binary' {Get-LabOwnedReceipt -Root $payload}
$receipt.status='installing';Save-TestReceipt
Check 'public installing receipt preflight permits missing owned binary' ((Get-LabOwnedReceipt -Root $payload).status -eq 'installing')
$receipt.status='uninstalling';Save-TestReceipt
Check 'public uninstalling receipt preflight permits missing owned binary' ((Get-LabOwnedReceipt -Root $payload).status -eq 'uninstalling')
$receipt.status='unknown';Save-TestReceipt
Reject 'public receipt rejects unknown partial status' {Get-LabOwnedReceipt -Root $payload}
$receipt.status='installing';$receipt.manifest_sha256=('0'*64);Save-TestReceipt
Reject 'public receipt rejects changed manifest digest' {Get-LabOwnedReceipt -Root $payload}
$receipt.manifest_sha256=Get-LabManifestDigest $real;Save-TestReceipt
[IO.File]::WriteAllText((Get-LabPath $payload '.weasel-lab-install.next.json'),(@{installation_identity='foreign';manifest_sha256=$receipt.manifest_sha256;manifest=$real}|ConvertTo-Json -Depth 16))
Reject 'public receipt rejects foreign pending journal' {Get-LabOwnedReceipt -Root $payload}
Reject 'uninstall profile-state gate remains failclosed' {Assert-LabUninstallProfileGate}
$controller=[IO.File]::ReadAllText([IO.Path]::Combine($PSScriptRoot,'Manage-Lab.ps1'))
Check 'public controller uses the shared receipt preflight' ($controller.Contains('Get-LabOwnedReceipt -Root $context.install_root') -and -not $controller.Contains('Test-LabPayload -Manifest $manifest -Root $context.install_root -Installed'))
$moduleSource=[IO.File]::ReadAllText([IO.Path]::Combine($PSScriptRoot,'LabPackage.psm1'))
Check 'native gate is source constant false' ($moduleSource.Contains('$script:ReviewedRuntimeAdapterEnabled=$false'))
Check 'native adapter also requires validated action context' ($moduleSource.Contains('$script:ValidatedActionSpec=$null') -and $moduleSource.Contains('Assert-LabActionSpec -Spec $spec'))
$sid='S-1-5-21-1-2-3-1001';$now=[DateTimeOffset]::Parse('2030-01-01T00:00:00Z')
$spec=New-LabActionSpec -Manifest $manifest -Context $context -Action Install -TargetUserSid $sid -ComputerName 'SYNTHETIC' -ExpiresUtc '2030-01-01T01:00:00Z' -ReviewReference 'synthetic-only-no-approval' -SeedDescriptorSha256 ('0'*64)
$code=@{'LabPackage.psm1'=('0'*64);'Manage-Lab.ps1'=('0'*64)}
Check 'exact synthetic action specification passes pure policy' (Assert-LabActionSpec -Spec $spec -Manifest $manifest -Context $context -Action Install -TargetUserSid $sid -ComputerName 'SYNTHETIC' -CodeHashes $code -Now $now)
$a=@{z=1;a=@{y=2;x=3};b=@(2,1)};$z=[ordered]@{b=@(2,1);a=[ordered]@{x=3;y=2};z=1}
Check 'operation digest is independent of map insertion order' ((Get-LabPlanDigest $a) -ceq (Get-LabPlanDigest $z))
foreach($mutation in @('action','target_user_sid','computer_name','install_root','user_root','manifest_sha256','plan_sha256','starts_server','changes_os_default','touches_original','copies_live_userdb')){
  $bad=Clone $spec
  if($mutation -in @('starts_server','changes_os_default','touches_original','copies_live_userdb')){$bad.$mutation=$true}else{$bad.$mutation='foreign'}
  Reject ('exact action rejects changed '+$mutation) {Assert-LabActionSpec -Spec $bad -Manifest $manifest -Context $context -Action Install -TargetUserSid $sid -ComputerName 'SYNTHETIC' -CodeHashes $code -Now $now}
}
Reject 'Install action cannot authorize Uninstall' {Assert-LabActionSpec -Spec $spec -Manifest $manifest -Context $context -Action Uninstall -TargetUserSid $sid -ComputerName 'SYNTHETIC' -CodeHashes $code -Now $now}
Reject 'expired exact action refused' {Assert-LabActionSpec -Spec $spec -Manifest $manifest -Context $context -TargetUserSid $sid -ComputerName 'SYNTHETIC' -CodeHashes $code -Now $now.AddHours(2)}
Reject 'action validity exceeds 24 hours refused' {Assert-LabActionSpec -Spec $spec -Manifest $manifest -Context $context -TargetUserSid $sid -ComputerName 'SYNTHETIC' -CodeHashes $code -Now $now.AddDays(-2)}
$changedCode=@{'LabPackage.psm1'=('1'*64);'Manage-Lab.ps1'=('0'*64)}
Reject 'loaded installer module differs from pinned package' {Assert-LabActionSpec -Spec $spec -Manifest $manifest -Context $context -TargetUserSid $sid -ComputerName 'SYNTHETIC' -CodeHashes $changedCode -Now $now}
Reject 'action spec file digest mismatch blocks before native context' {Invoke-LabPlan -Manifest $manifest -PayloadRoot $out -ActionSpecPath ([IO.Path]::Combine($PSScriptRoot,'Manage-Lab.ps1')) -ExpectedActionSpecSha256 ('0'*64)}
$sourceRoot=[IO.Path]::Combine($out,'synthetic-trial','user');[IO.Directory]::CreateDirectory($sourceRoot)|Out-Null
$seedContext=Clone $context;$seedContext.user_root=[IO.Path]::Combine($out,'Rime-WeaselLab')
$seedFiles=[Collections.Generic.List[object]]::new()
foreach($i in 0..333){$relative=('inert{0:D3}.txt' -f $i);$path=Get-LabPath $sourceRoot $relative;$bytes=[Text.Encoding]::UTF8.GetBytes(('synthetic '+$i));[IO.File]::WriteAllBytes($path,$bytes);$seedFiles.Add(@{relative_path=$relative;source_absolute=$path;bytes=$bytes.Length;sha256=(Get-LabHash $bytes)})}
$sync=[IO.Path]::Combine($seedContext.user_root,'sync');$seedId='weasellab-synthetic'
foreach($relative in @('.weasel-lab-owner','installation.yaml')){$path=Get-LabPath $sourceRoot $relative;$text=if($relative -eq '.weasel-lab-owner'){$manifest.installation_identity}else{'installation_id: '+($seedId|ConvertTo-Json -Compress)+"`nsync_dir: "+($sync|ConvertTo-Json -Compress)+"`n"};$bytes=[Text.Encoding]::UTF8.GetBytes($text);[IO.File]::WriteAllBytes($path,$bytes);$seedFiles.Add(@{relative_path=$relative;source_absolute=$path;bytes=$bytes.Length;sha256=(Get-LabHash $bytes)})}
$seed=@{format=1;product='WeaselLab';owner_marker=@{name='.weasel-lab-owner';utf8_no_bom_no_newline=$manifest.installation_identity};source_root=$sourceRoot;intended_root=$seedContext.user_root;sync_dir=$sync;installation_id=$seedId;file_count=336;files=$seedFiles.ToArray();database_count=9;database_bytes_equal_to_snapshot=$true;fresh_regular_copy=$true;no_hardlinks_created=$true;snapshot_manifest_sha256=('0'*64);logical_snapshot_evidence_sha256=('0'*64);syncback=$false;original_ime_fallback=$false;automatic_sync_or_migration=$false}
Check 'synthetic exact initial seed source passes without destination creation' (Test-LabTrialSeed -Descriptor $seed -Root $sourceRoot -Context $seedContext -Source)
foreach($key in @('intended_root','sync_dir','installation_id','file_count','database_count','database_bytes_equal_to_snapshot','syncback','automatic_sync_or_migration')){
  $bad=Clone $seed
  if($key -eq 'database_bytes_equal_to_snapshot'){$bad.$key=$false}elseif($key -in @('syncback','automatic_sync_or_migration')){$bad.$key=$true}elseif($key -in @('file_count','database_count')){$bad.$key=1}else{$bad.$key='foreign'}
  Reject ('seed refuses changed '+$key) {Test-LabTrialSeed -Descriptor $bad -Root $sourceRoot -Context $seedContext -Source}
}
$bad=Clone $seed;$bad.files[0].source_absolute='C:\foreign\inert000.txt';Reject 'seed source cannot escape reviewed source root' {Test-LabTrialSeed -Descriptor $bad -Root $sourceRoot -Context $seedContext -Source}
[IO.File]::WriteAllText((Get-LabPath $sourceRoot 'inert000.txt'),'tampered')
Reject 'seed source hash change fails before import' {Test-LabTrialSeed -Descriptor $seed -Root $sourceRoot -Context $seedContext -Source}
Check 'pure seed verification never creates target' (-not [IO.Directory]::Exists($seedContext.user_root))
Check 'both hives are preflighted before native COM effects' ($moduleSource.Contains('[Microsoft.Win32.RegistryHive]::LocalMachine,[Microsoft.Win32.RegistryHive]::CurrentUser') -and $moduleSource.Contains('Unexpected per-user merged COM registration'))
Check 'receipt persisted immediately after creating fresh root' ($moduleSource.Contains("'CreateFreshInstallRoot' {[IO.Directory]::CreateDirectory(`$op.path)|Out-Null;Save-LabProgress}"))
Check 'receipt update is an atomic same-directory move' ($moduleSource.Contains('[IO.File]::Move($nextReceiptPath,$receiptPath,$true)'))
$result=@{passed=$results.Count;failed=0;scope='pure plans and inert synthetic files only';runtime_adapter_called=$false;native_mutations=$false;checks=$results.ToArray()}
[IO.File]::WriteAllText([IO.Path]::Combine($out,'results.json'),($result|ConvertTo-Json -Depth 7))
$result|Select-Object passed,failed,scope,native_mutations|ConvertTo-Json
