# 貢獻指南

感謝您對 Minecraft 伺服器管理器的關注與貢獻。送出 Pull Request 前，請先閱讀以下開發環境與提交流程規範。

## 開發環境需求

- **作業系統**：Windows 11 x64（`net10.0-windows10.0.26100.0`，僅支援 Windows 11）
- **SDK**：.NET 10 SDK（精確版本見 [global.json](global.json)）
- **Shell**：PowerShell 7（`pwsh`）
- **機密掃描**：`betterleaks`（例如 `winget install Betterleaks.Betterleaks`）

## 建置與品質門禁

修改 `src/` 或 `tests/` 後，送出 PR 前必須於本機通過品質門禁（0 警告、0 錯誤、測試全過並達涵蓋率標準）：

```powershell
pwsh -NoProfile -File scripts\dotnet_quality_gate.ps1
```

若修改涉及 NativeAOT、裁剪設定或發布封裝，請一併執行發布驗證：

```powershell
pwsh -NoProfile -File scripts\dotnet_publish.ps1
```

## 開發與架構規範

- 專案分層、共用入口與架構測試規則（A1～A45）請參閱 [技術手冊](docs/TECHNICAL_OVERVIEW.md)。
- 遵循 `.editorconfig` 與 `.gitattributes` 的編碼與換行格式（`.ps1` 一律使用 UTF-8 with BOM）。
- 除程式碼外，專案註解與文件統一使用繁體中文（台灣常用開發術語）。
- 測試須保持全自動、不彈出實體視窗且不依賴真實網路連線；重大新功能或錯誤修正須同步新增或更新對應的自動化測試。

## 分支與 Pull Request 規則

`master` 分支受 GitHub Rulesets 保護，所有合併皆須符合以下條件：

1. **簽章提交**：所有 Commit 均須經過 GPG 或 SSH 簽章驗證（Verified）。
2. **線性歷史與 Squash 合併**：僅接受 Squash merge，PR 合併前須與 `master` 保持同步。
3. **必要檢查全數通過**：包含 `C# Quality & Tests`、`NativeAOT 發布驗證`、`CodeQL (csharp)`、`CodeQL (actions)`、`CodeQL (javascript-typescript)` 與 `隱私與機密資訊檢查 (Betterleaks)`。
4. **程式碼審查**：須通過 Code Owner 審查並解決所有審查討論串。

## 問題回報與安全漏洞

- **錯誤回報與功能建議**：請使用對應的 [Issue 表單](https://github.com/Colin955023/MinecraftServerManager/issues/new/choose)。
- **一般討論與提問**：請至 [GitHub Discussions](https://github.com/Colin955023/MinecraftServerManager/discussions)。
- **安全漏洞**：請依 [安全性政策](.github/SECURITY.md) 透過 GitHub Security Advisory 私下通報，切勿於公開 Issue 或 PR 揭露細節。
