# Changelog

This file explains what changed in each DiskManagement update and what you may need to do.

For maintainers: add user-visible changes under **Unreleased**, then move them into a versioned section before tagging a release. Describe what changed, any steps users need to take, and any known limitations.

## [0.7.6] - Windows and Android

- Overview replaces shortcut tiles with storage categories, large files and space recovery details. Open a category to inspect its files.
- Review older files by modification date. This does not establish when you last opened them. Estimates depend on scan coverage.
- Android Disk Usage adds a grid. Windows can offer a selected file to Android over trusted LAN. Transfers are unencrypted. Keep your PIN private.

## [0.7.3] - Windows and Android

- Overview now puts storage usage first. Find cleanup, growth and photo tools in a responsive grid.
- Windows uses the selected theme throughout the dashboard. Android shows free space and a usage ring together.

## [0.7.2] - Windows and Android

- Choose Similar photos in Overview or Disk Usage to compare image content across file sizes and formats. Matching runs locally and skips unreadable images.
- Review nearby matches before deleting. This is a visual estimate, not proof of identical files. Same-size media remains available separately.

## [0.7.1] - Windows and Android

- Storage detective now leads Overview on both platforms. Review growth, cleanup and duplicates directly from the dashboard.
- Open the Windows Wi-Fi receiver from Overview. On Android, select files in Disk Usage and choose Send to PC.
- Includes the changes listed under 0.7.0 below.

## [0.7.0] - Windows and Android

- Send selected local files to a Windows receiver over trusted Wi-Fi. Verify each copy and keep originals. LAN traffic is not encrypted.
- Overview highlights growing folders. Windows Health shows average daily writes over observed intervals.
- Review cleanup scope and restore recycled items through the system bin. Manual cache cleanup skips failed recycling attempts. Build cache deletion is permanent.
- Filter developer leftovers and AI models. Compare equal-size media candidates manually. Matching size does not prove identical content.
- Android cleanup can narrow safe suggestions by size and defaults to App Trash. Empty Trash to reclaim space.

## [0.5.9] - Windows and Android

- Windows now includes SSD write history, file previews, shared search filters, AI model discovery and archive fixes from versions 0.5.3 through 0.5.8.
- Android adds a link to the 42-second product tour next to the repository link. The video opens in your browser and uses demo data.
- The website now includes the tour and direct Windows and Android downloads.

## [0.5.8] - Windows

- Hardware Health shows dated SSD write history for supported drives. The tray records one SMART reading per day without scanning folders.
- Investigate Writes captures five minutes of Windows disk and file activity on demand. Administrator approval is required. Open the saved trace in Windows Performance Analyzer to inspect writes by process and path.

## [0.5.7] - Windows

- Disk Usage keeps More actions and the focus bar on the same file while the menu is open.
- Open previews ZIP contents in the app and hands RAR files to the Windows default archive app.
- Open in Explorer selects the exact file and reports missing files or Shell errors.

## [0.5.6] - Windows

- Disk Usage List now shows clickable file thumbnails directly in filtered results. Fixed thumbnail requests that could return oversized images and leave Gallery tiles blank.

## [0.5.5] - Windows

- Added a Disk Usage Gallery with photo and video thumbnails and previews for supported files. Gallery keeps the current folder and file filters. Locked items hide their thumbnails.

## [0.5.4] - Windows

- Filter Disk Usage by category or extension and search by file name or path. List and Treemap share the active filters.

## [0.5.3] - Windows

- In Disk Usage, choose **AI models** to find GGUF and SafeTensors files and Ollama manifests and blobs in the scanned folder. See their sizes, open their locations, or move supported files to the Recycle Bin after review.
- Ollama model stores are protected because several models can share the same files. Remove an installed Ollama model by name with `ollama rm <name>`.

## [0.5.2] - Windows and Android

- Windows: expand Advanced SMART details independently for each physical drive.
- Android: choose Quick Monitor, Device Health, Minimal, Game Booster or Storage Cleaner from the widget picker.

## [0.5.1] - Android

- Compact health overview and game library with grouped graphics controls.
- Resize the home widget to change the layout. Choose theme, opacity, refresh interval and a pinned game in Widget settings. Android may delay background updates.

## [0.5.0] - 2026-12-20

