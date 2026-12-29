# 貢獻指南

歡迎幫忙改進 Minecraft 伺服器管理器！送出 PR 前請照下面步驟檢查。

## 需要安裝

- **系統**：Windows 10（2004+）或 Windows 11（64 位元）
- **工具**：Rust（`rustup`）、PowerShell 7（`pwsh`）、`cargo-machete`、`betterleaks`（本機與 CI 品質門禁必裝，例如 `winget install Betterleaks.Betterleaks`）

## 常用指令

改完程式或測試後，必跑：

```powershell
pwsh -NoProfile -File scripts\rust_quality_gate.ps1
```

要建置單一 `.exe` 執行檔，跑：

```powershell
pwsh -NoProfile -File scripts\rust_build.ps1
```

## 開發規則

- 分層與安全規則見 [技術手冊](docs/TECHNICAL_OVERVIEW.md)。
- 原始碼放 `src/`，測試放 `tests/`，不可混在一起。
- 除程式碼外，統一用**繁體中文（台灣用詞）**，寫短寫白話。
- `.ps1` 腳本存 **UTF-8 with BOM**。
- 測試不彈視窗、不連網、不留暫存檔。

## PR 與回報

- Commit 須有 GPG 或 SSH 簽章，只用 Squash 合併。
- 回報問題請用 [GitHub Issues](https://github.com/Colin955023/MinecraftServerManager/issues/new/choose)。
- 安全漏洞請依 [安全性政策](.github/SECURITY.md) 私下通報。
