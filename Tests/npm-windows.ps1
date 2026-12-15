# Test the packaged script with a known payload. Never run an actual installer.
param([string]$Fixture, [string]$Version)

$ErrorActionPreference = 'Stop'
$env:LOCALAPPDATA = $Fixture
$installer = Join-Path $Fixture 'scripts/install.ps1'
$arch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString().ToLowerInvariant()
$asset = "Cost-Bubble-Windows-$arch-setup.exe"
$expectedUrl = "https://github.com/anopows/cost-bubble/releases/download/v$Version/$asset"
$probe = @{ attempts = 0; payload = 'altered' }
function Invoke-WebRequest {
    param([switch]$UseBasicParsing, $Uri, $OutFile)
    if ($Uri -cne $expectedUrl) { throw "Unexpected request for $Uri" }
    [IO.File]::WriteAllBytes($OutFile, [Text.Encoding]::UTF8.GetBytes($probe.payload))
}
function Get-Process { param($Name, $ErrorAction) }
function Start-Process {
    param($FilePath, [string[]]$ArgumentList, [switch]$PassThru, [switch]$Wait)
    if ((Split-Path $FilePath -Leaf) -cne $asset -or $ArgumentList[0] -ne '/S') {
        throw 'Unexpected installer command'
    }
    $probe.attempts++
    return [pscustomobject]@{ ExitCode = 0 }
}

try {
    & $installer -ReleaseVersion $Version
    throw 'The installer accepted an invalid download.'
} catch {
    if ($_.Exception.Message -notlike 'Checksum mismatch*') { throw }
}
if ($probe.attempts -ne 0) { throw 'Ran the installer before verifying it.' }
$probe.payload = "test installer`n"
& $installer -ReleaseVersion $Version
if ($probe.attempts -ne 1) { throw 'Expected one verified installation.' }
