## 變更摘要

<!-- 簡單說明這次改了什麼；有對應 Issue 請寫 Closes #<編號> -->

## 變更類型

- [ ] 新功能（Feature）
- [ ] 問題修正（Bug fix）
- [ ] 重構或效能（Refactor / Perf）
- [ ] 文件或 CI 設定（Docs / CI / Chore）

## 驗證檢核

- [ ] 已跑過 `pwsh -NoProfile -File scripts\rust_quality_gate.ps1`（改程式或測試時必填）
- [ ] 若影響單一 `.exe` 打包，已跑過 `pwsh -NoProfile -File scripts\rust_build.ps1`
- [ ] 已更新對應文件（`docs/TECHNICAL_OVERVIEW.md`、`docs/USER_GUIDE.md`、`CHANGELOG.md`）
- [ ] 所有 Commit 已簽章，沒混入機密或暫存檔
