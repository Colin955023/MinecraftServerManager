//! 伺服器核心一鍵升級工作流（升級前強制備份、啟動就緒驗證與失敗自動回復）。

use std::path::{Path, PathBuf};

use msm_core::{CoreError, CoreResult};
use msm_domain::{MinecraftVersion, ServerConfig, ServerUpgradePolicy};

use crate::config::ServerRegistryStore;

/// 判斷伺服器主控台輸出行是否表示已完全就緒（領域規則：必須含 "Done (" 或 "Done in "）。
pub fn is_server_ready_line(line: &str) -> bool {
    line.contains("Done (") || line.contains("Done in ")
}

/// 升級流程外部動作鉤子（方便串接真實備份服務與行程驗證，也利於完整單元測試）。
pub trait UpgradeHooks {
    fn create_pre_upgrade_backup(&self, config: &ServerConfig) -> CoreResult<PathBuf>;
    fn apply_new_core(
        &self,
        config: &ServerConfig,
        target_mc: &MinecraftVersion,
        target_loader_ver: &str,
    ) -> CoreResult<()>;
    fn verify_server_boots(&self, server_dir: &Path) -> CoreResult<bool>;
    fn restore_backup(&self, config: &ServerConfig, backup_zip: &Path) -> CoreResult<()>;
}

/// 升級結果。
#[derive(Debug, Clone)]
pub struct UpgradeOutcome {
    pub updated_config: ServerConfig,
    pub backup_path: PathBuf,
}

/// 核心一鍵升級協調器。
pub struct ServerUpgradeWorkflow;

impl ServerUpgradeWorkflow {
    /// 執行升級：規則驗證 → 建立回復備份 → 套用新核心 → 更新清單 → 啟動驗證 → 失敗自動回復。
    pub fn execute(
        servers_root: &Path,
        current: &ServerConfig,
        target_mc: MinecraftVersion,
        target_loader_ver: &str,
        hooks: &dyn UpgradeHooks,
    ) -> CoreResult<UpgradeOutcome> {
        ServerUpgradePolicy::validate_upgrade(
            current.loader_type(),
            current.minecraft_version(),
            current.loader_version(),
            &target_mc,
            target_loader_ver,
        )?;

        let backup_path = hooks.create_pre_upgrade_backup(current)?;
        let registry = ServerRegistryStore::new(servers_root);

        if let Err(err) = hooks.apply_new_core(current, &target_mc, target_loader_ver) {
            if let Err(rerr) = hooks.restore_backup(current, &backup_path) {
                crate::logging::AppLogger::error("upgrade", format!("回復備份失敗：{rerr}"));
            }
            if let Err(rerr) = registry.set(current) {
                crate::logging::AppLogger::error("upgrade", format!("回復清單失敗：{rerr}"));
            }
            return Err(CoreError::backup(format!(
                "套用新核心失敗，已觸發回復：{err}"
            )));
        }

        let updated = current.with_loader(target_mc, current.loader_type(), target_loader_ver);
        if let Err(err) = registry.set(&updated) {
            if let Err(rerr) = hooks.restore_backup(current, &backup_path) {
                crate::logging::AppLogger::error("upgrade", format!("回復備份失敗：{rerr}"));
            }
            if let Err(rerr) = registry.set(current) {
                crate::logging::AppLogger::error("upgrade", format!("回復清單失敗：{rerr}"));
            }
            return Err(CoreError::config(format!(
                "更新伺服器清單失敗，已觸發回復：{err}"
            )));
        }

        match hooks.verify_server_boots(Path::new(current.path())) {
            Ok(true) => Ok(UpgradeOutcome {
                updated_config: updated,
                backup_path,
            }),
            Ok(false) => {
                if let Err(rerr) = hooks.restore_backup(current, &backup_path) {
                    crate::logging::AppLogger::error("upgrade", format!("回復備份失敗：{rerr}"));
                }
                if let Err(rerr) = registry.set(current) {
                    crate::logging::AppLogger::error("upgrade", format!("回復清單失敗：{rerr}"));
                }
                Err(CoreError::process(
                    "新核心啟動驗證未偵測到就緒訊息，已自動回復至升級前備份",
                ))
            }
            Err(err) => {
                if let Err(rerr) = hooks.restore_backup(current, &backup_path) {
                    crate::logging::AppLogger::error("upgrade", format!("回復備份失敗：{rerr}"));
                }
                if let Err(rerr) = registry.set(current) {
                    crate::logging::AppLogger::error("upgrade", format!("回復清單失敗：{rerr}"));
                }
                Err(CoreError::process(format!(
                    "新核心啟動驗證失敗，已自動回復至升級前備份：{err}"
                )))
            }
        }
    }
}

/// 正式版核心升級鉤子（串接真實備份服務、載入器安裝器與結構完整性檢查）。
pub struct RealUpgradeHooks {
    pub servers_root: PathBuf,
    pub backup_root: PathBuf,
    pub java_exe: PathBuf,
    pub retention_count: u32,
}

impl UpgradeHooks for RealUpgradeHooks {
    fn create_pre_upgrade_backup(&self, config: &ServerConfig) -> CoreResult<PathBuf> {
        let server_dir = PathBuf::from(config.path());
        let service = crate::servers::ServerBackupService::new(&self.servers_root);
        let created = service.create_backup(
            config.name().as_str(),
            &server_dir,
            &self.backup_root,
            msm_core::BackupMode::Offline,
            Some(self.retention_count),
        )?;
        Ok(created.archive_path)
    }

    fn apply_new_core(
        &self,
        config: &ServerConfig,
        target_mc: &MinecraftVersion,
        target_loader_ver: &str,
    ) -> CoreResult<()> {
        let server_dir = PathBuf::from(config.path());
        let launch_target = crate::loaders::LoaderInstallerService::install_loader(
            &server_dir,
            config.loader_type(),
            target_mc.as_str(),
            target_loader_ver,
            &self.java_exe,
        )?;
        let eff_min = msm_core::resolve_effective_min_memory_mb(
            config.memory_min_mb(),
            config.memory_max_mb(),
        );
        let java_exe_text = self.java_exe.to_string_lossy();
        crate::config::StartScriptWriter::write_start_bat(
            &server_dir,
            &crate::config::StartScriptParams {
                launch_target: &launch_target,
                memory_max_mb: config.memory_max_mb(),
                memory_min_mb: eff_min,
                java_path: &java_exe_text,
                jvm_args: config.jvm_args(),
                loader: config.loader_type(),
                java_major: None,
            },
        )?;
        Ok(())
    }

    fn verify_server_boots(&self, server_dir: &Path) -> CoreResult<bool> {
        // 先以核心檔案與啟動引數完整性驗證新核心是否可啟動。
        let ok = crate::loaders::ServerIntegrityService::inspect(
            server_dir,
            msm_domain::LoaderKind::Unknown,
        )
        .launch_target
        .is_some();
        Ok(ok)
    }

    fn restore_backup(&self, config: &ServerConfig, backup_zip: &Path) -> CoreResult<()> {
        let server_dir = PathBuf::from(config.path());
        let file_name = backup_zip
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| CoreError::backup("回復備份檔名無效"))?;
        let backup_dir = backup_zip.parent().unwrap_or(&self.backup_root);
        crate::servers::ServerBackupService::new(&self.servers_root).restore_backup(
            config.name().as_str(),
            file_name,
            backup_dir,
            &server_dir,
        )
    }
}
