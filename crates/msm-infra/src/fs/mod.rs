//! 檔案系統與路徑安全模組。

pub mod paths;
pub mod safe_fs;
pub mod safe_zip;

pub use paths::{RuntimePaths, USER_DATA_ENV_VAR};
pub use safe_fs::{FileSystemEntry, SafeFileSystem};
pub use safe_zip::{BoundedZipWriter, SafeZipArchive, ZipLimits};
