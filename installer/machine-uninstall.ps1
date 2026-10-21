# Weasel Lab machine-wide removal (run elevated; uninstall.ps1 starts it from a temp copy).
# User data in %APPDATA%\Rime-WeaselLab is never touched.
$ErrorActionPreference = 'Stop'
$log = Join-Path $env:TEMP 'weasel-lab-uninstall.log'
Start-Transcript -Path $log -Force | Out-Null
try {
  $id = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
  if (-not $id.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'Run as administrator' }
  if (-not [Environment]::Is64BitProcess) { throw 'Use 64-bit Windows PowerShell' }
  $name = 'weasel-lab-0.17.4-lab1'
  $installRoot = Join-Path ([Environment]::GetFolderPath('ProgramFiles')) "WeaselLab\$name"
  $x86Root = Join-Path ${env:ProgramFiles(x86)} "WeaselLab\$name"
  Add-Type -Namespace WeaselLab -Name Native -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("kernel32.dll", CharSet=System.Runtime.InteropServices.CharSet.Unicode, SetLastError=true)]
public static extern bool MoveFileEx(string existing, string target, int flags);
'@
  function Invoke-Exe([string]$exe, [string]$arguments) {
    $psi = New-Object Diagnostics.ProcessStartInfo $exe, $arguments
    $psi.UseShellExecute = $false
    $p = [Diagnostics.Process]::Start($psi); $p.WaitForExit(); return $p.ExitCode
  }
  $server = Join-Path $installRoot 'WeaselLabServer.exe'
  if (Test-Path -LiteralPath $server) {
    $null = Invoke-CimMethod Win32_Process -MethodName Create -Arguments @{ CommandLine = "`"$server`" /q"; CurrentDirectory = $installRoot }
    $until = (Get-Date).AddSeconds(10)
    while ((Get-Process WeaselLabServer -ErrorAction SilentlyContinue | Where-Object { $_.Path -ieq $server }) -and (Get-Date) -lt $until) { Start-Sleep -Milliseconds 200 }
    Get-Process WeaselLabServer -ErrorAction SilentlyContinue | Where-Object { $_.Path -ieq $server } | Stop-Process -Force
  }
  foreach ($job in @(@{ tool = "$env:windir\System32\regsvr32.exe"; dll = (Join-Path $installRoot 'x64\weasellabx64.dll') },
                     @{ tool = "$env:windir\SysWOW64\regsvr32.exe"; dll = (Join-Path $x86Root 'x86\weasellab.dll') })) {
    if (Test-Path -LiteralPath $job.dll) { $null = Invoke-Exe $job.tool "/u /s `"$($job.dll)`"" }
  }
  foreach ($view in 'Registry64', 'Registry32') {
    $base = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine', $view)
    $base.DeleteSubKeyTree('Software\WeaselLab', $false)
    $base.Dispose()
  }
  Remove-Item 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\WeaselLab' -Recurse -Force -ErrorAction SilentlyContinue
  # Loaded modules cannot be deleted: rename them and delete at reboot.
  foreach ($root in $installRoot, $x86Root) {
    if (-not (Test-Path -LiteralPath $root)) { continue }
    foreach ($f in Get-ChildItem -LiteralPath $root -Recurse -File -Force) {
      try { Remove-Item -LiteralPath $f.FullName -Force -ErrorAction Stop }
      catch {
        $old = "$($f.FullName).$([Environment]::TickCount).old"
        Move-Item -LiteralPath $f.FullName -Destination $old -Force
        [void][WeaselLab.Native]::MoveFileEx($old, $null, 4)
      }
    }
    Get-ChildItem -LiteralPath $root -Recurse -Directory -Force | Sort-Object { $_.FullName.Length } -Descending | ForEach-Object { Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue }
    Remove-Item -LiteralPath $root -Force -ErrorAction SilentlyContinue
  }
  foreach ($parent in (Split-Path $installRoot), (Split-Path $x86Root)) { Remove-Item -LiteralPath $parent -Force -ErrorAction SilentlyContinue }
  Write-Host 'Machine removal complete. Restart to finish deleting loaded modules.'
} catch {
  Write-Host "FAILED: $($_.Exception.Message)"
  Stop-Transcript | Out-Null
  exit 1
}
Stop-Transcript | Out-Null
exit 0
