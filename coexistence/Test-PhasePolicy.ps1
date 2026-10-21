param([Parameter(Mandatory)][string]$EvidenceDirectory)
# Pure source policy, plans and immutable descriptor reads. No adapter, registry,
# token discovery, native directory helper, IME binary or profile API is invoked.
$ErrorActionPreference='Stop'
Import-Module ([IO.Path]::Combine($PSScriptRoot,'LabPackage.psm1')) -Force
$workspace=[IO.Path]::GetFullPath([IO.Path]::Combine($PSScriptRoot,'..','..','..'))
$out=[IO.Path]::GetFullPath($EvidenceDirectory)
if(-not $out.StartsWith($workspace+'\',[StringComparison]::OrdinalIgnoreCase) -or [IO.Directory]::Exists($out)){throw 'Fresh workspace evidence required'}
[IO.Directory]::CreateDirectory($out)|Out-Null
$results=[Collections.Generic.List[object]]::new()
function Check($Name,[bool]$Passed){$results.Add(@{name=$Name;passed=$Passed});if(-not $Passed){throw $Name}}
function Reject($Name,[scriptblock]$Code){$r=$false;try{& $Code|Out-Null}catch{$r=$true};Check $Name $r}
function Clone($Object){$Object|ConvertTo-Json -Depth 20|ConvertFrom-Json -AsHashtable}
$manifest=[IO.File]::ReadAllText([IO.Path]::Combine($workspace,'experiments','coexistence','trial-package-20261021-v1','package-manifest.json'))|ConvertFrom-Json
$seed=[IO.File]::ReadAllText([IO.Path]::Combine($workspace,'experiments','data-seed','PRIVATE','trial-seed-install-descriptor.json'))|ConvertFrom-Json
$context=@{install_root='C:\Program Files\WeaselLab\weasel-lab-0.17.4-lab1';install_x86_root='C:\Program Files (x86)\WeaselLab\weasel-lab-0.17.4-lab1';user_root='C:\Users\example\AppData\Roaming\Rime-WeaselLab';registry_root='Software\WeaselLab\Frontend';uninstall_key='Software\Microsoft\Windows\CurrentVersion\Uninstall\WeaselLab'}
$sid='S-1-5-21-1000000000-1000000000-1000000000-1001';$other='S-1-5-21-1-2-3-500'
$code=@{};foreach($f in $manifest.files|Where-Object path -in @('LabPackage.psm1','Manage-Lab.ps1')){$code[$f.path]=$f.sha256}
$now=[DateTimeOffset]::Parse('2030-01-01T00:00:00Z')
$common=@{Manifest=$manifest;Context=$context;Seed=$seed;TransactionId='9c82b471-3c53-4a62-8533-0350de99351a';TargetUserSid=$sid;ComputerName='EXAMPLE-PC';ExpiresUtc='2030-01-01T01:00:00Z';ReviewReference='PURE TEST ONLY - NEVER EXECUTE';SeedDescriptorSha256=('2'*64)}
$plans=@{};$specs=@{}
foreach($phase in @('Seed','Machine','Enable')){
  $plans[$phase]=New-LabPhasePlan -Manifest $manifest -Context $context -Seed $seed -Phase $phase
  $args=@{};foreach($k in $common.Keys){$args[$k]=$common[$k]}
  if($phase -ne 'Seed'){$args.SeedActionSpecSha256='3'*64};if($phase -eq 'Enable'){$args.MachineActionSpecSha256='4'*64}
  $specs[$phase]=New-LabPhaseSpec @args -Phase $phase
  $actor=if($phase -eq 'Machine'){$other}else{$sid};$admin=$phase -eq 'Machine'
  Check ($phase+' correct role accepts') (Assert-LabPhaseSpec -Spec $specs[$phase] -Manifest $manifest -Context $context -Seed $seed -Phase $phase -ActorSid $actor -IsAdmin $admin -ComputerName 'EXAMPLE-PC' -CodeHashes $code -Now $now)
  foreach($utc in @([string]$specs[$phase].expires_utc)){
    $serialized=Clone $specs[$phase];$serialized.expires_utc=$utc
    $decoded=$serialized|ConvertTo-Json -Depth 20|ConvertFrom-Json -DateKind String
    Check ($phase+' serialized UTC remains exact string '+$utc) ($decoded.expires_utc -is [string] -and $decoded.expires_utc -ceq $utc)
    Check ($phase+' serialized UTC accepts '+$utc) (Assert-LabPhaseSpec -Spec $decoded -Manifest $manifest -Context $context -Seed $seed -Phase $phase -ActorSid $actor -IsAdmin $admin -ComputerName 'EXAMPLE-PC' -CodeHashes $code -Now $now)
  }
  foreach($invalid in @('2029-12-31T23:00:00Z','2030-01-01T09:00:00+08:00','2030-01-02T01:00:00Z')){
    $serialized=Clone $specs[$phase];$serialized.expires_utc=$invalid
    $decoded=$serialized|ConvertTo-Json -Depth 20|ConvertFrom-Json -DateKind String
    Reject ($phase+' serialized expired/nonUTC/over24h refuses '+$invalid) {Assert-LabPhaseSpec -Spec $decoded -Manifest $manifest -Context $context -Seed $seed -Phase $phase -ActorSid $actor -IsAdmin $admin -ComputerName 'EXAMPLE-PC' -CodeHashes $code -Now $now}
  }
  Reject ($phase+' opposite privilege refuses') {Assert-LabPhaseSpec -Spec $specs[$phase] -Manifest $manifest -Context $context -Seed $seed -Phase $phase -ActorSid $actor -IsAdmin (-not $admin) -ComputerName 'EXAMPLE-PC' -CodeHashes $code -Now $now}
  $bad=Clone $specs[$phase];$bad.arbitrary_command='unsafe'
  Reject ($phase+' extra command refuses') {Assert-LabPhaseSpec -Spec $bad -Manifest $manifest -Context $context -Seed $seed -Phase $phase -ActorSid $actor -IsAdmin $admin -ComputerName 'EXAMPLE-PC' -CodeHashes $code -Now $now}
  $bad=Clone $specs[$phase];$bad.plan_sha256='9'*64
  Reject ($phase+' changed operations refuses') {Assert-LabPhaseSpec -Spec $bad -Manifest $manifest -Context $context -Seed $seed -Phase $phase -ActorSid $actor -IsAdmin $admin -ComputerName 'EXAMPLE-PC' -CodeHashes $code -Now $now}
  Reject ($phase+' wrong host refuses') {Assert-LabPhaseSpec -Spec $specs[$phase] -Manifest $manifest -Context $context -Seed $seed -Phase $phase -ActorSid $actor -IsAdmin $admin -ComputerName 'OTHER' -CodeHashes $code -Now $now}
  Check ($phase+' no server/default/sync') (-not $plans[$phase].starts_server -and -not $plans[$phase].stops_server -and -not $plans[$phase].changes_os_default -and -not $plans[$phase].sync)
}
foreach($phase in @('Seed','Enable')){Reject ($phase+' different user refuses') {Assert-LabPhaseSpec -Spec $specs[$phase] -Manifest $manifest -Context $context -Seed $seed -Phase $phase -ActorSid $other -IsAdmin $false -ComputerName 'EXAMPLE-PC' -CodeHashes $code -Now $now}}
Reject 'cross phase refuses' {Assert-LabPhaseSpec -Spec $specs.Seed -Manifest $manifest -Context $context -Seed $seed -Phase Enable -ActorSid $sid -IsAdmin $false -ComputerName 'EXAMPLE-PC' -CodeHashes $code -Now $now}
Reject 'expired spec refuses' {Assert-LabPhaseSpec -Spec $specs.Seed -Manifest $manifest -Context $context -Seed $seed -Phase Seed -ActorSid $sid -IsAdmin $false -ComputerName 'EXAMPLE-PC' -CodeHashes $code -Now $now.AddDays(1)}
$badCode=Clone $code;$badCode['LabPackage.psm1']='8'*64
Reject 'changed loaded code refuses' {Assert-LabPhaseSpec -Spec $specs.Seed -Manifest $manifest -Context $context -Seed $seed -Phase Seed -ActorSid $sid -IsAdmin $false -ComputerName 'EXAMPLE-PC' -CodeHashes $badCode -Now $now}
Check 'Seed exactly 336 copies plus two lifecycle operations' ($plans.Seed.operations.Count -eq 338 -and @($plans.Seed.operations|Where-Object kind -eq CopyNewSeedFile).Count -eq 336)
Check 'Seed owner copied last' (($plans.Seed.operations|Where-Object kind -eq CopyNewSeedFile)[-1].relative -ceq '.weasel-lab-owner')
Check 'Machine count matches protected receipt contract' ($plans.Machine.operations.Count -eq $manifest.files.Count+12)
Check 'Machine no seed/profile action' (@($plans.Machine.operations|Where-Object kind -in @('EnableOwnProfile','ImportIndependentSnapshotSeed','CopyNewSeedFile')).Count -eq 0)
Check 'Machine two protected fresh roots' (@($plans.Machine.operations|Where-Object kind -in @('CreateProtectedInstallRoot','CreateProtectedX86InstallRoot')).Count -eq 2)
foreach($path in @('x86/weasellab.dll','x86/weasellab.ime','WeaselLabSetup.exe')){Check ($path+' PFx86 mapping') ((Get-LabMachineFilePath $context $path).StartsWith($context.install_x86_root+'\',[StringComparison]::Ordinal))}
foreach($path in @('x64/weasellabx64.dll','WeaselLabServer.exe','rime.dll')){Check ($path+' PF64 mapping') ((Get-LabMachineFilePath $context $path).StartsWith($context.install_root+'\',[StringComparison]::Ordinal))}
Check 'both frontend registry views use 64-bit backend root' (@($plans.Machine.operations|Where-Object {$_.kind -eq 'SetNewRegistryValue' -and $_.name -eq 'WeaselRoot' -and $_.value -ceq $context.install_root}).Count -eq 2)
Check 'Enable only 0404 flags zero' ($plans.Enable.operations.Count -eq 3 -and $plans.Enable.operations[1].kind -eq 'EnableOwnProfile' -and $plans.Enable.operations[1].flags -eq 0 -and $plans.Enable.operations[1].profile.StartsWith('0404:'))
$source=[IO.File]::ReadAllText([IO.Path]::Combine($PSScriptRoot,'LabPackage.psm1'))
Check 'both exact action-spec JSON readers preserve date strings' ([regex]::Matches($source,'\$spec=\[Text.Encoding\]::UTF8.GetString\(\$bytes\)\|ConvertFrom-Json -DateKind String').Count -eq 2)
Check 'all five native imports restrict System32' ([regex]::Matches($source,'\[DllImport\(').Count -eq 5 -and [regex]::Matches($source,'\[DefaultDllImportSearchPaths\(DllImportSearchPath.System32\)\] \[DllImport\(').Count -eq 5)
foreach($op in $plans.Machine.operations|Where-Object kind -in @('CreateProtectedInstallRoot','CreateProtectedX86InstallRoot')){
  $sd=[Security.AccessControl.RawSecurityDescriptor]::new($op.sddl)
  Check ($op.kind+' protected owner and five rules') ($sd.Owner.Value -eq 'S-1-5-32-544' -and $sd.DiscretionaryAcl.Count -eq 5 -and ($sd.ControlFlags -band [Security.AccessControl.ControlFlags]::DiscretionaryAclProtected) -ne 0)
  foreach($ace in $sd.DiscretionaryAcl){$privileged=$ace.SecurityIdentifier.Value -in @('S-1-5-18','S-1-5-32-544');Check ($op.kind+' '+$ace.SecurityIdentifier.Value+' exact access') ($ace.AccessMask -eq $(if($privileged){2032127}else{1179817}))}
}
foreach($path in @('LabPackage.psm1','Manage-Lab.ps1','Test-PhasePolicy.ps1')){$errors=$null;$tokens=$null;$null=[Management.Automation.Language.Parser]::ParseFile([IO.Path]::Combine($PSScriptRoot,$path),[ref]$tokens,[ref]$errors);Check ($path+' parses') ($errors.Count -eq 0)}
$report=@{checks=$results.Count;passed=@($results|Where-Object passed).Count;results=$results.ToArray();native_adapter_called=$false;actual_install_writes=$false;plans=@{Seed=(Get-LabPlanDigest $plans.Seed);Machine=(Get-LabPlanDigest $plans.Machine);Enable=(Get-LabPlanDigest $plans.Enable)}}
[IO.File]::WriteAllText([IO.Path]::Combine($out,'results.json'),($report|ConvertTo-Json -Depth 8),[Text.UTF8Encoding]::new($false))
$report|Select-Object checks,passed,native_adapter_called,actual_install_writes|ConvertTo-Json
