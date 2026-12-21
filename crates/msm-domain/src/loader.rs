//! 伺服器載入器型別、能力描述與檔案配置（單一真實來源）。

use crate::defaults::ServerDefaults;

/// 支援的 Minecraft 伺服器載入器類型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LoaderKind {
    #[default]
    Unknown,
    Paper,
    Fabric,
    Forge,
    NeoForge,
    Quilt,
    Vanilla,
}

/// 各載入器的伺服器檔案配置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoaderLayout {
    pub launch_jar_prefix: &'static str,
    pub launcher_jar_file_name: &'static str,
    pub library_segments: &'static [&'static str],
    pub excludes_installer_jars: bool,
}

impl LoaderLayout {
    pub const NONE: Self = Self {
        launch_jar_prefix: "",
        launcher_jar_file_name: "",
        library_segments: &[],
        excludes_installer_jars: false,
    };

    /// 檔名是否為 Paper 核心 JAR。
    pub fn is_paper_jar_name(file_name: &str) -> bool {
        LoaderKind::Paper.layout().is_launch_jar_name(file_name)
    }

    /// 檔名是否為安裝器 JAR（不分大小寫含 installer）。
    pub fn is_installer_jar(file_name: &str) -> bool {
        file_name.to_ascii_lowercase().contains("installer")
    }

    /// 檔名是否為現代 Forge Shim JAR（以 -shim.jar 結尾）。
    pub fn is_shim_jar(file_name: &str) -> bool {
        file_name.to_ascii_lowercase().ends_with("-shim.jar")
    }

    /// 檔名是否為原版伺服器 JAR。
    pub fn is_vanilla_server_jar_name(file_name: &str) -> bool {
        file_name.eq_ignore_ascii_case(ServerDefaults::SERVER_JAR_FILE)
            || file_name
                .to_ascii_lowercase()
                .starts_with("minecraft_server")
    }

    /// 檔名是否符合此載入器的啟動 JAR 規則。
    pub fn is_launch_jar_name(&self, file_name: &str) -> bool {
        !self.launch_jar_prefix.is_empty()
            && file_name
                .to_ascii_lowercase()
                .starts_with(&self.launch_jar_prefix.to_ascii_lowercase())
            && (!self.excludes_installer_jars || !Self::is_installer_jar(file_name))
    }

    /// 函式庫相對伺服器根目錄之路徑（以 / 分隔）。
    pub fn library_relative_path(&self) -> String {
        if self.library_segments.is_empty() {
            return format!("{}/", ServerDefaults::LIBRARIES_DIR);
        }
        format!(
            "{}/{}",
            ServerDefaults::LIBRARIES_DIR,
            self.library_segments.join("/")
        )
    }
}

/// 載入器集中能力與中繼資料描述。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoaderDescriptor {
    pub kind: LoaderKind,
    pub display_name: &'static str,
    pub modrinth_id: &'static str,
    pub modrinth_query_loaders: &'static [&'static str],
    pub is_plugin_ecosystem: bool,
    pub content_dir_name: &'static str,
    pub content_term: &'static str,
    pub supports_creation: bool,
    pub supports_upgrade: bool,
    pub supports_mods_or_plugins: bool,
    pub requires_explicit_loader_version: bool,
    pub uses_double_dash_nogui: bool,
    pub uses_user_jvm_args_file: bool,
    pub uses_win_args_library: bool,
    pub mrpack_dependency_key: Option<&'static str>,
    pub layout: LoaderLayout,
}

const UNKNOWN_DESC: LoaderDescriptor = LoaderDescriptor {
    kind: LoaderKind::Unknown,
    display_name: "未知",
    modrinth_id: "unknown",
    modrinth_query_loaders: &[],
    is_plugin_ecosystem: false,
    content_dir_name: ServerDefaults::MODS_DIR,
    content_term: "模組",
    supports_creation: false,
    supports_upgrade: false,
    supports_mods_or_plugins: false,
    requires_explicit_loader_version: false,
    uses_double_dash_nogui: false,
    uses_user_jvm_args_file: false,
    uses_win_args_library: false,
    mrpack_dependency_key: None,
    layout: LoaderLayout::NONE,
};

