use std::collections::BTreeMap;
use std::path::Path;

use msm_core::{CoreError, CoreResult, PropertiesDocumentCodec, ServerPropertiesValidator};
use msm_domain::ServerDefaults;

use crate::fs::SafeFileSystem;

pub struct ServerPropertiesStore;

impl ServerPropertiesStore {
    pub fn load(server_dir: &Path) -> CoreResult<BTreeMap<String, String>> {
        let path = server_dir.join(ServerDefaults::SERVER_PROPERTIES_FILE);
        if !path.exists() {
            return Ok(BTreeMap::new());
        }
        let mut last_err = None;
        let mut bytes_opt = None;
        for attempt in 0..8 {
            match SafeFileSystem::read_bytes_bounded(&path, 2 * 1024 * 1024) {
                Ok(b) => {
                    bytes_opt = Some(b);
                    break;
                }
                Err(err) if attempt < 7 && err.to_string().contains("os error 32") => {
                    last_err = Some(err);
                    let delay_ms = (80 * (attempt + 1)).min(250);
                    std::thread::sleep(std::time::Duration::from_millis(delay_ms));
                }
                Err(err) => return Err(err),
            }
        }
        let bytes = match bytes_opt {
            Some(b) => b,
            None => {
                return Err(
                    last_err.unwrap_or_else(|| CoreError::io("Failed to read server.properties"))
                );
            }
        };
        let content: std::borrow::Cow<'_, str> = match std::str::from_utf8(&bytes) {
            Ok(s) => std::borrow::Cow::Borrowed(s),
            Err(_) => {
                crate::AppLogger::warn(
                    "properties",
                    format!(
                        "server.properties is not valid UTF-8; falling back to ISO-8859-1 decoding ({})",
                        path.display()
                    ),
                );
                std::borrow::Cow::Owned(bytes.iter().map(|&b| b as char).collect())
            }
        };
        Ok(PropertiesDocumentCodec::parse(&content))
    }

    pub fn save_for_language(
        server_dir: &Path,
        properties: &BTreeMap<String, String>,
        validate: bool,
        is_english: bool,
    ) -> CoreResult<()> {
        if validate {
            for (key, value) in properties {
                if let Err(err) = ServerPropertiesValidator::validate_property_for_language(
                    key, value, None, is_english,
                ) {
                    return Err(CoreError::validation(format!("{key}: {err}")));
                }
            }
        }
        let serialized =
            PropertiesDocumentCodec::serialize(properties, Some("Minecraft server properties"));
        let path = server_dir.join(ServerDefaults::SERVER_PROPERTIES_FILE);
        SafeFileSystem::write_atomic(&path, serialized.as_bytes())
    }
}
