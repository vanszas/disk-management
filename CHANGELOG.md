# Changelog

This file explains what changed in each DiskManagement update and what you may need to do.

For maintainers: add user-visible changes under **Unreleased**, then move them into a versioned section before tagging a release. Describe what changed, any steps users need to take, and any known limitations.

## [Unreleased]

### Fixed
- The tray monitor retries every two seconds while Windows is getting the notification area ready. It restores its icon if Windows Explorer restarts.
- **Settings → Background monitoring** shows whether Windows registered the icon and offers **Retry tray icon**. If the icon is registered, check the hidden-icons arrow near the clock.

### Changed
- **Settings → What's New** shows the full changelog inside the app, even offline. When a newer version is available, its release notes appear at the top before you download it.
- GitHub releases use the matching version's notes from this file.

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
