# Prepares Weasel Lab for the current Windows user. Safe to run again:
# an existing %APPDATA%\Rime-WeaselLab (with its learning data) is never touched.
param([switch]$NoDefault, [switch]$NoStart)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
$user = Join-Path $env:APPDATA 'Rime-WeaselLab'
$marker = '{8089EBCF-BBAD-4B83-B260-6230F9671D2C}'
$tip = '0404:{7EC5F598-3354-4E6E-8FB5-2981D6B1EA65}{4B15104A-50FE-4180-869A-73A46F958F28}'

# Start-Process has dropped arguments for these GUI executables; use CreateProcess.
function Run([string]$exe, [string]$arguments, [switch]$Wait) {
  $psi = New-Object Diagnostics.ProcessStartInfo $exe, $arguments
  $psi.UseShellExecute = $false
  $psi.WorkingDirectory = $root
  $p = [Diagnostics.Process]::Start($psi)
  if ($Wait) { $p.WaitForExit(); return $p.ExitCode }
}

$seeded = $false
if (Test-Path -LiteralPath $user) {
  if (-not (Test-Path -LiteralPath (Join-Path $user '.weasel-lab-owner'))) {
    throw "Folder exists but is not Weasel Lab user data: $user"
  }
  Write-Host "Keeping existing user data: $user"
} else {
  & robocopy (Join-Path $root 'seed') $user /E /XJ /R:0 /W:0 /NFL /NDL /NJH /NJS | Out-Null
  if ($LASTEXITCODE -ge 8) { throw 'Copying schemas and settings failed' }
  [IO.File]::WriteAllText((Join-Path $user '.weasel-lab-owner'), $marker, (New-Object Text.ASCIIEncoding))
  $seeded = $true
  Write-Host "Created user data: $user"
}

$list = Get-WinUserLanguageList
$zh = $list | Where-Object { $_.LanguageTag -eq 'zh-Hant-TW' }
if (-not $zh) {
  $list.Add('zh-Hant-TW')
  $zh = $list | Where-Object { $_.LanguageTag -eq 'zh-Hant-TW' }
}
if ($zh.InputMethodTips -notcontains $tip) {
  $zh.InputMethodTips.Add($tip)
  Set-WinUserLanguageList $list -Force
  Write-Host 'Added Weasel Lab to the keyboard list'
}
if (-not $NoDefault) { Set-WinDefaultInputMethodOverride -InputTip $tip }

if ($seeded) {
  Write-Host 'Deploying schemas (first run takes about a minute)...'
  $code = Run (Join-Path $root 'WeaselLabDeployer.exe') '/deploy' -Wait
  if ($code -ne 0) { throw "Deployment failed with exit code $code" }
}
if (-not $NoStart) { Run (Join-Path $root 'WeaselLabServer.exe') '' }
