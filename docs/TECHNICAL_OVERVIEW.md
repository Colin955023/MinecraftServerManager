# Minecraft 伺服器管理器技術手冊（Rust + Slint）

## 技術堆疊

| 項目 | 技術 |
| :--- | :--- |
| **系統** | Windows 10（2004 / Build 19041+）與 Windows 11 x64 |
| **語言** | Rust（edition 2024）、靜態 CRT（`+crt-static`） |
| **介面** | Slint（`FemtoVG` ＋ `Software` 自動備援）、自訂無框 `FluentTitleBar` |
| **打包** | 真正單一 `.exe`，一般正式模式不解壓、不寫 `%TEMP%`（僅「試用模式」使用 `%TEMP%` 獨立暫存目錄） |
| **安全編譯** | `control-flow-guard`、`/CETCOMPAT`、`lto = "fat"`、`panic = "abort"` |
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
2. **安全檔案與壓縮**：用 Win32 控制代碼驗證真實路徑（防路徑逃逸與 Junction），原子替換寫檔；解壓防 Zip Slip、Zip Bomb，還原前先暫存 `logs/` 與 `crash-reports/`。
3. **行程與安全**：直接呼叫 `CreateProcessW` 啟動 `java.exe`（不經 `cmd.exe`）；短命工具綁定 Job Object；過濾危險 JVM 參數與敏感環境變數；Java 版本只依 Mojang 官方 JSON 判斷（快取未命中時於背景單筆補抓，且安裝／升級／手動掃描會強制略過快取重掃並覆寫 `java_candidates_cache.json`）。
4. **網路與更新**：僅走公開 HTTPS、TLS 1.2/1.3、逐跳檢查重新導向主機、限流與熔斷；自動更新只接受 GitHub 不可變 Release 並驗證 `.sha256`（不買商業憑證）。
5. **Win10/11 視覺與 DPI**：啟動時用 `RtlGetVersion` 判斷真實版本；Win11 用原生 Mica 與圓角，Win10 用深色標題列與模擬 Mica 柔和底色；主視窗於事件迴圈取得 `HWND` 後透過 `SetWindowPlacement` 還原座標、大小與最大化狀態；介面縮放倍率透過 `SLINT_SCALE_FACTOR` 套用，變更確認後會釋放單一執行個體鎖並移除繼承的舊環境變數後自動重新啟動。
6. **模組與相依解析**：掃描 Jar-in-Jar 內嵌相依（`embedded_ids`），並與 Modrinth 查詢流程整合（Hash-first 補查、批次版本快取、Quilt 展開 `["quilt", "fabric"]`、排除僅限用戶端／單人模組與跨主版本升級警示）。

## 架構測試規則（`tests/msm-arch-tests`）

- `msm-domain` 不能依賴任何內部 crate。
- `msm-core` 只能依賴 `msm-domain`。
- 所有 crate 的 `src/` 不能寫 `#[cfg(test)]`。
- 禁止不安全子行程呼叫（例如 `cmd.exe /c`）。
- 檢查 PowerShell 腳本編碼（UTF-8 with BOM）。

## 建置與安全工具鏈

- `scripts/rust_quality_gate.ps1`：`cargo fmt --all` → `cargo clippy --workspace --all-targets -- -D warnings` → `cargo test --locked` → 版本一致性與網站 JS 語法檢查 → `betterleaks` 掃描（本機與 CI 皆強制通過）。
- `scripts/rust_build.ps1`：以 `cargo build --release --locked` 建置單一執行檔至 `output\MinecraftServerManager.exe` 並印出大小、SHA-256 與耗時。
- `.github/workflows/ci-test.yml`：額外執行 `dependency-audit`（釘選 `cargo-audit` `0.23.0`）。
- `.github/workflows/build-release.yml`：使用 Anchore `syft` v1.58.0 產生 `SPDX-2.3` SBOM 並搭配 GitHub `actions/attest` 進行 provenance 與 SBOM 簽證。
