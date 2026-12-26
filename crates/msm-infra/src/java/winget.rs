//! Java winget 套件識別碼目錄、白名單驗證與安裝／更新執行器。

use std::collections::BTreeMap;
use std::path::PathBuf;

use msm_core::{CoreError, CoreResult, JavaInstallerPort, ProcessLaunchSpec};

use crate::process::ProcessRunner;

/// Java 發行商與 winget 套件識別碼對照目錄。
pub struct JavaWingetPackageCatalog;

impl JavaWingetPackageCatalog {
    /// 依據發行商與 Java 主要版本回傳候選 winget 套件識別碼清單。
    pub fn candidate_package_ids(vendor: &str, major_version: u32) -> Vec<String> {
        let v = vendor.trim().to_ascii_lowercase();
        if v.is_empty() || major_version == 0 {
            return Vec::new();
        }
        match v.as_str() {
            "microsoft" | "microsoft openjdk" if major_version > 8 => {
                vec![format!("Microsoft.OpenJDK.{major_version}")]
            }
            "oracle" if major_version == 8 => vec!["Oracle.JavaRuntimeEnvironment".to_owned()],
            "oracle" if major_version >= 17 => vec![format!("Oracle.JDK.{major_version}")],
            "eclipse adoptium" if major_version >= 8 => vec![
                format!("EclipseAdoptium.Temurin.{major_version}.JDK"),
                format!("EclipseAdoptium.Temurin.{major_version}.JRE"),
            ],
            "azul zulu" if major_version >= 8 => vec![
                format!("Azul.Zulu.{major_version}.JDK"),
                format!("Azul.Zulu.{major_version}.JRE"),
            ],
            "amazon corretto" if major_version >= 8 => {
                vec![format!("Amazon.Corretto.{major_version}.JDK")]
            }
            "bellsoft liberica" if major_version >= 8 => {
                vec![format!("BellSoft.LibericaJDK.{major_version}")]
            }
            "ibm semeru" if major_version >= 8 => {
                vec![format!("IBM.Semeru.{major_version}.JDK")]
            }
            _ => Vec::new(),
        }
    }

    /// 取得自動安裝指定 Java 主版本時優先使用的 winget 套件識別碼（支援 Microsoft OpenJDK 與 Eclipse Temurin）。
    pub fn resolve_install_package_id(major_version: u32) -> CoreResult<String> {
        Self::resolve_install_package_id_with_vendor(major_version, "microsoft")
    }

    /// 依據指定廠商（`microsoft` / `temurin`）與主版本解析 winget 安裝套件識別碼。
    pub fn resolve_install_package_id_with_vendor(
        major_version: u32,
        vendor: &str,
    ) -> CoreResult<String> {
        let is_temurin = vendor.trim().eq_ignore_ascii_case("temurin")
            || vendor.trim().to_ascii_lowercase().contains("adoptium");
        match (major_version, is_temurin) {
            (8, true) => Ok("EclipseAdoptium.Temurin.8.JRE".to_owned()),
            (8, false) => Ok("Oracle.JavaRuntimeEnvironment".to_owned()),
            (m, true) if m > 8 => Ok(format!("EclipseAdoptium.Temurin.{m}.JDK")),
            (m, false) if m > 8 => Ok(format!("Microsoft.OpenJDK.{m}")),
            _ => Err(CoreError::java(format!(
                "不支援自動安裝 Java 主要版本 {major_version}，請手動前往官網下載"
            ))),
        }
    }

    /// 驗證 winget 套件識別碼僅含安全字元（A-Za-z0-9._-），且不得以 - 開頭或含 ..。
    pub fn is_valid_package_id(package_id: &str) -> bool {
        if package_id.is_empty() || package_id.starts_with('-') || package_id.contains("..") {
            return false;
        }
        package_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    }
}

/// winget upgrade 回傳「無可用更新」的官方結束碼（0x8A15002B）。
pub const WINGET_EXIT_UPDATE_NOT_APPLICABLE: i32 = 0x8A15_002Bu32 as i32;

/// 判斷 winget 執行結果是否僅代表「目前已是最新版本，無可用升級」。
pub fn is_no_applicable_upgrade_result(subcommand: &str, exit_code: i32, output: &str) -> bool {
    if !subcommand.eq_ignore_ascii_case("upgrade") {
        return false;
    }
    exit_code == WINGET_EXIT_UPDATE_NOT_APPLICABLE
        || output.contains("找不到可用的升級")
        || output
            .to_ascii_lowercase()
            .contains("no available upgrade found")
}

/// 判斷 winget list 輸出是否指出指定套件有可用的新版本（支援中英文欄位，不受 CJK 全形欄寬影響）。
pub fn parse_winget_list_has_update(output: &str, package_id: &str) -> bool {
    let target = package_id.trim().to_ascii_lowercase();
    if target.is_empty() {
        return false;
    }
    for line in output.lines() {
        let lower = line.to_ascii_lowercase();
        let Some(id_pos) = lower.find(&target) else {
            continue;
        };
        let after_id = &line[id_pos + target.len()..];
        let tokens: Vec<&str> = after_id.split_whitespace().collect();
        // 無更新：<Version> <Source> (2 欄)；有更新：<Version> <Available> <Source> (3 欄以上)
        if tokens.len() >= 3 {
            let avail = tokens[1];
            if avail.chars().any(|c| c.is_ascii_digit()) && !avail.eq_ignore_ascii_case("winget") {
                return true;
            }
        }
    }
    false
}

