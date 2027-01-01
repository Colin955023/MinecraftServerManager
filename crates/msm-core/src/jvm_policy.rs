use std::collections::BTreeMap;

use msm_domain::LoaderKind;

const COMMAND_EXECUTION_OPTION_PREFIXES: &[&str] = &[
    "-XX:OnError",
    "-XX:OnOutOfMemoryError",
    "-XX:Flags",
    "-XX:OptionsFile",
    "-XX:VMOptionsFile",
    "-agentpath",
    "-agentlib",
    "-javaagent:",
    "-Xrun",
    "-Xbootclasspath",
    "-XX:ErrorFile=",
    "-Djava.system.class.loader=",
    "-XX:LogFile=",
    "-XX:HeapDumpPath=",
    "-XX:CompileCommandFile=",
    "-XX:ArchiveClassesAtExit=",
    "-XX:StartFlightRecording=",
    "-Djava.library.path=",
    "--patch-module",
    "--upgrade-module-path",
    "-XX:SharedArchiveFile=",
    "-XX:ReplayDataFile=",
    "-XX:DumpLoadedClassList=",
    "-XX:FlightRecorderOptions=",
    "-XX:SharedClassListFile=",
    "-Djava.ext.dirs=",
    "-Djava.endorsed.dirs=",
    "-Dcom.sun.management.jmxremote",
    "-Dlog4j.configurationFile=",
    "-Dlog4j2.configurationFile=",
    "-Djava.util.logging.config.class=",
];

const CUSTOM_CLASSPATH_OPTION_NAMES: &[&str] = &[
    "-cp",
    "-classpath",
    "--class-path",
    "-jar",
    "-p",
    "--module-path",
];

const KNOWN_GC_OPTIONS: &[&str] = &[
    "-XX:+UseG1GC",
    "-XX:+UseZGC",
    "-XX:+UseShenandoahGC",
    "-XX:+UseParallelGC",
    "-XX:+UseParallelOldGC",
    "-XX:+UseSerialGC",
    "-XX:+UseConcMarkSweepGC",
    "-XX:+UseEpsilonGC",
];

pub const CONSOLE_UTF8_PROPERTY_PREFIXES: &[&str] = &[
    "-Dstdout.encoding=",
    "-Dstderr.encoding=",
    "-Dsun.stdout.encoding=",
    "-Dsun.stderr.encoding=",
];

pub const INJECTED_JAVA_OPTION_VARIABLES: &[&str] = &[
    "JAVA_TOOL_OPTIONS",
    "JDK_JAVA_OPTIONS",
    "_JAVA_OPTIONS",
    "IBM_JAVA_OPTIONS",
    "OPENJ9_JAVA_OPTIONS",
];

const SENSITIVE_INHERITED_ENV_PREFIXES: &[&str] = &["MSM_", "AWS_"];

const SENSITIVE_INHERITED_ENV_NAMES: &[&str] = &[
    "GITHUB_TOKEN",
    "GH_TOKEN",
    "AZURE_CLIENT_SECRET",
    "OPENAI_API_KEY",
    "ANTHROPIC_API_KEY",
    "GEMINI_API_KEY",
    "NPM_TOKEN",
    "NUGET_API_KEY",
];

pub struct JvmOptionPolicy;

impl JvmOptionPolicy {
    pub fn add_utf8_encoding_args(args: &mut Vec<String>, custom_args: &[String]) {
        for prefix in CONSOLE_UTF8_PROPERTY_PREFIXES {
            if !custom_args.iter().any(|arg| arg.starts_with(prefix)) {
                args.push(format!("{prefix}UTF-8"));
            }
        }
    }

    pub fn create_java_process_env_overrides(
        overrides: Option<&BTreeMap<String, Option<String>>>,
    ) -> BTreeMap<String, Option<String>> {
        let mut env = BTreeMap::new();
        for &key in INJECTED_JAVA_OPTION_VARIABLES {
            env.insert(key.to_owned(), None);
        }
        if let Some(extra) = overrides {
            for (k, v) in extra {
                env.insert(k.clone(), v.clone());
            }
        }
        env
    }

