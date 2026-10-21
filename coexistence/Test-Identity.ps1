param([string]$Output='C:\Users\alex.shen\Documents\Codex\2026-10-20\task-3\experiments\coexistence\STATIC-CHECKS.json')
$ErrorActionPreference='Stop'
$root=[IO.Path]::GetFullPath([IO.Path]::Combine($PSScriptRoot,'..'))
function Source($p){[IO.File]::ReadAllText([IO.Path]::Combine($root,$p))}
$checks=[Collections.Generic.List[object]]::new()
function Check($name,[bool]$pass){$checks.Add(@{name=$name;passed=$pass});if(-not $pass){throw ('Identity check failed: '+$name)}}
$identity=Source 'coexistence\identity.json'|ConvertFrom-Json
$header=Source 'include\WeaselLabIdentity.h'
foreach($entry in @(@('CLSID','text_service_clsid'),@('PROFILE','profile_guid'),@('LANGBAR','langbar_guid'),@('DISPLAY','display_attribute_guid'),@('PRESERVED_KEY','preserved_key_guid'))){
 $line=($header.Split([char]10)|Where-Object {$_.StartsWith('#define WEASEL_LAB_'+$entry[0]+'_INIT ')})
 $n=@([regex]::Matches($line,'0x([a-fA-F0-9]+)')|ForEach-Object {[Convert]::ToUInt32($_.Groups[1].Value,16)})
 Check ($entry[0]+' has complete initializer') ($n.Count -eq 11)
 $bytes=[byte[]](@([BitConverter]::GetBytes([uint32]$n[0]))+@([BitConverter]::GetBytes([uint16]$n[1]))+@([BitConverter]::GetBytes([uint16]$n[2]))+@($n[3..10]|ForEach-Object {[byte]$_}))
 $actual=[Guid]::new($bytes).ToString('B').ToUpperInvariant()
 Check ($entry[0]+' matches manifest') ($actual -eq $identity.($entry[1]))
}
$allGuids=@($identity.text_service_clsid,$identity.profile_guid,$identity.langbar_guid,$identity.display_attribute_guid,$identity.preserved_key_guid,$identity.installation_identity)
Check 'all six private identities distinct' (@($allGuids|Select-Object -Unique).Count -eq 6)
Check 'no original COM/profile identity' ($allGuids -notcontains '{A3F4CDED-B1E9-41EE-9CA6-7B4D0DE6CB0A}' -and $allGuids -notcontains '{3D02CAB6-2B8E-4781-BA20-1C9267529467}')
foreach($p in @('WeaselTSF\Globals.cpp','WeaselSetup\imesetup.cpp')){
 $s=Source $p
 Check ($p+' shared CLSID/profile') ($s.Contains('c_clsidTextService = WEASEL_LAB_CLSID_INIT') -and $s.Contains('c_guidProfile = WEASEL_LAB_PROFILE_INIT'))
}
$ipc=Source 'include\WeaselIPC.h'
Check 'independent pipe and window' ($ipc.Contains('L"WeaselLabNamedPipe"') -and $ipc.Contains('L"WeaselLabIPCWindow_1.0"'))
Check 'independent instance mutex' ((Source 'WeaselIPCServer\WeaselServerImpl.cpp').Contains('(WEASEL-LAB)Furandoru-'))
Check 'independent service' ((Source 'WeaselServer\WeaselService.h').Contains('WeaselLabInputService'))
$utility=Source 'RimeWithWeasel\WeaselUtility.cpp'
Check 'fixed user path no registry alias' ($utility.Contains('%APPDATA%\\Rime-WeaselLab') -and -not $utility.Contains('RegQueryValueEx'))
Check 'user and shared ownership markers required' ($utility.Contains('return RequireLabRoot(fs::path(path));') -and $utility.Contains('return RequireLabRoot(fs::path(path).remove_filename().append("data"));') -and $utility.Contains('owner != WEASEL_LAB_INSTALL_ID'))
Check 'data reparse points refused' ($utility.Contains('FILE_ATTRIBUTE_REPARSE_POINT'))
$constants=Source 'include\WeaselConstants.h'
Check 'registry is separate product subtree' ($constants.Contains('L"Software\\WeaselLab\\Frontend"') -and $constants.Contains('L"Software\\WeaselLab"'))
Check 'separate logs' ((Source 'include\WeaselUtility.h').Contains('%LOCALAPPDATA%\\WeaselLab\\logs'))
Check 'no default-enable API' (-not (Source 'WeaselSetup\imesetup.cpp').Contains('EnableLanguageProfileByDefault'))
Check 'RegisterProfile not enabled by default' ((Source 'WeaselTSF\Register.cpp').Contains('hkl, 0, FALSE, 0)'))
Check 'upstream updater not initialized' (-not (Source 'WeaselServer\WeaselServerApp.cpp').Contains('win_sparkle_init();'))
Check 'manual update fails closed' ((Source 'WeaselServer\WeaselServerApp.h').Contains('separately validated Lab package'))
$setup=Source 'WeaselSetup\imesetup.cpp'
Check 'setup install/uninstall gated' (([regex]::Matches($setup,'#ifndef WEASEL_LAB_VALIDATED_INSTALLER')).Count -eq 2)
Check 'system copy refuses overwrites' ($setup.Contains('CopyFileW(src.c_str(), dest.c_str(), TRUE)') -and -not $setup.Contains('MOVEFILE_DELAY_UNTIL_REBOOT'))
Check 'NSIS packaging blocked' ((Source 'output\install.nsi').Contains('!error "Weasel Lab installer is blocked'))
foreach($p in @('output\install.bat','output\uninstall.bat','output\rime-install-config.bat','output\rime-install.bat')){Check ($p+' disabled') ((Source $p).Contains('exit /b 5'))}
foreach($entry in @(@('WeaselServer','WeaselLabServer'),@('WeaselDeployer','WeaselLabDeployer'),@('WeaselSetup','WeaselLabSetup'))){
 $p=$entry[0]+'\'+$entry[0]+'.vcxproj';$s=Source $p;$xml=[xml]$s
 Check ($p+' basename') ($s.Contains('<TargetName>'+$entry[1]+'</TargetName>'))
 foreach($node in $xml.SelectNodes('//*[local-name()="OutputFile"]')){Check ($p+' actual Link.OutputFile '+$node.ParentNode.ParentNode.Condition) ($node.InnerText -eq '$(OutDir)$(TargetName)$(TargetExt)')}
}
foreach($p in @('WeaselTSF\WeaselTSF.vcxproj','WeaselIME\WeaselIME.vcxproj')){ $s=Source $p;$xml=[xml]$s;Check ($p+' unique modules') ($s.Contains('<TargetName>weasellab') -and -not $s.Contains('<TargetName>weasel<') -and -not $s.Contains('<TargetName>weasel$('));foreach($node in $xml.SelectNodes('//*[local-name()="OutputFile"]')){Check ($p+' actual Link.OutputFile '+$node.ParentNode.ParentNode.Condition) ($node.InnerText -eq '$(OutDir)$(TargetName)$(TargetExt)')}}
$languageBar=Source 'WeaselTSF\LanguageBar.cpp'
Check 'TSF user settings has fixed owned Lab data only' ($languageBar.Contains('GetOwnedLabUserDirectory()') -and -not $languageBar.Contains('%AppData%\\Rime"') -and -not $languageBar.Contains('L"RimeUserDir", dir'))
Check 'TSF install directory ownership checked before use' ($languageBar.Contains('IsOwnedLabInstallDirectory(fs::path(dir))') -and $languageBar.Contains('dir = _GetRootDir();') -and -not $languageBar.Contains('WOW6432Node'))
Check 'TSF empty root cannot start a relative script' ((Source 'WeaselTSF\WeaselTSF.cpp').Contains('if (dir.empty()) {'))
Check 'detached startup does not capture TSF lifetime' (-not (Source 'WeaselTSF\WeaselTSF.cpp').Contains('std::thread th([dir, this]'))
Check 'TSF startup has no detached DLL worker' (-not (Source 'WeaselTSF\WeaselTSF.cpp').Contains('.detach()') -and -not $languageBar.Contains('.detach()'))
$launch=Source 'include\WeaselLabLaunch.h'
Check 'startup worker holds and atomically releases DLL reference' ($launch.Contains('GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS') -and $launch.Contains('FreeLibraryAndExitThread(module, status);'))
Check 'startup concurrency gate has an independent identity' ($launch.Contains('L"Local\\WeaselLabStartupGate"') -and $identity.startup_gate -eq 'Local\WeaselLabStartupGate')
$paths=Source 'include\WeaselLabPaths.h'
Check 'local drive guard precedes filesystem access' ($paths.IndexOf('drive.size() != 2') -lt $paths.IndexOf('GetFileAttributesW'))
$installGuard=$paths.Substring($paths.IndexOf('inline bool IsOwnedLabInstallDirectory'))
Check 'empty and basename rejection precedes install filesystem access' ($installGuard.IndexOf('root.empty()') -lt $installGuard.IndexOf('GetFileAttributesW') -and $installGuard.IndexOf('root.filename()') -lt $installGuard.IndexOf('GetFileAttributesW'))
foreach($p in @('WeaselIME\WeaselIME.rc','WeaselTSF\WeaselTSF.rc','WeaselServer\WeaselServer.rc','WeaselSetup\WeaselSetup.rc')){$b=[IO.File]::ReadAllBytes([IO.Path]::Combine($root,$p));Check ($p+' keeps UTF16 resource encoding') ($b[0] -eq 255 -and $b[1] -eq 254)}
$oldRegistrySites=0;$oldExeSites=0
foreach($p in @(& git -C $root ls-files)){
 if($p -notmatch '\.(cpp|h)$' -or $p -match '^include/wtl/'){continue}
 $s=Source $p
 if($s -match 'Software\\\\(?:WOW6432Node\\\\)?Rime'){ $oldRegistrySites++ }
 if($s -match '(?i)\bWeasel(?:Server|Setup|Deployer)\.exe\b'){ $oldExeSites++ }
}
Check 'no legacy production registry string' ($oldRegistrySites -eq 0)
Check 'no legacy production executable string' ($oldExeSites -eq 0)
Check 'manifest makes no runtime/install claim' (-not $identity.install_ready -and -not $identity.runtime_verified -and -not $identity.registered_or_installed -and -not $identity.set_os_default)
$result=@{utc=[DateTime]::UtcNow.ToString('o');passed=$checks.Count;failed=0;checks=@($checks.ToArray());scope='static source and manifest only; no IME/DLL/installer/registry execution';runtime_coexistence_verified=$false}
[IO.File]::WriteAllText($Output,($result|ConvertTo-Json -Depth 6),[Text.UTF8Encoding]::new($false))
@{passed=$checks.Count;failed=0;runtime_coexistence_verified=$false;output=$Output}|ConvertTo-Json
