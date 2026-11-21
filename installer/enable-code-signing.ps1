#requires -Version 5.1
#requires -RunAsAdministrator
# One-time setup so auto-update.ps1 signs the TIP DLLs. Creates a code-signing-only certificate with a
# non-exportable key in the current user's store, and trusts its public part machine-wide. League of
# Legends refuses to load an unknown unsigned TIP.
$ErrorActionPreference = 'Stop'
$subject = 'CN=Weasel Rust Local Code Signing'
$cert = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert | Where-Object Subject -eq $subject |
  Sort-Object NotAfter -Descending | Select-Object -First 1
if (!$cert) {
  $cert = New-SelfSignedCertificate -Type CodeSigningCert -Subject $subject -CertStoreLocation Cert:\CurrentUser\My `
    -KeyExportPolicy NonExportable -KeyAlgorithm RSA -KeyLength 3072 -HashAlgorithm SHA256 -NotAfter (Get-Date).AddYears(10)
}
$public = Join-Path $env:TEMP "weasel-rust-signing-$($cert.Thumbprint).cer"
Export-Certificate -Cert $cert -FilePath $public | Out-Null
try {
  foreach ($store in 'Root', 'TrustedPublisher') {
    Import-Certificate -FilePath $public -CertStoreLocation "Cert:\LocalMachine\$store" | Out-Null
  }
} finally {
  Remove-Item -LiteralPath $public
}
Write-Output "Trusted code-signing certificate $($cert.Thumbprint)"
# Rebuild now so the installed TIPs carry the signature instead of waiting for the next commit.
& (Join-Path $PSScriptRoot 'auto-update.ps1') -Force
