; Wraps the release layout built by New-RustRelease.ps1 into one Setup.exe.
; Compiled with: ISCC /DVersion=v0.1.1 /DSource=<release layout dir> /DOutDir=<dir> /DModelUrl=<url> /DModelSha256=<hash> setup.iss
; Runs unelevated on purpose: the PowerShell steps refuse an elevated shell and the machine step raises its own single
; UAC prompt. This file is UTF-8 with a BOM so the Traditional Chinese text compiles correctly.
[Setup]
AppName=Weasel Rust Lab
AppVersion={#Version}
AppPublisher=Yupoer
CreateAppDir=no
DisableProgramGroupPage=yes
DisableWelcomePage=no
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
WelcomeLabel2=這會在這台電腦安裝 [name/ver]，並加入 Win+空白鍵的輸入法清單。已經安裝過時會更新並修復，不會動到你的詞庫與設定。%n%n安裝約需一到兩分鐘，中途會跳出一次 Windows 權限確認。第一次安裝需要下載台灣語言模型（約 444 MB），請保持網路連線。
FinishedLabel=安裝完成。按 Win+空白鍵，選擇「小狼毫 Rust」輸入法即可使用，不需要登出。已經開啟的程式如果沒有出現這個輸入法，重新開啟該程式即可。%n%n要移除時，開啟小狼毫 Rust 設定的「維護」頁，按「移除輸入法」。

[Files]
Source: "{#Source}\*"; DestDir: "{tmp}\payload"; Flags: dontcopy recursesubdirs

[Code]
var
  Location: TInputDirWizardPage;
  Download: TDownloadWizardPage;
  Progress: TOutputProgressWizardPage;

procedure InitializeWizard;
begin
  // The TIP DLL is loaded into every program, so the install folder is fixed: shown, but not editable.
  Location := CreateInputDirPage(wpWelcome, '安裝位置', '小狼毫 Rust 會安裝在下列資料夾。',
    '輸入法的程式檔會被載入每一個程式，包括以系統管理員身分執行的程式，所以只能放在一般使用者無法修改的 Program Files，無法更改位置。', False, '');
  Location.Add('');
  Location.Values[0] := ExpandConstant('{commonpf64}\WeaselRustLab');
  Location.Edits[0].Enabled := False;
  Location.Buttons[0].Visible := False;
  Download := CreateDownloadPage('下載語言模型', '正在下載台灣語言模型…', nil);
  Download.ShowBaseNameInsteadOfUrl := True;
end;

// Runs one installer\Install-WeaselRust.ps1 step. The output goes to an ANSI log (the code page
// LoadStringFromFile reads) so an error text stays readable; the caller reads the log back on failure.
function RunStep(const Step: String; const Model: Boolean): Boolean;
var
  payload, log, args: String;
  code: Integer;
begin
  payload := ExpandConstant('{tmp}\payload');
  log := ExpandConstant('{tmp}\install.log');
  args := '-PackageRoot ''' + payload + '\package'' -SharedSource ''' + payload + '\shared'' -UserSource ''' + payload + '\seed\user'' -Step ' + Step;
  if Model then args := args + ' -ModelSource ''' + payload + '\model''';
  Result := Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
    '-NoProfile -ExecutionPolicy Bypass -Command "try { & ''' + payload + '\installer\Install-WeaselRust.ps1'' ' + args +
    ' *>&1 | Out-File -Encoding Default ''' + log + ''' } catch { $_.Exception.Message | Out-File -Append -Encoding Default ''' +
    log + '''; exit 1 }"', '', SW_HIDE, ewWaitUntilTerminated, code) and (code = 0);
end;

function StepError(const Title: String): String;
var
  raw: AnsiString;
begin
  Result := Title;
  if LoadStringFromFile(ExpandConstant('{tmp}\install.log'), raw) then
    Result := Result + #13#10#13#10 + Copy(String(raw), 1, 1500);
end;

// The install runs here, not after the copy step: an error returned from PrepareToInstall stops Setup with
// a non-zero exit code, while an error in CurStepChanged would still end on the "Installed" page.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  payload, gram: String;
  withModel: Boolean;
  code: Integer;
begin
  payload := ExpandConstant('{tmp}\payload');
  withModel := True;
  // Upgrades keep the model that is already in the user's shared data.
  if not FileExists(ExpandConstant('{localappdata}\WeaselRustLab\runtime\shared\weasel-tw.gram')) then
  begin
    Download.Clear;
    Download.Add('{#ModelUrl}', 'weasel-tw.gram', '{#ModelSha256}');
    Download.Show;
    try
      try
        Download.Download;
      except
        if SuppressibleMsgBox('無法下載語言模型：' + GetExceptionMessage + #13#10#13#10 +
            '要不安裝語言模型，繼續安裝嗎？選「否」會取消安裝。之後可以重新執行安裝程式補上。',
            mbError, MB_YESNO, IDNO) = IDNO then
        begin
          Result := '已取消安裝：無法下載語言模型。';
          Exit;
        end;
        withModel := False;
      end;
    finally
      Download.Hide;
    end;
  end;

  Progress := CreateOutputProgressPage('安裝中', '正在安裝小狼毫 Rust，請稍候。');
  Progress.Show;
  try
    Progress.SetText('解開安裝檔…', '');
    Progress.SetProgress(0, 100);
    ExtractTemporaryFiles('{tmp}\payload\*');
    gram := ExpandConstant('{tmp}\weasel-tw.gram');
    if withModel and FileExists(gram) and not RenameFile(gram, payload + '\model\weasel-tw.gram') then
    begin
      Result := '無法準備語言模型檔案。';
      Exit;
    end;

    Progress.SetText('安裝程式檔…', 'Windows 會跳出權限確認，請按「是」。');
    Progress.SetProgress(10, 100);
    if not RunStep('Machine', withModel) then begin Result := StepError('安裝程式檔失敗。'); Exit; end;

    Progress.SetText('整理詞庫與輸入方案…', '');
    Progress.SetProgress(30, 100);
    if not RunStep('Data', withModel) then begin Result := StepError('整理詞庫與輸入方案失敗。'); Exit; end;

    Progress.SetText('加入輸入法並設定開機啟動…', '');
    Progress.SetProgress(50, 100);
    if not RunStep('User', withModel) then begin Result := StepError('加入輸入法失敗。'); Exit; end;

    Progress.SetText('編譯輸入法方案…', '約需一分鐘。');
    Progress.SetProgress(60, 100);
    if (not Exec(ExpandConstant('{commonpf64}\WeaselRustLab\weasel-native-server.exe'), '--redeploy', '', SW_HIDE, ewWaitUntilTerminated, code)) or (code <> 0) then
    begin
      Result := '編譯輸入法方案失敗。輸入法已安裝，可以從系統匣選單執行「重新部署」再試一次。';
      Exit;
    end;
    Progress.SetProgress(100, 100);
  finally
    Progress.Hide;
  end;
end;
