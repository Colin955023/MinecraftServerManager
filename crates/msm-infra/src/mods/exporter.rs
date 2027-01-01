use std::io::Write;
use std::path::Path;

use msm_core::{CoreError, CoreResult};
use msm_domain::LoaderKind;
use serde::Serialize;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::fs::SafeFileSystem;
use crate::mods::scanner::InstalledModInfo;
use crate::servers::format_size_bytes;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModListExportFormat {
    Txt,
    Json,
    Html,
    Xlsx,
}

impl ModListExportFormat {
    pub fn from_index(index: i32) -> CoreResult<Self> {
        match index {
            0 => Ok(Self::Txt),
            1 => Ok(Self::Json),
            2 => Ok(Self::Html),
            3 => Ok(Self::Xlsx),
            _ => Err(CoreError::validation(format!(
                "不支援的匯出格式索引：{index}"
            ))),
        }
    }

    pub const fn extension(self) -> &'static str {
        match self {
            Self::Txt => "txt",
            Self::Json => "json",
            Self::Html => "html",
            Self::Xlsx => "xlsx",
        }
    }

    pub const fn dialog_filter(self) -> (&'static str, &'static str) {
        self.dialog_filter_for_language(false)
    }

    pub const fn dialog_filter_for_language(
        self,
        is_english: bool,
    ) -> (&'static str, &'static str) {
        if is_english {
            match self {
                Self::Txt => ("Text List", "*.txt"),
                Self::Json => ("JSON File", "*.json"),
                Self::Html => ("HTML Page", "*.html"),
                Self::Xlsx => ("Excel Workbook", "*.xlsx"),
            }
        } else {
            match self {
                Self::Txt => ("文字清單", "*.txt"),
                Self::Json => ("JSON 檔案", "*.json"),
                Self::Html => ("HTML 網頁", "*.html"),
                Self::Xlsx => ("Excel 活頁簿", "*.xlsx"),
            }
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CleanExportRow {
    enabled: bool,
    name: String,
    version: String,
    minecraft_version: String,
    loader_type: String,
    author: String,
    filename: String,
    id: String,
    file_size: String,
    modified_time: String,
    description: String,
}

pub struct ModListExporter;

impl ModListExporter {
    pub fn export_with_loader(
        items: &[InstalledModInfo],
        format: ModListExportFormat,
        output_path: &Path,
        loader: LoaderKind,
    ) -> CoreResult<()> {
        Self::export_with_loader_for_language(items, format, output_path, loader, false)
    }

    pub fn export_with_loader_for_language(
        items: &[InstalledModInfo],
        format: ModListExportFormat,
        output_path: &Path,
        loader: LoaderKind,
        is_english: bool,
    ) -> CoreResult<()> {
        let is_plugin = matches!(loader, LoaderKind::Paper);
        let rows: Vec<CleanExportRow> = items.iter().map(sanitize_row).collect();
        match format {
            ModListExportFormat::Txt => {
                let text = render_txt(&rows, is_plugin, is_english);
                let mut bytes = Vec::with_capacity(SafeFileSystem::UTF8_BOM.len() + text.len());
                bytes.extend_from_slice(SafeFileSystem::UTF8_BOM);
                bytes.extend_from_slice(text.as_bytes());
                SafeFileSystem::write_atomic(output_path, &bytes)
            }
            ModListExportFormat::Json => {
                let json = serde_json::to_vec_pretty(&rows)
                    .map_err(|e| CoreError::io(format!("Failed to serialize JSON export: {e}")))?;
                SafeFileSystem::write_atomic(output_path, &json)
            }
            ModListExportFormat::Html => {
                let html = render_html(&rows, is_plugin, is_english);
                let mut bytes = Vec::with_capacity(SafeFileSystem::UTF8_BOM.len() + html.len());
                bytes.extend_from_slice(SafeFileSystem::UTF8_BOM);
                bytes.extend_from_slice(html.as_bytes());
                SafeFileSystem::write_atomic(output_path, &bytes)
            }
            ModListExportFormat::Xlsx => write_xlsx(&rows, is_plugin, is_english, output_path),
        }
    }
}

fn sanitize_row(item: &InstalledModInfo) -> CleanExportRow {
    CleanExportRow {
        enabled: item.enabled,
        name: strip_mc_formatting_codes(&item.name),
        version: strip_mc_formatting_codes(&item.version),
        minecraft_version: normalize_display_mc_version(
            &item.minecraft_version,
            &item.version,
            &item.file_name,
        ),
        loader_type: clean_placeholder(&item.loader_hint),
        author: clean_placeholder(&item.authors),
        filename: strip_mc_formatting_codes(&item.file_name),
        id: strip_mc_formatting_codes(&item.id),
        file_size: format_size_bytes(item.file_size),
        modified_time: clean_placeholder(&item.modified_time),
        description: strip_mc_formatting_codes(&item.description),
    }
}

pub fn normalize_display_mc_version(raw: &str, mod_version: &str, file_name: &str) -> String {
    let cleaned = clean_placeholder(raw);
    if !cleaned.is_empty() {
        let mut normalized = Vec::new();
        for tok in cleaned.split_whitespace() {
            let trimmed = if tok.ends_with('-')
                && tok.len() >= 2
                && tok.as_bytes()[tok.len() - 2].is_ascii_digit()
                && !tok.starts_with("<-")
            {
                &tok[..tok.len() - 1]
            } else {
                tok
            };
            normalized.push(trimmed);
        }
        return normalized.join(" ");
    }
    extract_mc_prefixed_version_token(mod_version)
        .or_else(|| extract_mc_prefixed_version_token(file_name))
        .unwrap_or_default()
}

fn extract_mc_prefixed_version_token(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let mut search_from = 0usize;
    while let Some(rel) = lower[search_from..].find("mc") {
        let idx = search_from + rel;
        let prev_ok = idx == 0 || !text.as_bytes()[idx - 1].is_ascii_alphanumeric();
        let after = idx + 2;
        if prev_ok && after < text.len() {
            let tail = text[after..].trim_start_matches(['.', '-', '_', '+']);
            if let Some(ver) = crate::servers::inspector::extract_mc_version_token(tail)
                && tail.starts_with(&ver)
            {
                return Some(ver);
            }
        }
        search_from = after;
    }
    None
}

fn clean_placeholder(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "-" || trimmed.eq_ignore_ascii_case("unknown") {
        String::new()
    } else {
        strip_mc_formatting_codes(trimmed)
    }
}

pub fn strip_mc_formatting_codes(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            let _ = chars.next();
            continue;
        }
        out.push(c);
    }
    out
}

