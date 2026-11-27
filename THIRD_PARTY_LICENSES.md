# Third-Party Licenses & Legal Notices

## 1. DiskManagement Original Code & Artwork

All Rust source files (`src/**`), build scripts (`build.rs`), UI vector graphics (`src/ui/icons.rs`), the application icon (`assets/app_icon.ico`), and documentation/web assets (`docs/**`, `README.md`) in this repository are original works created for **DiskManagement** and licensed under the **MIT License** (see [`LICENSE`](LICENSE)).

All sidebar vector glyphs and the 3-tier database application icon are **100% original procedurally generated geometry** written in Rust; no third-party icon packs, external SVGs, or proprietary raster icons are included or redistributed.

---

## 2. Direct Rust Dependencies

This project compiles against open-source Rust crates managed via `Cargo.toml` and `Cargo.lock`:

| Crate | Purpose | SPDX License |
| --- | --- | --- |
| [`eframe`](https://crates.io/crates/eframe) | Native Windows GUI framework (`egui` app runner) | `MIT OR Apache-2.0` |
| [`egui`](https://crates.io/crates/egui) | Immediate-mode 2D GUI toolkit | `MIT OR Apache-2.0` |
| [`windows`](https://crates.io/crates/windows) | Windows DXGI / Win32 bindings | `MIT OR Apache-2.0` |
| [`windows-sys`](https://crates.io/crates/windows-sys) | Lightweight Win32 / Wdk system bindings | `MIT OR Apache-2.0` |
| [`winreg`](https://crates.io/crates/winreg) | Read-only & startup registry inspection | `MIT` |
| [`trash`](https://crates.io/crates/trash) | Recycle Bin integration (safe reversible deletion) | `MIT` |
| [`rayon`](https://crates.io/crates/rayon) | Data-parallel directory scanning & hashing | `MIT OR Apache-2.0` |
| [`serde`](https://crates.io/crates/serde) / [`serde_json`](https://crates.io/crates/serde_json) | Settings, snapshot & MCP JSON serialization | `MIT OR Apache-2.0` |
| [`chrono`](https://crates.io/crates/chrono) | Timestamps & daily scan history dates | `MIT OR Apache-2.0` |
| [`sha2`](https://crates.io/crates/sha2) | SHA-256 hashing for duplicate file verification | `MIT OR Apache-2.0` |
| [`flate2`](https://crates.io/crates/flate2) | Compressed local growth snapshot storage | `MIT OR Apache-2.0` |

### Transitive Dependencies

All transitive crates resolved in `Cargo.lock` for Windows builds are permissively licensed (`MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Zlib`, `Unicode-3.0`, `0BSD`, `BSL-1.0`, `Unlicense`). Dual-licensed transitive crates (`r-efi` under `MIT OR Apache-2.0 OR LGPL-2.1-or-later`, and `self_cell` under `Apache-2.0 OR GPL-2.0-only`) are used and distributed strictly under their permissive **`MIT`** / **`Apache-2.0`** license options.

---

## 3. Bundled Fonts in Compiled Windows Binaries

Prebuilt `.exe` binaries statically include `egui`'s default UI fonts (`epaint_default_fonts`):

- **Hack** — Licensed under the MIT License and Bitstream Vera License (`Copyright (c) 2018 Source Foundry Authors`).
- **Ubuntu-Light** — Licensed under the Ubuntu Font License 1.0 (`Copyright 2011 Canonical Ltd.`).

---

## 4. Trademarks & No-Affiliation Disclaimer

Microsoft Windows, NTFS, WSL2, NVIDIA, GeForce, AMD, Intel, Ollama, HuggingFace, Node.js/npm, Rust/Cargo, Gradle, and any other third-party product names mentioned in the UI or documentation are trademarks or registered trademarks of their respective owners. Their mention is purely descriptive for compatibility and monitoring features; **DiskManagement** is an independent open-source project and is not affiliated with, sponsored by, or endorsed by any of those entities.
