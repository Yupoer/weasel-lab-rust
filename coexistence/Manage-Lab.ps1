param([ValidateSet('PlanInstall','PlanUninstall','Install','Uninstall')][string]$Action='PlanInstall',[ValidateSet('Seed','Machine','Enable')][string]$Phase,[string]$PackageDirectory,[string]$ActionSpecPath,[string]$ExpectedActionSpecSha256,[string]$SeedDescriptorPath)
$ErrorActionPreference='Stop'
Import-Module ([IO.Path]::Combine($PSScriptRoot,'LabPackage.psm1')) -Force
if($Action -in @('Install','Uninstall') -and ([string]::IsNullOrWhiteSpace($ActionSpecPath) -or $ExpectedActionSpecSha256 -cnotmatch '^[0-9a-f]{64}$')){
  # A default control-panel invocation cannot mutate without a separately pinned,
  # exact action specification. No implicit UAC or consent prompt is generated.
  Assert-LabRuntimeGate
}
if($Action -in @('PlanInstall','Install')){
  if(-not $Phase -or -not $SeedDescriptorPath){throw 'Install/PlanInstall requires explicit Seed, Machine or Enable phase and pinned seed descriptor'}
  if(-not $PackageDirectory){throw 'Provide an independently staged package directory'}
  Assert-LabNoReparse $PackageDirectory
  $manifest=[IO.File]::ReadAllText([IO.Path]::Combine($PackageDirectory,'package-manifest.json'))|ConvertFrom-Json
  $null=Test-LabPayload -Manifest $manifest -Root ([IO.Path]::Combine($PackageDirectory,'payload'))
  if($Action -eq 'Install'){Invoke-LabPhase -Manifest $manifest -PayloadRoot ([IO.Path]::Combine($PackageDirectory,'payload')) -Phase $Phase -ActionSpecPath $ActionSpecPath -ExpectedActionSpecSha256 $ExpectedActionSpecSha256 -SeedDescriptorPath $SeedDescriptorPath}
  else{$context=Get-LabPhaseContext $Phase;Assert-LabNoReparse $SeedDescriptorPath;$seed=[IO.File]::ReadAllText($SeedDescriptorPath)|ConvertFrom-Json;New-LabPhasePlan -Manifest $manifest -Context $context -Seed $seed -Phase $Phase|ConvertTo-Json -Depth 14}
}else{
  $context=Get-LabNativeContext
  Assert-LabNoReparse $context.install_root
  $receipt=Get-LabOwnedReceipt -Root $context.install_root
  $manifest=$receipt.manifest
  if($Action -eq 'Uninstall'){Invoke-LabPlan -Manifest $manifest -PayloadRoot $context.install_root -Action Uninstall -ActionSpecPath $ActionSpecPath -ExpectedActionSpecSha256 $ExpectedActionSpecSha256}
  else{New-LabPlan -Manifest $manifest -Context $context -Action Uninstall|ConvertTo-Json -Depth 12}
}
