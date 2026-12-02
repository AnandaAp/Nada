<#
.SYNOPSIS
    One-click trust installer for Nada Desktop Player public certificate.
#>

[CmdletBinding()]
param(
    [string]$CertFile = "Nada-PublicCert.cer",
    [switch]$Force = $false
)

$ErrorActionPreference = "Stop"

$certPath = if (Test-Path $CertFile) { $CertFile } else { Join-Path $PSScriptRoot $CertFile }

if (-not (Test-Path $certPath)) {
    Write-Error "Certificate file '$CertFile' not found."
    exit 1
}

$resolvedCertPath = (Resolve-Path $certPath).Path
$cert = New-Object System.Security.Cryptography.X509Certificates.X509Certificate2($resolvedCertPath)
try {
    $sha256 = [System.Security.Cryptography.SHA256]::Create()
    try {
        $hashBytes = $sha256.ComputeHash($cert.RawData)
    } finally {
        $sha256.Dispose()
    }
    $sha256Thumbprint = ([System.BitConverter]::ToString($hashBytes) -replace '-', '')

    Write-Host "Certificate details:" -ForegroundColor Cyan
    Write-Host "  Subject           : $($cert.Subject)"
    Write-Host "  SHA-256 Thumbprint: $sha256Thumbprint"
} finally {
    $cert.Dispose()
}

if (-not $Force) {
    $confirm = Read-Host "Install this certificate into CurrentUser Trusted Root (Cert:\CurrentUser\Root)? [y/N]"
    if ($confirm -notin @("y", "Y", "yes", "YES")) {
        Write-Host "Installation cancelled." -ForegroundColor Yellow
        exit 0
    }
}

Write-Host "Installing Nada Public Certificate to Trusted Root..." -ForegroundColor Cyan
Import-Certificate -FilePath $resolvedCertPath -CertStoreLocation "Cert:\CurrentUser\Root" | Out-Null
Write-Host "Done! Nada installers and binaries signed with this certificate are now trusted on this PC." -ForegroundColor Green
