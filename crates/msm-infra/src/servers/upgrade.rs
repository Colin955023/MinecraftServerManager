use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use msm_core::{CoreError, CoreResult, ManagedProcessPort, ServerRegistryPort};
use msm_domain::{MinecraftVersion, ServerConfig, ServerUpgradePolicy};

use crate::config::ServerRegistryStore;

pub fn is_server_ready_line(line: &str) -> bool {
    line.contains("Done (") || line.contains("Done in ")
}

const UNCONFIRMED_VERIFICATION_EXIT: &str = "Verification process exit unconfirmed";

fn terminate_and_confirm_exit(
    process: &dyn ManagedProcessPort,
    timeout: Duration,
) -> CoreResult<()> {
    if matches!(process.try_wait(), Ok(Some(_))) {
        return Ok(());
    }

    if let Err(kill_err) = process.kill() {
        return match process.try_wait() {
            Ok(Some(_)) => Ok(()),
            Ok(None) => Err(CoreError::process(format!(
                "{UNCONFIRMED_VERIFICATION_EXIT}: force-kill failed: {kill_err}"
            ))),
            Err(wait_err) => Err(CoreError::process(format!(
                "{UNCONFIRMED_VERIFICATION_EXIT}: force-kill failed ({kill_err}) and process status check failed ({wait_err})"
            ))),
        };
    }

    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        match process.try_wait() {
            Ok(Some(_)) => return Ok(()),
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(err) => {
                return Err(CoreError::process(format!(
                    "{UNCONFIRMED_VERIFICATION_EXIT}: failed to query process status after force-kill: {err}"
                )));
            }
        }
    }

    Err(CoreError::process(format!(
        "{UNCONFIRMED_VERIFICATION_EXIT}: process still running {}s after force-kill",
        timeout.as_secs()
    )))
}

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

#[derive(Debug, Clone)]
pub struct UpgradeOutcome {
    pub updated_config: ServerConfig,
}

pub struct ServerUpgradeWorkflow;

impl ServerUpgradeWorkflow {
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
            let rollback_note = rollback_upgrade(hooks, &registry, current, &backup_path);
            return Err(CoreError::backup(format!(
                "Failed to apply new core ({rollback_note}): {err}"
            )));
        }

        let updated = current.with_loader(target_mc, current.loader_type(), target_loader_ver);
        if let Err(err) = registry.set(&updated) {
            let rollback_note = rollback_upgrade(hooks, &registry, current, &backup_path);
            return Err(CoreError::config(format!(
                "Failed to update server registry ({rollback_note}): {err}"
            )));
        }

        match hooks.verify_server_boots(Path::new(current.path())) {
            Ok(true) => Ok(UpgradeOutcome {
                updated_config: updated,
            }),
            Ok(false) => {
                let rollback_note = rollback_upgrade(hooks, &registry, current, &backup_path);
                Err(CoreError::process(format!(
                    "New core boot verification did not detect ready signal ({rollback_note})"
                )))
            }
            Err(err) => {
                let err_text = err.to_string();
                if err_text.contains(UNCONFIRMED_VERIFICATION_EXIT) {
                    crate::logging::AppLogger::error_with_detail(
                        "upgrade",
                        format!(
                            "Verification server could not be confirmed stopped; aborting auto-rollback to avoid conflicting with live process (backup: {})",
                            backup_path.display()
                        ),
                        &err,
                    );
                    return Err(CoreError::process(format!(
                        "New core boot verification failed and verification process termination could not be confirmed (auto-rollback aborted to prevent data corruption; stop Java manually and restore from backup {}): {err_text}",
                        backup_path.display()
                    )));
                }
                let rollback_note = rollback_upgrade(hooks, &registry, current, &backup_path);
                Err(CoreError::process(format!(
                    "New core boot verification failed ({rollback_note}): {err_text}"
                )))
            }
        }
    }
}

