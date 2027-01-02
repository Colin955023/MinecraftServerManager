# Minecraft Server Manager — Technical Overview (Rust + Slint)

**English** | [繁體中文](TECHNICAL_OVERVIEW.zh-TW.md)

## Technology Stack

| Area | Technology |
| :--- | :--- |
| **Platform** | Windows 10 (2004 / Build 19041+) and Windows 11 (x64) |
| **Language** | Rust (edition 2024), static CRT (`+crt-static`) |
| **UI** | Slint (`FemtoVG` with automatic `Software` fallback), custom frameless `FluentTitleBar` |
| **Packaging** | True standalone `.exe`; normal mode never extracts or writes to `%TEMP%` (only Trial Mode uses an isolated `%TEMP%` directory) |
| **Hardened Build** | `control-flow-guard`, `/CETCOMPAT`, `lto = "fat"`, `panic = "abort"`, `strip = "symbols"` |
| **License** | `GPL-3.0-only` |

## Workspace Architecture

```text
Cargo.toml
.cargo/config.toml
crates/
├─ msm-domain/      Pure domain models, version rules, and name validation (zero OS dependencies)
├─ msm-core/        Workflows, backup orchestration, and trait boundaries (depends only on msm-domain)
├─ msm-win32/       Windows API wrappers (visual fallbacks, window placement/DPI conversion, local timezone formatting, safe file open, Job Objects, EcoQoS, sleep inhibition)
├─ msm-infra/       Filesystem, ZIP, HTTP, process, Java, and config implementations
└─ msm-app/         Slint UI and application entry point (.slint sources in ui/)
tests/
└─ msm-arch-tests/  Static architecture tests enforcing layer boundaries and security invariants
```

- **Strict source/test separation**: Each crate's `src/` contains only production code; tests live exclusively under `tests/` (inline `#[cfg(test)]` modules in `src/` are prohibited).

## Core Design Highlights

1. **Data Compatibility**: Stores data in `%LOCALAPPDATA%\Programs\MinecraftServerManager` (overridable via `MSM_USER_DATA_DIR`), maintaining 100% compatibility with C# v2.3.3 `user_settings.json`, `servers.json`, `running_servers.json`, and launch scripts.
2. **Safe File I/O & Archives**: Verifies canonical paths via Win32 handles (preventing path traversal and junctions) and performs atomic file replacement. Archive extraction guards against Zip Slip and Zip Bombs, and backup restores stage `logs/` and `crash-reports/` before overwriting.
3. **Process Execution & Security**: Launches `java.exe` directly via `CreateProcessW` (never `cmd.exe`), binds short-lived utilities to Job Objects, and filters dangerous JVM flags and sensitive environment variables. Required Java versions are determined strictly from official Mojang JSON metadata (missing entries are fetched individually in the background; install, upgrade, and manual scan actions bypass the cache and refresh `java_candidates_cache.json`).
4. **Networking & Self-Updates**: Restricts traffic to public HTTPS (TLS 1.2/1.3) with per-hop redirect host validation, rate limiting, and circuit breaking. Auto-updates only accept immutable GitHub Releases and verify `.sha256` digests and 64-bit PE headers (without commercial code-signing certificates).
5. **Win10/11 Visuals & DPI**: Detects the true OS build via `RtlGetVersion` at startup. Applies native Mica and rounded corners on Windows 11, falling back to a dark title bar and simulated Mica tint on Windows 10. Restores window coordinates, size, and maximized state via `SetWindowPlacement` once the `HWND` is ready. UI scaling is applied through `SLINT_SCALE_FACTOR`; confirming a change releases the single-instance lock, strips inherited stale environment variables, and restarts automatically.
6. **Mod & Dependency Resolution**: Inspects Jar-in-Jar embedded dependencies (`embedded_ids`) and integrates with Modrinth (hash-first lookup, batched version caching, Quilt expanded to `["quilt", "fabric"]`, NeoForge kept as `["neoforge"]`, client-only mod filtering, and major-version upgrade warnings).

## Shared Entry Points & Architecture Rules (R1–R15, carried from v2.3.2 and aligned with Rust)

> Rules marked **Automated** are enforced on every `cargo test` run by [architecture.rs](../tests/msm-arch-tests/tests/architecture.rs). Update both this table and the test suite whenever adding a shared entry point or allowlisted exception.

