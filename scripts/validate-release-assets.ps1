param(
    [Parameter(Mandatory = $true)]
    [string]$AssetDirectory,

    [Parameter(Mandatory = $true)]
    [string]$Version,

    [Parameter(Mandatory = $true)]
    [string]$Tag,

    [Parameter(Mandatory = $true)]
    [string]$Repository
)

$ErrorActionPreference = "Stop"

if ($Tag -ne "v$Version") {
    throw "Release tag '$Tag' does not match version '$Version'."
}

$manifestPath = Join-Path $AssetDirectory "latest.json"
$signaturePath = Join-Path $AssetDirectory "ControlON-Windows-x64-setup.exe.sig"
$installerPath = Join-Path $AssetDirectory "ControlON-Windows-x64-setup.exe"
$apkPath = Join-Path $AssetDirectory "ControlON-Android.apk"
foreach ($path in @($manifestPath, $signaturePath, $installerPath, $apkPath)) {
    if (-not (Test-Path -LiteralPath $path) -or (Get-Item -LiteralPath $path).Length -eq 0) {
        throw "A required release asset is missing or empty: $path"
    }
}

$manifest = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
if ($manifest.version -ne $Version) {
    throw "Prebuilt updater manifest version '$($manifest.version)' does not match '$Version'."
}

$platform = $manifest.platforms.'windows-x86_64'
$assetSignature = (Get-Content -LiteralPath $signaturePath -Raw).Trim()
if ([string]::IsNullOrWhiteSpace($assetSignature) -or $platform.signature -ne $assetSignature) {
    throw "The prebuilt updater manifest signature does not match the published signature asset."
}

$expectedUrl = "https://github.com/$Repository/releases/download/$Tag/ControlON-Windows-x64-setup.exe"
if ($platform.url -ne $expectedUrl) {
    throw "The prebuilt updater URL does not match the published release."
}
