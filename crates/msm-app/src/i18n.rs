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
