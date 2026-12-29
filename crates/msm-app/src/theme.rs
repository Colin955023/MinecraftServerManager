pub const DEFAULT_ACCENT_HEX: &str = "#0078D4";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    System,
    Dark,
    Light,
}

impl ThemeMode {
    pub fn from_setting(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "dark" => Self::Dark,
            "light" => Self::Light,
            _ => Self::System,
        }
    }

    pub const fn as_setting_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    pub const fn as_index(self) -> i32 {
        match self {
            Self::System => 0,
            Self::Dark => 1,
            Self::Light => 2,
        }
    }

    pub const fn from_index(index: i32) -> Self {
        match index {
            1 => Self::Dark,
            2 => Self::Light,
            _ => Self::System,
        }
    }

    pub const fn resolves_to_dark(self, system_dark: bool) -> bool {
        match self {
            Self::System => system_dark,
            Self::Dark => true,
            Self::Light => false,
        }
    }
}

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

    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedTheme {
    pub mode: ThemeMode,
    pub dark_mode: bool,
    pub accent: RgbColor,
    pub accent_hover: RgbColor,
    pub caption_rgb: (u8, u8, u8),
}

impl ResolvedTheme {
    pub fn resolve(mode_str: &str, custom_accent: Option<&str>, system_dark: bool) -> Self {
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
