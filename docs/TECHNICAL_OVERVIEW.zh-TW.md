# Minecraft 伺服器管理器技術手冊（Rust + Slint）

[English](TECHNICAL_OVERVIEW.md) | **繁體中文**

## 技術堆疊

| 項目 | 技術 |
| :--- | :--- |
| **系統** | Windows 10（2004 / Build 19041+）與 Windows 11 x64 |
| **語言** | Rust（edition 2024）、靜態 CRT（`+crt-static`） |
| **介面** | Slint（`FemtoVG` ＋ `Software` 自動備援）、自訂無框 `FluentTitleBar` |
| **打包** | 真正單一 `.exe`，一般正式模式不解壓縮、不寫 `%TEMP%`（僅「試用模式」使用 `%TEMP%` 獨立暫存目錄） |
| **安全編譯** | `control-flow-guard`、`/CETCOMPAT`、`lto = "fat"`、`panic = "abort"`、`strip = "symbols"` |
| **授權** | `GPL-3.0-only` |

## 專案分層

```text
Cargo.toml
.cargo/config.toml
crates/
├─ msm-domain/      純資料、版本規則、名稱檢查（零系統相依）
├─ msm-core/        工作流程、備份協調、介面 Trait（只依賴 msm-domain）
├─ msm-win32/       Windows API（視覺降級、視窗位置／最大化還原與 DPI 換算、本機時區格式化、安全開檔、Job Object、EcoQoS、防睡眠）
├─ msm-infra/       檔案、ZIP、HTTP、行程、Java、設定檔實作
└─ msm-app/         Slint 介面與程式進入點（ui/ 放 .slint）
tests/
└─ msm-arch-tests/  跨層相依與安全規則靜態掃描測試
```

- **測試分離**：各 crate 的 `src/` 只放正式程式，測試放各自 `tests/`（禁止 `src/` 內嵌 `#[cfg(test)]`）。

## 核心設計重點

1. **資料相容**：固定放 `%LOCALAPPDATA%\Programs\MinecraftServerManager`（支援 `MSM_USER_DATA_DIR` 覆寫），100% 相容 C# v2.3.3 的 `user_settings.json`、`servers.json`、`running_servers.json` 與啟動腳本。
2. **安全檔案與壓縮**：用 Win32 控制代碼驗證真實路徑（防路徑逃逸與 Junction），原子替換寫檔；解壓縮防 Zip Slip、Zip Bomb，還原前先暫存 `logs/` 與 `crash-reports/`。
3. **行程與安全**：直接呼叫 `CreateProcessW` 啟動 `java.exe`（不經 `cmd.exe`）；短命工具綁定 Job Object；過濾危險 JVM 參數與敏感環境變數；Java 版本只依 Mojang 官方 JSON 判斷（快取未命中時於背景單筆補抓，且安裝／升級／手動掃描會強制略過快取重掃並覆寫 `java_candidates_cache.json`）。
4. **網路與更新**：僅走公開 HTTPS、TLS 1.2/1.3、逐跳檢查重新導向主機、限流與熔斷；自動更新只接受 GitHub 不可變 Release 並驗證 `.sha256` 與 64 位元 PE 標頭（不買商業憑證）。
5. **Win10/11 視覺與 DPI**：啟動時用 `RtlGetVersion` 判斷真實版本；Win11 用原生 Mica 與圓角，Win10 用深色標題列與模擬 Mica 柔和底色；主視窗於事件迴圈取得 `HWND` 後透過 `SetWindowPlacement` 還原座標、大小與最大化狀態；介面縮放倍率透過 `SLINT_SCALE_FACTOR` 套用，變更確認後會釋放單一執行個體鎖並移除繼承的舊環境變數後自動重新啟動。
6. **模組與相依解析**：掃描 Jar-in-Jar 內嵌相依（`embedded_ids`），並與 Modrinth 查詢流程整合（Hash-first 補查、批次版本快取、Quilt 展開 `["quilt", "fabric"]`、NeoForge 維持 `["neoforge"]`、排除僅限用戶端／單人模組與跨主版本升級警示）。

