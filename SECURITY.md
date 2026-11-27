# Security Policy

## Safety & Privacy Design

DiskManagement is designed to minimize accidental data loss and protect local privacy:

1. **Recycle Bin First**: Cleanup and delete operations send items to the Windows Recycle Bin via `trash` unless the user explicitly chooses permanent deletion or empties the Recycle Bin.
2. **OS & Critical Path Guards**: Critical Windows directories (`C:\Windows`, `Program Files`, EFI/boot paths, system hives) and protected OS processes are blocked from accidental deletion or termination (`src/safety.rs`).
3. **Zero Telemetry**: DiskManagement collects **no analytics, no usage tracking, and no crash uploads**.
4. **Local-Only Network Queries**: The optional **Ollama Models in VRAM** panel queries `http://127.0.0.1:11434` (`localhost` loopback only) when checking locally loaded models. No external network requests are made by the application.
5. **No Silent Privilege Escalation**: Read-only monitoring and user-space cache cleanup work without Administrator privileges. Elevated actions only occur if the user explicitly confirms an administrative action.

## Supported Versions

| Version | Supported |
| --- | --- |
| `0.1.x` | Yes |

## Reporting a Vulnerability

If you discover a safety bypass, path traversal issue, unintended deletion edge case, or privilege issue:

1. Please **do not** disclose exploit details publicly before a fix is available.
2. Open a private **Security Advisory** on GitHub (`Security` -> `Advisories` -> `Report a vulnerability`) or contact the maintainer via GitHub (`@vanszas`) if advisories are unavailable.
3. Include reproduction steps, Windows version, and affected path/module if known.