/// 透過 winget 安裝或更新 Java 的實作。
#[derive(Debug, Default, Clone, Copy)]
pub struct JavaWingetInstaller {
    runner: ProcessRunner,
}

impl JavaWingetInstaller {
    pub fn new() -> Self {
        Self {
            runner: ProcessRunner::new(),
        }
    }

    fn resolve_winget_exe() -> CoreResult<PathBuf> {
        let local_app_data = std::env::var_os("LOCALAPPDATA")
            .ok_or_else(|| CoreError::java("找不到 LOCALAPPDATA 環境變數，無法定位 winget.exe"))?;
        let candidate = PathBuf::from(local_app_data)
            .join("Microsoft")
            .join("WindowsApps")
            .join("winget.exe");
        if std::fs::symlink_metadata(&candidate).is_ok_and(|m| !m.is_dir()) {
            Ok(candidate)
        } else {
            Err(CoreError::java(
                "找不到系統 winget.exe。Windows 10 21H1 及以下版本預設未內建 winget，請開啟 Microsoft Store 更新或安裝「應用程式安裝程式（App Installer）」，或手動至 microsoft/winget-cli Releases 下載安裝。",
            ))
        }
    }

    /// 透過 winget list 檢查指定套件目前是否有可用更新。
    pub fn check_package_has_update(&self, package_id: &str) -> CoreResult<bool> {
        if !JavaWingetPackageCatalog::is_valid_package_id(package_id) {
            return Err(CoreError::validation(format!(
                "拒絕不安全的 winget 套件識別碼：{package_id}"
            )));
        }
        let winget_exe = Self::resolve_winget_exe()?;
        let spec = ProcessLaunchSpec {
            program: winget_exe,
            args: vec![
                "list".to_owned(),
                "--id".to_owned(),
                package_id.to_owned(),
                "--exact".to_owned(),
                "--source".to_owned(),
                "winget".to_owned(),
                "--accept-source-agreements".to_owned(),
            ],
            working_dir: PathBuf::new(),
            env_overrides: BTreeMap::new(),
            no_window: true,
        };
        let proc = self.runner.spawn_managed(&spec)?;
        let (code, output) = proc.wait_with_collected_output()?;
        if code != 0 {
            return Err(CoreError::process(format!(
                "winget list 檢查 {package_id} 失敗（代碼 {code}）：{}",
                output.trim()
            )));
        }
        Ok(parse_winget_list_has_update(&output, package_id))
    }

    /// 透過 winget install 安裝指定的 Java 套件。
    pub fn install_package(&self, package_id: &str) -> CoreResult<()> {
        self.run_winget("install", package_id)
    }

    /// 透過 winget uninstall 解除安裝指定的 Java 套件。
    pub fn uninstall_package(&self, package_id: &str) -> CoreResult<()> {
        if !JavaWingetPackageCatalog::is_valid_package_id(package_id) {
            return Err(CoreError::validation(format!(
                "拒絕不安全的 winget 套件識別碼：{package_id}"
            )));
        }
        let winget_exe = Self::resolve_winget_exe()?;
        let spec = ProcessLaunchSpec {
            program: winget_exe,
            args: vec![
                "uninstall".to_owned(),
                "--id".to_owned(),
                package_id.to_owned(),
                "--exact".to_owned(),
                "--source".to_owned(),
                "winget".to_owned(),
                "--accept-source-agreements".to_owned(),
            ],
            working_dir: PathBuf::new(),
            env_overrides: BTreeMap::new(),
            no_window: true,
        };
        let proc = self.runner.spawn_managed(&spec)?;
        let (code, output) =
            proc.wait_with_collected_output_timeout(std::time::Duration::from_secs(300))?;
        if code != 0 {
            return Err(CoreError::java(format!(
                "winget uninstall 失敗（exit={code}）：{output}"
            )));
        }
        Ok(())
    }

    fn run_winget(&self, subcommand: &str, package_id: &str) -> CoreResult<()> {
        if !JavaWingetPackageCatalog::is_valid_package_id(package_id) {
            return Err(CoreError::validation(format!(
                "拒絕不安全的 winget 套件識別碼：{package_id}"
            )));
        }
        let winget_exe = Self::resolve_winget_exe()?;
        let spec = ProcessLaunchSpec {
            program: winget_exe,
            args: vec![
                subcommand.to_owned(),
                "--id".to_owned(),
                package_id.to_owned(),
                "--exact".to_owned(),
                "--source".to_owned(),
                "winget".to_owned(),
                "--accept-source-agreements".to_owned(),
                "--accept-package-agreements".to_owned(),
            ],
            working_dir: PathBuf::new(),
            env_overrides: BTreeMap::new(),
            no_window: true,
        };
        let proc = self.runner.spawn_managed(&spec)?;
        let (code, output) =
            proc.wait_with_collected_output_timeout(std::time::Duration::from_secs(600))?;
        if code != 0 {
            if is_no_applicable_upgrade_result(subcommand, code, &output) {
                return Ok(());
            }
            return Err(CoreError::java(format!(
                "winget {subcommand} 失敗（exit={code}）：{output}"
            )));
        }
        Ok(())
    }
}

impl JavaInstallerPort for JavaWingetInstaller {
    fn install_major(&self, major_version: u32) -> CoreResult<()> {
        let package_id = JavaWingetPackageCatalog::resolve_install_package_id(major_version)?;
        self.run_winget("install", &package_id)
    }

    fn upgrade_package(&self, package_id: &str) -> CoreResult<()> {
        self.run_winget("upgrade", package_id)
    }
}
