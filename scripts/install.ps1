# Latest-release installer for Cost Bubble on Windows 10/11 (x64 and ARM64).
# Usage:
#   irm https://raw.githubusercontent.com/anopows/cost-bubble/main/scripts/install.ps1 | iex
param(
    [switch]$Interactive,
    [ValidatePattern('^[0-9]+\.[0-9]+\.[0-9]+$')]
    [string]$ReleaseVersion
)

$ErrorActionPreference = 'Stop'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$baseUrl = 'https://github.com/anopows/cost-bubble/releases/latest/download'

if ($ReleaseVersion) {
    $baseUrl = "https://github.com/anopows/cost-bubble/releases/download/v$ReleaseVersion"
}

$osArch = $null
try {
    $osArch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
} catch {
    $osArch = $env:PROCESSOR_ARCHITECTURE
}

switch -Regex ($osArch) {
    '^(Arm64|ARM64)$' { $arch = 'arm64' }
    '^(X64|AMD64)$'   { $arch = 'x64' }
    default           { throw "Unsupported Windows architecture: $osArch" }
}

$asset = "Cost-Bubble-Windows-$arch-setup.exe"
$stage = Join-Path ([IO.Path]::GetTempPath()) ("cost-bubble-install-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $stage -Force | Out-Null

try {
    $sumsPath = Join-Path $stage 'SHA256SUMS.txt'
    $installerPath = Join-Path $stage $asset

    Write-Host "Downloading Cost Bubble ($asset)..."
    if ($ReleaseVersion) {
        $sumsPath = Join-Path $PSScriptRoot 'SHA256SUMS.txt'
    } else {
        Invoke-WebRequest -UseBasicParsing -Uri "$baseUrl/SHA256SUMS.txt" -OutFile $sumsPath
    }
    Invoke-WebRequest -UseBasicParsing -Uri "$baseUrl/$asset" -OutFile $installerPath

    $expected = $null
    foreach ($line in Get-Content -LiteralPath $sumsPath) {
        if ($line -match '^([0-9a-fA-F]{64})\s+(.+)$' -and $Matches[2].Trim() -eq $asset) {
            $expected = $Matches[1].ToLowerInvariant()
            break
        }
    }
    if (-not $expected) {
        throw "Checksum entry not found for $asset in SHA256SUMS.txt."
    }

    # Windows PowerShell launched from pwsh can lack the Get-FileHash function.
    $hasher = [Security.Cryptography.SHA256]::Create()
    try {
        $hash = $hasher.ComputeHash([IO.File]::ReadAllBytes($installerPath))
        $actual = [BitConverter]::ToString($hash).Replace('-', '').ToLowerInvariant()
    } finally {
        $hasher.Dispose()
    }
    if ($actual -ne $expected) {
        throw "Checksum mismatch for $asset (expected $expected, got $actual)."
    }

    Write-Host "Installing Cost Bubble..."
    Get-Process -Name 'cost-bubble' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    $procArgs = if ($Interactive) { @() } else { @('/S') }
    $proc = if ($procArgs.Count -gt 0) {
        Start-Process -FilePath $installerPath -ArgumentList $procArgs -PassThru -Wait
    } else {
        Start-Process -FilePath $installerPath -PassThru -Wait
    }
    if ($proc.ExitCode -ne 0) {
        throw "Installer exited with code $($proc.ExitCode)."
    }

    $installedExe = Join-Path $env:LOCALAPPDATA 'Cost Bubble\cost-bubble.exe'
    if (Test-Path $installedExe) {
        Start-Process -FilePath $installedExe
        Write-Host "Installed and launched Cost Bubble ($installedExe)."
    } else {
        Write-Host "Installed Cost Bubble. Launch it from the Start menu."
    }
} finally {
    Remove-Item -Path $stage -Recurse -Force -ErrorAction SilentlyContinue
}
