# Weasel Lab machine-wide install (run elevated; install.ps1 starts it).
# Windows PowerShell 5.1, ASCII only. Idempotent: identical files are kept,
# loaded modules are renamed and removed at reboot, user data is never touched.
param([Parameter(Mandatory)][string]$PackageRoot, [switch]$DryRun)
$ErrorActionPreference = 'Stop'
$log = Join-Path $env:TEMP 'weasel-lab-install.log'
Start-Transcript -Path $log -Force | Out-Null
try {
  $id = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
  if (-not $id.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'Run as administrator' }
  if (-not [Environment]::Is64BitProcess) { throw 'Use 64-bit Windows PowerShell' }

  $name = 'weasel-lab-0.17.4-lab1'
  $installRoot = Join-Path ([Environment]::GetFolderPath('ProgramFiles')) "WeaselLab\$name"
  $x86Root = Join-Path ${env:ProgramFiles(x86)} "WeaselLab\$name"
  $payload = Join-Path $PackageRoot 'payload'
  $clsid = '{7EC5F598-3354-4E6E-8FB5-2981D6B1EA65}'
  $profile = '{4B15104A-50FE-4180-869A-73A46F958F28}'
  $marker = '{8089EBCF-BBAD-4B83-B260-6230F9671D2C}'
  $label = -join ([char]0x5C0F, [char]0x72FC, [char]0x6BEB) + ' (Weasel Lab)'

  # ---- verify the package before touching anything
  $manifest = Get-Content -LiteralPath (Join-Path $PackageRoot 'MANIFEST.json') -Raw | ConvertFrom-Json
  foreach ($row in $manifest) {
    $p = Join-Path $payload $row.path
    if (-not (Test-Path -LiteralPath $p)) { throw "Missing package file: $($row.path)" }
    if ((Get-FileHash -LiteralPath $p -Algorithm SHA256).Hash.ToLowerInvariant() -ne $row.sha256) { throw "Package file changed: $($row.path)" }
  }
  Write-Host "Package verified: $(@($manifest).Count) files"
  if ($DryRun) { Write-Host "Dry run: would install to $installRoot and $x86Root"; return }

  Add-Type -Namespace WeaselLab -Name Native -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("kernel32.dll", CharSet=System.Runtime.InteropServices.CharSet.Unicode, SetLastError=true)]
public static extern bool MoveFileEx(string existing, string target, int flags);
'@

  function Invoke-Exe([string]$exe, [string]$arguments, [switch]$Wait) {
    $psi = New-Object Diagnostics.ProcessStartInfo $exe, $arguments
    $psi.UseShellExecute = $false
    $p = [Diagnostics.Process]::Start($psi)
    if ($Wait) { $p.WaitForExit(); return $p.ExitCode }
  }

  # ---- stop only the Lab server that lives in the install root
  $server = Join-Path $installRoot 'WeaselLabServer.exe'
  $running = @(Get-Process WeaselLabServer -ErrorAction SilentlyContinue | Where-Object { $_.Path -ieq $server })
  if ($running.Count) {
    Write-Host 'Stopping Weasel Lab server'
    $null = Invoke-CimMethod Win32_Process -MethodName Create -Arguments @{ CommandLine = "`"$server`" /q"; CurrentDirectory = $installRoot }
    $until = (Get-Date).AddSeconds(10)
    while ((Get-Process WeaselLabServer -ErrorAction SilentlyContinue | Where-Object { $_.Path -ieq $server }) -and (Get-Date) -lt $until) { Start-Sleep -Milliseconds 200 }
    Get-Process WeaselLabServer -ErrorAction SilentlyContinue | Where-Object { $_.Path -ieq $server } | Stop-Process -Force
  }

  function Place([string]$source, [string]$target) {
    New-Item -ItemType Directory -Force -Path (Split-Path $target) | Out-Null
    if ((Test-Path -LiteralPath $target) -and
        (Get-FileHash -LiteralPath $target -Algorithm SHA256).Hash -eq (Get-FileHash -LiteralPath $source -Algorithm SHA256).Hash) { return }
    if (Test-Path -LiteralPath $target) {
      # A module loaded by running applications cannot be overwritten, but it can be renamed.
      $old = "$target.$([Environment]::TickCount).old"
      Move-Item -LiteralPath $target -Destination $old -Force
      [void][WeaselLab.Native]::MoveFileEx($old, $null, 4)   # delete at reboot
    }
    Copy-Item -LiteralPath $source -Destination $target
  }

  foreach ($row in $manifest) {
    $src = Join-Path $payload $row.path
    $dst = if ($row.path -like 'x86\*') { Join-Path $x86Root $row.path } else { Join-Path $installRoot ($row.path -replace '^program\\', '') }
    Place $src $dst
  }
  # ownership marker: exactly the 38 GUID bytes, no newline
  $markerPath = Join-Path $installRoot 'data\.weasel-lab-owner'
  [IO.File]::WriteAllText($markerPath, $marker, (New-Object Text.ASCIIEncoding))
  foreach ($script in 'uninstall.ps1', 'machine-uninstall.ps1') { Copy-Item -LiteralPath (Join-Path $PackageRoot $script) -Destination (Join-Path $installRoot $script) -Force }
  Write-Host "Files installed under $installRoot"

  # ---- registry: install root and server name, in both registry views
  foreach ($view in 'Registry64', 'Registry32') {
    $base = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine', $view)
    $key = $base.CreateSubKey('Software\WeaselLab\Frontend')
    $key.SetValue('WeaselRoot', $installRoot)
    $key.SetValue('ServerExecutable', 'WeaselLabServer.exe')
    $key.Dispose(); $base.Dispose()
  }

  # ---- COM / TSF registration for 64-bit and 32-bit applications
  $env:TEXTSERVICE_PROFILE = 'hant'
  $x64dll = Join-Path $installRoot 'x64\weasellabx64.dll'
  $x86dll = Join-Path $x86Root 'x86\weasellab.dll'
  foreach ($job in @(@{ tool = "$env:windir\System32\regsvr32.exe"; dll = $x64dll }, @{ tool = "$env:windir\SysWOW64\regsvr32.exe"; dll = $x86dll })) {
    $code = Invoke-Exe $job.tool "/s `"$($job.dll)`"" -Wait
    if ($code -ne 0) { throw "regsvr32 failed ($code) for $($job.dll)" }
  }
  # The DLL registers an older display name; show the plain name in the keyboard list.
  foreach ($lcid in '0x00000404', '0x00000804', '0x00000c04', '0x00001004', '0x00001404') {
    $k = "HKLM:\SOFTWARE\Microsoft\CTF\TIP\$clsid\LanguageProfile\$lcid\$profile"
    if (Test-Path $k) { Set-ItemProperty -Path $k -Name Description -Value $label }
  }

  # ---- Apps & features entry
  $u = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\WeaselLab'
  New-Item -Path $u -Force | Out-Null
  Set-ItemProperty $u DisplayName 'Weasel Lab'
  Set-ItemProperty $u DisplayVersion '0.17.4-lab1'
  Set-ItemProperty $u Publisher 'Weasel Lab'
  Set-ItemProperty $u InstallLocation $installRoot
  Set-ItemProperty $u UninstallString "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$installRoot\uninstall.ps1`""
  Set-ItemProperty $u NoModify 1 -Type DWord
  Set-ItemProperty $u NoRepair 1 -Type DWord
  Write-Host 'Machine install complete'
} catch {
  Write-Host "FAILED: $($_.Exception.Message)"
  Stop-Transcript | Out-Null
  exit 1
}
Stop-Transcript | Out-Null
exit 0
