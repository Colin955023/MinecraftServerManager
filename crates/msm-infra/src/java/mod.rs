//! Java 執行環境偵測、快取與 winget 安裝更新模組。

pub mod detector;
pub mod pe_inspector;
pub mod version_parser;
pub mod winget;

pub use detector::{
    JAVA_CACHE_FILE_NAME, JavaCacheEntry, JavaCachePayload, JavaRuntimeDetector,
    invalidate_java_memory_cache, system_time_to_dotnet_ticks,
};
pub use pe_inspector::{
    IMAGE_FILE_MACHINE_AMD64, IMAGE_FILE_MACHINE_ARM64, IMAGE_FILE_MACHINE_I386,
    IMAGE_FILE_MACHINE_IA64, PortableExecutableInspector,
};
pub use version_parser::{JavaVersionDetails, JavaVersionParser};
pub use winget::{JavaWingetInstaller, JavaWingetPackageCatalog, parse_winget_list_has_update};