    pub fn create_server_process_env_overrides(
        current_env_keys: impl IntoIterator<Item = String>,
        overrides: Option<&BTreeMap<String, Option<String>>>,
    ) -> BTreeMap<String, Option<String>> {
        let mut env = Self::create_java_process_env_overrides(overrides);
        for &name in SENSITIVE_INHERITED_ENV_NAMES {
            env.entry(name.to_owned()).or_insert(None);
        }
        for key in current_env_keys {
            let upper = key.to_ascii_uppercase();
            if SENSITIVE_INHERITED_ENV_PREFIXES
                .iter()
                .any(|prefix| upper.starts_with(prefix))
            {
                env.entry(key).or_insert(None);
            }
        }
        env
    }

    pub fn is_command_execution_option(argument: &str) -> bool {
        is_blocked_option_inner(argument, true)
    }

    pub fn is_rejected_argfile_argument(argument: &str) -> bool {
        Self::contains_script_unsafe_chars(argument) || is_blocked_option_inner(argument, false)
    }

    pub fn contains_script_unsafe_chars(argument: &str) -> bool {
        argument.chars().any(|c| {
            matches!(
                c,
                '\r' | '\n' | '\0' | '\x0B' | '\x0C' | '&' | '|' | '<' | '>' | '^' | '%' | '"'
            )
        }) || (argument.contains([' ', '\t']) && argument.ends_with('\\'))
    }

    pub fn is_rejected_custom_argument(argument: &str) -> bool {
        Self::contains_script_unsafe_chars(argument) || Self::is_command_execution_option(argument)
    }

    pub fn normalize_jvm_args(raw_args: &str) -> Vec<String> {
        if raw_args.trim().is_empty() {
            return Vec::new();
        }
        let mut tokens = Vec::new();
        let mut current = String::new();
        let mut quote: Option<char> = None;
        let mut quote_start = 0usize;
        let mut has_token = false;

        for (i, c) in raw_args.char_indices() {
            if let Some(q) = quote {
                if c == q {
                    quote = None;
                } else {
                    current.push(c);
                }
                continue;
            }
            if c == '\'' || c == '"' {
                quote = Some(c);
                quote_start = i;
                has_token = true;
                continue;
            }
            if c.is_whitespace() {
                if has_token && !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                } else {
                    current.clear();
                }
                has_token = false;
                continue;
            }
            current.push(c);
            has_token = true;
        }

        if quote.is_some() {
            let mut token_start = quote_start;
            let bytes = raw_args.as_bytes();
            while token_start > 0 && !bytes[token_start - 1].is_ascii_whitespace() {
                token_start -= 1;
            }
            tokens.push(raw_args[token_start..].trim_end().to_owned());
        } else if has_token && !current.is_empty() {
            tokens.push(current);
        }

