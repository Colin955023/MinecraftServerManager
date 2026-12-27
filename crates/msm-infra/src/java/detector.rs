//! Java 執行環境偵測、Oracle javapath／shim 過濾與 java_candidates_cache.json 相容快取。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

use msm_core::{
    CoreError, CoreResult, JavaDetectorPort, JavaRuntimeInfo, JvmOptionPolicy, ProcessLaunchSpec,
};
use serde::{Deserialize, Serialize};

use crate::config::SafeScriptValidator;
use crate::fs::SafeFileSystem;
use crate::java::pe_inspector::PortableExecutableInspector;
use crate::java::version_parser::JavaVersionParser;
use crate::process::ProcessRunner;

/// 相容快取檔名。
pub const JAVA_CACHE_FILE_NAME: &str = "java_candidates_cache.json";

const COMMON_VENDOR_DIRS: &[&str] = &[
    "Java",
    "Microsoft",
    "Eclipse Adoptium",
    "Eclipse Foundation",
    "Zulu",
    "Amazon Corretto",
    "BellSoft",
    "Oracle",
    "Semeru",
];

const IGNORED_PATH_SEGMENTS: &[&str] = &[
    "\\oracle\\java\\javapath",
    "\\oracle\\java\\javapathtemp",
    "\\common files\\oracle\\java\\javapath",
    "\\common files\\oracle\\java\\javapathtemp",
    "\\javapath_target_",
];

/// 相容快取單筆欄位（camelCase JSON）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JavaCacheEntry {
    #[serde(alias = "Path")]
    pub path: String,
    #[serde(alias = "Major", alias = "majorVersion", alias = "MajorVersion")]
    pub major: u32,
    #[serde(
        rename = "is64Bit",
        alias = "Is64Bit",
        alias = "is_64_bit",
        default = "default_true"
    )]
    pub is_64_bit: bool,
    #[serde(
        rename = "javawPath",
        alias = "JavawPath",
        alias = "javaw_path",
        default
    )]
    pub javaw_path: Option<String>,
    #[serde(default, alias = "Vendor")]
    pub vendor: Option<String>,
    #[serde(
        rename = "lastWriteTicks",
        alias = "LastWriteTicks",
        alias = "last_write_ticks",
        default
    )]
    pub last_write_ticks: i64,
    #[serde(rename = "fileSize", alias = "FileSize", alias = "file_size", default)]
    pub file_size: u64,
    #[serde(
        rename = "detailedVersion",
        alias = "DetailedVersion",
        alias = "detailed_version",
        default
    )]
    pub detailed_version: Option<String>,
}

/// 相容快取整份結構。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JavaCachePayload {
    #[serde(default, alias = "Candidates")]
    pub candidates: Vec<JavaCacheEntry>,
    #[serde(
        rename = "sourceFingerprint",
        alias = "SourceFingerprint",
        alias = "source_fingerprint",
        default
    )]
    pub source_fingerprint: Option<String>,
}

/// 行程級 Java 偵測記憶體快取（可快取空結果以防止重複掃描 18 個目錄與子行程）。
struct JavaMemCacheEntry {
    runtimes: Vec<JavaRuntimeInfo>,
    stored_at: Instant,
}

const JAVA_MEM_CACHE_TTL_NON_EMPTY: Duration = Duration::from_secs(300);
const JAVA_MEM_CACHE_TTL_EMPTY: Duration = Duration::from_secs(60);

static JAVA_MEMORY_CACHE: LazyLock<Mutex<HashMap<(PathBuf, String), JavaMemCacheEntry>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// 清除行程級 Java 偵測記憶體快取（供使用者手動重新掃描時呼叫）。
pub fn invalidate_java_memory_cache() {
    if let Ok(mut guard) = JAVA_MEMORY_CACHE.lock() {
        guard.clear();
    }
}

/// Java 偵測器。
pub struct JavaRuntimeDetector {
    cache_dir: PathBuf,
    search_roots: Vec<PathBuf>,
    runner: ProcessRunner,
}

impl JavaRuntimeDetector {
    pub fn new(cache_dir: PathBuf, search_roots: Vec<PathBuf>) -> Self {
        Self {
            cache_dir,
            search_roots,
            runner: ProcessRunner::new(),
        }
    }

