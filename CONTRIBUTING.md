# Contributing Guide

**English** | [繁體中文](docs/CONTRIBUTING.zh-TW.md)

Thank you for contributing to Minecraft Server Manager! Please follow the checklist below before opening a pull request.

## Prerequisites

- **OS**: Windows 10 (2004+) or Windows 11 (x64)
- **Tools**: Rust (`rustup`), PowerShell 7.1+ (`pwsh`), `cargo-machete` (e.g., `cargo install cargo-machete`), and `betterleaks` (required by both local and CI quality gates, e.g., `winget install Betterleaks.Betterleaks`)

## Common Commands

Run the quality gate after modifying code or tests:

```powershell
pwsh -NoProfile -File scripts\rust_quality_gate.ps1
```

Build the standalone `.exe`:

```powershell
pwsh -NoProfile -File scripts\rust_build.ps1
```

## Development Guidelines

- Follow the layered architecture and security rules in the [Technical Overview](docs/TECHNICAL_OVERVIEW.md).
- Keep production code in `src/` and tests in `tests/`; do not mix inline `#[cfg(test)]` modules into `src/`.
- Include or update automated tests (unit, integration, or architecture tests) for significant features and bug fixes.
- Default public documentation is written in **English**; keep matching Traditional Chinese counterparts (`docs/*.zh-TW.md`) concise and aligned with Taiwan terminology where applicable.
- Save all PowerShell scripts under `scripts/` as **UTF-8 with BOM**, starting with `#Requires -Version 7.1` on the first line.
- Tests must be headless (no GUI pop-ups), offline (no live network calls), and leave no leftover temporary files.

## Pull Requests and Reporting

- All commits must be GPG- or SSH-signed; pull requests are merged via **Squash and merge** only.
- For bug reports or feature requests, open a [GitHub Issue](https://github.com/Colin955023/MinecraftServerManager/issues/new/choose).
- For security vulnerabilities, report privately according to the [Security Policy](.github/SECURITY.md).