fn list_title(is_plugin: bool, is_english: bool) -> &'static str {
    match (is_plugin, is_english) {
        (true, true) => "Plugin List",
        (false, true) => "Mod List",
        (true, false) => "外掛清單",
        (false, false) => "模組清單",
    }
}

fn build_headers(is_plugin: bool, is_english: bool) -> [String; 11] {
    if is_english {
        let item = if is_plugin { "Plugin" } else { "Mod" };
        [
            "Status".to_owned(),
            format!("{item} Name"),
            "Version".to_owned(),
            "Minecraft Version".to_owned(),
            "Loader".to_owned(),
            "Author".to_owned(),
            "File Name".to_owned(),
            format!("{item} ID"),
            "File Size".to_owned(),
            "Modified".to_owned(),
            "Description".to_owned(),
        ]
    } else {
        let term = if is_plugin { "外掛" } else { "模組" };
        [
            "啟用狀態".to_owned(),
            format!("{term}名稱"),
            "版本".to_owned(),
            "Minecraft版本".to_owned(),
            "載入器".to_owned(),
            "作者".to_owned(),
            "檔案名稱".to_owned(),
            format!("{term}ID"),
            "檔案大小".to_owned(),
            "修改時間".to_owned(),
            "描述".to_owned(),
        ]
    }
}

fn render_txt(rows: &[CleanExportRow], is_plugin: bool, is_english: bool) -> String {
    let title = list_title(is_plugin, is_english);
    let mut out = format!("# {title}\r\n\r\n");
    for row in rows {
        let state = match (row.enabled, is_english) {
            (true, true) => "[Enabled]",
            (false, true) => "[Disabled]",
            (true, false) => "[啟用]",
            (false, false) => "[停用]",
        };
        let author_part = if row.author.is_empty() {
            String::new()
        } else {
            format!(" - by {}", row.author)
        };
        out.push_str(&format!(
            "{state} {} ({}){author_part}\r\n",
            row.name, row.version
        ));
    }
    out
}