fn rollback_upgrade(
    hooks: &dyn UpgradeHooks,
    registry: &ServerRegistryStore,
    original: &ServerConfig,
    backup_path: &Path,
) -> String {
    let mut errors = Vec::new();
    if let Err(rerr) = hooks.restore_backup(original, backup_path) {
        crate::logging::AppLogger::error_with_detail("upgrade", "Failed to restore backup", &rerr);
        errors.push(format!("backup restore failed: {rerr}"));
    }
    if let Err(rerr) = registry.set(original) {
        crate::logging::AppLogger::error_with_detail(
            "upgrade",
            "Failed to restore server registry",
            &rerr,
        );
        errors.push(format!("registry restore failed: {rerr}"));
    }
    if errors.is_empty() {
        "automatically rolled back to pre-upgrade backup".to_owned()
    } else {
        format!(
            "auto-rollback was incomplete; please verify and restore manually from backup {} ({})",
            backup_path.display(),
            errors.join("; ")
        )
    }
}

pub struct RealUpgradeHooks {
    pub servers_root: PathBuf,
    pub backup_root: PathBuf,
    pub java_exe: PathBuf,
    pub java_major: Option<u32>,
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
        let launch_target = crate::loaders::LoaderInstallerService::install_loader_with_progress(
            &server_dir,
            config.loader_type(),
            target_mc.as_str(),
            target_loader_ver,
            &self.java_exe,
            |_, _| {},
        )?;
        let eff_min = msm_core::resolve_effective_min_memory_mb(
            config.memory_min_mb(),
            config.memory_max_mb(),
        );
        let java_exe_text = self.java_exe.to_string_lossy();
        if config.loader_type().descriptor().uses_user_jvm_args_file
            && let Err(err) = crate::config::StartScriptWriter::write_user_jvm_args(
                &server_dir,
                config.memory_max_mb(),
                config.memory_min_mb(),
                config.jvm_args(),
                config.loader_type(),
                self.java_major,
            )
        {
            crate::logging::AppLogger::warn_with_detail(
                "upgrade",
                "Failed to write user_jvm_args.txt after upgrade",
                &err,
            );
        }
        crate::config::StartScriptWriter::write_start_bat(
            &server_dir,
            &crate::config::StartScriptParams {
                launch_target: &launch_target,
                memory_max_mb: config.memory_max_mb(),
                memory_min_mb: eff_min,
                java_path: &java_exe_text,
                jvm_args: config.jvm_args(),
                loader: config.loader_type(),
                java_major: self.java_major,
            },
        )?;
        let extracted =
            crate::config::analyze_server_startup_scripts(&server_dir, Some(&launch_target));
        if !extracted.matched_scripts.is_empty()
            && let Err(err) = crate::config::verify_and_cleanup_startup_scripts(
                &server_dir,
                &extracted.matched_scripts,
                &launch_target,
                eff_min,
                config.memory_max_mb(),
                config.jvm_args(),
                "upgrade",
            )
        {
            crate::logging::AppLogger::warn_with_detail(
                "upgrade",
                "Unified startup script verification failed after upgrade; keeping legacy scripts",
                &err,
            );
        }
        Ok(())
    }

    fn verify_server_boots(&self, server_dir: &Path) -> CoreResult<bool> {
        use msm_core::ProcessLaunchSpec;

        let matched_cfg = ServerRegistryStore::new(&self.servers_root)
            .get_all()
            .ok()
            .and_then(|list| {
                list.into_iter().find(|c| {
                    crate::fs::SafeFileSystem::is_same_or_descendant(
                        Path::new(c.path()),
                        server_dir,
                    ) && crate::fs::SafeFileSystem::is_same_or_descendant(
                        server_dir,
                        Path::new(c.path()),
                    )
                })
            });
        let loader_type = matched_cfg
            .as_ref()
            .map(|c| c.loader_type())
            .filter(|k| *k != msm_domain::LoaderKind::Unknown)
            .unwrap_or_else(|| {
                crate::servers::ServerInspector::inspect_directory(server_dir).loader_type
            });

        let Some(launch_target) =
            crate::loaders::ServerIntegrityService::inspect(server_dir, loader_type).launch_target
        else {
            return Ok(false);
        };

        let mut args = Vec::new();
        if let Some(cfg) = matched_cfg {
            args.extend(cfg.jvm_args().iter().cloned());
            args.push(format!("-Xms{}M", cfg.effective_min_memory_mb()));
            args.push(format!("-Xmx{}M", cfg.memory_max_mb()));
        } else {
            args.push("-Xms512M".to_owned());
            args.push("-Xmx2048M".to_owned());
        }
        let nogui_flag = if loader_type.descriptor().uses_double_dash_nogui {
            "--nogui"
        } else {
            "nogui"
        };
        if launch_target.starts_with('@') {
            args.push(launch_target);
            args.push(nogui_flag.to_owned());
        } else {
            args.push("-jar".to_owned());
            args.push(launch_target);
            args.push(nogui_flag.to_owned());
        }

        let env_overrides = msm_core::JvmOptionPolicy::create_server_process_env_overrides(
            std::env::vars().map(|(k, _)| k),
            None,
        );
        let spec = ProcessLaunchSpec {
            program: self.java_exe.clone(),
            args,
            working_dir: server_dir.to_path_buf(),
            env_overrides,
            no_window: true,
        };
        let proc = crate::process::ProcessRunner::new().spawn_managed(&spec)?;

        let boot_deadline = Instant::now() + Duration::from_secs(180);
        let mut ready = false;
        while Instant::now() < boot_deadline {
            for line in proc.drain_output_lines() {
                if is_server_ready_line(&line.text) {
                    ready = true;
                    break;
                }
            }
            if ready {
                break;
            }
            let exit_status = match proc.try_wait() {
                Ok(status) => status,
                Err(err) => {
                    let termination = terminate_and_confirm_exit(&proc, Duration::from_secs(10));
                    proc.join_output_readers_timeout(Duration::from_secs(3));
                    termination?;
                    return Err(CoreError::process(format!(
                        "Failed to query upgrade verification process status; process exit confirmed: {err}"
                    )));
                }
            };
            if exit_status.is_some() {
                proc.join_output_readers_timeout(Duration::from_secs(3));
                return Ok(false);
            }
            std::thread::sleep(Duration::from_millis(250));
        }

        if ready {
            if let Err(err) = proc.write_stdin_line("stop") {
                let termination = terminate_and_confirm_exit(&proc, Duration::from_secs(10));
                proc.join_output_readers_timeout(Duration::from_secs(3));
                termination?;
                return Err(CoreError::process(format!(
                    "Upgrade verification server became ready, but failed to send stop command; process exit confirmed: {err}"
                )));
            }
            let stop_deadline = Instant::now() + Duration::from_secs(30);
            while Instant::now() < stop_deadline {
                match proc.try_wait() {
                    Ok(Some(code)) => {
                        proc.join_output_readers_timeout(Duration::from_secs(3));
                        if code == 0 {
                            return Ok(true);
                        }
                        crate::logging::AppLogger::warn(
                            "upgrade",
                            format!(
                                "Upgrade verification server exited with non-zero code during shutdown (code={code}); marking verification failed"
                            ),
                        );
                        return Ok(false);
                    }
                    Ok(None) => {}
                    Err(err) => {
                        let termination =
                            terminate_and_confirm_exit(&proc, Duration::from_secs(10));
                        proc.join_output_readers_timeout(Duration::from_secs(3));
                        termination?;
                        return Err(CoreError::process(format!(
                            "Failed to query ready verification process status; process exit confirmed: {err}"
                        )));
                    }
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            let termination = terminate_and_confirm_exit(&proc, Duration::from_secs(10));
            proc.join_output_readers_timeout(Duration::from_secs(3));
            termination?;
            return Err(CoreError::process(
                "Verification server became ready, but did not stop gracefully within 30s (force-killed and exit confirmed)",
            ));
        }

        let termination = terminate_and_confirm_exit(&proc, Duration::from_secs(10));
        proc.join_output_readers_timeout(Duration::from_secs(3));
        termination?;
        Ok(false)
    }

    fn restore_backup(&self, config: &ServerConfig, backup_zip: &Path) -> CoreResult<()> {
        let server_dir = PathBuf::from(config.path());
        let file_name = backup_zip
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| CoreError::backup("Invalid rollback backup filename"))?;
        let backup_dir = backup_zip.parent().unwrap_or(&self.backup_root);
        crate::servers::ServerBackupService::new(&self.servers_root).restore_backup(
            config.name().as_str(),
            file_name,
            backup_dir,
            &server_dir,
        )
    }
}