const VANILLA_DESC: LoaderDescriptor = LoaderDescriptor {
    kind: LoaderKind::Vanilla,
    display_name: "Vanilla",
    modrinth_id: "vanilla",
    ..UNKNOWN_DESC
};

const PAPER_DESC: LoaderDescriptor = LoaderDescriptor {
    kind: LoaderKind::Paper,
    display_name: "Paper",
    modrinth_id: "paper",
    modrinth_query_loaders: &["paper"],
    is_plugin_ecosystem: true,
    content_dir_name: ServerDefaults::PLUGINS_DIR,
    content_term: "外掛",
    supports_creation: true,
    supports_upgrade: true,
    supports_mods_or_plugins: true,
    requires_explicit_loader_version: false,
    uses_double_dash_nogui: true,
    uses_user_jvm_args_file: false,
    uses_win_args_library: false,
    mrpack_dependency_key: None,
    layout: LoaderLayout {
        launch_jar_prefix: "paper",
        launcher_jar_file_name: "",
        library_segments: &[],
        excludes_installer_jars: false,
    },
};

const FABRIC_DESC: LoaderDescriptor = LoaderDescriptor {
    kind: LoaderKind::Fabric,
    display_name: "Fabric",
    modrinth_id: "fabric",
    modrinth_query_loaders: &["fabric"],
    is_plugin_ecosystem: false,
    content_dir_name: ServerDefaults::MODS_DIR,
    content_term: "模組",
    supports_creation: true,
    supports_upgrade: true,
    supports_mods_or_plugins: true,
    requires_explicit_loader_version: true,
    uses_double_dash_nogui: false,
    uses_user_jvm_args_file: false,
    uses_win_args_library: false,
    mrpack_dependency_key: Some("fabric-loader"),
    layout: LoaderLayout {
        launch_jar_prefix: "fabric-server-launch",
        launcher_jar_file_name: "fabric-server-launch.jar",
        library_segments: &["net", "fabricmc", "fabric-loader"],
        excludes_installer_jars: false,
    },
};

const QUILT_DESC: LoaderDescriptor = LoaderDescriptor {
    kind: LoaderKind::Quilt,
    display_name: "Quilt",
    modrinth_id: "quilt",
    modrinth_query_loaders: &["quilt", "fabric"],
    is_plugin_ecosystem: false,
    content_dir_name: ServerDefaults::MODS_DIR,
    content_term: "模組",
    supports_creation: true,
    supports_upgrade: true,
    supports_mods_or_plugins: true,
    requires_explicit_loader_version: true,
    uses_double_dash_nogui: false,
    uses_user_jvm_args_file: false,
    uses_win_args_library: false,
    mrpack_dependency_key: Some("quilt-loader"),
    layout: LoaderLayout {
        launch_jar_prefix: "quilt-server-launch",
        launcher_jar_file_name: "quilt-server-launch.jar",
        library_segments: &["org", "quiltmc", "quilt-loader"],
        excludes_installer_jars: false,
    },
};

const FORGE_DESC: LoaderDescriptor = LoaderDescriptor {
    kind: LoaderKind::Forge,
    display_name: "Forge",
    modrinth_id: "forge",
    modrinth_query_loaders: &["forge"],
    is_plugin_ecosystem: false,
    content_dir_name: ServerDefaults::MODS_DIR,
    content_term: "模組",
    supports_creation: true,
    supports_upgrade: true,
    supports_mods_or_plugins: true,
    requires_explicit_loader_version: true,
    uses_double_dash_nogui: false,
    uses_user_jvm_args_file: true,
    uses_win_args_library: true,
    mrpack_dependency_key: Some("forge"),
    layout: LoaderLayout {
        launch_jar_prefix: "forge",
        launcher_jar_file_name: "",
        library_segments: &["net", "minecraftforge", "forge"],
        excludes_installer_jars: true,
    },
};

