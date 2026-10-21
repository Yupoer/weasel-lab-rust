; Weasel Lab installer (x64 Windows 10/11). Built by Build-LabRelease.ps1:
;   makensis /DPAYLOAD=<staged payload> /DOUTFILE=<exe> /DWEASEL_VERSION=.. /DWEASEL_BUILD=..
; The install root name is fixed: the frontend only launches a server from
; ...\WeaselLab\weasel-lab-0.17.4-lab1 with an owned data\ marker.
!include LogicLib.nsh
!include MUI2.nsh
!include x64.nsh
!include WinVer.nsh

Unicode true

!ifndef WEASEL_VERSION
!define WEASEL_VERSION 0.17.4
!endif
!ifndef WEASEL_BUILD
!define WEASEL_BUILD 1
!endif
!ifndef PAYLOAD
!error "Pass /DPAYLOAD=<staged payload directory>"
!endif
!ifndef OUTFILE
!define OUTFILE "weasel-lab-installer.exe"
!endif

!define LAB_DIR "weasel-lab-0.17.4-lab1"
!define REG_UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\WeaselLab"
!define REG_RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"
!define DISPLAYNAME "小狼毫 Lab"

Name "${DISPLAYNAME} ${WEASEL_VERSION}-lab${WEASEL_BUILD}"
OutFile "${OUTFILE}"
InstallDir "$PROGRAMFILES64\WeaselLab\${LAB_DIR}"
RequestExecutionLevel admin
SetCompressor /SOLID lzma
ShowInstDetails show

VIProductVersion "${WEASEL_VERSION}.${WEASEL_BUILD}"
VIAddVersionKey /LANG=1028 "ProductName" "${DISPLAYNAME}"
VIAddVersionKey /LANG=1028 "FileDescription" "${DISPLAYNAME} 輸入法安裝程式"
VIAddVersionKey /LANG=1028 "FileVersion" "${WEASEL_VERSION}-lab${WEASEL_BUILD}"
VIAddVersionKey /LANG=1028 "LegalCopyright" "GPL-3.0, based on RIME Weasel"

!define MUI_ICON "..\resource\weasel.ico"
!define MUI_UNICON "..\resource\weasel.ico"
!insertmacro MUI_PAGE_LICENSE "${PAYLOAD}\LICENSE.txt"
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "TradChinese"

Function .onInit
  ${IfNot} ${RunningX64}
  ${OrIfNot} ${AtLeastWin10}
    MessageBox MB_OK|MB_ICONSTOP "${DISPLAYNAME} 需要 64 位元 Windows 10 或更新版本。"
    Abort
  ${EndIf}
  SetRegView 64
  StrCpy $INSTDIR "$PROGRAMFILES64\WeaselLab\${LAB_DIR}"
FunctionEnd

Function un.onInit
  SetRegView 64
FunctionEnd

Section "Weasel Lab" SecMain
  SectionIn RO
  SetShellVarContext all

  ; Upgrade in place: stop the running Lab server (Lab pipe only).
  IfFileExists "$INSTDIR\WeaselLabServer.exe" 0 +3
    ExecWait '"$INSTDIR\WeaselLabServer.exe" /q'
    Sleep 1000

  SetOutPath "$INSTDIR"
  SetOverwrite on
  File /r "${PAYLOAD}\*.*"

  ; Register the TSF text service (copies weasellab*.dll to the system folders).
  ExecWait '"$INSTDIR\WeaselLabSetup.exe" /t' $0
  ${If} $0 != 0
    MessageBox MB_OK|MB_ICONSTOP "註冊輸入法失敗（代碼 $0）。"
    Abort
  ${EndIf}
  WriteRegDWORD HKCU "Software\WeaselLab\Frontend" "Hant" 1
  WriteRegStr HKCU "Software\WeaselLab\Frontend\Updates" "CheckForUpdates" "0"

  DeleteRegKey HKLM "${REG_UNINST_KEY}"
  WriteRegStr HKLM "${REG_UNINST_KEY}" "DisplayName" "${DISPLAYNAME}"
  WriteRegStr HKLM "${REG_UNINST_KEY}" "DisplayIcon" '"$INSTDIR\WeaselLabServer.exe"'
  WriteRegStr HKLM "${REG_UNINST_KEY}" "DisplayVersion" "${WEASEL_VERSION}-lab${WEASEL_BUILD}"
  WriteRegStr HKLM "${REG_UNINST_KEY}" "Publisher" "Weasel Lab"
  WriteRegStr HKLM "${REG_UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${REG_UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKLM "${REG_UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKLM "${REG_UNINST_KEY}" "NoRepair" 1
  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKLM "${REG_RUN_KEY}" "WeaselLabServer" '"$INSTDIR\WeaselLabServer.exe"'

  ; Per-user data, keyboard list and default input method for this user.
  DetailPrint "正在建立使用者資料並部署方案…"
  ExecWait 'powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$INSTDIR\init-user.ps1" -NoStart' $0
  ${If} $0 != 0
    MessageBox MB_OK|MB_ICONEXCLAMATION "使用者資料初始化失敗（代碼 $0）。$\n請稍後從開始功能表執行「初始化使用者資料」。"
  ${EndIf}

  ; Start the server unelevated through the shell.
  Exec '"$WINDIR\explorer.exe" "$INSTDIR\WeaselLabServer.exe"'

  CreateDirectory "$SMPROGRAMS\${DISPLAYNAME}"
  CreateShortCut "$SMPROGRAMS\${DISPLAYNAME}\【小狼毫 Lab】輸入法設定.lnk" "$INSTDIR\WeaselLabDeployer.exe" "" "$SYSDIR\shell32.dll" 21
  CreateShortCut "$SMPROGRAMS\${DISPLAYNAME}\【小狼毫 Lab】重新部署.lnk" "$INSTDIR\WeaselLabDeployer.exe" "/deploy" "$SYSDIR\shell32.dll" 144
  CreateShortCut "$SMPROGRAMS\${DISPLAYNAME}\【小狼毫 Lab】用戶文件夾.lnk" "$INSTDIR\WeaselLabServer.exe" "/userdir" "$SYSDIR\shell32.dll" 126
  CreateShortCut "$SMPROGRAMS\${DISPLAYNAME}\【小狼毫 Lab】初始化使用者資料.lnk" "powershell.exe" '-NoProfile -ExecutionPolicy Bypass -File "$INSTDIR\init-user.ps1"' "$SYSDIR\shell32.dll" 160
  CreateShortCut "$SMPROGRAMS\${DISPLAYNAME}\卸載小狼毫 Lab.lnk" "$INSTDIR\uninstall.exe"
SectionEnd

Section "Uninstall"
  SetShellVarContext all
  ExecWait '"$INSTDIR\WeaselLabServer.exe" /q'
  ExecWait '"$INSTDIR\WeaselLabSetup.exe" /u'
  DeleteRegValue HKLM "${REG_RUN_KEY}" "WeaselLabServer"
  DeleteRegKey HKLM "${REG_UNINST_KEY}"
  Delete "$SMPROGRAMS\${DISPLAYNAME}\*.lnk"
  RMDir "$SMPROGRAMS\${DISPLAYNAME}"
  ; Program files only. User data in %APPDATA%\Rime-WeaselLab is kept.
  SetOutPath "$TEMP"
  RMDir /r "$PROGRAMFILES64\WeaselLab\${LAB_DIR}"
  RMDir "$PROGRAMFILES64\WeaselLab"
  SetRebootFlag true
SectionEnd
