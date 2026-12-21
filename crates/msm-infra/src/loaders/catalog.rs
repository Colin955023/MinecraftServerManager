//! 5 大載入器官方來源白名單與版本目錄模型。

use msm_domain::LoaderKind;
use serde::{Deserialize, Serialize};

/// Mojang 官方版本清單端點。
pub const MOJANG_VERSION_MANIFEST_URL: &str =
    "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

/// 官方載入器 API 與下載主機白名單。
pub const OFFICIAL_LOADER_HOSTS: &[&str] = &[
    "launchermeta.mojang.com",
    "piston-meta.mojang.com",
    "piston-data.mojang.com",
    "api.papermc.io",
    "fill.papermc.io",
    "fill-data.papermc.io",
    "meta.fabricmc.net",
    "meta.quiltmc.org",
    "files.minecraftforge.net",
    "maven.minecraftforge.net",
    "maven.neoforged.net",
];

/// 載入器可選版本資訊。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoaderVersion {
    pub loader_type: String,
    pub minecraft_version: String,
    pub version: String,
    pub stable: bool,
    pub download_url: Option<String>,
}

/// 取得指定載入器允許的官方下載主機清單。
pub fn allowed_hosts_for_loader(loader: LoaderKind) -> &'static [&'static str] {
    match loader {
        LoaderKind::Paper => &["api.papermc.io", "fill.papermc.io", "fill-data.papermc.io"],
        LoaderKind::Fabric => &["meta.fabricmc.net", "maven.fabricmc.net"],
        LoaderKind::Quilt => &["meta.quiltmc.org", "maven.quiltmc.org"],
        LoaderKind::Forge => &[
            "files.minecraftforge.net",
            "maven.minecraftforge.net",
            "piston-meta.mojang.com",
            "piston-data.mojang.com",
        ],
        LoaderKind::NeoForge => &[
            "maven.neoforged.net",
            "piston-meta.mojang.com",
            "piston-data.mojang.com",
        ],
        LoaderKind::Vanilla => &[
            "launchermeta.mojang.com",
            "piston-meta.mojang.com",
            "piston-data.mojang.com",
        ],
        LoaderKind::Unknown => &[],
    }
}

/// 判斷載入器是否支援一鍵建服（5 大載入器）。
pub const fn is_creatable_loader(loader: LoaderKind) -> bool {
    loader.descriptor().supports_creation
}