### Windows
- Group drive health, temperature and space per device in Quick Monitor and Hardware Monitor. Separate Windows status from measured endurance, with SMART details on demand.
- Open Cleanup & Cache from the monitor for review. Opening the panel never deletes files.
- Quick Monitor links to Windows Game Mode settings and can reduce its own polling while gaming.

### Android
- Open Game Center and Safe Clean from Overview or the widget. Review old DiskManagement preview files before cleanup; other apps stay untouched.
- Hardware readings depend on the sensors Android exposes. Game profiles default to Safe. Manual recommendations do not modify games. Advanced controls are for offline use only; check game rules, since account and save risks remain.

## [0.4.23] - 2026-12-20

### Windows
- Distinguish partial USB SMART data from verified endurance. Show why health is unavailable even when temperature and hours can be read.

## [0.4.22] - 2026-12-20

### Windows
- Show estimated SSD health and source on Overview, with per-drive summaries above tray details.
- Try SCSI endurance and SAT-12 for USB drives. A zero Windows USB wear counter alone no longer implies 100% health.

## [0.4.21] - 2026-12-19

### Windows
- Quick Monitor shows Windows health, estimated endurance and used space separately for each drive. Added NVMe temperature sensors and a Current/Minimum/Maximum history table.
- Try Check drives for USB SMART via compatible SAT bridges. Unavailable readings remain N/A.

## [0.4.20] - 2026-12-19

### Fixed
- Windows Quick Monitor keeps SMART readings below the header while scrolling CPU, memory and Disk Usage. Additional drives scroll independently.

## [0.4.19] - 2026-12-19

### Added
- Windows tray: hover for temperature and estimated drive endurance, click for SMART and GPU readings even with notifications off.
- Windows Hardware Monitor: automatic read-only NVMe SMART, ATA failure prediction and attributes where supported, endurance history, sensor ranges, charts and JSON export. Check drives retries with Windows approval. USB bridges may hide SMART.
- NVIDIA power, fan, clocks and hardware thermal slowdown; memory speed, battery and optional LibreHardwareMonitor WMI telemetry. Opt in to hardware alerts in tray settings. No kernel driver installed.

## [0.4.18] - 2026-12-13

### Fixed
- Windows evaluates Rust incremental caches per compilation session, so recent builds no longer hide older sessions.

### Added
- Windows Cleanup & Cache can filter Rust incremental and Next.js webpack caches unchanged for over seven days. Select Safe respects the current filter. Only recognized generated files are permanently removed. Builds may take longer afterward.
- Settings → Daily cleanup lets you opt in per scanned cache. The longer of seven days and your configured minimum applies. Scan again to discover new projects.

## [0.4.16] - 2026-12-13

### Fixed
- **Windows Explorer `.dmlock` Double-Click & App Chooser**: Replaced the custom PowerShell/WPF `MediaElement` locked-file viewer (`locked_viewer.ps1`) with the native Windows **Open with** app chooser (`Choose App...` / `Default`) when unlocking `.dmlock` items from File Explorer (`--unlock`) or Spotlight Preview, and fixed `open_with_app_chooser` argument passing via `CommandExt::raw_arg` for `rundll32.exe shell32.dll,OpenAs_RunDLL`.

## [0.4.15] - 2026-12-13

### Changed
- **Play & Open With System App Chooser (Android & Windows)**: Replaced Android's embedded custom Media3 player with an OS-wide **Choose App to Play / Open With...** launcher (`Intent.createChooser` with broad `video/*`, `audio/*`, `image/*`, and `text/*` intents + Android 11+ `<queries>` package visibility) so users can play movies, music, and files with any installed player app. Added **`Choose App...`** (`rundll32 shell32.dll,OpenAs_RunDLL`) right beside default open inside Windows Spotlight Preview.

## [0.4.14] - 2026-12-13

- Android's header shows the full installed version. More now offers Add home screen shortcut on supported launchers.
- Windows Settings can add a desktop shortcut with the DiskManagement icon. The main window, tray and locked-file viewer use the existing app icon.
- Fixed the Windows PowerShell path used to launch the locked-file viewer.

## [0.4.13] - 2026-12-13

- Windows asks for administrator approval each time you check drive health. The main app stays at its original privilege level, and failed drive counters show their reason.
- Windows and Android show application icons in Installed Apps when available.
- Android includes the repository changelog with the installed version selected by default.