## 共用入口與架構規則（R1～R15，承襲 v2.3.2 規範並對齊 Rust）

> 由 [architecture.rs](../tests/msm-arch-tests/tests/architecture.rs) 在每次 `cargo test` 自動把關標示「自動」之規則；新增共用入口或白名單例外須同步更新本表與測試。

| 編號 | 規則 | 統一入口／要求 | 自動把關 | 允許例外（白名單） |
| :--- | :--- | :--- | :--- | :--- |
| R1 | 分層相依 | `msm-domain` 零內部依賴；`msm-core` 僅依賴 `msm-domain`；`msm-win32` 不依賴 `msm-core`/`msm-infra`/`msm-app`；`msm-infra` 不依賴 `msm-app` | 自動 | 無 |
| R2 | 原始碼與測試分離 | 所有 `crates/*/src/` 禁止內嵌 `#[cfg(test)]` | 自動 | 無 |
| R3 | 單一平台目標 | 僅支援 Windows 10/11 x64，正式碼禁止冗餘 `#[cfg(windows)]` 或 `#[cfg(not(windows))]` | 自動 | 無 |
| R4 | `unsafe` 封裝 | Win32 `unsafe` 集中封裝於 `msm-win32` 並附 `// SAFETY:` 註解 | 人工／審查 | `crates/msm-app/src/main.rs`（啟動單執行緒前端設定環境變數） |
| R5 | 檔案 I/O 與防符號連結 | 讀寫／邊界驗證統一經 `SafeFileSystem`（`read_bytes_bounded`、`write_atomic`、`resolve_stable_*`、`sanitize_*`）；防重剖析開檔用 `msm_win32::open_file_no_reparse`；目錄屬性用 `fs::symlink_metadata`；`FILE_ATTRIBUTE_REPARSE_POINT` 常數唯一來源為 `msm_win32::FILE_ATTRIBUTE_REPARSE_POINT` | 自動（常數與 `ZipArchive::extract`） | `crates/msm-infra/src/logging.rs`（日誌與 `session.marker` 直接呼叫 `std::fs`）；試用模式／底層串流／既有目錄操作（`app_shell.rs`、`backup.rs`、`import.rs`、`relocator.rs`、`updater/service.rs`、`safe_zip.rs`、`mrpack.rs`、`http/client.rs`、`exporter.rs`、`pe_inspector.rs`、`inspector.rs`） |
| R6 | ZIP / JAR 安全 | 禁止 `ZipArchive::extract(`（防 `RUSTSEC-2026-0546` / CVE-2026-115909）；解壓縮統一複用 `SafeZipArchive`（含 `is_link_or_special_node` 與壓縮炸彈檢查）；JAR MANIFEST 解析統一用 `integrity_jar::parse_manifest_headers`（支援 RFC 續行） | 自動 | `crates/msm-infra/src/servers/mrpack.rs`（逐項解壓縮 `.mrpack` 覆寫檔，共用 `is_link_or_special_node`） |
| R7 | 外部行程安全 | 禁止 `cmd.exe /c` 或 `cmd /c`；直接呼叫 `CreateProcessW` 或 `ProcessRunner`（短命工具綁定 `JobObject`） | 自動 | 無 |
| R8 | HTTP 與重導向安全 | 統一經 `HttpDownloadClient` + `TrustedHostPolicy` + `resolve_redirect_url`；強制 TLS 1.2/1.3、逐跳驗證公開 IP 與主機白名單 | 審查／整合測試 | `crates/msm-infra/src/network.rs`（`PUBLIC_IP_CLIENT`：並行 HTTPS 競速探測公網 IP，已掛載共用 `PublicIpDnsResolver`，強制 HTTPS/TLS 1.2+、禁止重導向、4 秒逾時） |
| R9 | 載入器規則單一來源 | 載入器解析、檔案配置與 Modrinth 查詢清單統一經 `LoaderKind::parse`、`LoaderKind::descriptor()`、`LoaderKind::layout()` | 審查／單元測試 | `crates/msm-infra/src/mods/modrinth.rs`（額外支援 `spigot`／`purpur`／`velocity`／`waterfall`／`bungeecord` 查詢別名） |
| R10 | 外部 JSON 防護 | 外部可能為 `null` 之欄位須搭配 `#[serde(default, deserialize_with = "crate::deserialize_null_default")]` | 審查 | 無 |
| R11 | UI 任務與旗標 | `msm-app` 背景 UI 任務與 panic-safe 互斥旗標統一經 `ui_task::{spawn_ui_task, AtomicFlagGuard}` 與 `app_context::{BG_TASKS, PendingTaskSlot}`（單一 `AtomicU8` 狀態機＋消費型守衛），禁止他處重複定義 `AtomicFlagGuard`／`ResetFlag`／`ResetQueueFlag` | 自動 | 無 |
| R12 | Slint 共用元件 | 記憶體警告統一用 `MemoryWarningBanner`；確認彈窗統一用 Slint `ConfirmDialog` | 審查 | 無 |
| R13 | PowerShell 腳本規範 | `scripts/` 下所有 `.ps1` 必須為 UTF-8 with BOM 且首行 `#Requires -Version 7.1` | 自動 | 無 |
| R14 | 測試暫存目錄衛生 | 測試暫存目錄統一使用 `tests/common/mod.rs` 的 `TempTestDir`（RAII 自動清理 + PID + 原子序號） | 審查 | `crates/msm-win32/tests/fs_handle_tests.rs`（獨立底層 crate 無法共用 `msm-infra`／`msm-app` 之 `tests/common/mod.rs`，已自備 RAII + PID + 原子序號） |
| R15 | i18n 零散落未受管中文 | 所有 `.slint` 介面字串集中於 `crates/msm-app/ui/strings.slint`；`msm-win32` 與 `msm-domain` 原始碼不得含未受管 CJK 字元；`msm-core` 與 `msm-infra` 僅限明確白名單檔含中文 | 自動 | `crates/msm-app/ui/strings.slint`（Slint 全域字串表）；`crates/msm-core/src/{properties_metadata.rs,properties_codec.rs,jvm_policy.rs}`（雙語中繼資料與驗證文案）；`crates/msm-infra/src/{network.rs,mods/exporter.rs,updater/service.rs,java/winget.rs}`（網路標籤、另存新檔篩選器、雙語發行說明、中文 Windows `winget` 輸出解析） |

