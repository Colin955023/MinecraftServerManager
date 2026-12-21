//! 5 載入器伺服器建立工作流（安全目錄建立、eula.txt、啟動腳本與清單登記）。

use std::path::{Path, PathBuf};

use msm_core::{CoreError, CoreResult, resolve_effective_min_memory_mb};
use msm_domain::{
    LoaderKind, MinecraftVersion, ServerConfig, ServerConfigParams, ServerDefaults, ServerName,
};

use crate::config::{ServerRegistryStore, StartScriptWriter};
use crate::fs::SafeFileSystem;
use crate::loaders::catalog::is_creatable_loader;

/// 建服請求參數。
#[derive(Debug, Clone)]
pub struct CreateServerRequest {
    pub name: ServerName,
    pub minecraft_version: MinecraftVersion,
    pub loader_type: LoaderKind,
    pub loader_version: String,
    pub memory_max_mb: u32,
    pub memory_min_mb: Option<u32>,
    pub jvm_args: Vec<String>,
    pub backup_path: String,
    pub java_path: String,
    pub java_major: Option<u32>,
    pub launch_target: String,
    pub accept_eula: bool,
}

/// 建服完成結果。
#[derive(Debug, Clone)]
pub struct CreateServerResult {
    pub config: ServerConfig,
    pub server_dir: PathBuf,
}

/// 伺服器建立工作流。
pub struct ServerCreationWorkflow;

impl ServerCreationWorkflow {
    /// 於 servers_root 下安全建立伺服器目錄、標準設定檔、啟動腳本並寫入 servers.json。
    pub fn initialize_server(
        servers_root: &Path,
        request: CreateServerRequest,
    ) -> CoreResult<CreateServerResult> {
        if !is_creatable_loader(request.loader_type) {
            return Err(CoreError::validation(format!(
                "不支援建立 {} 載入器伺服器",
                request.loader_type.descriptor().display_name
            )));
        }
        let stable_root = SafeFileSystem::resolve_stable_directory(servers_root, true)?;
        let server_dir = stable_root.join(request.name.as_str());
        let stable_dir = SafeFileSystem::resolve_stable_directory(&server_dir, true)?;

        let config = ServerConfig::new(ServerConfigParams {
            name: request.name,
            minecraft_version: request.minecraft_version,
            loader_type: request.loader_type,
            loader_version: request.loader_version,
            memory_max_mb: request.memory_max_mb,
            memory_min_mb: request.memory_min_mb,
            path: stable_dir.to_string_lossy().into_owned(),
            jvm_args: request.jvm_args.clone(),
            backup_path: request.backup_path,
            java_path: request.java_path.clone(),
            backup_interval_hours: 0,
        })?;

        let content_dir = stable_dir.join(config.content_dir_name());
        SafeFileSystem::resolve_stable_directory(&content_dir, true)?;

        let eula_content = if request.accept_eula {
            "eula=true\r\n"
        } else {
            "eula=false\r\n"
        };
        SafeFileSystem::write_atomic(
            &stable_dir.join(ServerDefaults::EULA_FILE),
            eula_content.as_bytes(),
        )?;

        let effective_min =
            resolve_effective_min_memory_mb(config.memory_min_mb(), config.memory_max_mb());
        let java_bin = if config.has_custom_java() {
            config.java_path()
        } else {
            ServerDefaults::DEFAULT_JAVA_COMMAND
        };
        StartScriptWriter::write_start_bat(
            &stable_dir,
            &crate::config::StartScriptParams {
                launch_target: &request.launch_target,
                memory_max_mb: config.memory_max_mb(),
                memory_min_mb: effective_min,
                java_path: java_bin,
                jvm_args: config.jvm_args(),
                loader: config.loader_type(),
                java_major: request.java_major,
            },
        )?;
        if config.loader_type().descriptor().uses_user_jvm_args_file {
            StartScriptWriter::write_user_jvm_args(
                &stable_dir,
                config.memory_max_mb(),
                config.memory_min_mb(),
                config.jvm_args(),
                config.loader_type(),
                request.java_major,
            )?;
        }

        let registry = ServerRegistryStore::new(&stable_root);
        registry.set(&config)?;

        Ok(CreateServerResult {
            config,
            server_dir: stable_dir,
        })
    }
}
