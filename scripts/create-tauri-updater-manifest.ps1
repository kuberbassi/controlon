param(
    [Parameter(Mandatory = $true)]
    [string]$Version,

    [Parameter(Mandatory = $true)]
    [string]$Tag,

    [Parameter(Mandatory = $true)]
    [string]$Repository,

    [Parameter(Mandatory = $true)]
    [string]$BundleDirectory,

    [Parameter(Mandatory = $true)]
    [string]$OutputPath
)

$ErrorActionPreference = "Stop"

$installerPath = Join-Path $BundleDirectory "ControlON_${Version}_x64-setup.exe"
if (-not (Test-Path -LiteralPath $installerPath)) {
    throw "The NSIS setup executable for version $Version was not found: $installerPath"
}

$signaturePath = "$installerPath.sig"
if (-not (Test-Path -LiteralPath $signaturePath)) {
    throw "The signed updater artifact is missing: $signaturePath"
}

$manifest = @{
    version = $Version
    notes = "ControlON Windows update $Version"
    pub_date = [DateTime]::UtcNow.ToString("o")
    platforms = @{
        "windows-x86_64" = @{
            signature = (Get-Content -LiteralPath $signaturePath -Raw).Trim()
            url = "https://github.com/$Repository/releases/download/$Tag/ControlON-Windows-x64-setup.exe"
        }
    }
}

$json = $manifest | ConvertTo-Json -Depth 5
$outputDirectory = Split-Path -Parent $OutputPath
New-Item -ItemType Directory -Force -Path $outputDirectory | Out-Null
$utf8WithoutBom = New-Object System.Text.UTF8Encoding($false)
[System.IO.File]::WriteAllText($OutputPath, $json, $utf8WithoutBom)