    /// 使用系統預設搜尋目錄（JAVA_HOME、PATH、Program Files 與 Program Files (x86)）。
    pub fn with_system_defaults(cache_dir: PathBuf) -> Self {
        let mut roots = Vec::new();
        if let Ok(java_home) = env::var("JAVA_HOME")
            && !java_home.trim().is_empty()
        {
            roots.push(PathBuf::from(java_home));
        }
        if let Ok(path_var) = env::var("PATH") {
            for entry in env::split_paths(&path_var) {
                if !entry.as_os_str().is_empty() {
                    roots.push(entry);
                }
            }
        }
        for env_key in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Ok(base) = env::var(env_key) {
                let base_path = PathBuf::from(base);
                for vendor in COMMON_VENDOR_DIRS {
                    roots.push(base_path.join(vendor));
                }
            }
        }
        Self::new(cache_dir, roots)
    }

    /// 判斷是否為應忽略的 Oracle javapath 或 shim 轉跳路徑。
    pub fn is_ignored_or_shim_path(path: &str) -> bool {
        let lower = path.replace('/', "\\").to_ascii_lowercase();
        IGNORED_PATH_SEGMENTS.iter().any(|seg| lower.contains(seg))
    }

    /// 計算搜尋來源指紋（用來判斷快取是否需要重掃）。
    pub fn compute_fingerprint(&self) -> String {
        let mut normalized: Vec<String> = self
            .search_roots
            .iter()
            .map(|p| p.to_string_lossy().to_ascii_lowercase())
            .collect();
        normalized.sort_unstable();
        normalized.dedup();

        let joined = format!("{}\n", normalized.join("\n"));
        crate::http::compute_hex_digest(msm_core::HashAlgorithm::Sha256, joined.as_bytes())
    }

    /// 僅讀取記憶體或磁碟快取（絕不啟動 `java.exe -version` 掃描），適合 UI 主執行緒即時顯示。
    pub fn load_cached_only(&self) -> Option<Vec<JavaRuntimeInfo>> {
        let fingerprint = self.compute_fingerprint();
        let mem_key = (
            PathBuf::from(self.cache_dir.to_string_lossy().to_ascii_lowercase()),
            fingerprint.clone(),
        );
        if let Ok(guard) = JAVA_MEMORY_CACHE.lock()
            && let Some(entry) = guard.get(&mem_key)
        {
            return Some(entry.runtimes.clone());
        }
        self.load_cache(&fingerprint)
    }

    /// 讀取並驗證快取；若指紋符合且各檔案大小／修改時間未變，直接回傳可用清單。
    pub fn load_cache(&self, expected_fingerprint: &str) -> Option<Vec<JavaRuntimeInfo>> {
        let cache_path = self.cache_dir.join(JAVA_CACHE_FILE_NAME);
        if !cache_path.exists() {
            return None;
        }
        let raw = SafeFileSystem::read_bytes_bounded(&cache_path, 4 * 1024 * 1024).ok()?;
        let content = SafeFileSystem::strip_utf8_bom(&raw);
        let payload: JavaCachePayload = serde_json::from_slice(content).ok()?;
        if payload.source_fingerprint.as_deref() != Some(expected_fingerprint)
            || payload.candidates.is_empty()
        {
            return None;
        }

        let mut valid = Vec::new();
        for item in payload.candidates {
            if !SafeScriptValidator::is_local_drive_absolute_path(&item.path)
                || Self::is_ignored_or_shim_path(&item.path)
            {
                return None;
            }
            let meta = fs::metadata(&item.path).ok()?;
            let mtime_ticks = system_time_to_dotnet_ticks(meta.modified().ok()?);
            if item.last_write_ticks <= 0
                || mtime_ticks != item.last_write_ticks
                || meta.len() != item.file_size
                || item.major == 0
            {
                return None;
            }
            valid.push(JavaRuntimeInfo {
                path: item.path.clone(),
                major_version: item.major,
                is_64_bit: item.is_64_bit,
                javaw_path: item.javaw_path.unwrap_or(item.path),
                vendor: item.vendor.unwrap_or_default(),
                detailed_version: item.detailed_version.unwrap_or_default(),
            });
        }
        Some(normalize_runtimes(valid))
    }

    /// 原子寫入 java_candidates_cache.json。
    pub fn save_cache(&self, runtimes: &[JavaRuntimeInfo], fingerprint: &str) -> CoreResult<()> {
        let candidates: Vec<JavaCacheEntry> = runtimes
            .iter()
            .filter(|r| {
                SafeScriptValidator::is_local_drive_absolute_path(&r.path)
                    && !Self::is_ignored_or_shim_path(&r.path)
            })
            .map(|r| {
                let (ticks, size) = fs::metadata(&r.path)
                    .ok()
                    .and_then(|m| {
                        let t = system_time_to_dotnet_ticks(m.modified().ok()?);
                        Some((t, m.len()))
                    })
                    .unwrap_or((0, 0));
                JavaCacheEntry {
                    path: r.path.clone(),
                    major: r.major_version,
                    is_64_bit: r.is_64_bit,
                    javaw_path: Some(r.javaw_path.clone()),
                    vendor: (!r.vendor.is_empty()).then(|| r.vendor.clone()),
                    last_write_ticks: ticks,
                    file_size: size,
                    detailed_version: (!r.detailed_version.is_empty())
                        .then(|| r.detailed_version.clone()),
                }
            })
            .collect();

        let payload = JavaCachePayload {
            candidates,
            source_fingerprint: Some(fingerprint.to_owned()),
        };
        let json = serde_json::to_vec(&payload)
            .map_err(|e| CoreError::java(format!("序列化 Java 快取失敗：{e}")))?;
        SafeFileSystem::write_atomic(&self.cache_dir.join(JAVA_CACHE_FILE_NAME), &json)
    }

    /// 強制略過記憶體與磁碟快取，重新掃描系統 Java 環境並覆寫快取檔與記憶體快取。
    pub fn detect_all_fresh(&self) -> CoreResult<Vec<JavaRuntimeInfo>> {
        let fingerprint = self.compute_fingerprint();
        let mem_key = (
            PathBuf::from(self.cache_dir.to_string_lossy().to_ascii_lowercase()),
            fingerprint.clone(),
        );
        Ok(self.scan_and_cache(&fingerprint, mem_key))
    }

    fn scan_and_cache(
        &self,
        fingerprint: &str,
        mem_key: (PathBuf, String),
    ) -> Vec<JavaRuntimeInfo> {
        let candidates = self.collect_candidates();
        let mut runtimes = Vec::new();
        for candidate in candidates {
            if let Some(info) = self.probe_runtime(&candidate) {
                runtimes.push(info);
            }
        }
        let sorted = normalize_runtimes(runtimes);
        if let Err(err) = self.save_cache(&sorted, fingerprint) {
            crate::AppLogger::warn("java", format!("寫入 Java 偵測快取失敗：{err}"));
        }
        if let Ok(mut guard) = JAVA_MEMORY_CACHE.lock() {
            guard.insert(
                mem_key,
                JavaMemCacheEntry {
                    runtimes: sorted.clone(),
                    stored_at: Instant::now(),
                },
            );
        }
        sorted
    }

    fn collect_candidates(&self) -> Vec<PathBuf> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for root in &self.search_roots {
            if !root.is_dir() {
                continue;
            }
            push_if_java(&root.join("java.exe"), &mut seen, &mut out);
            push_if_java(&root.join("bin").join("java.exe"), &mut seen, &mut out);
            if let Ok(entries) = fs::read_dir(root) {
                for entry in entries.flatten().take(128) {
                    let sub = entry.path();
                    if sub.is_dir() {
                        push_if_java(&sub.join("bin").join("java.exe"), &mut seen, &mut out);
                    }
                }
            }
        }
        out
    }

    fn probe_runtime(&self, exe_path: &Path) -> Option<JavaRuntimeInfo> {
        let path_str = exe_path.to_string_lossy().into_owned();
        if !SafeScriptValidator::is_local_drive_absolute_path(&path_str)
            || Self::is_ignored_or_shim_path(&path_str)
        {
            return None;
        }
        let env_overrides =
            JvmOptionPolicy::create_java_process_env_overrides(Some(&BTreeMap::new()));
        let spec = ProcessLaunchSpec {
            program: exe_path.to_path_buf(),
            args: vec!["-version".to_owned()],
            working_dir: PathBuf::new(),
            env_overrides,
            no_window: true,
        };
        let proc = self.runner.spawn_managed(&spec).ok()?;
        let (code, output) = proc.wait_with_collected_output().ok()?;
        if code != 0 {
            return None;
        }
        let details = JavaVersionParser::parse_details(&output)?;
        let is_64_bit = PortableExecutableInspector::try_read_machine(exe_path)
            .map_or(details.is_64_bit, PortableExecutableInspector::is_64_bit);
        let javaw_candidate = exe_path.parent().map(|d| d.join("javaw.exe"));
        let javaw_path = javaw_candidate
            .filter(|p| p.is_file())
            .map_or_else(|| path_str.clone(), |p| p.to_string_lossy().into_owned());

        Some(JavaRuntimeInfo {
            path: path_str,
            major_version: details.major_version,
            is_64_bit,
            javaw_path,
            vendor: details.vendor.unwrap_or_default(),
            detailed_version: details.detailed_version,
        })
    }
}