fn render_html(rows: &[CleanExportRow], is_plugin: bool, is_english: bool) -> String {
    let headers = build_headers(is_plugin, is_english);
    let title = list_title(is_plugin, is_english);
    let html_lang = if is_english { "en" } else { "zh-TW" };
    let mut out = String::with_capacity(1024 + rows.len() * 512);
    out.push_str(&format!(
        "<!DOCTYPE html>\r\n<html lang=\"{html_lang}\">\r\n"
    ));
    out.push_str(&format!(
        "<head><meta charset=\"UTF-8\"><title>{title}</title>\r\n"
    ));
    out.push_str("<style>table{border-collapse:collapse;width:100%;}th,td{border:1px solid silver;padding:6px;text-align:left;}th{background:whitesmoke;}.status-badge{display:inline-block;padding:2px 8px;border-radius:999px;font-size:0.85em;font-weight:600;border:1px solid transparent;}.status-enabled{background:#e6f4ea;color:#137333;border-color:#a8dab5;}.status-disabled{background:#fce8e6;color:#c5221f;border-color:#f6aea9;}</style>\r\n");
    out.push_str(&format!(
        "</head><body>\r\n<h2>{title}</h2>\r\n<table>\r\n<tr>"
    ));
    for h in &headers {
        out.push_str("<th>");
        out.push_str(&escape_xml(h));
        out.push_str("</th>");
    }
    out.push_str("</tr>\r\n");

    for row in rows {
        let status_html = match (row.enabled, is_english) {
            (true, true) => "<span class=\"status-badge status-enabled\">Enabled</span>",
            (false, true) => "<span class=\"status-badge status-disabled\">Disabled</span>",
            (true, false) => "<span class=\"status-badge status-enabled\">啟用</span>",
            (false, false) => "<span class=\"status-badge status-disabled\">停用</span>",
        };
        out.push_str(&format!(
            "<tr><td>{status_html}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\r\n",
            escape_xml(&row.name),
            escape_xml(&row.version),
            escape_xml(&row.minecraft_version),
            escape_xml(&row.loader_type),
            escape_xml(&row.author),
            escape_xml(&row.filename),
            escape_xml(&row.id),
            escape_xml(&row.file_size),
            escape_xml(&row.modified_time),
            escape_xml(&row.description),
        ));
    }

    out.push_str("</table></body></html>\r\n");
    out
}

fn write_xlsx(
    rows: &[CleanExportRow],
    is_plugin: bool,
    is_english: bool,
    output_path: &Path,
) -> CoreResult<()> {
    let stable = SafeFileSystem::resolve_stable_path(output_path, true)?;
    let temp = SafeFileSystem::create_temp_sibling_path(&stable);

    let write_res = (|| -> CoreResult<()> {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|e| CoreError::io(format!("建立 XLSX 暫存檔失敗：{e}")))?;
        let mut zip = ZipWriter::new(file);
        let opt = SimpleFileOptions::default();

        let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
  <Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
</Types>"#;

        let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#;

        let sheet_title = list_title(is_plugin, is_english);
        let workbook = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="{sheet_title}" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#
        );

        let workbook_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#;

        let headers = build_headers(is_plugin, is_english);
        let header_refs: Vec<&str> = headers.iter().map(String::as_str).collect();
        let mut sheet = String::from(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>"#,
        );
        append_xlsx_row(&mut sheet, 1, &header_refs);
        for (idx, row) in rows.iter().enumerate() {
            let state = match (row.enabled, is_english) {
                (true, true) => "Yes",
                (false, true) => "No",
                (true, false) => "是",
                (false, false) => "否",
            };
            append_xlsx_row(
                &mut sheet,
                idx + 2,
                &[
                    state,
                    &row.name,
                    &row.version,
                    &row.minecraft_version,
                    &row.loader_type,
                    &row.author,
                    &row.filename,
                    &row.id,
                    &row.file_size,
                    &row.modified_time,
                    &row.description,
                ],
            );
        }
        sheet.push_str("</sheetData></worksheet>");

        for (name, body) in [
            ("[Content_Types].xml", content_types),
            ("_rels/.rels", rels),
            ("xl/workbook.xml", workbook.as_str()),
            ("xl/_rels/workbook.xml.rels", workbook_rels),
            ("xl/worksheets/sheet1.xml", sheet.as_str()),
        ] {
            zip.start_file(name, opt)
                .map_err(|e| CoreError::io(format!("寫入 XLSX 結構失敗：{e}")))?;
            zip.write_all(body.as_bytes())
                .map_err(|e| CoreError::io(format!("寫入 XLSX 內容失敗：{e}")))?;
        }
        let file = zip
            .finish()
            .map_err(|e| CoreError::io(format!("封存 XLSX 失敗：{e}")))?;
        file.sync_all()
            .map_err(|e| CoreError::io(format!("同步 XLSX 暫存檔失敗：{e}")))?;
        Ok(())
    })();

    if let Err(err) = write_res {
        SafeFileSystem::try_delete_file(&temp);
        return Err(err);
    }
    msm_win32::fs_handle::replace_file_atomic(&stable, &temp).map_err(|e| {
        SafeFileSystem::try_delete_file(&temp);
        CoreError::io(format!("替換 XLSX 目標檔失敗：{e}"))
    })?;
    Ok(())
}

