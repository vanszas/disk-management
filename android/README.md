# DiskManagement for Android

Internal read-only MVP. The Android build is independent of the Windows Cargo package and release workflow.

- Choose a folder through Android's Storage Access Framework. Sizes are logical and reflect the latest scan of that folder.
- Browse the list or touch treemap, see the 100 largest measured files, or check groups with matching file sizes using full SHA-256.
- Provider omissions and unreadable children are reported. The scanner caps a single result at 100,000 entries and reports truncation. No broad storage permission is requested.

## Build

Install PowerShell 7, JDK 21, Android SDK platform 36, NDK 28.2.13676358, and Rust with the `aarch64-linux-android`, `armv7-linux-androideabi`, and `x86_64-linux-android` targets. Set `ANDROID_HOME` and `JAVA_HOME`.

```powershell
./android/build-android.ps1 -Bundle -Instrumented
```

The script packages native binaries for arm64, armv7, and x86_64. Gradle outputs a debug APK and, with `-Bundle`, an unsigned release AAB under `android/app/build/outputs`. Use a current emulator or device for the instrumentation smoke test.

For local iteration, use `./android/build-android.ps1 -Abi arm64-v8a` for an ARM64 phone or `./android/build-android.ps1 -Abi x86_64` for an x86_64 emulator. The debug APK at the usual output path contains only the selected ABI. Run the script without `-Abi` to rebuild the universal APK.

```powershell
adb install -r android/app/build/outputs/apk/debug/app-debug.apk
adb install -r android/app/build/outputs/apk/androidTest/debug/app-debug-androidTest.apk
adb shell am instrument -w dev.diskmanagement.mobile.test/dev.diskmanagement.mobile.StorageSmoke
```

Before a Play submission, configure release signing, review Data Safety, and test physical Android devices. The Android workflow uploads internal build artifacts without publishing. Saved growth reports, manual deletion, and scheduled maintenance are outside this build.
