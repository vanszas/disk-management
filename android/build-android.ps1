param(
    [switch]$Bundle,
    [switch]$ReleaseApk,
    [switch]$Instrumented,
    [ValidateSet('arm64-v8a', 'armeabi-v7a', 'x86_64')][string]$Abi
)
$ErrorActionPreference = 'Stop'
if ($Bundle -and $Abi) { throw 'Build the release bundle with all supported ABIs.' }
$sdk = if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { $env:ANDROID_SDK_ROOT }
if (!$sdk) { throw 'Set ANDROID_HOME to the Android SDK first.' }
$onWindows = if ($null -ne $IsWindows) { $IsWindows } else { $env:OS -eq 'Windows_NT' }
$hostTag = if ($onWindows) { 'windows-x86_64' } else { 'linux-x86_64' }
$ndkBin = Join-Path $sdk "ndk/28.2.13676358/toolchains/llvm/prebuilt/$hostTag/bin"
$suffix = if ($onWindows) { '.cmd' } else { '' }
$architectures = @(
    @{ Target = 'aarch64-linux-android'; Abi = 'arm64-v8a'; Compiler = 'aarch64-linux-android' },
    @{ Target = 'armv7-linux-androideabi'; Abi = 'armeabi-v7a'; Compiler = 'armv7a-linux-androideabi' },
    @{ Target = 'x86_64-linux-android'; Abi = 'x86_64'; Compiler = 'x86_64-linux-android' }
) | Where-Object { !$Abi -or $_.Abi -eq $Abi }
$cargoArgs = @('build', '--manifest-path', "$PSScriptRoot/native/Cargo.toml", '--target-dir', "$PSScriptRoot/native/target", '--release', '--locked')
$previousLinkers = @{}
try {
    foreach ($arch in $architectures) {
        $linker = Join-Path $ndkBin ($arch.Compiler + '26-clang' + $suffix)
        if (!(Test-Path -LiteralPath $linker)) { throw "Install NDK 28.2.13676358 for $hostTag." }
        $key = 'CARGO_TARGET_' + $arch.Target.ToUpperInvariant().Replace('-', '_') + '_LINKER'
        $previousLinkers[$key] = [Environment]::GetEnvironmentVariable($key)
        [Environment]::SetEnvironmentVariable($key, $linker)
        $cargoArgs += @('--target', $arch.Target)
    }
    cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) { throw 'Native build failed.' }
} finally {
    foreach ($key in $previousLinkers.Keys) {
        [Environment]::SetEnvironmentVariable($key, $previousLinkers[$key])
    }
}
foreach ($arch in $architectures) {
    $output = Join-Path $PSScriptRoot "app/src/main/jniLibs/$($arch.Abi)"
    $null = New-Item -ItemType Directory -Force $output
    Copy-Item -LiteralPath "$PSScriptRoot/native/target/$($arch.Target)/release/libdisk_mobile_core.so" -Destination $output
}
$wrapper = if ($onWindows) { "$PSScriptRoot/gradlew.bat" } else { "$PSScriptRoot/gradlew" }
$tasks = @('assembleDebug')
if ($ReleaseApk) { $tasks = @('assembleRelease') }
if ($Bundle) { $tasks += 'bundleRelease' }
if ($Instrumented) { $tasks += 'assembleDebugAndroidTest' }
if ($Abi) { $tasks += "-PdiskManagementAbi=$Abi" }
if ($onWindows) { & $wrapper -p $PSScriptRoot @tasks --console=plain }
else { & bash $wrapper -p $PSScriptRoot @tasks --console=plain }
if ($LASTEXITCODE -ne 0) { throw 'Gradle build failed.' }
