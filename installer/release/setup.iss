; Wraps the release layout built by New-RustRelease.ps1 into one Setup.exe.
; Compiled with: ISCC /DVersion=v0.1.1 /DSource=<release layout dir> /DOutDir=<dir> setup.iss
; Runs unelevated on purpose: Install.ps1 refuses an elevated shell and raises its own single UAC prompt.
[Setup]
AppName=Weasel Rust Lab
AppVersion={#Version}
AppPublisher=Yupoer
CreateAppDir=no
DisableProgramGroupPage=yes
DisableReadyPage=yes
PrivilegesRequired=lowest
Uninstallable=no
OutputDir={#OutDir}
OutputBaseFilename=weasel-rust-lab-{#Version}-setup
Compression=lzma2
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
WizardStyle=modern

[Messages]
FinishedLabel=Installed. Sign out and back in once, then press Win+Space and choose the Weasel Rust keyboard.

[Files]
Source: "{#Source}\*"; DestDir: "{tmp}\payload"; Flags: dontcopy recursesubdirs

[Code]
// The install runs here, not after the copy step: an error returned from PrepareToInstall stops Setup with
// a non-zero exit code, while an error in CurStepChanged would still end on the "Installed" page.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  code: Integer;
  script, log: String;
  raw: AnsiString;
begin
  ExtractTemporaryFiles('{tmp}\payload\*');
  script := ExpandConstant('{tmp}\payload\Install.ps1');
  log := ExpandConstant('{tmp}\install.log');
  WizardForm.PreparingLabel.Caption := 'Installing (about a minute). Approve the Windows permission prompt when it appears...';
  if (not Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
        '-NoProfile -ExecutionPolicy Bypass -Command "try { & ''' + script + ''' *> ''' + log + ''' } catch { $_ | Out-File -Append ''' + log + '''; exit 1 }"',
        '', SW_HIDE, ewWaitUntilTerminated, code)) or (code <> 0) then
  begin
    Result := 'Install failed.';
    if LoadStringFromFile(log, raw) then Result := Result + #13#10#13#10 + Copy(String(raw), 1, 1500);
  end;
end;