| ID | Rule | Required Entry Point / Constraint | Enforcement | Allowlisted Exceptions |
| :--- | :--- | :--- | :--- | :--- |
| R1 | Layer dependencies | `msm-domain` has zero internal dependencies; `msm-core` depends only on `msm-domain`; `msm-win32` never depends on `msm-core`/`msm-infra`/`msm-app`; `msm-infra` never depends on `msm-app` | Automated | None |
| R2 | Source/test separation | Inline `#[cfg(test)]` is forbidden in all `crates/*/src/` files | Automated | None |
| R3 | Single target platform | Windows 10/11 x64 only; redundant `#[cfg(windows)]` or `#[cfg(not(windows))]` branches are forbidden in production code | Automated | None |
| R4 | `unsafe` encapsulation | Win32 `unsafe` code is centralized in `msm-win32` with `// SAFETY:` comments | Code review | `crates/msm-app/src/main.rs` (single-threaded startup environment setup) |
| R5 | File I/O & symlink safety | Route bounded reads, atomic writes, and path boundary checks through `SafeFileSystem` (`read_bytes_bounded`, `write_atomic`, `resolve_stable_*`, `sanitize_*`); use `msm_win32::open_file_no_reparse` to block reparse points and `fs::symlink_metadata` for directory checks; `msm_win32::FILE_ATTRIBUTE_REPARSE_POINT` is the sole constant source | Automated (constant & `ZipArchive::extract`) | `crates/msm-infra/src/logging.rs` (direct `std::fs` for logs and `session.marker`); Trial Mode, low-level streaming, and legacy directory operations (`app_shell.rs`, `backup.rs`, `import.rs`, `relocator.rs`, `updater/service.rs`, `safe_zip.rs`, `mrpack.rs`, `http/client.rs`, `exporter.rs`, `pe_inspector.rs`, `inspector.rs`) |
| R6 | ZIP / JAR safety | Forbid `ZipArchive::extract(` (mitigates `RUSTSEC-2026-0546` / CVE-2026-115909); reuse `SafeZipArchive` (with `is_link_or_special_node` and zip-bomb limits); parse JAR manifests via `integrity_jar::parse_manifest_headers` (RFC continuation support) | Automated | `crates/msm-infra/src/servers/mrpack.rs` (entry-by-entry `.mrpack` override extraction sharing `is_link_or_special_node`) |
| R7 | External process safety | Forbid `cmd.exe /c` and `cmd /c`; invoke `CreateProcessW` or `ProcessRunner` directly (short-lived tools bound to `JobObject`) | Automated | None |
| R8 | HTTP & redirect safety | Route requests through `HttpDownloadClient` + `TrustedHostPolicy` + `resolve_redirect_url`; enforce TLS 1.2/1.3, per-hop public IP checks, and host allowlists | Review / integration tests | `crates/msm-infra/src/network.rs` (`PUBLIC_IP_CLIENT`: parallel HTTPS public IP race using shared `PublicIpDnsResolver`, TLS 1.2+, redirects disabled, 4s timeout) |
| R9 | Single source of loader rules | Resolve loaders, layouts, and Modrinth query tags via `LoaderKind::parse`, `LoaderKind::descriptor()`, and `LoaderKind::layout()` | Review / unit tests | `crates/msm-infra/src/mods/modrinth.rs` (extra query aliases for `spigot`, `purpur`, `velocity`, `waterfall`, `bungeecord`) |
| R10 | External JSON null safety | Nullable external JSON fields must use `#[serde(default, deserialize_with = "crate::deserialize_null_default")]` | Code review | None |
| R11 | UI tasks & mutual exclusion | Centralize `msm-app` background UI tasks and panic-safe guards in `ui_task::{spawn_ui_task, AtomicFlagGuard}` and `app_context::{BG_TASKS, PendingTaskSlot}` (single `AtomicU8` state machine + consuming guard); duplicate `AtomicFlagGuard`/`ResetFlag`/`ResetQueueFlag` definitions are forbidden | Automated | None |
| R12 | Shared Slint components | Use `MemoryWarningBanner` for memory warnings and Slint `ConfirmDialog` for confirmation dialogs | Code review | None |
| R13 | PowerShell script standard | Every `.ps1` script under `scripts/` must be UTF-8 with BOM and begin with `#Requires -Version 7.1` | Automated | None |
| R14 | Test temp-directory hygiene | Use `TempTestDir` from `tests/common/mod.rs` (RAII cleanup + PID + atomic counter) | Code review | `crates/msm-win32/tests/fs_handle_tests.rs` (standalone low-level crate with its own RAII + PID + atomic counter helper) |
| R15 | i18n unmanaged CJK guard | Centralize all Slint UI strings in `crates/msm-app/ui/strings.slint`; forbid unmanaged CJK characters in `msm-win32`, `msm-domain`, and non-allowlisted `msm-core` and `msm-infra` sources | Automated | `crates/msm-app/ui/strings.slint` (Slint global string table); `crates/msm-core/src/{properties_metadata.rs,properties_codec.rs,jvm_policy.rs}` (bilingual metadata and validation copy); `crates/msm-infra/src/{network.rs,mods/exporter.rs,updater/service.rs,java/winget.rs}` (network labels, save-dialog filters, bilingual release notes, localized Windows `winget` stdout parsing) |

## Build & Security Toolchain

- `scripts/rust_quality_gate.ps1`: Runs `cargo fmt --all -- --check` → `cargo clippy --workspace --all-targets --locked -- -D warnings` → `cargo machete` / `cargo deny check` → `cargo nextest run --workspace --locked` + `cargo test --doc --workspace --locked` → version consistency & website JS syntax checks → `betterleaks` secret scan (enforced locally and in CI; pass `-Fix` locally to auto-format and apply Clippy fixes).
- `scripts/rust_build.ps1`: Builds the standalone executable via `cargo build --release --locked` to `output\MinecraftServerManager.exe` and prints its size, SHA-256 digest, and elapsed time.
- `.github/workflows/ci-test.yml` and `build-release.yml`: Both pin `Swatinem/rust-cache` by commit SHA (`ci-test.yml` writes baseline caches on `master` only; `build-release.yml` reuses `win-release` with `save-if: "false"`). `ci-test.yml` also runs `dependency-audit` (pinned `cargo-audit` `0.23.0`). `.github/workflows/codeql.yml` analyzes `rust`, `actions`, and `javascript-typescript` using `build-mode: none`.
- `.github/workflows/build-release.yml`: Generates an `SPDX-2.3` SBOM via Anchore `syft` v1.58.0 and attaches SLSA provenance and SBOM attestations via GitHub `actions/attest`.
