use msm_domain::LoaderKind;

pub const MOJANG_VERSION_MANIFEST_URL: &str =
    "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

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
