## 變更摘要 / Summary



## 變更類型 / Type of Change

- [ ] 新功能（Feature）
- [ ] 問題修正（Bug fix）
- [ ] 重構或效能（Refactor / Perf）
- [ ] 文件或 CI 設定（Docs / CI / Chore）

## 驗證檢核 / Verification Checklist

- [ ] 已跑過 `pwsh -NoProfile -File scripts\rust_quality_gate.ps1`（改程式或測試時必填 / Required for code or test changes）
- [ ] 若影響單一 `.exe` 打包，已跑過 `pwsh -NoProfile -File scripts\rust_build.ps1`（If single-`.exe` packaging is affected）
- [ ] 已同步更新對應雙語文件（`docs/TECHNICAL_OVERVIEW*.md`、`docs/USER_GUIDE*.md`、`CHANGELOG.md`）
- [ ] 所有 Commit 已簽章，未混入機密或暫存檔（All commits are signed with no secrets or temporary files）