        tokens
    }

    pub fn has_gc_option(args: &[String]) -> bool {
        args.iter().any(|arg| {
            let trimmed = arg.trim();
            let candidate = if trimmed.contains(['"', '\'']) {
                strip_quotes(trimmed)
            } else {
                trimmed.to_owned()
            };
            KNOWN_GC_OPTIONS
                .iter()
                .any(|known| candidate.eq_ignore_ascii_case(known))
        })
    }

    pub fn recommended_jvm_args_details(
        java_major: Option<u32>,
        memory_max_mb: u32,
        loader_type: LoaderKind,
    ) -> Vec<(&'static str, &'static str)> {
        Self::recommended_jvm_args_details_for_language(
            java_major,
            memory_max_mb,
            loader_type,
            false,
        )
    }

    pub fn recommended_jvm_args_details_for_language(
        java_major: Option<u32>,
        memory_max_mb: u32,
        loader_type: LoaderKind,
        is_english: bool,
    ) -> Vec<(&'static str, &'static str)> {
        let pick = |zh: &'static str, en: &'static str| if is_english { en } else { zh };
        let mut args = Vec::new();
        if let Some(major) = java_major
            && major >= 21
        {
            args.push((
                "-XX:+UseZGC",
                pick(
                    "啟用 ZGC 低延遲垃圾回收器",
                    "Enable the low-latency ZGC garbage collector",
                ),
            ));
            if major < 23 {
                args.push((
                    "-XX:+ZGenerational",
                    pick(
                        "啟用分代 ZGC 大幅降低 CPU 使用率並減少記憶體停頓",
                        "Enable Generational ZGC to lower CPU overhead and memory pauses",
                    ),
                ));
            }
            args.push((
                "-XX:+AlwaysPreTouch",
                pick(
                    "啟動時預先配置實體記憶體分頁以避免執行時延遲",
                    "Pre-touch physical memory pages at startup to avoid runtime latency",
                ),
            ));
            args.push((
                "-XX:+DisableExplicitGC",
                pick(
                    "禁止模組手動觸發 GC 避免非預期停頓",
                    "Prevent mods from triggering explicit GC pauses",
                ),
            ));
        } else {
            args.push((
                "-XX:+UseG1GC",
                pick(
                    "啟用 G1GC 垃圾回收器平衡吞吐量與延遲",
                    "Enable G1GC to balance throughput and pause times",
                ),
            ));
            args.push((
                "-XX:+ParallelRefProcEnabled",
                pick(
                    "啟用多執行緒處理弱參考減少暫停時間",
                    "Process weak references in parallel to shorten GC pauses",
                ),
            ));
            args.push((
                "-XX:MaxGCPauseMillis=200",
                pick(
                    "設定最大 GC 暫停時間目標為 200 毫秒",
                    "Target a maximum GC pause time of 200 ms",
                ),
            ));
            args.push((
                "-XX:+UnlockExperimentalVMOptions",
                pick(
                    "解鎖實驗性 JVM 參數以允許進階效能調校",
                    "Unlock experimental JVM flags for advanced tuning",
                ),
            ));
            args.push((
                "-XX:+DisableExplicitGC",
                pick(
                    "禁止手動觸發 System.gc",
                    "Disable explicit System.gc() calls",
                ),
            ));
            args.push((
                "-XX:+AlwaysPreTouch",
                pick(
                    "啟動時預先配置實體記憶體分頁",
                    "Pre-touch physical memory pages at startup",
                ),
            ));
            args.push((
                "-XX:G1NewSizePercent=30",
                pick(
                    "設定年輕代初始大小佔總堆積的 30%",
                    "Set initial young generation size to 30% of heap",
                ),
            ));
            args.push((
                "-XX:G1MaxNewSizePercent=40",
                pick(
                    "設定年輕代最大佔總堆積的 40%",
                    "Set maximum young generation size to 40% of heap",
                ),
            ));
            if memory_max_mb >= 12_288 {
                args.push((
                    "-XX:G1HeapRegionSize=16M",
                    pick(
                        "設定 G1GC 區域大小為 16M（大記憶體最佳化）",
                        "Set G1GC heap region size to 16M (large-heap tuning)",
                    ),
                ));
            } else {
                args.push((
                    "-XX:G1HeapRegionSize=8M",
                    pick("設定 G1GC 區域大小為 8M", "Set G1GC heap region size to 8M"),
                ));
            }
            args.push((
                "-XX:G1ReservePercent=20",
                pick(
                    "保留 20% 記憶體作為 GC 緩衝防止晉升失敗",
                    "Reserve 20% heap headroom to avoid promotion failures",
                ),
            ));
            args.push((
                "-XX:G1HeapWastePercent=5",
                pick(
                    "允許浪費 5% 記憶體以縮短回收時間",
                    "Allow 5% heap waste to shorten mixed GC cycles",
                ),
            ));
            args.push((
                "-XX:G1MixedGCCountTarget=4",
                pick(
                    "設定混合 GC 目標次數分攤回收壓力",
                    "Spread mixed GC work across 4 target cycles",
                ),
            ));
            args.push((
                "-XX:InitiatingHeapOccupancyPercent=15",
                pick(
                    "提早至 15% 佔用率即開始並行標記適合 Minecraft",
                    "Start concurrent marking early at 15% heap occupancy",
                ),
            ));
            args.push((
                "-XX:G1MixedGCLiveThresholdPercent=90",
                pick(
                    "提高舊生代回收門檻值增加回收效率",
                    "Raise old-gen live threshold to 90% for efficient reclamation",
                ),
            ));
            args.push((
                "-XX:G1RSetUpdatingPauseTimePercent=5",
                pick(
                    "限制更新記憶集時間比例為 5% 縮短暫停時間",
                    "Cap remembered-set update time at 5% to reduce pauses",
                ),
            ));
            args.push((
                "-XX:SurvivorRatio=32",
                pick(
                    "增大 Survivor 區比例減少物件過早晉升",
                    "Adjust survivor ratio to reduce premature object promotion",
                ),
            ));
            args.push((
                "-XX:+PerfDisableSharedMem",
                pick(
                    "停用效能監控資料共享記憶體防止磁碟延遲",
                    "Disable JVM perf shared memory to avoid disk I/O stalls",
                ),
            ));
            args.push((
                "-XX:MaxTenuringThreshold=1",
                pick(
                    "設定物件最大晉升年齡為 1 加速回收短命物件",
                    "Set max tenuring threshold to 1 for short-lived objects",
                ),
            ));
            args.push((
                "-Dusing.aikars.flags=https://mcflags.emc.gs",
                pick(
                    "Aikar 參數識別標記屬性",
                    "Aikar's flags identification property",
                ),
            ));
            args.push((
                "-Daikars.new.flags=true",
                pick(
                    "標記使用新版 Aikar 參數",
                    "Mark modern Aikar's flags preset",
                ),
            ));
        }

        if let Some(major) = java_major
            && major >= 22
        {
            args.push((
                "--enable-native-access=ALL-UNNAMED",
                pick(
                    "允許未命名模組呼叫原生方法消除 Java 22+ 警告",
                    "Allow unnamed modules native access to silence Java 22+ warnings",
                ),
            ));
        }

        if loader_type.descriptor().uses_user_jvm_args_file {
            args.push((
                "-Dfml.readTimeout=120",
                pick(
                    "增加 FML 讀取逾時至 120 秒避免大型模組包斷線",
                    "Raise FML read timeout to 120s for large modpacks",
                ),
            ));
            args.push((
                "-Dfml.queryResult=confirm",
                pick(
                    "自動確認 FML 模組變更警告避免啟動卡住",
                    "Auto-confirm FML mod-change prompts on startup",
                ),
            ));
        }

        args
    }

    pub fn recommend_gc_args(
        memory_max_mb: u32,
        java_major: Option<u32>,
        loader_type: LoaderKind,
        existing_args: Option<&[String]>,
    ) -> Vec<String> {
        if existing_args.is_some_and(Self::has_gc_option) {
            return Vec::new();
        }
        Self::recommended_jvm_args_details_for_language(
            java_major,
            memory_max_mb,
            loader_type,
            true,
        )
        .into_iter()
        .map(|(opt, _)| opt.to_owned())
        .collect()
    }
}

