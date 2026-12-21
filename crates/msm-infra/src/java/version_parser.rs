//! 解析 java -version 輸出與發行廠商辨識。

/// java -version 解析結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JavaVersionDetails {
    pub major_version: u32,
    pub detailed_version: String,
    pub is_64_bit: bool,
    pub vendor: Option<String>,
}

/// 較明確的發行版名稱須排在通用字樣（Oracle、OpenJDK）之前。
const VENDOR_MARKERS: &[(&str, &str)] = &[
    ("Microsoft", "Microsoft"),
    ("Temurin", "Eclipse Adoptium"),
    ("Adoptium", "Eclipse Adoptium"),
    ("AdoptOpenJDK", "Eclipse Adoptium"),
    ("Zulu", "Azul Zulu"),
    ("Azul", "Azul Zulu"),
    ("Corretto", "Amazon Corretto"),
    ("Liberica", "BellSoft Liberica"),
    ("BellSoft", "BellSoft Liberica"),
    ("Semeru", "IBM Semeru"),
    ("IBM", "IBM Semeru"),
    ("GraalVM", "GraalVM"),
    ("JetBrains", "JetBrains Runtime"),
    ("SapMachine", "SAP SapMachine"),
    ("Dragonwell", "Alibaba Dragonwell"),
    ("Red_Hat", "Red Hat"),
    ("Red Hat", "Red Hat"),
    ("Java(TM)", "Oracle"),
    ("Oracle", "Oracle"),
    ("OpenJDK", "OpenJDK"),
];

/// java -version 輸出解析器。
pub struct JavaVersionParser;

impl JavaVersionParser {
    /// 從 java -version 合併文字解析主版本、詳細版本、位元數與發行商。
    pub fn parse_details(output: &str) -> Option<JavaVersionDetails> {
        let detailed_version = extract_quoted_version(output)?;
        let major_version = parse_effective_major(&detailed_version)?;
        let lower = output.to_ascii_lowercase();
        let has_32 = lower.contains("32-bit") || lower.contains("x86_32");
        let has_64 = lower.contains("64-bit")
            || lower.contains("x86_64")
            || lower.contains("amd64")
            || lower.contains("aarch64");
        let is_64_bit = !has_32 && has_64;
        let vendor = detect_vendor(&lower).map(str::to_owned);

        Some(JavaVersionDetails {
            major_version,
            detailed_version,
            is_64_bit,
            vendor,
        })
    }
}

fn extract_quoted_version(output: &str) -> Option<String> {
    let lower = output.to_ascii_lowercase();
    let idx = lower.find("version")?;
    let after = output[idx + "version".len()..].trim_start();
    let rest = after.strip_prefix('"')?;
    let end = rest.find(['"', '\r', '\n'])?;
    let version = rest[..end].trim();
    if version.is_empty() {
        return None;
    }
    Some(version.to_owned())
}

fn parse_effective_major(detailed: &str) -> Option<u32> {
    let mut parts = detailed.split(|c: char| !c.is_ascii_digit());
    let first = parts.find(|p| !p.is_empty())?.parse::<u32>().ok()?;
    if first == 1 {
        parts.find(|p| !p.is_empty())?.parse::<u32>().ok()
    } else {
        Some(first)
    }
}

fn detect_vendor(lower_output: &str) -> Option<&'static str> {
    for &(keyword, vendor) in VENDOR_MARKERS {
        if lower_output.contains(&keyword.to_ascii_lowercase()) {
            return Some(vendor);
        }
    }
    None
}
