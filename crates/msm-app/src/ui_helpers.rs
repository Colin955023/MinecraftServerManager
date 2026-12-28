//! 主程式共用 UI 模型轉換、樣式與輔助函式。

use std::path::Path;
use std::process::Command;

use msm_infra::SafeFileSystem;
use slint::{ModelRc, SharedString, VecModel};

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
    let model: Vec<SharedString> = items.iter().map(SharedString::from).collect();
    to_model(model)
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

/// 以 Windows 檔案總管開啟指定檔案（使用預設關聯程式或檔案總管）。
pub(crate) fn open_file_in_explorer(path: &Path) -> Result<(), String> {
    Command::new("explorer.exe")
        .arg(path)
        .spawn()
        .map_err(|err| format!("無法自動開啟檔案（{}）：{err}", path.display()))?;
    Ok(())
}

/// 在 Windows 檔案總管中開啟上層目錄並選取指定檔案。
pub(crate) fn reveal_file_in_explorer(path: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{}\"", path.display()))
        .spawn()
        .map_err(|err| format!("在檔案總管中顯示檔案失敗：{err}"))?;
    Ok(())
}
