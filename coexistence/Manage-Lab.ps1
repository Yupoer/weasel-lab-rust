param([ValidateSet('PlanInstall','PlanUninstall','Install','Uninstall')][string]$Action='PlanInstall',[string]$PackageDirectory,[string]$ActionSpecPath,[string]$ExpectedActionSpecSha256,[string]$SeedDescriptorPath)
$ErrorActionPreference='Stop'
Import-Module ([IO.Path]::Combine($PSScriptRoot,'LabPackage.psm1')) -Force
if($Action -in @('Install','Uninstall') -and ([string]::IsNullOrWhiteSpace($ActionSpecPath) -or $ExpectedActionSpecSha256 -cnotmatch '^[0-9a-f]{64}$')){
  # A default control-panel invocation cannot mutate without a separately pinned,
  # exact action specification. No implicit UAC or consent prompt is generated.
  Assert-LabRuntimeGate
}
$context=Get-LabNativeContext
if($Action -in @('PlanInstall','Install')){
  if(-not $PackageDirectory){throw 'Provide an independently staged package directory'}
  Assert-LabNoReparse $PackageDirectory
  $manifest=[IO.File]::ReadAllText([IO.Path]::Combine($PackageDirectory,'package-manifest.json'))|ConvertFrom-Json
  $null=Test-LabPayload -Manifest $manifest -Root ([IO.Path]::Combine($PackageDirectory,'payload'))
  if($Action -eq 'Install'){Invoke-LabPlan -Manifest $manifest -PayloadRoot ([IO.Path]::Combine($PackageDirectory,'payload')) -Action Install -ActionSpecPath $ActionSpecPath -ExpectedActionSpecSha256 $ExpectedActionSpecSha256 -SeedDescriptorPath $SeedDescriptorPath}
  else{New-LabPlan -Manifest $manifest -Context $context -Action Install|ConvertTo-Json -Depth 12}
}else{
  Assert-LabNoReparse $context.install_root
  $receipt=Get-LabOwnedReceipt -Root $context.install_root
  $manifest=$receipt.manifest
  if($Action -eq 'Uninstall'){Invoke-LabPlan -Manifest $manifest -PayloadRoot $context.install_root -Action Uninstall -ActionSpecPath $ActionSpecPath -ExpectedActionSpecSha256 $ExpectedActionSpecSha256}
  else{New-LabPlan -Manifest $manifest -Context $context -Action Uninstall|ConvertTo-Json -Depth 12}
}
