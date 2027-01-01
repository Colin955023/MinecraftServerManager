use std::path::Path;
use std::process::Command;

use msm_infra::SafeFileSystem;
use slint::{ModelRc, SharedString, VecModel};

pub(crate) fn to_model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

pub(crate) fn to_empty_model<T: Clone + 'static>() -> ModelRc<T> {
    ModelRc::new(VecModel::from(Vec::<T>::new()))
}

pub(crate) fn to_string_model(items: &[String]) -> ModelRc<SharedString> {
    let model: Vec<SharedString> = items.iter().map(SharedString::from).collect();
    to_model(model)
}

pub(crate) fn format_backup_schedule_status(hours: u32) -> String {
    let lang = msm_app::i18n::active_language();
    if hours == 0 {
        lang.tr(
            "排程備份已關閉（可於右側下拉選單設定自動備份週期）",
            "Scheduled backup is off (choose an interval on the right)",
        )
        .to_owned()
    } else if lang.is_english() {
        format!(
            "Scheduled backup enabled: every {} (auto-runs while server is online)",
            lang.plural(hours as usize, "小時", "hour", "hours")
        )
    } else {
        format!("排程備份已啟用：每 {hours} 小時自動線上備份（伺服器執行中自動生效）")
    }
}

fn system_explorer_path() -> std::path::PathBuf {
    std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"))
        .join("explorer.exe")
}

pub(crate) fn open_directory_in_explorer(path: &Path) -> Result<(), String> {
    let lang = msm_app::i18n::active_language();
    let resolved = SafeFileSystem::resolve_stable_directory(path, true).map_err(|err| {
        if lang.is_english() {
            format!("Failed to create or verify directory: {err}")
        } else {
            format!("無法建立或驗證目錄：{err}")
        }
    })?;
    Command::new(system_explorer_path())
        .arg(&resolved)
        .spawn()
        .map_err(|err| {
            if lang.is_english() {
                format!("Failed to launch File Explorer: {err}")
            } else {
                format!("無法啟動檔案總管：{err}")
            }
        })?;
    Ok(())
}

pub(crate) fn open_file_in_explorer(path: &Path) -> Result<(), String> {
    let lang = msm_app::i18n::active_language();
    Command::new(system_explorer_path())
        .arg(path)
        .spawn()
        .map_err(|err| {
            if lang.is_english() {
                format!("Failed to open file ({}): {err}", path.display())
            } else {
                format!("無法自動開啟檔案（{}）：{err}", path.display())
            }
        })?;
    Ok(())
}

pub(crate) fn reveal_file_in_explorer(path: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let lang = msm_app::i18n::active_language();
    Command::new(system_explorer_path())
        .raw_arg(format!("/select,\"{}\"", path.display()))
        .spawn()
        .map_err(|err| {
            if lang.is_english() {
                format!("Failed to reveal file in File Explorer: {err}")
            } else {
                format!("在檔案總管中顯示檔案失敗：{err}")
            }
        })?;
    Ok(())
}
