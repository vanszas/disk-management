<div align="center">

<img src="docs/favicon.svg" alt="DiskManagement Logo" width="68" height="68" />

# DiskManagement

**Fast, minimalist Windows disk space analyzer, developer cache cleaner, and live GPU/VRAM & RAM monitor — compiled into a single native Rust executable.**

[![License: MIT](https://img.shields.io/badge/License-MIT-3B82F6.svg)](LICENSE)
[![Release](https://img.shields.io/github/v/release/vanszas/disk-management?label=Release&color=10B981)](https://github.com/vanszas/disk-management/releases/latest)
[![Platform: Windows & Android](https://img.shields.io/badge/Platform-Windows%2010%2F11%20%7C%20Android%208%2B-0078D6.svg)](https://github.com/vanszas/disk-management/releases/latest)
[![Built with Rust](https://img.shields.io/badge/Built%20with-Rust%20%2B%20egui%20%2F%20Compose-orange.svg)](Cargo.toml)
[![Website](https://img.shields.io/badge/Website-GitHub%20Pages-6366F1.svg)](https://vanszas.github.io/disk-management/)
[![Creator: vanszas](https://img.shields.io/badge/Creator-vanszas-1ED760.svg)](https://github.com/vanszas)

[Download Latest (`.exe` &amp; `.apk`)](https://github.com/vanszas/disk-management/releases/latest) · [Changelog](CHANGELOG.md) · [Official Landing Page](https://vanszas.github.io/disk-management/) · [GitHub @vanszas](https://github.com/vanszas) · [Report a Bug](https://github.com/vanszas/disk-management/issues) · [Third-Party Licenses](THIRD_PARTY_LICENSES.md)

</div>

---

## Overview

**DiskManagement** is an open-source, lightweight Windows utility written in **Rust** (`eframe`/`egui` + native Win32/DXGI APIs) for developers, creators, and power users who want a modern alternative to WizTree, WinDirStat, and BleachBit — with real-time **GPU/VRAM & Ollama telemetry**, **RAM focus trimming**, and **zero bloatware or telemetry**.

<p align="center">
  <img src="docs/screenshots/overview-dark.png" alt="DiskManagement Overview Dashboard Dark Mode showing CPU GPU VRAM RAM telemetry, drive capacity, safe reclaimable space, and folder drill-down" width="100%" />
</p>

---

## Key Features

### Storage Analysis & Navigation
- **Fast Drive & Folder Scanning (`$MFT` + Win32)**: Multithreaded NTFS scanning with optional direct NTFS `$MFT` / USN volume enumeration (when elevated), realistic **0–100% progress bar**, live speed (`files/s`), and ETA estimation.
- **Interactive Folder Explorer & Squarified Treemap (`Disk Usage`)**: Switch between **List | Treemap** modes, browse subdirectories with **Back / Forward history**, **Up / Root**, **clickable breadcrumbs**, and **Keyboard Focus Bar navigation** (`ArrowUp`/`ArrowDown`, `Enter`, `Backspace`, `Delete` confirmation) plus instant file-type filtering and search.
- **Growth Tracking, Bloat Spikes & Space Goals**: Daily/weekly/monthly storage snapshots (`.gz`-compressed locally) with sudden **Bloat Spike** detection, alert cards, and tray notifications.
- **Windows Explorer Integration & Opt-In Watchdog**: One-click HKCU-only (no admin required) Explorer right-click `"Scan with DiskManagement"` menu (`--scan <path>` with single-instance handoff) and an opt-in 24h **Auto-Clean Watchdog** restricted strictly to safe allowlisted caches.
- **Heavy Files, Cold Files & Duplicates / Similar Photos**: Fast size-bucket prefiltering with SHA-256 duplicate verification, Cold Files age filters (`>90d`, `>180d`, `>365d`), CSV export, and perceptual dHash **Similar Photos** grouping with **Keep Best**.
- **Spotlight Preview & Shrink Copy**: Inspect selected files or folders in a frosted-veil overlay (disabling background hover) with inline Win32 Explorer thumbnails, launch media in default apps, read text snippets, and create non-destructive compressed copies (`Shrink Copy`).

### Safe Developer, AI & System Cache Cleanup
- **Allowlisted Cache & Dev Artifact Detection**: Identifies `uv`, `pip`, `npm`, stale project build trees (`node_modules`, Cargo `target`, `.venv`, Unreal `Intermediate/Saved`, Gradle), `NVIDIA DXCache`, Windows `Temp`, `HuggingFace Hub`, and `Ollama` model caches with **Safe** vs. **Review** risk classification.
- **SSD / NVMe Health, Hidden System Space & Recycle Bin Restore**: Check S.M.A.R.T. temperature/wear/errors, break down `hiberfil.sys`, `pagefile.sys`, `swapfile.sys`, `SoftwareDistribution`, `WinSxS`, and restore recently deleted items directly from the in-app **Recycle Bin** drawer.

### Android Companion App (`android/`)
- **Signed R8 Mobile Parity & Rust JNI Core**: Full internal & multi-volume storage scan (`MANAGE_EXTERNAL_STORAGE`), Obsidian & Emerald UI, Rust JNI Treemap + SHA-256 fast hashing, Spotlight background blur with **Media3 ExoPlayer** video/audio playback, Android 11+ safe **Move to Trash (30d)**, WhatsApp/Telegram/Screenshot cleaners, daily **WorkManager Watchdog** notifications, Home Screen Widget, and in-app GitHub APK self-updater with SHA-256 verification.
- **Recycle Bin First**: Cleanup actions send items to the Windows Recycle Bin by default via [`trash`](https://crates.io/crates/trash), with critical OS paths strictly protected in [`src/safety.rs`](src/safety.rs).
- **Smart Clean**: One-click selection of verified safe caches and stale temp items without touching user documents or OS folders.

### Live Hardware, VRAM, RAM & System Tools
- **GPU, Dedicated VRAM & Ollama Telemetry**: Live DXGI adapter monitoring showing GPU utilization, temperature, Dedicated VRAM vs. Shared GPU Memory pressure, per-process VRAM breakdown, and local Ollama resident models (`127.0.0.1:11434`).
- **RAM & Focus Mode**: Process grouping, physical/commit RAM breakdown, and safe working-set trimming (`EmptyWorkingSet`) to reclaim memory without killing apps.
- **Installed Apps, Startup & Background Tasks**: Detect unused/rarely-used installed programs, manage HKCU/HKLM startup entries, and inspect running services.
- **Tray Quick Monitor Flyout**: Left-clicking the tray icon opens a compact Obsidian & Emerald popup showing CPU, GPU, Temp, RAM, and VRAM donut gauges, clickable **Top 3 Heavy Processes** peek drawers, 1-click **Trim RAM** & **Unload Ollama** actions, live **Disk & Network I/O sparklines**, Today / Week / Month / Year disk usage, and an **Open App** button.
- **In-App GitHub Updater**: Checks the latest GitHub release automatically, downloads updates with 0–100% progress and SHA-256 verification, and cleanly restarts into the new version.
- **Locksmith & WSL2 Tools**: Identify processes locking files/folders via Windows Restart Manager and reclaim space from WSL2 virtual disks.
- **MCP Server Mode (`--mcp`)**: Built-in Model Context Protocol (`stdio`) interface for AI coding assistants to inspect drive usage safely (read-only/guided).

---

## Screenshots

| Live 0–100% Scan & Cleanup Progress | Folder History & Breadcrumbs (`Disk Usage`) |
| :---: | :---: |
| <img src="docs/screenshots/overview-progress.png" alt="Realistic 0-100% scan progress bar with ETA and active cleanup progress" /> | <img src="docs/screenshots/disk-usage.png" alt="Disk Usage explorer with Back Forward history buttons and clickable breadcrumbs" /> |

| GPU, Dedicated VRAM & Process Monitor | Developer & AI Cache Cleanup |
| :---: | :---: |
| <img src="docs/screenshots/gpu-vram.png" alt="Live NVIDIA GPU utilization, Dedicated VRAM monitor, and Ollama model telemetry" /> | <img src="docs/screenshots/cleanup-cache.png" alt="Safe cleanup view highlighting uv, npm, NVIDIA DXCache, Cargo target, and Ollama models" /> |

<details>
<summary><strong>Preview Light Theme</strong></summary>
<br />
<img src="docs/screenshots/overview-light.png" alt="DiskManagement Overview Dashboard in Clean Light Theme" width="100%" />
</details>

---

## Why DiskManagement vs. Alternatives?

| Feature | DiskManagement | WinDirStat | WizTree | BleachBit |
| --- | :---: | :---: | :---: | :---: |
| **Native Rust Single `.exe` (No Installer Required)** | Yes | No | Proprietary | Python Runtime |
| **Dark & Light Responsive Modern UI** | Yes | Legacy | Legacy | GTK |
| **Back / Forward / Breadcrumb Navigation** | Yes | Partial | Partial | No |
| **Developer & AI Caches (`uv`, `npm`, `Cargo`, `Ollama`, `DXCache`)** | Yes | No | No | Partial |
| **Live GPU & Dedicated VRAM Process Monitor** | Yes | No | No | No |
| **RAM Grouping & Focus Trimming** | Yes | No | No | No |
| **Open-Source License** | **MIT** | GPL-2.0 | Proprietary Freeware | GPL-3.0 |

---

## Quick Start

### Option 1: Download Prebuilt Binary / APK (Recommended)
1. Go to the [**Latest Release page**](https://github.com/vanszas/disk-management/releases/latest).
2. Download the Windows x64 executable (`disk-management-*-windows-x64.exe`) or the Android APK (`disk-management-*-android.apk`).
3. Optionally verify its checksum against `SHA256SUMS.txt` in PowerShell:
   ```powershell
   Get-FileHash .\disk-management-*-windows-x64.exe -Algorithm SHA256
   ```
4. Double-click to run — **no installation, no telemetry, no admin rights required** for normal drive scans, Explorer HKCU integration, and user cache cleanup.

> **Note on Windows SmartScreen**: Unsigned open-source binaries may trigger a first-run SmartScreen prompt until reputation builds up. You can inspect the entire Rust source code in this repository or compile from source below. See also the [Winget manifest template](packaging/winget/vanszas.DiskManagement.yaml).

### Option 2: Build from Source
Requirements: **Rust (2024 edition)** and **Windows 10/11 SDK** (`rc.exe` is used by `build.rs` to embed [`assets/app_icon.ico`](assets/app_icon.ico)).

```powershell
git clone https://github.com/vanszas/disk-management.git
cd disk-management
cargo test
cargo build --release
.\target\release\disk-management.exe
```

### Optional CLI Flags
- `--scan <path>`: Open and immediately scan a folder (hands off to an already-running `DiskManagement` window if present).
- `--tray`: Start the lightweight Windows notification-area background monitor.
- `--tray-popup`: Open the borderless Tray Quick Monitor flyout window.
- `--mcp`: Start the stdio Model Context Protocol server (`src/mcp.rs`).
- `--visual-audit <dir>`: Capture automated responsive Light & Dark layout verification screenshots.
- `--demo-screenshots <dir>`: Render sanitized sample screenshots for documentation.

---

## Safety, Privacy & Zero-Telemetry Guarantee

- **100% Local Execution**: All scanning, hashing, snapshot compression, and hardware monitoring run strictly on your machine. No analytics, tracking SDKs, or outbound telemetry requests exist.
- **Reversible Deletions**: Files and caches sent to cleanup use the Windows Recycle Bin by default.
- **Strict OS Protection**: Core system paths (`Windows`, `Program Files`, boot partitions) and critical system processes are guarded in [`src/safety.rs`](src/safety.rs).
- Read [`SECURITY.md`](SECURITY.md) for our complete security architecture and vulnerability reporting process.

---

## License & Legal Clarity

- **License**: Released under the permissive [**MIT License**](LICENSE) (`Copyright (c) 2026 Ivan Susendra (vanszas)`). You are free to use, modify, and distribute this software (including commercially) provided the copyright notice and license disclaimer are preserved.
- **Original Artwork**: The database application icon and all sidebar vector glyphs are 100% original procedural artwork written for DiskManagement (`src/ui/icons.rs`).
- **Third-Party Components**: Full crate licenses and bundled UI font attributions (`Hack`, `Ubuntu-Light`) are documented transparently in [**`THIRD_PARTY_LICENSES.md`**](THIRD_PARTY_LICENSES.md).
- **Warranty Disclaimer**: Provided **"AS IS"**, without warranty of any kind. Always review flagged `Review`-risk items (such as compiled build targets or AI model weights) before cleaning.
