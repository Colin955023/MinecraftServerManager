//! 主程式共用 UI 模型轉換、樣式與輔助函式。

use std::path::Path;
use std::process::Command;

use msm_app::server_pages::ServerSummaryRow;
use msm_app::theme::RgbColor;
use msm_domain::LoaderKind;
use msm_infra::SafeFileSystem;
use slint::{Color, ModelRc, SharedString, VecModel};

use crate::UiServerItem;

/// 將 `Vec<T>` 轉換為 Slint `ModelRc<T>`，消除重複的 `ModelRc::new(VecModel::from(...))` 樣板。
pub(crate) fn to_model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

/// 建立空的 Slint `ModelRc<T>`。
pub(crate) fn to_empty_model<T: Clone + 'static>() -> ModelRc<T> {
    ModelRc::new(VecModel::from(Vec::<T>::new()))
}

/// 將字串切片轉換為 Slint `ModelRc<SharedString>`，消除重複的 `VecModel::from` 樣板。
pub(crate) fn to_string_model(items: &[String]) -> ModelRc<SharedString> {
    let model: Vec<SharedString> = items.iter().cloned().map(Into::into).collect();
    to_model(model)
}

/// 將 `ServerSummaryRow` 轉換為 Slint 清單項目模型。
pub(crate) fn to_ui_server_item(row: &ServerSummaryRow) -> UiServerItem {
    UiServerItem {
        name: row.name.clone().into(),
        loader_display: row.loader_display.clone().into(),
        mc_version: row.minecraft_version.clone().into(),
        loader_version: row.loader_version.clone().into(),
        memory_label: row.memory_label.clone().into(),
        size_label: row.size_label.clone().into(),
        memory_max_text: row.memory_max_mb.to_string().into(),
        memory_min_text: row
            .memory_min_mb
            .map(|m| m.to_string())
            .unwrap_or_default()
            .into(),
        path: row.path.clone().into(),
        backup_path: row.backup_path.clone().into(),
        java_path: row.java_path.clone().into(),
        jvm_args: row.jvm_args_joined.clone().into(),
        is_running: row.is_running,
        integrity_ok: row.integrity_ok,
        integrity_summary: row.integrity_summary.clone().into(),
        java_ready: row.java_ready,
        java_status_label: row.java_status_label.clone().into(),
    }
}

/// 將領域 `RgbColor` 轉換為 Slint `Color`。
pub(crate) fn to_slint_color(color: RgbColor) -> Color {
    Color::from_rgb_u8(color.r, color.g, color.b)
}

/// 格式化排程備份週期狀態文字。
pub(crate) fn format_backup_schedule_status(hours: u32) -> String {
    if hours == 0 {
        "排程備份已關閉（可於右側下拉選單設定自動備份週期）".to_owned()
    } else {
        format!("排程備份已啟用：每 {hours} 小時自動線上備份（伺服器執行中自動生效）")
    }
}

/// 以 Windows 檔案總管開啟指定資料夾（先驗證並建立穩定目錄）。
pub(crate) fn open_directory_in_explorer(path: &Path) -> Result<(), String> {
    let resolved = SafeFileSystem::resolve_stable_directory(path, true)
        .map_err(|err| format!("無法建立或驗證目錄：{err}"))?;
    Command::new("explorer.exe")
        .arg(&resolved)
        .spawn()
        .map_err(|err| format!("無法啟動檔案總管：{err}"))?;
    Ok(())
}

/// 將建立頁下拉選單索引轉換為 `LoaderKind`。
pub(crate) fn loader_kind_from_index(idx: i32) -> LoaderKind {
    match idx {
        1 => LoaderKind::Vanilla,
        2 => LoaderKind::Fabric,
        3 => LoaderKind::Forge,
        4 => LoaderKind::NeoForge,
        _ => LoaderKind::Paper,
    }
}
