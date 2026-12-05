## 變更摘要

<!-- 簡要說明本次修改的目標與重點；若有對應 Issue，請填寫 Closes #<編號> -->

## 變更類型

- [ ] 功能新增（Feature）
- [ ] 問題修正（Bug fix）
- [ ] 重構或效能調整（Refactor / Perf）
- [ ] 文件或 CI／儲存庫設定（Docs / CI / Chore）

## 驗證檢核

- [ ] 本機已通過 `pwsh -NoProfile -File scripts\dotnet_quality_gate.ps1`（改動 `src/` 或 `tests/` 時必填）
- [ ] 若影響裁剪、AOT 或發布產物，已本機驗證 `pwsh -NoProfile -File scripts\dotnet_publish.ps1`
- [ ] 已同步更新對應文件（`docs/TECHNICAL_OVERVIEW.md`、`docs/USER_GUIDE.md`）與 `CHANGELOG.md`（若屬使用者可見功能變更）
- [ ] 所有提交皆已完成 GPG／SSH 簽章，且未包含機密資訊或本機暫存檔