fn append_xlsx_row(out: &mut String, row_num: usize, cols: &[&str]) {
    out.push_str(&format!("<row r=\"{row_num}\">"));
    for (i, val) in cols.iter().enumerate() {
        let col = (b'A' + i as u8) as char;
        let safe = neutralize_xlsx_formula(val);
        out.push_str(&format!(
            "<c r=\"{col}{row_num}\" t=\"inlineStr\"><is><t>{}</t></is></c>",
            escape_xml(&safe)
        ));
    }
    out.push_str("</row>");
}

fn neutralize_xlsx_formula(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|&c| {
            matches!(
                c as u32,
                0x09 | 0x0A | 0x0D | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF
            )
        })
        .collect();
    let trimmed = cleaned.trim_start();
    if matches!(cleaned.chars().next(), Some('\t' | '\r' | '\n'))
        || matches!(trimmed.chars().next(), Some('=' | '+' | '-' | '@'))
    {
        format!("'{cleaned}")
    } else {
        cleaned
    }
}

fn escape_xml(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

const MAX_MOD_LIST_IMPORT_BYTES: u64 = 2 * 1024 * 1024;

pub fn parse_mod_list_file(path: &Path) -> CoreResult<Vec<String>> {
    let bytes = SafeFileSystem::read_bytes_bounded(path, MAX_MOD_LIST_IMPORT_BYTES)?;
    let content = String::from_utf8(bytes)
        .map_err(|e| CoreError::validation(format!("Mod list file is not valid UTF-8: {e}")))?;
    let trimmed = content.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }

    let is_json = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        || trimmed.starts_with('[')
        || trimmed.starts_with('{');

    let mut seen = std::collections::HashSet::new();
    let mut queries = Vec::new();
    let mut push_unique = |raw: &str| {
        let q = raw.trim();
        if q.is_empty() {
            return;
        }
        let key = q.to_ascii_lowercase();
        if seen.insert(key) {
            queries.push(q.to_owned());
        }
    };

    let strip_mod_suffixes = |s: &str| -> String {
        let no_disabled = s.strip_suffix(".disabled").unwrap_or(s);
        no_disabled
            .strip_suffix(".jar")
            .unwrap_or(no_disabled)
            .to_owned()
    };

    if is_json {
        let value: serde_json::Value = serde_json::from_str(trimmed)
            .map_err(|e| CoreError::validation(format!("Invalid JSON mod list: {e}")))?;
        let items = value
            .as_array()
            .or_else(|| value.get("mods").and_then(serde_json::Value::as_array))
            .or_else(|| value.get("items").and_then(serde_json::Value::as_array))
            .ok_or_else(|| CoreError::validation("JSON mod list must be an array of entries"))?;
        for item in items {
            if let Some(s) = item.as_str() {
                push_unique(&strip_mod_suffixes(s));
            } else if let Some(obj) = item.as_object() {
                let picked = ["id", "mod_id", "name", "filename", "file_name"]
                    .into_iter()
                    .find_map(|k| {
                        obj.get(k)
                            .and_then(serde_json::Value::as_str)
                            .map(str::trim)
                            .filter(|s| {
                                !s.is_empty()
                                    && *s != "未知"
                                    && *s != "-"
                                    && !s.eq_ignore_ascii_case("unknown")
                            })
                    });
                if let Some(val) = picked {
                    push_unique(&strip_mod_suffixes(val));
                }
            }
        }
    } else {
        for raw_line in trimmed.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let without_status = line
                .strip_prefix("[啟用]")
                .or_else(|| line.strip_prefix("[停用]"))
                .or_else(|| line.strip_prefix("[Enabled]"))
                .or_else(|| line.strip_prefix("[Disabled]"))
                .unwrap_or(line)
                .trim();
            let before_author = without_status
                .split(" - by ")
                .next()
                .unwrap_or(without_status)
                .trim();
            let before_version = before_author
                .rfind(" (")
                .map(|idx| before_author[..idx].trim())
                .unwrap_or(before_author);
            push_unique(&strip_mod_suffixes(before_version));
        }
    }

    Ok(queries)
}
