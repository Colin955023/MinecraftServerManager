//! 高頻主控台日誌模型：支援 ANSI 色碼剝除、等級與關鍵字篩選，以及高水位增量修剪。

use std::collections::VecDeque;
use std::sync::Arc;

/// 預設日誌高水位上限（行數）。
pub const DEFAULT_HIGH_WATERMARK: usize = 2200;

/// 日誌等級。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Warn,
    Error,
    System,
}

impl LogLevel {
    /// 由文字行判斷日誌等級。
    pub fn classify(clean_line: &str) -> Self {
        if clean_line.contains("[System]") {
            Self::System
        } else if clean_line.contains("/ERROR]")
            || clean_line.contains("[ERROR]")
            || clean_line.contains("Exception:")
        {
            Self::Error
        } else if clean_line.contains("/WARN]") || clean_line.contains("[WARN]") {
            Self::Warn
        } else {
            Self::Info
        }
    }

    /// 供介面顯示的等級代碼。
    pub const fn tag(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
            Self::System => "SYS",
        }
    }
}

/// 篩選等級選項。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LevelFilter {
    #[default]
    All,
    Info,
    Warn,
    Error,
}

impl LevelFilter {
    pub const fn matches(self, level: LogLevel) -> bool {
        match self {
            Self::All => true,
            Self::Info => matches!(level, LogLevel::Info | LogLevel::System),
            Self::Warn => matches!(level, LogLevel::Warn),
            Self::Error => matches!(level, LogLevel::Error),
        }
    }
}

/// 單筆日誌項目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    pub level: LogLevel,
    pub text: Arc<str>,
}

/// 支援增量修剪的高頻日誌緩衝區。
#[derive(Debug)]
pub struct ConsoleLogBuffer {
    high_watermark: usize,
    all_entries: VecDeque<LogEntry>,
    displayed_entries: VecDeque<LogEntry>,
    level_filter: LevelFilter,
    keyword_lower: String,
    total_ingested: usize,
    total_evicted: usize,
}

impl ConsoleLogBuffer {
    /// 建立日誌緩衝區（high_watermark 最小為 1）。
    pub fn new(high_watermark: usize) -> Self {
        Self {
            high_watermark: high_watermark.max(1),
            all_entries: VecDeque::new(),
            displayed_entries: VecDeque::new(),
            level_filter: LevelFilter::All,
            keyword_lower: String::new(),
            total_ingested: 0,
            total_evicted: 0,
        }
    }

    /// 目前是否未套用等級與關鍵字篩選。
    pub fn is_unfiltered(&self) -> bool {
        self.level_filter == LevelFilter::All && self.keyword_lower.is_empty()
    }

    /// 附加一批原始日誌行；超水位時採增量修剪，不重掃整份清單。
    pub fn push_batch<I, S>(&mut self, lines: I)
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        for raw in lines {
            let clean = strip_ansi_codes(raw.as_ref());
            let level = LogLevel::classify(&clean);
            let entry = LogEntry {
                level,
                text: Arc::<str>::from(clean),
            };
            let matched = self.matches_filter(&entry);

            self.all_entries.push_back(entry.clone());
            if matched {
                self.displayed_entries.push_back(entry);
            }
            self.total_ingested += 1;

            if self.all_entries.len() > self.high_watermark
                && let Some(removed) = self.all_entries.pop_front()
            {
                self.total_evicted += 1;
                if self.matches_filter(&removed) {
                    let _ = self.displayed_entries.pop_front();
                }
            }
        }
    }

    /// 變更等級或關鍵字篩選（變更篩選條件時才重建顯示集合）。
    pub fn set_filter(&mut self, level_filter: LevelFilter, keyword: &str) {
        let next_kw = keyword.trim().to_ascii_lowercase();
        if self.level_filter == level_filter && self.keyword_lower == next_kw {
            return;
        }
        self.level_filter = level_filter;
        self.keyword_lower = next_kw;
        self.rebuild_displayed();
    }

    /// 清空全部紀錄。
    pub fn clear(&mut self) {
        self.all_entries.clear();
        self.displayed_entries.clear();
        self.total_ingested = 0;
        self.total_evicted = 0;
    }

    pub fn total_ingested(&self) -> usize {
        self.total_ingested
    }

    pub fn total_evicted(&self) -> usize {
        self.total_evicted
    }

    pub fn displayed_entries(&self) -> &VecDeque<LogEntry> {
        &self.displayed_entries
    }

    pub fn all_entries(&self) -> &VecDeque<LogEntry> {
        &self.all_entries
    }

    fn matches_filter(&self, entry: &LogEntry) -> bool {
        if !self.level_filter.matches(entry.level) {
            return false;
        }
        if self.keyword_lower.is_empty() {
            return true;
        }
        if self.keyword_lower.is_ascii() {
            let needle = self.keyword_lower.as_bytes();
            let hay = entry.text.as_bytes();
            hay.len() >= needle.len()
                && hay
                    .windows(needle.len())
                    .any(|w| w.eq_ignore_ascii_case(needle))
        } else {
            contains_ignore_case_unicode(&entry.text, &self.keyword_lower)
        }
    }

    fn rebuild_displayed(&mut self) {
        self.displayed_entries.clear();
        for entry in &self.all_entries {
            if self.matches_filter(entry) {
                self.displayed_entries.push_back(entry.clone());
            }
        }
    }
}

fn contains_ignore_case_unicode(hay: &str, needle_lower: &str) -> bool {
    let mut needle_chars = needle_lower.chars();
    let Some(first_needle) = needle_chars.next() else {
        return true;
    };
    for (byte_idx, ch) in hay.char_indices() {
        if !ch.to_lowercase().eq(std::iter::once(first_needle)) {
            continue;
        }
        let rest_hay = &hay[byte_idx + ch.len_utf8()..];
        let mut h_iter = rest_hay.chars().flat_map(char::to_lowercase);
        let mut matched = true;
        for nc in needle_lower[first_needle.len_utf8()..].chars() {
            if h_iter.next() != Some(nc) {
                matched = false;
                break;
            }
        }
        if matched {
            return true;
        }
    }
    false
}

/// 剝除常見 ANSI CSI 跳脫序列（例如 \x1b[32m、\x1b[0m）。
pub fn strip_ansi_codes(input: &str) -> String {
    if !input.as_bytes().contains(&0x1B) {
        return input.to_string();
    }

    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1B' && chars.peek() == Some(&'[') {
            let _ = chars.next();
            for seq_ch in chars.by_ref() {
                if ('@'..='~').contains(&seq_ch) {
                    break;
                }
            }
        } else {
            out.push(ch);
        }
    }
    out
}