## [0.4.12] - 2026-12-13

- Windows Hardware Monitor checks physical drive status, temperature, wear, power-on time, and uncorrected errors when the driver reports them. The Health tab also shows live CPU, RAM, GPU load, and supported GPU temperatures, plus the latest available Windows memory diagnostic and recent display driver recovery event.
- Android Overview shows storage headroom, RAM pressure, battery status and temperature, and Android thermal status in one Hardware Monitor panel.

## [0.4.11] - 2026-12-13

- Opening a locked item from File Explorer shows a standalone password prompt. The prompt closes after the private viewing session ends and its temporary copy is removed.

## [0.4.10] - 2026-12-13

- Locked items open in a private Windows viewer. Closing it removes the temporary readable copy and requires the password again.
- Browse locked folders and preview supported images and media without exporting a permanent copy.

## [0.4.9] - 2026-12-13

### Windows
- Opening a locked file prompts for its password immediately in Disk Usage or Windows Explorer.

## [0.4.8] - 2026-12-13

### Windows
- Lock preserves NTFS file streams, including download metadata, in the encrypted vault and restores them on Unlock.

## [0.4.7] - 2026-12-13

### Windows
- Successful Lock immediately replaces the original row with a labeled locked item and closes the original preview.

## [0.4.6] - 2026-12-13

### Windows
- Lock shows progress through preparation, encryption, verification, and replacement. 100% appears after success.

## [0.4.5] - 2026-12-13

### Windows
- Lock a file or folder with a password from its preview. Locked items conceal names and file contents until unlocked. Unlocking exports a readable copy.

## [0.4.4] - 2026-12-12

### Android
- Settings reads the version from the installed APK and shows it separately from the latest public release.

## [0.4.3] - 2026-12-12

### Android
- File types uses compact Overview rows and a full-screen browser with separate extension and file search.

## [0.4.2] - 2026-12-12

### Android
- Long-press a file or folder in Disk Usage to select it. Tap additional items to add them to the selection.

## [0.4.1] - 2026-12-12

### Windows and Android
- File and folder menus now expose selection and ZIP actions directly in Disk Usage.
- **Back to folder** exits a file-type filter and restores the previous List or Treemap for the same scan location.
- **Overview → File types** filters extensions and opens their files from the saved scan.
- **Create ZIP** supports files and folders with optional AES-256 passwords. Open a ZIP to browse and extract it.
- **Disk Usage → Select items** moves checked local files and folders to Trash or Recycle Bin after confirmation.

### Windows
- **Windows profile protection** blocks selecting or recycling whole profile folders, the Users root, and ProgramData. Protected rows show a warning label.
- **Batch Recycle Bin** requires a path review and skips folders with protected, redirected, or unreadable contents.
- **File type lists** align extensions and file counts on the left, with sizes and disk shares on the right. Wide layouts add proportional usage bars.
- **Largest file types** in Overview filters the biggest extensions and opens their files from the saved scan. By Type reuses background counts and renders only visible rows.
- **Disk Usage → By Type** opens all files with the selected extension in the current folder and its subfolders.
- **System Tools → Recycle Bin** previews recycled items and restores them to their original location.
- **Browse ZIP** lists archive contents and extracts them into a new folder next to the ZIP.

## [0.4.0] - 2026-12-06

### Added
- **CorpseFinder (Windows & Android)**: Detects orphaned application folders left behind by uninstalled apps (`LocalAppData`/`Roaming` matched against Windows Registry Uninstall keys; `Android/media/` & `Android/obb/` matched against Android `PackageManager`).
- **File-Types Breakdown (Windows & Android)**: Added a `By Type` / `Types` view in **Disk Usage** grouping storage by file extension with size bars and click-to-filter navigation.
- **Zero-Loss NTFS Recovery (Windows)**: Added **Hardlink Selected (Zero-Loss)** in **Duplicates** to replace identical same-drive copies with NTFS hardlinks, plus **NTFS LZX Folder Compression** (`compact.exe /c /s /exe:lzx`) in **System Tools**.
- **Game Launchers, Browsers, Docker/WSL & Hygiene Cleaners**: Expanded Windows cache targets (`Steam` httpcache/shaders/downloading, `Epic Games`, `Discord`, `Chrome`/`Edge`/`Brave`/`Firefox`), added 1-click **Docker Prune** & **WSL fstrim** pre-compact buttons, and added a **Hygiene Scanner** (empty folders, 0-byte files, corrupt media headers, dead symlinks — Windows + Android).
- **Secure File Shredder & Wi-Fi LAN Offload (Android ↔ Windows)**: Added 2-step **Shred Permanently** (PRNG + zero overwrite before unlink) on both platforms, plus direct **Wi-Fi LAN Offload** streaming heavy phone photos/videos to DiskManagement Windows with 6-digit PIN pairing and SHA-256 verification.

