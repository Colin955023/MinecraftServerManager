//! 主題模式、強調色解析與 Windows 10/11 視覺配色計算。

use msm_win32::WindowVisualCapabilities;

/// 預設 Fluent 強調色（Windows 11 經典藍）。
pub const DEFAULT_ACCENT_HEX: &str = "#0078D4";

/// 主題模式（與 user_settings.json 的 theme_mode 欄位完全對應）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    System,
    Dark,
    Light,
}

impl ThemeMode {
    /// 從設定檔字串解析主題模式，未知值安全退回 System。
    pub fn from_setting(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "dark" => Self::Dark,
            "light" => Self::Light,
            _ => Self::System,
        }
    }

    /// 轉回設定檔字串。
    pub const fn as_setting_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    /// 對應導覽／設定頁索引（0=跟隨系統、1=深色、2=淺色）。
    pub const fn as_index(self) -> i32 {
        match self {
            Self::System => 0,
            Self::Dark => 1,
            Self::Light => 2,
        }
    }

    /// 從索引轉回主題模式。
    pub const fn from_index(index: i32) -> Self {
        match index {
            1 => Self::Dark,
            2 => Self::Light,
            _ => Self::System,
        }
    }

    /// 依系統深淺色狀態決定實際是否為深色模式。
    pub const fn resolves_to_dark(self, system_dark: bool) -> bool {
        match self {
            Self::System => system_dark,
            Self::Dark => true,
            Self::Light => false,
        }
    }
}

/// 8-bit RGB 色彩值。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RgbColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl RgbColor {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// 解析 #RRGGBB 或 RRGGBB 色碼。
    pub fn parse_hex(input: &str) -> Option<Self> {
        let trimmed = input.trim();
        let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
        if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some(Self { r, g, b })
    }

    /// 轉為標準大寫 #RRGGBB 字串。
    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    /// 計算滑鼠懸停時的強調色變化。
    pub const fn hover_variant(self, dark_mode: bool) -> Self {
        if dark_mode {
            Self {
                r: self.r.saturating_add(22),
                g: self.g.saturating_add(22),
                b: self.b.saturating_add(22),
            }
        } else {
            Self {
                r: self.r.saturating_sub(20),
                g: self.g.saturating_sub(20),
                b: self.b.saturating_sub(20),
            }
        }
    }
}

/// 經解析後的完整執行期主題配色。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedTheme {
    pub mode: ThemeMode,
    pub dark_mode: bool,
    pub accent: RgbColor,
    pub accent_hover: RgbColor,
    pub caption_rgb: (u8, u8, u8),
}

impl ResolvedTheme {
    /// 依據設定檔欄位與系統深淺色解析最終主題（Windows 10/11 統一採用中性 Fluent 色票）。
    pub fn resolve(
        mode_str: &str,
        custom_accent: Option<&str>,
        system_dark: bool,
        _caps: &WindowVisualCapabilities,
    ) -> Self {
        let mode = ThemeMode::from_setting(mode_str);
        let dark_mode = mode.resolves_to_dark(system_dark);

        let default_accent =
            RgbColor::parse_hex(DEFAULT_ACCENT_HEX).unwrap_or(RgbColor::new(0x00, 0x78, 0xD4));
        let accent = custom_accent
            .and_then(RgbColor::parse_hex)
            .unwrap_or(default_accent);
        let accent_hover = accent.hover_variant(dark_mode);

        let caption_rgb = if dark_mode {
            (0x19, 0x19, 0x19)
        } else {
            (0xEA, 0xEA, 0xEA)
        };

        Self {
            mode,
            dark_mode,
            accent,
            accent_hover,
            caption_rgb,
        }
    }
}
