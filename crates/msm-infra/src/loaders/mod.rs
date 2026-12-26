//! 5 載入器建服、官方 Java 需求與結構完整性檢查模組。

pub mod catalog;
pub mod catalog_client;
pub mod creation;
pub mod installer;
pub mod integrity;
pub mod java_requirement;
pub mod parsers;
pub mod version_cache;
mod version_cache_migration;

pub use catalog::{
    LoaderVersion, MOJANG_VERSION_MANIFEST_URL, OFFICIAL_LOADER_HOSTS, allowed_hosts_for_loader,
    is_creatable_loader,
};
pub use catalog_client::LoaderCatalogClient;
pub use creation::{CreateServerRequest, CreateServerResult, ServerCreationWorkflow};
pub use installer::LoaderInstallerService;
pub use integrity::{
    ServerIntegrityReport, ServerIntegrityService, detect_launch_target, is_eula_accepted,
};
pub use java_requirement::{
    JAVA_REQUIREMENTS_CACHE_FILE, MinecraftJavaRequirementService,
    parse_java_major_from_version_json, parse_manifest_release_urls,
};
pub use parsers::{
    PaperBuildDownload, derive_mc_version_from_neoforge, filter_neoforge_for_mc,
    is_neoforge_compatible, neoforge_mc_versions, parse_fabric_game_versions,
    parse_fabric_loader_versions, parse_forge_loader_entries, parse_forge_loader_versions,
    parse_forge_mc_versions, parse_maven_metadata_release, parse_neoforge_versions,
    parse_paper_builds, parse_paper_fill_v3_builds, parse_paper_versions,
    select_neoforge_compact_entries,
};
pub use version_cache::{
    CachedLoaderVersion, compare_version_desc, consolidate_all_legacy_loader_caches,
    consolidated_loader_builds_cache_path, format_loader_version_display, has_official_server_jar,
    is_cache_file_fresh, is_official_release_version, mc_versions_cache_path,
    read_loader_build_entries_memory, read_loader_build_entries_stale, read_loader_versions_memory,
    read_mc_versions_cache, strip_loader_version_label, write_loader_build_entries_memory,
    write_loader_versions_memory, write_mc_versions_cache,
};