const NEOFORGE_DESC: LoaderDescriptor = LoaderDescriptor {
    kind: LoaderKind::NeoForge,
    display_name: "NeoForge",
    modrinth_id: "neoforge",
    modrinth_query_loaders: &["neoforge", "forge"],
    is_plugin_ecosystem: false,
    content_dir_name: ServerDefaults::MODS_DIR,
    content_term: "模組",
    supports_creation: true,
    supports_upgrade: true,
    supports_mods_or_plugins: true,
    requires_explicit_loader_version: true,
    uses_double_dash_nogui: false,
    uses_user_jvm_args_file: true,
    uses_win_args_library: true,
    mrpack_dependency_key: Some("neoforge"),
    layout: LoaderLayout {
        launch_jar_prefix: "neoforge",
        launcher_jar_file_name: "",
        library_segments: &["net", "neoforged", "neoforge"],
        excludes_installer_jars: true,
    },
};

impl LoaderDescriptor {
    /// 可建立與升級的五大載入器清單（固定順序）。
    pub const CREATABLE_LOADERS: &'static [Self] = &[
        PAPER_DESC,
        FABRIC_DESC,
        QUILT_DESC,
        FORGE_DESC,
        NEOFORGE_DESC,
    ];

    /// 依 modrinth.index.json 的相依鍵查詢載入器描述。
    pub fn by_mrpack_key(key: &str) -> Option<&'static Self> {
        let trimmed = key.trim();
        Self::CREATABLE_LOADERS.iter().find(|desc| {
            desc.mrpack_dependency_key
                .is_some_and(|k| k.eq_ignore_ascii_case(trimmed))
        })
    }
}

impl LoaderKind {
    /// 取得載入器能力描述。
    pub const fn descriptor(self) -> &'static LoaderDescriptor {
        match self {
            Self::Unknown => &UNKNOWN_DESC,
            Self::Vanilla => &VANILLA_DESC,
            Self::Paper => &PAPER_DESC,
            Self::Fabric => &FABRIC_DESC,
            Self::Quilt => &QUILT_DESC,
            Self::Forge => &FORGE_DESC,
            Self::NeoForge => &NEOFORGE_DESC,
        }
    }

    /// 取得載入器檔案配置。
    pub const fn layout(self) -> &'static LoaderLayout {
        &self.descriptor().layout
    }

    /// 不分大小寫解析載入器名稱。
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "unknown" => Some(Self::Unknown),
            "paper" => Some(Self::Paper),
            "fabric" => Some(Self::Fabric),
            "forge" => Some(Self::Forge),
            "neoforge" => Some(Self::NeoForge),
            "quilt" => Some(Self::Quilt),
            "vanilla" => Some(Self::Vanilla),
            _ => None,
        }
    }

    /// 解析載入器名稱，失敗時回傳預設值。
    pub fn parse_or_default(value: &str, fallback: Self) -> Self {
        Self::parse(value).unwrap_or(fallback)
    }

    /// 解析 Modrinth 載入器識別字（排除 unknown、datapack 等）。
    pub fn parse_modrinth_id(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "paper" => Some(Self::Paper),
            "fabric" => Some(Self::Fabric),
            "forge" => Some(Self::Forge),
            "neoforge" => Some(Self::NeoForge),
            "quilt" => Some(Self::Quilt),
            "vanilla" => Some(Self::Vanilla),
            _ => None,
        }
    }

    pub const fn content_term(self) -> &'static str {
        self.descriptor().content_term
    }

    pub const fn to_modrinth_id(self) -> &'static str {
        self.descriptor().modrinth_id
    }
}
