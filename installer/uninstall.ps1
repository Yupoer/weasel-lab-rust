# Weasel Lab removal for the current user (also the Apps & features entry).
# Removes the program and the input method; %APPDATA%\Rime-WeaselLab is kept.
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$clsid = '{7EC5F598-3354-4E6E-8FB5-2981D6B1EA65}'
$profile = '{4B15104A-50FE-4180-869A-73A46F958F28}'
Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; namespace WeaselLab { public static class InstallApi { [DefaultDllImportSearchPaths(DllImportSearchPath.System32)] [DllImport("input.dll", CharSet=CharSet.Unicode, SetLastError=true)] public static extern bool InstallLayoutOrTip(string profile, uint flags); } }'
foreach ($lang in '0404', '0804') { [void][WeaselLab.InstallApi]::InstallLayoutOrTip("${lang}:$clsid$profile", 1) }
# Run the machine part from a temp copy: it deletes the folder this script lives in.
$tmp = Join-Path $env:TEMP "weasel-lab-uninstall-$PID"
New-Item -ItemType Directory -Path $tmp | Out-Null
Copy-Item -LiteralPath (Join-Path $here 'machine-uninstall.ps1') -Destination $tmp
$p = Start-Process powershell.exe -Verb RunAs -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$tmp\machine-uninstall.ps1`"" -Wait -PassThru
if ($p.ExitCode -ne 0) { throw "Machine removal failed (exit $($p.ExitCode)). Log: $env:TEMP\weasel-lab-uninstall.log" }
Write-Host 'Weasel Lab removed. Your user data is kept in %APPDATA%\Rime-WeaselLab. Restart to finish cleanup.'
