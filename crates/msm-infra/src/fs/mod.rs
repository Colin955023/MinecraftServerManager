//! 檔案系統與路徑安全模組。

pub mod paths;
pub mod safe_fs;
pub mod safe_zip;

pub use paths::{RuntimePaths, USER_DATA_ENV_VAR};
pub use safe_fs::{DEFAULT_MAX_ENTRIES, DEFAULT_MAX_TOTAL_BYTES, FileSystemEntry, SafeFileSystem};
pub use safe_zip::{
    BoundedZipWriter, DEFAULT_MAX_ARCHIVE_BYTES, DEFAULT_MAX_COMPRESSION_RATIO,
    DEFAULT_MAX_MEMBER_BYTES, DEFAULT_MAX_MEMBERS, RATIO_CHECK_MIN_MEMBER_BYTES, SafeZipArchive,
    ZipLimits,
};
