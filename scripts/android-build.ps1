param(
    [ValidateSet("Debug", "Release")]
    [string]$Variant = "Release"
)

$ErrorActionPreference = "Stop"

if (-not $env:ANDROID_SDK_ROOT) {
    if ($env:ANDROID_HOME) { $env:ANDROID_SDK_ROOT = $env:ANDROID_HOME }
    else { throw "Set ANDROID_SDK_ROOT to your Android SDK folder." }
}

if ($Variant -eq "Release" -and -not (Test-Path "android/keystore.properties")) {
    throw "Release signing is not set up. Add android/keystore.properties and its keystore first."
}

$ndkRoot = Join-Path $env:ANDROID_SDK_ROOT "ndk"
$ndk = Get-ChildItem -LiteralPath $ndkRoot -Directory | Sort-Object Name -Descending | Select-Object -First 1
if (-not $ndk) { throw "Install the Android NDK through Android Studio." }

$bin = Join-Path $ndk.FullName "toolchains/llvm/prebuilt/windows-x86_64/bin"
$clang = Join-Path $bin "aarch64-linux-android28-clang.cmd"
if (-not (Test-Path $clang)) { throw "Android NDK compiler was not found: $clang" }

$env:CC_aarch64_linux_android = $clang
$env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = $clang
$env:AR_aarch64_linux_android = Join-Path $bin "llvm-ar.exe"

cargo build --manifest-path android-native/Cargo.toml --release --target aarch64-linux-android
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$jni = "android/app/src/main/jniLibs/arm64-v8a"
New-Item -ItemType Directory -Force -Path $jni | Out-Null
Copy-Item "android-native/target/aarch64-linux-android/release/libcontrolon_android_bridge.so" `
    (Join-Path $jni "libcontrolon_android_bridge.so") -Force

gradle -p android "assemble$Variant" --console=plain
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
