param(
  [ValidateSet('x64','Win32')][string]$Platform='x64',
  [ValidateSet('Compile','Build')][string]$Stage='Compile',
  [switch]$CapsOsPassThrough,
  [Parameter(Mandatory)][string]$EvidenceDirectory,
  [Parameter(Mandatory)][string]$BoostRoot,
  [Parameter(Mandatory)][string]$DependencyDirectory,
  [string[]]$Projects=@('WeaselIPC','WeaselIPCServer','RimeWithWeasel','WeaselUI','WeaselTSF','WeaselIME','WeaselServer','WeaselDeployer','WeaselSetup')
)
# This invokes only Microsoft's compiler/linker targets. It never executes outputs,
# stock build.bat, generators, package scripts, a registration tool or an IME.
$ErrorActionPreference='Stop'
$source=[IO.Path]::GetFullPath([IO.Path]::Combine($PSScriptRoot,'..'))
$workspace=[IO.Path]::GetFullPath([IO.Path]::Combine($source,'..','..'))
$out=[IO.Path]::GetFullPath($EvidenceDirectory)
if(-not $out.StartsWith($workspace+'\',[StringComparison]::OrdinalIgnoreCase)){throw 'Evidence must stay within task workspace'}
if([IO.Directory]::Exists($out)){throw 'Use a fresh evidence directory; never overwrite previous evidence'}
$boost=[IO.Path]::GetFullPath($BoostRoot)
$deps=[IO.Path]::GetFullPath($DependencyDirectory)
foreach($dir in @($boost,$deps)){if(-not $dir.StartsWith($workspace+'\',[StringComparison]::OrdinalIgnoreCase)){throw 'Dependency must be staged within task workspace'}}
$allowed=@('WeaselIPC','WeaselIPCServer','RimeWithWeasel','WeaselUI','WeaselTSF','WeaselIME','WeaselServer','WeaselDeployer','WeaselSetup')
$audit=[Collections.Generic.List[object]]::new()
foreach($name in $Projects){
  if($name -notin $allowed){throw ('Unaudited project: '+$name)}
  $xml=[xml][IO.File]::ReadAllText([IO.Path]::Combine($source,$name,$name+'.vcxproj'))
  foreach($node in $xml.SelectNodes('//*[local-name()="Exec" or local-name()="Command" or local-name()="CustomBuild" or local-name()="CustomBuildStep"]')){
    if($node.InnerText.Trim().Length){throw ('Custom command requires review: '+$name+' '+$node.LocalName)}
  }
  foreach($node in $xml.SelectNodes('//*[local-name()="Import"]')){
    $import=$node.GetAttribute('Project')
    if($import -notmatch '^\$\(VCTargetsPath\)\\Microsoft\.Cpp\.(Default\.props|props|targets)$|^\.\.\\weasel\.props$|^\$\(UserRootDir\)\\Microsoft\.Cpp\.\$\(Platform\)\.user\.props$'){throw ('Unreviewed import: '+$import)}
  }
  foreach($node in $xml.SelectNodes('//*[local-name()="OutputFile"]')){
    if($node.InnerText -ne '$(OutDir)$(TargetName)$(TargetExt)'){throw ('Output identity mismatch: '+$name)}
  }
  $audit.Add(@{project=$name;commands='none';imports='official Cpp + local version properties; user/Directory.Build imports disabled';output_identity_checked=$true})
}
[IO.Directory]::CreateDirectory($out)|Out-Null
$images=[IO.Path]::Combine($out,'artifacts',$Platform);[IO.Directory]::CreateDirectory($images)|Out-Null
$empty=[IO.Path]::Combine($out,'empty-userprops');[IO.Directory]::CreateDirectory($empty)|Out-Null
$temp=[IO.Path]::Combine($out,'temp');[IO.Directory]::CreateDirectory($temp)|Out-Null
[IO.File]::WriteAllText([IO.Path]::Combine($out,'source-audit.json'),($audit.ToArray()|ConvertTo-Json -Depth 5))
function Local-Git([string[]]$Arguments){
  $git=[Diagnostics.ProcessStartInfo]::new('git');$git.WorkingDirectory=$source;$git.UseShellExecute=$false;$git.CreateNoWindow=$true;$git.RedirectStandardOutput=$true;$git.RedirectStandardError=$true
  foreach($arg in $Arguments){$git.ArgumentList.Add($arg)}
  $process=[Diagnostics.Process]::Start($git);$stdout=$process.StandardOutput.ReadToEndAsync();$stderr=$process.StandardError.ReadToEndAsync();$process.WaitForExit()
  if($process.ExitCode -ne 0){throw $stderr.GetAwaiter().GetResult()};$stdout.GetAwaiter().GetResult()
}
$inputPaths=@((Local-Git @('ls-files','--cached','--others','--exclude-standard')).Split([char]10)|ForEach-Object {$_.TrimEnd([char]13)}|Where-Object {$_ -match '\.(cpp|h|hpp|rc|def|vcxproj|props|manifest)$'})
$inputPaths+=@('weasel.props','include/rime_api.h','include/rime_api_deprecated.h','include/rime_api_stdbool.h','include/rime_levers_api.h')
$inputs=@(foreach($relative in @($inputPaths|Sort-Object -Unique)){
  $path=[IO.Path]::Combine($source,$relative.Replace('/','\'));if(-not [IO.File]::Exists($path)){continue}
  $hash=[Security.Cryptography.SHA256]::Create();try{@{relative_path=$relative;sha256=([BitConverter]::ToString($hash.ComputeHash([IO.File]::ReadAllBytes($path)))).Replace('-','').ToLowerInvariant()}}finally{$hash.Dispose()}
})
$dependencyInputs=@(foreach($path in [IO.Directory]::EnumerateFiles($deps,'*.lib')){
  $hash=[Security.Cryptography.SHA256]::Create();try{@{absolute_path=$path;sha256=([BitConverter]::ToString($hash.ComputeHash([IO.File]::ReadAllBytes($path)))).Replace('-','').ToLowerInvariant()}}finally{$hash.Dispose()}
})
[IO.File]::WriteAllText([IO.Path]::Combine($out,'build-inputs.json'),(@{source_commit=(Local-Git @('rev-parse','HEAD')).Trim();source_status=(Local-Git @('status','--porcelain'));source_files=$inputs;dependency_libraries=$dependencyInputs;boost_root=$boost;platform=$Platform;stage=$Stage;caps_os_passthrough=$CapsOsPassThrough.IsPresent;outputs_executed=$false}|ConvertTo-Json -Depth 8))
$vswhere='C:\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe'
if(-not [IO.File]::Exists($vswhere)){throw 'Visual Studio discovery prerequisite missing'}
$vsInstall=& $vswhere -latest -products '*' -requires Microsoft.Component.MSBuild -property installationPath
if($LASTEXITCODE -ne 0 -or -not $vsInstall){throw 'Microsoft MSBuild prerequisite missing'}
$msbuild=[IO.Path]::Combine($vsInstall.Trim(),'MSBuild','Current','Bin','MSBuild.exe')
if(-not [IO.File]::Exists($msbuild)){throw 'Microsoft MSBuild prerequisite missing'}
$results=[Collections.Generic.List[object]]::new()
foreach($name in $Projects){
  if($name -eq 'WeaselSetup' -and $Platform -ne 'Win32'){continue} # Upstream controller has Win32 configurations only.
  $target=if($Stage -eq 'Compile'){'PrepareForBuild;ClCompile;ResourceCompile'}else{'Build'}
  $psi=[Diagnostics.ProcessStartInfo]::new($msbuild);$psi.UseShellExecute=$false;$psi.CreateNoWindow=$true
  $psi.WindowStyle=[Diagnostics.ProcessWindowStyle]::Hidden;$psi.WorkingDirectory=$source
  $psi.RedirectStandardOutput=$true;$psi.RedirectStandardError=$true
  $psi.Environment['TEMP']=$temp;$psi.Environment['TMP']=$temp
  $psi.ArgumentList.Add(('/p:LabCapsOsPassThrough='+$CapsOsPassThrough.IsPresent.ToString().ToLowerInvariant()))
  foreach($arg in @([IO.Path]::Combine($source,$name,$name+'.vcxproj'),'/nologo','/m:1','/nr:false','/v:minimal',('/t:'+$target),'/p:Configuration=Release',('/p:Platform='+$Platform),'/p:PlatformToolset=v143','/p:PLATFORM_TOOLSET=v143','/p:WindowsTargetPlatformVersion=10.0.26100.0',('/p:SolutionDir='+$source+'\'),('/p:OutDir='+$images+'\'),('/p:BOOST_ROOT='+$boost),('/p:LabDependencyDir='+$deps),('/p:ForceImportBeforeCppTargets='+[IO.Path]::Combine($PSScriptRoot,'CompileOnly.props')),'/p:BuildProjectReferences=false','/p:ImportDirectoryBuildProps=false','/p:ImportDirectoryBuildTargets=false','/p:PreBuildEventUseInBuild=false','/p:PreLinkEventUseInBuild=false','/p:PostBuildEventUseInBuild=false',('/p:UserRootDir='+$empty+'\'))){$psi.ArgumentList.Add($arg)}
  $started=[DateTime]::UtcNow;$child=[Diagnostics.Process]::Start($psi)
  [IO.File]::WriteAllText([IO.Path]::Combine($out,'active-project.json'),(@{project=$name;platform=$Platform;stage=$Stage;pid=$child.Id;started_utc=$started.ToString('o')}|ConvertTo-Json))
  $stdout=$child.StandardOutput.ReadToEndAsync();$stderr=$child.StandardError.ReadToEndAsync()
  $child.WaitForExit()
  $log=$stdout.GetAwaiter().GetResult()+$stderr.GetAwaiter().GetResult()
  [IO.File]::WriteAllText([IO.Path]::Combine($out,$name+'.log'),$log)
  $results.Add(@{project=$name;platform=$Platform;stage=$Stage;exit_code=$child.ExitCode;elapsed_seconds=([DateTime]::UtcNow-$started).TotalSeconds})
  [IO.File]::WriteAllText([IO.Path]::Combine($out,'results.json'),($results.ToArray()|ConvertTo-Json -Depth 6))
  if($child.ExitCode -ne 0){throw ('MSBuild failed; inspect '+[IO.Path]::Combine($out,$name+'.log'))}
  if($Stage -eq 'Build'){
    $expectedName=switch($name){
      'WeaselTSF' {if($Platform -eq 'x64'){'weasellabx64.dll'}else{'weasellab.dll'}}
      'WeaselIME' {if($Platform -eq 'x64'){'weasellabx64.ime'}else{'weasellab.ime'}}
      'WeaselServer' {'WeaselLabServer.exe'}
      'WeaselDeployer' {'WeaselLabDeployer.exe'}
      'WeaselSetup' {'WeaselLabSetup.exe'}
      default {$name+'.lib'}
    }
    $expected=[IO.Path]::Combine($images,$expectedName)
    if(-not [IO.File]::Exists($expected) -or ([IO.FileInfo]::new($expected)).Length -eq 0){throw ('Target returned success without actual expected artifact: '+$expected)}
  }
}
$files=@(foreach($path in [IO.Directory]::EnumerateFiles($images,'*',[IO.SearchOption]::AllDirectories)){
  $bytes=[IO.File]::ReadAllBytes($path);$sha=[Security.Cryptography.SHA256]::Create()
  $row=@{absolute_path=$path;bytes=$bytes.LongLength;sha256=([BitConverter]::ToString($sha.ComputeHash($bytes))).Replace('-','').ToLowerInvariant()}
  if([IO.Path]::GetExtension($path) -in @('.dll','.ime','.exe')){
    if($bytes.Length -lt 64 -or $bytes[0] -ne 77 -or $bytes[1] -ne 90){throw ('Not PE: '+$path)}
    $pe=[BitConverter]::ToInt32($bytes,60);$machine=[BitConverter]::ToUInt16($bytes,$pe+4)
    $expected=if($Platform -eq 'x64'){0x8664}else{0x14c};if($machine -ne $expected){throw ('Wrong PE architecture: '+$path)}
    $row.pe_machine=('0x{0:X4}' -f $machine)
  }
  $row
})
[IO.File]::WriteAllText([IO.Path]::Combine($out,'artifacts.json'),(ConvertTo-Json -InputObject $files -Depth 6))
@{passed=$results.Count;platform=$Platform;stage=$Stage;actual_files=$files.Count;outputs_executed=$false;evidence=$out}|ConvertTo-Json
