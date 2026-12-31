use std::collections::VecDeque;
use std::sync::Arc;

pub const DEFAULT_HIGH_WATERMARK: usize = 2200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Warn,
    Error,
    System,
}

impl LogLevel {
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

    pub const fn tag(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
            Self::System => "SYS",
        }
    }
}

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    pub level: LogLevel,
    pub text: Arc<str>,
}

#[derive(Debug)]
pub struct ConsoleLogBuffer {
    high_watermark: usize,
    all_entries: VecDeque<LogEntry>,
    displayed_entries: VecDeque<LogEntry>,
    level_filter: LevelFilter,
    keyword_lower: String,
}

impl ConsoleLogBuffer {
    pub fn new(high_watermark: usize) -> Self {
        Self {
            high_watermark: high_watermark.max(1),
            all_entries: VecDeque::new(),
            displayed_entries: VecDeque::new(),
            level_filter: LevelFilter::All,
            keyword_lower: String::new(),
        }
    }

    pub fn is_unfiltered(&self) -> bool {
        self.level_filter == LevelFilter::All && self.keyword_lower.is_empty()
    }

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

            if self.all_entries.len() > self.high_watermark
                && let Some(removed) = self.all_entries.pop_front()
                && self.matches_filter(&removed)
            {
                let _ = self.displayed_entries.pop_front();
            }
        }
    }

    pub fn set_filter(&mut self, level_filter: LevelFilter, keyword: &str) {
        let next_kw = keyword.trim().to_ascii_lowercase();
        if self.level_filter == level_filter && self.keyword_lower == next_kw {
            return;
        }
        self.level_filter = level_filter;
        self.keyword_lower = next_kw;
        self.rebuild_displayed();
    }

    pub fn clear(&mut self) {
        self.all_entries.clear();
        self.displayed_entries.clear();
    }

    pub fn displayed_entries(&self) -> &VecDeque<LogEntry> {
        &self.displayed_entries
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

pub fn strip_ansi_codes(input: &str) -> String {
    if !input
        .chars()
        .any(|c| c == '\x1B' || c == '\u{009B}' || (c.is_control() && c != '\t'))
    {
        return input.to_string();
    }

    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1B' {
            match chars.peek().copied() {
                Some('[') => {
                    let _ = chars.next();
                    for seq_ch in chars.by_ref() {
                        if ('@'..='~').contains(&seq_ch) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    let _ = chars.next();
                    while let Some(osc_ch) = chars.next() {
                        if osc_ch == '\x07' {
                            break;
                        }
                        if osc_ch == '\x1B' && chars.peek() == Some(&'\\') {
                            let _ = chars.next();
                            break;
                        }
                    }
                }
                Some(c) if (' '..='/').contains(&c) => {
                    for seq_ch in chars.by_ref() {
                        if ('0'..='~').contains(&seq_ch) {
                            break;
                        }
                    }
                }
                Some(_) => {
                    let _ = chars.next();
                }
                None => {}
            }
        } else if ch == '\u{009B}' {
            for seq_ch in chars.by_ref() {
                if ('@'..='~').contains(&seq_ch) {
                    break;
                }
            }
        } else if ch.is_control() && ch != '\t' {
            continue;
        } else {
            out.push(ch);
        }
    }
    out
}
