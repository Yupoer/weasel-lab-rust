param([Parameter(Mandatory)][string]$InputsManifest,[Parameter(Mandatory)][string]$Destination)
# File staging and static PE inspection only. No executable/DLL/installer is run.
$ErrorActionPreference='Stop'
Import-Module ([IO.Path]::Combine($PSScriptRoot,'LabPackage.psm1')) -Force
$workspace=[IO.Path]::GetFullPath([IO.Path]::Combine($PSScriptRoot,'..','..','..'))
$dest=[IO.Path]::GetFullPath($Destination)
if(-not $dest.StartsWith($workspace+'\',[StringComparison]::OrdinalIgnoreCase)){throw 'Package must stay in task workspace'}
if([IO.Directory]::Exists($dest) -or [IO.File]::Exists($dest)){throw 'Fresh package destination required'}
Assert-LabNoReparse $dest
$inputs=[IO.File]::ReadAllText($InputsManifest)|ConvertFrom-Json
if($inputs.capslock_toggles_ascii -ne $false){throw 'Explicit Caps policy/source evidence required'}
$items=[Collections.Generic.List[object]]::new()
foreach($row in $inputs.files){$items.Add(@{path=[string]$row.path;source=[IO.Path]::GetFullPath([string]$row.source);expected_sha256=[string]$row.sha256})}
foreach($name in @('LabPackage.psm1','Manage-Lab.ps1')){
  $path=[IO.Path]::Combine($PSScriptRoot,$name)
  $items.Add(@{path=$name;source=$path;expected_sha256=(Get-LabHash ([IO.File]::ReadAllBytes($path)))})
}
$seen=[Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
$manifestFiles=[Collections.Generic.List[object]]::new()
foreach($row in $items){
  $null=Get-LabPath $dest $row.path
  if(-not $seen.Add($row.path)){throw 'Duplicate package path'}
  if(-not $row.source.StartsWith($workspace+'\',[StringComparison]::OrdinalIgnoreCase)){throw 'Sources must be staged in task workspace; never read live original data'}
  Assert-LabNoReparse $row.source
  $bytes=[IO.File]::ReadAllBytes($row.source);$hash=Get-LabHash $bytes
  if($hash -cne $row.expected_sha256){throw ('Input source hash mismatch: '+$row.path)}
  $file=@{path=$row.path;bytes=$bytes.LongLength;sha256=$hash}
  if([IO.Path]::GetExtension($row.path) -in @('.dll','.ime','.exe')){
    if($bytes.Length -lt 64 -or $bytes[0] -ne 77 -or $bytes[1] -ne 90){throw ('Not a PE image: '+$row.path)}
    $pe=[BitConverter]::ToInt32($bytes,60)
    if($pe -lt 64 -or $pe+26 -gt $bytes.Length -or [BitConverter]::ToUInt32($bytes,$pe) -ne 0x4550){throw 'Invalid PE header'}
    $machine=[BitConverter]::ToUInt16($bytes,$pe+4)
    $expected=if($row.path.StartsWith('x86/') -or $row.path -eq 'WeaselLabSetup.exe'){0x14c}else{0x8664}
    if($machine -ne $expected){throw ('Wrong PE machine: '+$row.path)}
    $file.pe_machine=('0x{0:X4}' -f $machine)
  }
  $manifestFiles.Add($file)
}
$owner=[Text.Encoding]::UTF8.GetBytes('{8089EBCF-BBAD-4B83-B260-6230F9671D2C}')
if(-not $seen.Add('data/.weasel-lab-owner')){throw 'Owner marker is generated, not supplied by input'}
$manifestFiles.Add(@{path='data/.weasel-lab-owner';bytes=$owner.Length;sha256=(Get-LabHash $owner)})
$manifest=@{format=1;product='WeaselLab';installation_identity='{8089EBCF-BBAD-4B83-B260-6230F9671D2C}';text_service_clsid='{7EC5F598-3354-4E6E-8FB5-2981D6B1EA65}';profile_guid='{4B15104A-50FE-4180-869A-73A46F958F28}';language='0404';set_os_default=$false;install_startup=$false;install_service=$false;install_legacy_imm=$false;capslock_toggles_ascii=$false;runtime_verified=$false;install_ready=$false;source_evidence=$inputs.source_evidence;files=$manifestFiles.ToArray()}
$null=Assert-LabManifest $manifest
# Preflight the entire manifest and all source hashes before creating any output.
$payload=[IO.Path]::Combine($dest,'payload');[IO.Directory]::CreateDirectory($payload)|Out-Null
foreach($row in $items){$path=Get-LabPath $payload $row.path;[IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($path))|Out-Null;[IO.File]::Copy($row.source,$path,$false)}
[IO.File]::WriteAllBytes((Get-LabPath $payload 'data/.weasel-lab-owner'),$owner)
$null=Test-LabPayload -Manifest $manifest -Root $payload
[IO.File]::WriteAllText([IO.Path]::Combine($dest,'package-manifest.json'),($manifest|ConvertTo-Json -Depth 10),[Text.UTF8Encoding]::new($false))
@{package=$dest;files=$manifestFiles.Count;runtime_verified=$false;install_ready=$false;executed_outputs=$false}|ConvertTo-Json