### Fixed
- **Zero-Rate-Limit Updater Fallback & Instant Post-Delete UI**: Added automatic `github.com/releases/latest` web-redirect fallback when `api.github.com` returns HTTP 403, and instant in-memory tree pruning after file/folder deletions without full re-scans.

## [0.3.2] - 2026-12-06

### Added
- **Spotlight Preview, Inline Shell Thumbnails & Shrink Copy (Windows)**: Inspect files and folders in a frosted-veil Spotlight overlay (`Esc` or backdrop click closes, background hover disabled), display inline Win32 Explorer thumbnails (`IShellItemImageFactory`) for images/videos/documents, launch media in default Windows apps, view 6 KB text snippets, and create non-destructive compressed copies (`Shrink Copy` via JPEG/ffmpeg).
- **Turbo NTFS `$MFT` / USN Drive Scanner (Windows)**: Elevated drive scans automatically use native NTFS `FSCTL_QUERY_USN_JOURNAL` / `FSCTL_ENUM_USN_DATA` volume enumeration paired with `rayon` stat aggregation (silently falling back to multithreaded Win32 directory traversal when non-admin or non-NTFS).
- **SSD / NVMe S.M.A.R.T. Health & In-App Recycle Bin Restore (Windows)**: Added live physical disk health, temperature (`°C`), wear `%`, power-on hours, and error counters plus searchable **In-App Recycle Bin Restore** inside **System Tools**.
- **Advanced Windows Storage Tools**: Added **Cold Files** age filters (`All | >90d | >180d | >365d`), **CSV Export**, perceptual **Similar Photos** (dHash + `Keep Best`), **Stale Dev Project Artifacts** scanner (`node_modules`, Rust `target`, `.venv`, Unreal `Intermediate/Saved`, Gradle), and **Hidden Windows System Space** breakdown (`hiberfil.sys`, `pagefile.sys`, `swapfile.sys`, `SoftwareDistribution`, `WinSxS`, `System Volume Information`).
- **Android Companion App (`android/`, Signed R8 Release APK)**: Full internal and multi-volume storage scan (`MANAGE_EXTERNAL_STORAGE`), Obsidian & Emerald UI parity (`List | Treemap` + SHA-256 fast hashing in Rust JNI) with Windows-matching adaptive launcher icon, real-time `0–100%` scan progress (`files/s` & ETA), Spotlight preview with real background blur (`Modifier.blur`), **Media3 ExoPlayer** inline video/audio playback, Android 11+ safe **Move to Trash (30d)** (`MediaStore.createTrashRequest`), WhatsApp Sent/Media, Telegram Cache, Old Screenshots (`>30d`), Similar Photos, Cold Files, CSV/JSON report export, Home Screen Widget, daily **WorkManager Storage Watchdog** alerts, and an in-app GitHub APK self-updater with SHA-256 verification.

## [0.3.1]

### Added
- **Disk Usage** can move a folder to the Recycle Bin from the list menu or treemap. Review the exact path and acknowledge that the entire folder will move.
- **Settings → Daily cleanup** lets you check individual temp and cache locations, set a local run time, and choose a minimum file age. Cleanup runs through the tray monitor and permanently deletes eligible old files after you acknowledge the warning.

### Fixed
- Overview, Heavy Files, Cleanup, and system tables keep their row buttons visible. On narrow windows, wide tables scroll independently of the page controls.
- The tray monitor retries every two seconds while Windows is getting the notification area ready. It restores its icon if Windows Explorer restarts.
- **Settings → Background monitoring** shows whether Windows registered the icon and offers **Retry tray icon**. If the icon is registered, check the hidden-icons arrow near the clock.