impl JavaDetectorPort for JavaRuntimeDetector {
    fn detect_all(&self) -> CoreResult<Vec<JavaRuntimeInfo>> {
        let fingerprint = self.compute_fingerprint();
        let mem_key = (
            PathBuf::from(self.cache_dir.to_string_lossy().to_ascii_lowercase()),
            fingerprint.clone(),
        );
        if let Ok(guard) = JAVA_MEMORY_CACHE.lock()
            && let Some(entry) = guard.get(&mem_key)
        {
            let ttl = if entry.runtimes.is_empty() {
                JAVA_MEM_CACHE_TTL_EMPTY
            } else {
                JAVA_MEM_CACHE_TTL_NON_EMPTY
            };
            if entry.stored_at.elapsed() < ttl {
                return Ok(entry.runtimes.clone());
            }
        }
        if let Some(cached) = self.load_cache(&fingerprint) {
            if let Ok(mut guard) = JAVA_MEMORY_CACHE.lock() {
                guard.insert(
                    mem_key,
                    JavaMemCacheEntry {
                        runtimes: cached.clone(),
                        stored_at: Instant::now(),
                    },
                );
            }
            return Ok(cached);
        }
        Ok(self.scan_and_cache(&fingerprint, mem_key))
    }
}

fn push_if_java(path: &Path, seen: &mut HashSet<String>, out: &mut Vec<PathBuf>) {
    if !path.is_file() {
        return;
    }
    let s = path.to_string_lossy();
    if !SafeScriptValidator::is_local_drive_absolute_path(&s)
        || JavaRuntimeDetector::is_ignored_or_shim_path(&s)
    {
        return;
    }
    let key = s.to_ascii_lowercase();
    if seen.insert(key) {
        out.push(path.to_path_buf());
    }
}

