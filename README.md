# Minecraft Server Manager

**English** | [繁體中文](docs/README.zh-TW.md)

[![Platform](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?logo=windows&logoColor=white)](https://www.microsoft.com/windows)
[![Rust](https://img.shields.io/badge/Rust-Edition%202024-000000?logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Slint](https://img.shields.io/badge/UI-Slint-2379F4)](https://slint.dev/)
[![License: GPLv3](https://img.shields.io/badge/License-GPLv3-blue)](LICENSE)
[![CI](https://github.com/Colin955023/MinecraftServerManager/actions/workflows/ci-test.yml/badge.svg)](https://github.com/Colin955023/MinecraftServerManager/actions/workflows/ci-test.yml)
[![CodeQL Analysis](https://github.com/Colin955023/MinecraftServerManager/actions/workflows/codeql.yml/badge.svg)](https://github.com/Colin955023/MinecraftServerManager/actions/workflows/codeql.yml)
[![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/Colin955023/MinecraftServerManager/badge)](https://scorecard.dev/viewer/?uri=github.com/Colin955023/MinecraftServerManager)
[![OpenSSF Best Practices](https://www.bestpractices.dev/projects/11917/badge)](https://www.bestpractices.dev/projects/11917)

A free, open-source Minecraft server manager for Windows, built with **Rust + Slint**. Distributed as a **single portable `.exe`** with no installation or extraction required, supporting Windows 10 (2004+) and Windows 11 (x64). See the [User Guide](docs/USER_GUIDE.md#system-requirements--environment) for system requirements.

**[Download latest MinecraftServerManager.exe](https://github.com/Colin955023/MinecraftServerManager/releases/latest/download/MinecraftServerManager.exe)** ([All releases & changelog](https://github.com/Colin955023/MinecraftServerManager/releases) · [Project website](https://colin955023.github.io/MinecraftServerManager/))

## Key Features

- **Create & Import**: Supports Paper, Fabric, Quilt, Forge, and NeoForge. Import existing server folders, ZIP archives, or Modrinth `.mrpack` modpacks (copy or move mode) with automatic Java matching from official Mojang JSON metadata, readiness indicators, and startup guardrails.
- **Multi-Server & Monitoring**: Track registered servers with background disk-usage calculation, live console (level/keyword filtering, command history, incremental sync), IP/VPN/NIC/Wi-Fi detection, multi-interface switching, port probing, click-to-copy addresses and player names, online players, and crash reports.
- **Backups & Server Lists**: Offline, live, and scheduled backups with automatic rotation, safe restore (preserving live `logs/` and `crash-reports/`), root directory relocation, OP/whitelist/ban lists, and a validated GUI editor for `server.properties` (common, advanced, and custom entries).
- **Server Upgrades & Java**: One-click Minecraft and loader upgrades with automatic pre-upgrade backup, rollback on failure, and downgrade protection. Detect local Java installations and install, update, or uninstall them via `winget`.
- **Mods & Plugins**: Scan `mods/` and Paper `plugins/`, one-click enable/disable, Modrinth update selection with dependency previews, local JAR installation queue, and TXT/JSON/HTML/XLSX export.
- **Single Portable Executable**: Native GPU-accelerated UI (FemtoVG with software fallback) compiled with `lto = "fat"` and zero extra runtime dependencies. Normal mode never writes to `%TEMP%`; optional Trial Mode runs inside an isolated `%TEMP%` directory with optional cleanup on exit.

## Usage

Download `MinecraftServerManager.exe` and double-click to launch (no installer, no extraction). For full feature walkthroughs, shortcuts, and tips, see the **[User Guide](docs/USER_GUIDE.md)**.

> [!NOTE]
> **Windows SmartScreen**: Because this open-source executable is not signed with a commercial EV certificate, Windows SmartScreen may display an "Unknown publisher" warning on first launch. You can verify the release integrity against the public GitHub Actions build logs and the release `.sha256` checksum.

> [!NOTE]
> **Windows 10 21H1 and earlier (`winget`)**: `winget` is preinstalled starting with Windows 10 21H2. On earlier builds, update or install **App Installer** from the Microsoft Store or download it from [`microsoft/winget-cli`](https://github.com/microsoft/winget-cli/releases). Alternatively, install Java manually from its official website and the app will auto-detect it.

### Building from Source

Requires **Windows 10 (2004+)** or **Windows 11 x64** and the **Rust toolchain**.
- `cargo run -p msm-app` works in standard Windows PowerShell 5.1 or Command Prompt.
- Scripts under `scripts\*.ps1` require **PowerShell 7.1 or later (`pwsh`)**; Windows PowerShell 5.1 is not supported for these scripts. PowerShell 7 installs side-by-side with 5.1:
  - With `winget`: `winget install Microsoft.PowerShell`
  - On older Windows 10 builds without `winget`: see Microsoft Learn [Installing PowerShell on Windows](https://learn.microsoft.com/en-us/powershell/scripting/install/installing-powershell-on-windows) for MSI/MSIX installers.
  - Run `pwsh` to start a PowerShell 7 session, then verify with `pwsh -NoProfile -Command '$PSVersionTable.PSVersion'`.
- `scripts\rust_quality_gate.ps1` additionally requires `cargo-machete` (e.g., `cargo install cargo-machete`) and `betterleaks` (e.g., `winget install Betterleaks.Betterleaks`).

```powershell
# Run app
cargo run -p msm-app

# Quality gate: fmt, Clippy, dependency check, tests, and secret scan (requires PowerShell 7.1+, cargo-machete, betterleaks)
pwsh -NoProfile -File scripts\rust_quality_gate.ps1

# Build the standalone release executable to output\MinecraftServerManager.exe (add -SmokeTest for isolated startup verification)
pwsh -NoProfile -File scripts\rust_build.ps1
```

## Documentation

- [Technical Overview](docs/TECHNICAL_OVERVIEW.md)
- [User Guide](docs/USER_GUIDE.md)
- [Contributing Guide](CONTRIBUTING.md)

## License

[GPL-3.0-only](LICENSE) (third-party notices in [COPYING.md](COPYING.md)).

---

*NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT.*
