# Contributing to DiskManagement

Thank you for your interest in contributing to **DiskManagement**!

## Development Setup (Windows)

### Prerequisites
- Rust toolchain (stable, edition `2024`)
- Windows 10 or Windows 11 SDK (`rc.exe` is used by `build.rs` to embed `assets/app_icon.rc`)

### Useful Commands
```powershell
# Run unit & layout tests
cargo test

# Build optimized release binary
cargo build --release

# Run visual audit (writes live screenshots to a folder)
.\target\release\disk-management.exe --visual-audit .\audit_out
```

## Coding Guidelines
- Keep safety guards in `src/safety.rs` intact — never bypass OS/user data protection checks.
- Preserve responsive layouts down to narrow window sizes (`760x620` and `420x380` minimum).
- All progress indicators must display clear, deterministic `0–100%` states via `theme::loading_bar`.
- Do not add third-party copyrighted icons, telemetry, or external network dependencies.

## License (Inbound = Outbound)

By submitting a pull request or patch to this repository, you agree that your contributions will be licensed under the project's **MIT License** (`LICENSE`), and that you have the right to grant that license.
