#requires -Version 5.1
param([ValidateSet('Enable', 'Persist', 'Undo')][string]$Action = 'Enable')
$ErrorActionPreference = 'Stop'
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$session = [Diagnostics.Process]::GetCurrentProcess().SessionId
if ($session -eq 0 -or $identity.Name -match 'CodexSandbox|\\SYSTEM$') { throw 'Use the signed-in account.' }
$programRoot = Join-Path ${env:ProgramW6432} 'WeaselRustLab'
$starter = Join-Path $programRoot 'start-rust-server.ps1'
$dataRoot = Join-Path $env:LOCALAPPDATA 'WeaselRustLab'
$beforePath = Join-Path $dataRoot 'user-input-before.json'
$psExe = Join-Path $env:windir 'System32\WindowsPowerShell\v1.0\powershell.exe'
$runValue = '"' + $psExe + '" -NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File "' + $starter + '"'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$runName = 'WeaselRustLab'
$class = '{60D6A742-DE98-458D-979A-DCEFF2207B8D}'
$profile = '{588FFC69-1E4C-4E11-9142-82C6594D1051}'
$tip = "0404:$class$profile"
$apiTip = '0x' + $tip
Add-Type -TypeDefinition @'
using System.Runtime.InteropServices;
namespace WeaselRustLab {
    public static class Input {
        [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
        [DllImport("input.dll", CharSet = CharSet.Unicode)]
        public static extern bool InstallLayoutOrTip(string tip, uint flags);
    }
}
'@

function Read-InputState {
  [pscustomobject]@{
    Default = (Get-WinDefaultInputMethodOverride).InputMethodTip
    Languages = @(foreach ($language in (Get-WinUserLanguageList)) {
      [pscustomobject]@{ Tag = $language.LanguageTag; Tips = @($language.InputMethodTips) }
    })
  }
}
function Confirm-Originals($before, $after) {
  $baseline = $before | ConvertTo-Json -Depth 5 -Compress
  foreach ($lang in $after.Languages) { $lang.Tips = @($lang.Tips | Where-Object { $_ -ine $tip }) }
  if (($after | ConvertTo-Json -Depth 5 -Compress) -cne $baseline) {
    throw 'Existing Windows languages, keyboard order, or default changed.'
  }
}
function Has-Tip($list) { $tip -in @($list.Languages | ForEach-Object { $_.Tips }) }

switch ($Action) {
  'Enable' {
    if (Test-Path -LiteralPath $beforePath) { throw 'A user profile receipt exists; inspect actual state before retrying.' }
    $before = Read-InputState
    if (!('zh-Hant-TW' -in @($before.Languages.Tag)) -or (Has-Tip $before)) {
      throw 'Expected existing Traditional Chinese (Taiwan) and no Rust TIP.'
    }
    New-Item -ItemType Directory -Path $dataRoot -Force | Out-Null; $before | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $beforePath -Encoding UTF8
    & $starter
    if (![WeaselRustLab.Input]::InstallLayoutOrTip($apiTip, 0)) { throw 'Windows did not add the Rust keyboard.' }
    $after = Read-InputState
    if (!(Has-Tip $after)) { throw 'Rust TIP is missing from the user list after installation.' }
    try { Confirm-Originals $before $after } catch {
      [void][WeaselRustLab.Input]::InstallLayoutOrTip($apiTip, 1)
      throw
    }
    'Rust keyboard was added; the previous keyboard order and default are unchanged.'
  }
  'Persist' {
    $before = Get-Content -LiteralPath $beforePath -Raw | ConvertFrom-Json
    $after = Read-InputState
    if (!(Has-Tip $after)) { throw 'Rust TIP is not enabled for this user.' }
    Confirm-Originals $before $after
    $current = (Get-ItemProperty -LiteralPath $runKey -Name $runName -ErrorAction SilentlyContinue).$runName
    if ($current -and $current -cne $runValue) { throw 'Another startup entry already uses this name.' }
    Set-ItemProperty -LiteralPath $runKey -Name $runName -Value $runValue
    if ((Get-ItemProperty -LiteralPath $runKey -Name $runName).$runName -cne $runValue) {
      throw 'Could not verify Rust user startup.'
    }
    'Rust server will start hidden for the signed-in user after sign-in.'
  }
  'Undo' {
    $current = (Get-ItemProperty -LiteralPath $runKey -Name $runName -ErrorAction SilentlyContinue).$runName
    if ($current -ceq $runValue) { Remove-ItemProperty -LiteralPath $runKey -Name $runName }
    Unregister-ScheduledTask -TaskName "WeaselRustServer-$env:USERNAME" -Confirm:$false -ErrorAction SilentlyContinue
    if ((Has-Tip (Read-InputState)) -and ![WeaselRustLab.Input]::InstallLayoutOrTip($apiTip, 1)) {
      throw 'Switch to the old keyboard before retrying the Rust-only removal.'
    }
    $before = Get-Content -LiteralPath $beforePath -Raw | ConvertFrom-Json
    Confirm-Originals $before (Read-InputState)
    'Rust startup and user keyboard entry removed; the previous default and data are unchanged.'
  }
}
