use std::sync::atomic::{AtomicBool, Ordering};

use msm_core::CoreError;
use msm_domain::{ContentKind, DomainError, DomainErrorKind, LoaderKind};

static ACTIVE_IS_ENGLISH: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiLanguage {
    ZhTw,
    En,
}

impl UiLanguage {
    pub fn from_setting(setting: &str) -> Self {
        let normalized = setting.trim().to_ascii_lowercase();
        if normalized.starts_with("zh") {
            Self::ZhTw
        } else if normalized.starts_with("en") {
            Self::En
        } else if msm_win32::detect_system_ui_language() == "zh-TW" {
            Self::ZhTw
        } else {
            Self::En
        }
    }

    pub fn from_index(index: i32) -> &'static str {
        match index {
            1 => "zh-TW",
            2 => "en",
            _ => "system",
        }
    }

    pub fn setting_to_index(setting: &str) -> i32 {
        let normalized = setting.trim().to_ascii_lowercase();
        if normalized.starts_with("zh") {
            1
        } else if normalized.starts_with("en") {
            2
        } else {
            0
        }
    }

    pub const fn is_english(self) -> bool {
        matches!(self, Self::En)
    }

    pub fn tr(self, zh_tw: &'static str, en: &'static str) -> &'static str {
        match self {
            Self::ZhTw => zh_tw,
            Self::En => en,
        }
    }

    pub fn plural(self, count: usize, zh_unit: &str, en_singular: &str, en_plural: &str) -> String {
        match self {
            Self::ZhTw => format!("{count} {zh_unit}"),
            Self::En => {
                let unit = if count == 1 { en_singular } else { en_plural };
                format!("{count} {unit}")
            }
        }
    }

    pub const fn list_sep(self) -> &'static str {
        match self {
            Self::ZhTw => "、",
            Self::En => ", ",
        }
    }

    pub const fn as_code(self) -> &'static str {
        match self {
            Self::ZhTw => "zh-TW",
            Self::En => "en",
        }
    }
}

pub fn set_active_language(lang: UiLanguage) {
    ACTIVE_IS_ENGLISH.store(lang.is_english(), Ordering::Relaxed);
}

pub fn active_language() -> UiLanguage {
    if ACTIVE_IS_ENGLISH.load(Ordering::Relaxed) {
        UiLanguage::En
    } else {
        UiLanguage::ZhTw
    }
}

pub fn is_english_active() -> bool {
    ACTIVE_IS_ENGLISH.load(Ordering::Relaxed)
}

pub fn tr_active(zh_tw: &'static str, en: &'static str) -> &'static str {
    active_language().tr(zh_tw, en)
}

pub fn content_term(kind: ContentKind, lang: UiLanguage) -> &'static str {
    match (kind, lang) {
        (ContentKind::Mod, UiLanguage::ZhTw) => "模組",
        (ContentKind::Mod, UiLanguage::En) => "mod",
        (ContentKind::Plugin, UiLanguage::ZhTw) => "外掛",
        (ContentKind::Plugin, UiLanguage::En) => "plugin",
    }
}

pub fn loader_display_name(loader: LoaderKind, lang: UiLanguage) -> &'static str {
    match loader {
        LoaderKind::Unknown => lang.tr("未知", "Unknown"),
        _ => loader.descriptor().display_name,
    }
}

pub fn format_domain_error(err: &DomainError, lang: UiLanguage) -> String {
    match (err.kind(), lang) {
        (DomainErrorKind::InvalidMinecraftVersion(shown), UiLanguage::ZhTw) => {
            if shown.is_empty() {
                "無效的 Minecraft 版本：（空白）".to_owned()
            } else {
                format!("無效的 Minecraft 版本：{shown}")
            }
        }
        (DomainErrorKind::MaxMemoryMustBePositive, UiLanguage::ZhTw) => {
            "最大記憶體必須大於 0 MB".to_owned()
        }
        (DomainErrorKind::MinMemoryMustBePositive, UiLanguage::ZhTw) => {
            "最小記憶體必須大於 0 MB".to_owned()
        }
        (DomainErrorKind::MinMemoryExceedsMax, UiLanguage::ZhTw) => {
            "最小記憶體不可大於最大記憶體".to_owned()
        }
        (DomainErrorKind::UnsupportedBackupInterval(hours), UiLanguage::ZhTw) => {
            format!("不支援的排程備份間隔：{hours} 小時")
        }
        (DomainErrorKind::ServerNameMaxLengthInvalid, UiLanguage::ZhTw) => {
            "伺服器名稱長度上限必須大於 0".to_owned()
        }
        (DomainErrorKind::ServerNameEmptyOrWhitespace, UiLanguage::ZhTw) => {
            "伺服器名稱不可為空或包含前後空白".to_owned()
        }
        (DomainErrorKind::ServerNameTooLong { max_len }, UiLanguage::ZhTw) => {
            format!("伺服器名稱過長（上限 {max_len} 字元）")
        }
        (DomainErrorKind::ServerNameReservedPath, UiLanguage::ZhTw) => {
            "伺服器名稱與內部保留路徑衝突".to_owned()
        }
        (DomainErrorKind::ServerNameInvalidChars, UiLanguage::ZhTw) => {
            "伺服器名稱不可包含路徑分隔或非法字元".to_owned()
        }
        (DomainErrorKind::ServerNameInvalidWindowsName, UiLanguage::ZhTw) => {
            "伺服器名稱不符合 Windows 檔名規範".to_owned()
        }
        (DomainErrorKind::LoaderUpgradeUnsupported(loader), UiLanguage::ZhTw) => {
            format!(
                "{} 載入器不支援一鍵核心升級",
                loader_display_name(*loader, lang)
            )
        }
        (DomainErrorKind::TargetLoaderVersionRequired, UiLanguage::ZhTw) => {
            "請先選擇目標載入器版本".to_owned()
        }
        (DomainErrorKind::MinecraftDowngradeUnsupported, UiLanguage::ZhTw) => {
            "不支援將 Minecraft 版本降級".to_owned()
        }
        (DomainErrorKind::UpgradeVersionUnchanged, UiLanguage::ZhTw) => {
            "目標版本與目前版本相同".to_owned()
        }
        (DomainErrorKind::LoaderDowngradeUnsupported, UiLanguage::ZhTw) => {
            "不支援將載入器版本降級".to_owned()
        }
        (DomainErrorKind::Custom(msg), _) => msg.clone(),
        (_, UiLanguage::En) => err.to_string(),
    }
}

pub fn format_core_error(err: &CoreError, lang: UiLanguage) -> String {
    match err {
        CoreError::Domain(domain) => format_domain_error(domain, lang),
        CoreError::Cancelled => lang.tr("操作已取消", "Operation cancelled").to_owned(),
        _ => err.to_string(),
    }
}
