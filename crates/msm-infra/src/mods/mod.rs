pub mod cache;
pub mod exporter;
pub mod modrinth;
pub mod scanner;

pub use cache::{ModCacheEntry, ModIndexPersistence};
pub use exporter::{ModListExportFormat, ModListExporter, parse_mod_list_file};
pub use modrinth::{
    DependencyKind, DependencyPlan, DependencyResolutionRequest, MODRINTH_ALLOWED_HOSTS,
    ModDependencyPlanner, ModDependencyRef, ModrinthClient, ModrinthProjectHit,
    ModrinthSearchRequest, ModrinthVersionFile, ModrinthVersionInfo, build_modrinth_search_facets,
    detect_major_version_jump, effective_loaders_for_query, encode_query_component,
    parse_modrinth_search_hits, parse_modrinth_versions,
};
pub use scanner::{
    InstalledModInfo, LocalModScanner, compute_file_sha512, compute_file_sha512_cached,
};
