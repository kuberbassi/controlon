param(
    [ValidateSet("Debug", "Release")]
    [string]$Variant = "Release",

    [string]$NdkVersion = "27.2.12479018"
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $PSScriptRoot
Set-Location $repoRoot

if (-not $env:ANDROID_SDK_ROOT) {
    if ($env:ANDROID_HOME) { $env:ANDROID_SDK_ROOT = $env:ANDROID_HOME }
    else { throw "Set ANDROID_SDK_ROOT to your Android SDK folder." }
}

if ($Variant -eq "Release" -and -not (Test-Path -LiteralPath (Join-Path $repoRoot "android\keystore.properties"))) {
    throw "Release signing is not set up. Add android/keystore.properties and its keystore first."
}

$ndkRoot = Join-Path $env:ANDROID_SDK_ROOT "ndk"
$ndkPath = Join-Path $ndkRoot $NdkVersion
if (-not (Test-Path -LiteralPath $ndkPath)) {
    throw "Android NDK $NdkVersion is not installed. Install it through Android Studio's SDK Manager or sdkmanager."
}

$bin = Join-Path $ndkPath "toolchains\llvm\prebuilt\windows-x86_64\bin"
$clang = Join-Path $bin "aarch64-linux-android28-clang.cmd"
if (-not (Test-Path -LiteralPath $clang)) { throw "Android NDK compiler was not found: $clang" }

$env:CC_aarch64_linux_android = $clang
$env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = $clang
$env:AR_aarch64_linux_android = Join-Path $bin "llvm-ar.exe"

cargo build --manifest-path (Join-Path $repoRoot "android-native\Cargo.toml") --release --target aarch64-linux-android
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$jni = Join-Path $repoRoot "android\app\src\main\jniLibs\arm64-v8a"
New-Item -ItemType Directory -Force -Path $jni | Out-Null
Copy-Item -LiteralPath (Join-Path $repoRoot "android-native\target\aarch64-linux-android\release\libcontrolon_android_bridge.so") `
    -Destination (Join-Path $jni "libcontrolon_android_bridge.so") -Force

$gradleWrapper = Join-Path $repoRoot "android\gradlew.bat"
if (-not (Test-Path -LiteralPath $gradleWrapper)) {
    throw "Gradle wrapper was not found: $gradleWrapper"
}

& $gradleWrapper -p android "assemble$Variant" --console=plain
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