### Changed
- **Settings → Daily cleanup** shows the current size of each cache and the total for checked locations. Use **Refresh sizes** to update them without rescanning the drive.
- Right-click a **Disk Usage** list row to open the same actions as its **⋯** menu.
- **Disk Usage → Treemap** uses coral, amber, blue, and slate to show each item's share of the current view. The legend explains the ranges, and a lock marks protected items.
- **Settings → View changelog** opens a compact dialog with grouped notes and a version dropdown. Read older releases offline or review the available update before downloading.
- GitHub releases use the matching version's notes from this file.
- The project website has a redesigned homepage and a Windows storage guide.

### What you need to do
- Turn on **Enable tray monitor** to show the icon. Turn on **Start in the tray when I sign in** if you want it after signing in to Windows.

## [0.3.0] - 2026-11-28

### Added
- **Interactive Squarified Treemap**: Added a `List | Treemap` toggle in **Disk Usage** with theme-aware Light and Dark tiles, hover tooltips, right-click actions, Focus Bar sync, and click-to-drill folder navigation.
- **Tray Quick Actions & Process Peek**: Added 1-click **Trim RAM** and **Unload Ollama** buttons directly in the Tray Quick Monitor flyout, plus an inline **Top 3 Heavy Processes** drawer toggled by clicking the CPU, RAM, or VRAM donut gauge.
- **Live Disk & Network I/O Sparklines**: Added real-time `R/W` disk throughput and `↓/↑` network throughput sparkline cards to the Tray Quick Monitor using native Windows PDH counters.
- **Keyboard Focus Bar Navigation**: Added `ArrowUp` / `ArrowDown` row stepping, `Enter` folder drill-down, `Backspace` parent navigation, and safety-checked `Delete` confirmation prompts in both **Overview** and **Disk Usage** (guarded when typing or confirming).
- **Windows Explorer Context Menu & `--scan <path>`**: Added HKCU-only (no admin elevation) Explorer right-click registration (`Directory` & `Directory\Background`) in **Settings**, plus `--scan <path>` CLI support with single-instance window handoff.
- **Bloat Spike Detection & Opt-In Watchdog**: Added daily summary Bloat Spike detection (`BloatSpike` alerts in **Growth & Alerts**, the top alert banner, and tray notifications) and an opt-in 24h **Auto-Clean Watchdog** strictly restricted to safe allowlisted user/app caches (rejecting Dev Bloat, AI models, OS, and user folders).
- **GitHub Actions CI & Winget Manifest**: Added `.github/workflows/release.yml` for automated Windows x64 builds, unit tests, `SHA256SUMS.txt` generation, and GitHub Releases, plus a singleton Winget manifest template at `packaging/winget/vanszas.DiskManagement.yaml`.

### Changed
- Expanded visual audit coverage across Light and Dark modes (`Usage`, `Cleanup & Cache`, `GPU, VRAM & CPU`, `Growth & Alerts`, and `Settings`) and tuned Tray Quick Monitor layout height (`704px`) so all drives and sparklines fit cleanly.

## [0.2.0] - 2026-11-24

### Added
- **Tray Quick Monitor Flyout**: Borderless Obsidian & Emerald tray popup (`--tray-popup`) with live CPU, GPU, Temp, RAM, and VRAM donut gauges plus Today / Week / Month / Year disk usage.
- **In-App GitHub Updater**: Automatic latest-release check against `vanszas/disk-management`, progress download bar, SHA-256 verification against `SHA256SUMS.txt`, and clean restart.
- **Usage Growth Graph & Vector Badges**: Interactive growth chart and procedural vector icon rail/navigation badges.

## [0.1.0] - 2026-11-20

### Added
- Initial public MIT release of **DiskManagement** by Ivan Susendra (`vanszas`).
- Multi-threaded NTFS drive and per-folder scoped scanning with 0–100% ETA progress and Back / Forward / Breadcrumb navigation.
- Safe developer and AI cache cleaner (`uv`, `pip`, `npm`, `Cargo target`, `Gradle`, `NVIDIA DXCache`, `HuggingFace`, `Ollama`) with Recycle Bin defaults and OS path protection in `src/safety.rs`.
- Live DXGI GPU/VRAM & Ollama telemetry, RAM grouping & Focus trimming, SHA-256 duplicate finder, startup/service inspection, Locksmith file-lock detection, WSL2 tools, and `--mcp` stdio server.
