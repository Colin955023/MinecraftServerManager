# 貢獻指南

[English](../CONTRIBUTING.md) | **繁體中文**

歡迎一起改進 Minecraft 伺服器管理器！送出 Pull Request 前，請先依下列步驟完成檢查。

## 環境需求

- **系統**：Windows 10（2004+）或 Windows 11（x64）
- **工具**：Rust（`rustup`）、PowerShell 7.1+（`pwsh`）、`cargo-machete`（例如 `cargo install cargo-machete`）、`betterleaks`（本機與 CI 品質門禁必裝，例如 `winget install Betterleaks.Betterleaks`）

## 常用指令

修改程式碼或測試後，請執行品質門禁：

```powershell
pwsh -NoProfile -File scripts\rust_quality_gate.ps1
```

建置單一 `.exe` 執行檔：

```powershell
pwsh -NoProfile -File scripts\rust_build.ps1
```

## 開發規範

- 分層與安全規則見[技術手冊](TECHNICAL_OVERVIEW.zh-TW.md)。
- 原始碼置於 `src/`、測試置於 `tests/`，不可混放。
- 重大新功能與錯誤修正須新增或更新對應的自動化測試（單元、整合或架構測試）。
- 預設公開文件使用**英文**；除程式碼與英文文件外，繁體中文對應文件（`docs/*.zh-TW.md`）統一使用**繁體中文（台灣用詞）**，力求簡潔明確。
- `scripts/` 下所有 `.ps1` 腳本須存成 **UTF-8 with BOM** 且首行須為 `#Requires -Version 7.1`。
- 測試不得彈出視窗、不得連線外部網路，且不得遺留暫存檔。

## Pull Request 與問題回報

- 所有 Commit 須包含 GPG 或 SSH 簽章，PR 僅採 Squash 合併。
- 問題回報與功能建議請使用 [GitHub Issues](https://github.com/Colin955023/MinecraftServerManager/issues/new/choose)。
- 安全漏洞請依[安全性政策](SECURITY.zh-TW.md)私下通報。
