param([ValidateSet('PlanInstall','PlanUninstall','Install','Uninstall')][string]$Action='PlanInstall',[string]$PackageDirectory)
$ErrorActionPreference='Stop'
Import-Module ([IO.Path]::Combine($PSScriptRoot,'LabPackage.psm1')) -Force
if($Action -in @('Install','Uninstall')){
  # Invoke before reading target roots: the source-level adapter gate is closed.
  # A caller cannot authorize runtime by passing a command-line flag.
  Assert-LabRuntimeGate
}
$context=Get-LabNativeContext
if($Action -in @('PlanInstall','Install')){
  if(-not $PackageDirectory){throw 'Provide an independently staged package directory'}
  Assert-LabNoReparse $PackageDirectory
  $manifest=[IO.File]::ReadAllText([IO.Path]::Combine($PackageDirectory,'package-manifest.json'))|ConvertFrom-Json
  $null=Test-LabPayload -Manifest $manifest -Root ([IO.Path]::Combine($PackageDirectory,'payload'))
  if($Action -eq 'Install'){Invoke-LabPlan -Manifest $manifest -PayloadRoot ([IO.Path]::Combine($PackageDirectory,'payload')) -Action Install}
  else{New-LabPlan -Manifest $manifest -Context $context -Action Install|ConvertTo-Json -Depth 12}
}else{
  Assert-LabNoReparse $context.install_root
  $receipt=[IO.File]::ReadAllText((Get-LabPath $context.install_root '.weasel-lab-install.json'))|ConvertFrom-Json
  $manifest=$receipt.manifest
  $null=Test-LabPayload -Manifest $manifest -Root $context.install_root -Installed
  if($Action -eq 'Uninstall'){Invoke-LabPlan -Manifest $manifest -PayloadRoot $context.install_root -Action Uninstall}
  else{New-LabPlan -Manifest $manifest -Context $context -Action Uninstall|ConvertTo-Json -Depth 12}
}