fn matches_blocked_prefix(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    COMMAND_EXECUTION_OPTION_PREFIXES
        .iter()
        .any(|prefix| lower.starts_with(&prefix.to_ascii_lowercase()))
}

fn matches_custom_classpath_option(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    CUSTOM_CLASSPATH_OPTION_NAMES.iter().any(|flag| {
        lower == *flag
            || lower
                .strip_prefix(flag)
                .is_some_and(|rest| rest.starts_with('=') || rest.starts_with(' '))
    })
}

fn is_unsafe_xlog_option(option: &str) -> bool {
    let Some(rest) = option
        .get(..6)
        .filter(|p| p.eq_ignore_ascii_case("-Xlog:"))
        .map(|_| &option[6..])
    else {
        return false;
    };
    let lower = option.to_ascii_lowercase();
    if lower.contains("file=") || option.contains(['\\', '/']) {
        return true;
    }
    let Some((_, after_selections)) = rest.split_once(':') else {
        return false;
    };
    let output = after_selections
        .split_once(':')
        .map_or(after_selections, |(o, _)| o);
    !(output.is_empty()
        || output.eq_ignore_ascii_case("stdout")
        || output.eq_ignore_ascii_case("stderr"))
}

fn is_blocked_option_inner(argument: &str, block_custom_classpath: bool) -> bool {
    let trimmed = argument.trim();
    if !trimmed.contains(['"', '\'']) {
        return trimmed.starts_with('@')
            || matches_blocked_prefix(trimmed)
            || (block_custom_classpath && matches_custom_classpath_option(trimmed))
            || is_unsafe_xlog_option(trimmed);
    }
    if has_unbalanced_quotes(trimmed) {
        return true;
    }
    let unquoted = strip_quotes(trimmed);
    unquoted.starts_with('@')
        || matches_blocked_prefix(&unquoted)
        || (block_custom_classpath && matches_custom_classpath_option(&unquoted))
        || is_unsafe_xlog_option(&unquoted)
}

fn has_unbalanced_quotes(text: &str) -> bool {
    let mut quote: Option<char> = None;
    for c in text.chars() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            continue;
        }
        if c == '"' || c == '\'' {
            quote = Some(c);
        }
    }
    quote.is_some()
}

fn strip_quotes(text: &str) -> String {
    if !text.contains(['"', '\'']) {
        return text.to_owned();
    }
    text.chars().filter(|&c| c != '"' && c != '\'').collect()
}