fn normalize_runtimes(runtimes: Vec<JavaRuntimeInfo>) -> Vec<JavaRuntimeInfo> {
    let mut seen = HashSet::new();
    let mut unique: Vec<JavaRuntimeInfo> = runtimes
        .into_iter()
        .filter(|r| seen.insert(r.path.to_ascii_lowercase()))
        .collect();
    unique.sort_unstable_by(|a, b| {
        a.major_version
            .cmp(&b.major_version)
            .then_with(|| b.is_64_bit.cmp(&a.is_64_bit))
            .then_with(|| {
                a.path
                    .to_ascii_lowercase()
                    .cmp(&b.path.to_ascii_lowercase())
            })
    });
    unique
}

/// 將 SystemTime 轉為與 .NET DateTime.UtcTicks 相容之數值。
pub fn system_time_to_dotnet_ticks(time: std::time::SystemTime) -> i64 {
    const UNIX_TO_DOTNET_TICKS_OFFSET: i64 = 621_355_968_000_000_000;
    let Ok(dur) = time.duration_since(UNIX_EPOCH) else {
        return 0;
    };
    let ticks_since_unix = (dur.as_secs() as i64)
        .saturating_mul(10_000_000)
        .saturating_add(i64::from(dur.subsec_nanos() / 100));
    UNIX_TO_DOTNET_TICKS_OFFSET.saturating_add(ticks_since_unix)
}

const fn default_true() -> bool {
    true
}
