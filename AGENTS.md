# DiskManagement distribution

- After a requested build or update, copy each verified artifact being delivered to `G:\My Drive\DiskManagement`.
- Use the stable filenames `DiskManagement.exe` for the Windows release executable and `DiskManagement Android.apk` for the Android APK. Replace the corresponding copy on future deliveries to avoid duplicates.
- Build and test from the repository. Verify the destination SHA-256 matches its source before reporting delivery. Distinguish local Drive verification from cloud sync.

## Versioning and release

- Every delivered update must increase the version of its affected artifacts. For a shared public release, keep the Git tag, Cargo package version (manifest and lockfile), and Android versionName in sync. Increase Android versionCode for every new APK release.
- Update the changelog before building. Version badges must read the installed app metadata or compiled package version. Display the installed version separately from the latest public release. Verify the artifact version, Windows build and tests, and Android upgrade compatibility before publishing.
- Replace the Windows local test executable at `C:/AI/DiskManagement/target/release/disk-management.exe` with the verified release. Also update the stable Drive copies for the platforms being delivered and compare SHA-256 against each source.
- Published Android builds must keep the previous public signing certificate. The Drive tester APK must keep the previous tester certificate. For a published release, attach the versioned EXE and APK with their SHA-256 manifests and verify the public latest release resolves to the new artifacts.
