# Minecraft 伺服器管理器

[English](../README.md) | **繁體中文**

[![Platform](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?logo=windows&logoColor=white)](https://www.microsoft.com/windows)
[![Rust](https://img.shields.io/badge/Rust-Edition%202024-000000?logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Slint](https://img.shields.io/badge/UI-Slint-2379F4)](https://slint.dev/)
[![License: GPLv3](https://img.shields.io/badge/License-GPLv3-blue)](../LICENSE)
[![CI](https://github.com/Colin955023/MinecraftServerManager/actions/workflows/ci-test.yml/badge.svg)](https://github.com/Colin955023/MinecraftServerManager/actions/workflows/ci-test.yml)
[![CodeQL Analysis](https://github.com/Colin955023/MinecraftServerManager/actions/workflows/codeql.yml/badge.svg)](https://github.com/Colin955023/MinecraftServerManager/actions/workflows/codeql.yml)
[![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/Colin955023/MinecraftServerManager/badge)](https://scorecard.dev/viewer/?uri=github.com/Colin955023/MinecraftServerManager)
[![OpenSSF Best Practices](https://www.bestpractices.dev/projects/11917/badge)](https://www.bestpractices.dev/projects/11917)

免費開源的 Windows Minecraft 伺服器管理工具，以 **Rust + Slint** 開發，提供**免解壓縮的單一 `.exe`**，支援 Windows 10（2004+）與 Windows 11（x64）。系統需求見[使用手冊](USER_GUIDE.zh-TW.md#系統需求與環境)。

**[下載最新版 MinecraftServerManager.exe](https://github.com/Colin955023/MinecraftServerManager/releases/latest/download/MinecraftServerManager.exe)**（[所有版本與更新紀錄](https://github.com/Colin955023/MinecraftServerManager/releases) · [互動展示網站](https://colin955023.github.io/MinecraftServerManager/)）

## 主要特色

- **建立與匯入**：支援 Paper、Fabric、Quilt、Forge、NeoForge；可匯入既有伺服器資料夾、ZIP 或 Modrinth 模組包（`.mrpack`，支援複製／遷移模式），依 Mojang 官方 JSON 資訊自動配對 Java，並在管理頁顯示就緒狀態與啟動防呆。
- **多伺服器與監控**：檢視已登記伺服器狀態與背景容量計算、即時主控台（等級與關鍵字篩選、指令歷史、增量同步）、IP／VPN／介面卡與 Wi-Fi 名稱辨識、多介面切換與通訊埠探測、點選複製位址與玩家名稱、線上玩家及崩潰報告檢視。
- **備份與名單**：支援離線／即時／排程備份、自動輪替與安全還原（保留現場 `logs/` 與 `crash-reports/`）、根目錄遷移、OP／白名單／封鎖名單，以及圖形化 `server.properties`（常用／進階／自訂屬性）驗證編輯。
- **核心升級與 Java**：一鍵升級 Minecraft 或載入器版本（升級前自動備份、失敗自動回復，並阻擋降級）；偵測本機 Java 並經 `winget` 安裝、更新與解除安裝。
- **模組與外掛**：掃描 `mods/` 與 Paper `plugins/`、啟用／停用切換、Modrinth 勾選更新與相依預覽、本機 JAR 安裝佇列，以及 TXT／JSON／HTML／XLSX 匯出。
- **免安裝單一執行檔**：原生效能介面（FemtoVG 硬體加速＋軟體渲染備援）、單一 `.exe` 直接開啟（`lto = "fat"` 最佳化，零額外執行期依賴）。一般正式模式不寫入 `%TEMP%`；首次啟動亦可選擇免設定「試用模式」（於 `%TEMP%` 獨立暫存目錄體驗，關閉時可選擇清除）。

## 使用方法

下載 `MinecraftServerManager.exe` 按兩下直接執行（免安裝、免解壓縮）。完整功能介紹、快速鍵與操作技巧請參閱**[使用手冊](USER_GUIDE.zh-TW.md)**。

> [!NOTE]
> **Windows 10 21H1 及較舊版本使用者注意（`winget`）**：`winget` 自 Windows 10 21H2 起才預設內建；21H1 及較舊版本請先至 **Microsoft Store** 更新或安裝「**應用程式安裝程式（App Installer）**」，或手動從 [`microsoft/winget-cli`](https://github.com/microsoft/winget-cli/releases) 下載安裝；也可以自行從官網安裝 Java 後讓本程式自動偵測。

### 從原始碼建置

需要 **Windows 10（2004+）** 或 **Windows 11 x64** 與 **Rust 工具鏈**。
- `cargo run -p msm-app` 可直接在一般 Windows PowerShell 5.1 或命令提示字元執行。
- `scripts\*.ps1` 腳本均要求 **PowerShell 7.1 或更新版本（`pwsh`）**，Windows 內建的 **Windows PowerShell 5.1 無法替代**。PowerShell 7 可與 5.1 並行安裝：
  - 若環境已有 `winget`：`winget install Microsoft.PowerShell`
  - Windows 10 21H1 及較舊版本（可能未預裝 `winget`／App Installer）：請前往 Microsoft 官方文件[在 Windows 上安裝 PowerShell 7](https://learn.microsoft.com/zh-tw/powershell/scripting/install/installing-powershell-on-windows)改用 MSI／MSIX 安裝。
  - 在既有視窗中輸入 `pwsh` 才會啟動 PowerShell 7（重新開啟終端機後可用 `pwsh -NoProfile -Command '$PSVersionTable.PSVersion'` 確認版本）。
- 本機執行品質門禁 `scripts\rust_quality_gate.ps1` 另外需要安裝 `cargo-machete`（例如 `cargo install cargo-machete`）與 `betterleaks`（例如 `winget install Betterleaks.Betterleaks`）。

```powershell
# 直接執行（一般終端機即可）
cargo run -p msm-app

# 品質門禁：格式、Clippy、依賴檢查、測試與機密掃描（需 PowerShell 7.1+、cargo-machete、betterleaks）
pwsh -NoProfile -File scripts\rust_quality_gate.ps1

# 建置單一 Release 執行檔至 output\MinecraftServerManager.exe（需 PowerShell 7.1+；加 -SmokeTest 可執行隔離環境煙霧測試）
pwsh -NoProfile -File scripts\rust_build.ps1
```

## 說明文件

- [技術手冊](TECHNICAL_OVERVIEW.zh-TW.md)
- [使用手冊](USER_GUIDE.zh-TW.md)
- [貢獻指南](CONTRIBUTING.zh-TW.md)

## 授權條款

[GPL-3.0-only](../LICENSE)（第三方元件聲明見 [COPYING.md](../COPYING.md)）。

---

*非 Minecraft 官方產品，未經 Mojang 或 Microsoft 批准或與其相關。*
