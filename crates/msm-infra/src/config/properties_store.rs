//! server.properties 安全讀寫儲存。

use std::collections::BTreeMap;
use std::path::Path;

use msm_core::{CoreError, CoreResult, PropertiesDocumentCodec, ServerPropertiesValidator};
use msm_domain::ServerDefaults;

use crate::fs::SafeFileSystem;

/// 伺服器 server.properties 檔案讀寫。
pub struct ServerPropertiesStore;

impl ServerPropertiesStore {
    /// 讀取伺服器目錄下的 server.properties。
    pub fn load(server_dir: &Path) -> CoreResult<BTreeMap<String, String>> {
        let path = server_dir.join(ServerDefaults::SERVER_PROPERTIES_FILE);
        if !path.exists() {
            return Ok(BTreeMap::new());
        }
        let mut last_err = None;
        let mut bytes_opt = None;
        for attempt in 0..4 {
            match SafeFileSystem::read_bytes_bounded(&path, 2 * 1024 * 1024) {
                Ok(b) => {
                    bytes_opt = Some(b);
                    break;
                }
                Err(err) if attempt < 3 && err.to_string().contains("os error 32") => {
                    last_err = Some(err);
                    std::thread::sleep(std::time::Duration::from_millis(80 * (attempt + 1)));
                }
                Err(err) => return Err(err),
            }
        }
        let bytes = match bytes_opt {
            Some(b) => b,
            None => {
                return Err(
                    last_err.unwrap_or_else(|| CoreError::io("讀取 server.properties 失敗"))
                );
            }
        };
        let content: std::borrow::Cow<'_, str> = match std::str::from_utf8(&bytes) {
            Ok(s) => std::borrow::Cow::Borrowed(s),
            Err(_) => {
                crate::AppLogger::warn(
                    "properties",
                    format!(
                        "server.properties 非有效 UTF-8，已改以 ISO-8859-1 解碼 ({})",
                        path.display()
                    ),
                );
                std::borrow::Cow::Owned(bytes.iter().map(|&b| b as char).collect())
            }
        };
        Ok(PropertiesDocumentCodec::parse(&content))
    }

    /// 驗證並原子寫入 server.properties。
    pub fn save(
        server_dir: &Path,
        properties: &BTreeMap<String, String>,
        validate: bool,
    ) -> CoreResult<()> {
        if validate {
            for (key, value) in properties {
                if let Err(err) = ServerPropertiesValidator::validate_property(key, value, None) {
                    return Err(CoreError::validation(format!("屬性 {key} 無效：{err}")));
                }
            }
        }
        let serialized =
            PropertiesDocumentCodec::serialize(properties, Some("Minecraft server properties"));
        let path = server_dir.join(ServerDefaults::SERVER_PROPERTIES_FILE);
        SafeFileSystem::write_atomic(&path, serialized.as_bytes())
    }
}