## 建置與安全工具鏈

- `scripts/rust_quality_gate.ps1`：`cargo fmt --all -- --check` → `cargo clippy --workspace --all-targets --locked -- -D warnings` → `cargo machete` / `cargo deny check` → `cargo nextest run --workspace --locked` + `cargo test --doc --workspace --locked` → 版本一致性與網站 JS 語法檢查 → `betterleaks` 掃描（本機與 CI 皆強制通過；本機可加 `-Fix` 自動排版與修正 Clippy）。
- `scripts/rust_build.ps1`：以 `cargo build --release --locked` 建置單一執行檔至 `output\MinecraftServerManager.exe` 並印出大小、SHA-256 與耗時。
- `.github/workflows/ci-test.yml` 與 `build-release.yml`：均已設定釘選 commit SHA 的 `Swatinem/rust-cache` 加速建置（`ci-test.yml` 僅於 `master` 寫入基準快取，`build-release.yml` 共用 `win-release` 且 `save-if: "false"`）；`ci-test.yml` 額外執行 `dependency-audit`（釘選 `cargo-audit` `0.23.0`）。`.github/workflows/codeql.yml` 對 `rust`、`actions`、`javascript-typescript` 均採用 `build-mode: none`。
- `.github/workflows/build-release.yml`：使用 Anchore `syft` v1.58.0 產生 `SPDX-2.3` SBOM 並搭配 GitHub `actions/attest` 進行 provenance 與 SBOM 簽證。
