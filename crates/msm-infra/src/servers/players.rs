use std::path::Path;

use msm_core::{CoreError, CoreResult};
use msm_domain::ServerDefaults;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::fs::SafeFileSystem;

fn deserialize_op_level_null_default<'de, D>(deserializer: D) -> Result<u8, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<u8>::deserialize(deserializer)?.unwrap_or_else(default_op_level))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerUserCacheEntry {
    pub name: String,
    pub uuid: String,
    #[serde(
        rename = "expiresOn",
        default,
        deserialize_with = "crate::deserialize_null_default"
    )]
    pub expires_on: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerOperatorEntry {
    pub uuid: String,
    pub name: String,
    #[serde(
        default = "default_op_level",
        deserialize_with = "deserialize_op_level_null_default"
    )]
    pub level: u8,
    #[serde(
        rename = "bypassesPlayerLimit",
        default,
        deserialize_with = "crate::deserialize_null_default"
    )]
    pub bypasses_player_limit: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerWhitelistEntry {
    pub uuid: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerBannedPlayerEntry {
    pub uuid: String,
    pub name: String,
    #[serde(default, deserialize_with = "crate::deserialize_null_default")]
    pub created: String,
    #[serde(default, deserialize_with = "crate::deserialize_null_default")]
    pub source: String,
    #[serde(default, deserialize_with = "crate::deserialize_null_default")]
    pub expires: String,
    #[serde(default, deserialize_with = "crate::deserialize_null_default")]
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerBannedIpEntry {
    pub ip: String,
    #[serde(default, deserialize_with = "crate::deserialize_null_default")]
    pub created: String,
    #[serde(default, deserialize_with = "crate::deserialize_null_default")]
    pub source: String,
    #[serde(default, deserialize_with = "crate::deserialize_null_default")]
    pub expires: String,
    #[serde(default, deserialize_with = "crate::deserialize_null_default")]
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ServerPlayerConfigBundle {
    pub user_cache: Vec<ServerUserCacheEntry>,
    pub operators: Vec<ServerOperatorEntry>,
    pub whitelist: Vec<ServerWhitelistEntry>,
    pub banned_players: Vec<ServerBannedPlayerEntry>,
    pub banned_ips: Vec<ServerBannedIpEntry>,
}

pub struct ServerPlayerConfigStore;

impl ServerPlayerConfigStore {
    pub fn load_bundle(server_dir: &Path) -> CoreResult<ServerPlayerConfigBundle> {
        Ok(ServerPlayerConfigBundle {
            user_cache: read_list(server_dir, ServerDefaults::USER_CACHE_FILE, false)?,
            operators: read_list(server_dir, ServerDefaults::OPS_FILE, true)?,
            whitelist: read_list(server_dir, ServerDefaults::WHITELIST_FILE, true)?,
            banned_players: read_list(server_dir, ServerDefaults::BANNED_PLAYERS_FILE, true)?,
            banned_ips: read_list(server_dir, ServerDefaults::BANNED_IPS_FILE, true)?,
        })
    }

    pub fn save_bundle(server_dir: &Path, bundle: &ServerPlayerConfigBundle) -> CoreResult<()> {
        write_list(server_dir, ServerDefaults::OPS_FILE, &bundle.operators)?;
        write_list(
            server_dir,
            ServerDefaults::WHITELIST_FILE,
            &bundle.whitelist,
        )?;
        write_list(
            server_dir,
            ServerDefaults::BANNED_PLAYERS_FILE,
            &bundle.banned_players,
        )?;
        write_list(
            server_dir,
            ServerDefaults::BANNED_IPS_FILE,
            &bundle.banned_ips,
        )?;
        Ok(())
    }
}

fn read_list<T: DeserializeOwned>(
    server_dir: &Path,
    file_name: &str,
    required_for_editing: bool,
) -> CoreResult<Vec<T>> {
    let path = server_dir.join(file_name);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = match SafeFileSystem::read_bytes_bounded(&path, 8 * 1024 * 1024) {
        Ok(bytes) => bytes,
        Err(err) if required_for_editing => {
            return Err(CoreError::config(format!(
                "無法讀取玩家設定檔「{file_name}」：{err}"
            )));
        }
        Err(_) => return Ok(Vec::new()),
    };
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    let content = SafeFileSystem::strip_utf8_bom(&raw);
    match serde_json::from_slice::<Vec<T>>(content) {
        Ok(items) => Ok(items),
        Err(err) => {
            let _ = SafeFileSystem::preserve_corrupt_file(&path);
            if required_for_editing {
                Err(CoreError::config(format!(
                    "玩家設定檔 {file_name} 格式損毀，已另存新檔為 .bad：{err}"
                )))
            } else {
                Ok(Vec::new())
            }
        }
    }
}

fn write_list<T: Serialize>(server_dir: &Path, file_name: &str, items: &[T]) -> CoreResult<()> {
    let json = serde_json::to_vec_pretty(items)
        .map_err(|e| CoreError::config(format!("序列化 {file_name} 失敗：{e}")))?;
    SafeFileSystem::write_atomic(&server_dir.join(file_name), &json)
}

const fn default_op_level() -> u8 {
    4
}
