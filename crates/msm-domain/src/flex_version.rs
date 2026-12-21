// SPDX-License-Identifier: GPL-3.0-only
/*
 *  Minecraft Server Manager - FlexVersion
 *  Copyright (C) 2025-2026 Colin955023
 *
 *  This file is a Rust translation and modification of launcher/Version.h and
 *  launcher/Version.cpp from Prism Launcher (https://github.com/PrismLauncher/PrismLauncher).
 *  The original work carries the following notice:
 *
 *      Prism Launcher - Minecraft Launcher
 *      Copyright (C) 2023 flowln <flowlnlnln@gmail.com>
 *      Copyright (C) 2022 Sefa Eyeoglu <contact@scrumplex.net>
 *      Copyright (c) 2026 Trial97 <alexandru.tripon97@gmail.com>
 *
 *  This program is free software: you can redistribute it and/or modify
 *  it under the terms of the GNU General Public License as published by
 *  the Free Software Foundation, version 3.
 *
 *  This program is distributed in the hope that it will be useful,
 *  but WITHOUT ANY WARRANTY; without even the implied warranty of
 *  MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 *  GNU General Public License for more details.
 *
 *  You should have received a copy of the GNU General Public License
 *  along with this program.  If not, see <https://www.gnu.org/licenses/>.
 */

//! 彈性版本比較（移植自 Prism Launcher，授權見檔案開頭與 COPYING.md）。

use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};

use crate::numeric_segment::compare_numeric_segments;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SectionType {
    Null,
    Textual,
    Numeric,
    PreRelease,
}

#[derive(Debug, Clone, Copy)]
struct Section<'a> {
    kind: SectionType,
    value: &'a str,
}

/// 彈性版本值物件（支援前綴正規化、無溢位數字比較、PreRelease 排序與忽略建置中繼資料）。
#[derive(Debug, Clone)]
pub struct FlexVersion {
    raw: String,
}

impl FlexVersion {
    pub fn new(raw: impl Into<String>) -> Self {
        Self { raw: raw.into() }
    }

    pub fn raw(&self) -> &str {
        &self.raw
    }

    pub fn normalized(&self) -> &str {
        normalize_mod_version(&self.raw)
    }
}

impl fmt::Display for FlexVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.raw)
    }
}

impl PartialEq for FlexVersion {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for FlexVersion {}

impl PartialOrd for FlexVersion {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for FlexVersion {
    fn cmp(&self, other: &Self) -> Ordering {
        compare_mod_versions(&self.raw, &other.raw)
    }
}

impl Hash for FlexVersion {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let span = normalize_mod_version(&self.raw);
        let mut idx = 0;
        let mut count = 0usize;
        while let Some(sec) = next_section(span, &mut idx) {
            for b in sec.value.bytes() {
                b.to_ascii_lowercase().hash(state);
            }
            count += 1;
        }
        count.hash(state);
    }
}

/// 比較兩個模組或載入器版本字串（零堆積配置）。
pub fn compare_mod_versions(a: &str, b: &str) -> Ordering {
    if a.eq_ignore_ascii_case(b) {
        return Ordering::Equal;
    }

    let span_a = normalize_mod_version(a);
    let span_b = normalize_mod_version(b);
    let mut idx_a = 0;
    let mut idx_b = 0;

    loop {
        let sec_a = next_section(span_a, &mut idx_a);
        let sec_b = next_section(span_b, &mut idx_b);

        let (sa, sb) = match (sec_a, sec_b) {
            (None, None) => return Ordering::Equal,
            (Some(sa), Some(sb)) => (sa, sb),
            (Some(sa), None) => (
                sa,
                Section {
                    kind: SectionType::Null,
                    value: "",
                },
            ),
            (None, Some(sb)) => (
                Section {
                    kind: SectionType::Null,
                    value: "",
                },
                sb,
            ),
        };

        let cmp = compare_section(sa, sb);
        if cmp != Ordering::Equal {
            return cmp;
        }
    }
}

/// 正規化模組版本字串（去除 v/V、mc1.x- 與 1.21- 等常見前綴）。
pub fn normalize_mod_version(raw: &str) -> &str {
    let mut span = raw.trim();
    if span.is_empty() {
        return "";
    }

    let bytes = span.as_bytes();
    if bytes.len() > 1 && matches!(bytes[0], b'v' | b'V') && bytes[1].is_ascii_digit() {
        span = &span[1..];
    }

    let bytes = span.as_bytes();
    if bytes.len() > 2 && span[..2].eq_ignore_ascii_case("mc") && bytes[2].is_ascii_digit() {
        if let Some(sep_offset) = span.find(['-', '_'])
            && sep_offset > 2
            && bytes.get(sep_offset + 1).is_some_and(u8::is_ascii_digit)
            && is_minecraft_version_prefix(&span[2..sep_offset])
        {
            span = &span[sep_offset + 1..];
        }
    } else if bytes.first().is_some_and(u8::is_ascii_digit)
        && let Some(first_dash) = span.find('-')
        && first_dash > 0
        && bytes.get(first_dash + 1).is_some_and(u8::is_ascii_digit)
    {
        let remainder = &span[first_dash + 1..];
        if is_minecraft_version_prefix(&span[..first_dash]) && remainder.contains('.') {
            span = remainder;
        }
    }

    span
}

/// 判斷是否為 Minecraft 正式版號：1.x（x >= 2）或 26.x+ 年份版號，最多三段純數字。
fn is_minecraft_version_prefix(text: &str) -> bool {
    let mut values = [0u32; 3];
    let mut count = 0usize;

    for part in text.split('.') {
        if count >= 3 || part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        let Ok(num) = part.parse::<u32>() else {
            return false;
        };
        values[count] = num;
        count += 1;
    }

    if !(2..=3).contains(&count) {
        return false;
    }

    if values[0] == 1 {
        values[1] >= 2
    } else {
        values[0] >= 26
    }
}

fn next_section<'a>(span: &'a str, index: &mut usize) -> Option<Section<'a>> {
    let bytes = span.as_bytes();
    let len = bytes.len();

    while *index < len {
        let c = bytes[*index];
        if c == b'+' {
            // 忽略 '+' 之後的建置中繼資料（Build Metadata）
            *index = len;
            break;
        }

        let mut kind = SectionType::Textual;
        let mut start = *index;

        if matches!(c, b'-' | b' ') {
            *index += 1;
            if *index < len && !bytes[*index].is_ascii_digit() {
                kind = SectionType::PreRelease;
            }
        } else if c.is_ascii_digit() {
            kind = SectionType::Numeric;
        }

        while *index < len {
            let r = bytes[*index];
            if r.is_ascii_digit() != (kind == SectionType::Numeric)
                || (matches!(r, b'-' | b' ') && kind != SectionType::PreRelease)
                || r == b'+'
            {
                break;
            }
            *index += 1;
        }

        let mut length = *index - start;
        if kind == SectionType::Numeric {
            while length > 0 && bytes[start] == b'0' {
                start += 1;
                length -= 1;
            }
        }

        if length > 0 || kind == SectionType::Numeric {
            return Some(Section {
                kind,
                value: &span[start..start + length],
            });
        }
    }

    None
}

fn compare_section(a: Section<'_>, b: Section<'_>) -> Ordering {
    if a.kind == SectionType::Numeric && b.kind == SectionType::Numeric {
        return compare_numeric_segments(a.value, b.value);
    }

    if a.kind == SectionType::Null && b.kind == SectionType::Null {
        return Ordering::Equal;
    }

    // 正式版（Null）優先於 PreRelease 版
    if a.kind == SectionType::Null {
        return if b.kind == SectionType::PreRelease {
            Ordering::Greater
        } else {
            Ordering::Less
        };
    }
    if b.kind == SectionType::Null {
        return if a.kind == SectionType::PreRelease {
            Ordering::Less
        } else {
            Ordering::Greater
        };
    }

    compare_ascii_ignore_case(a.value, b.value)
}

fn compare_ascii_ignore_case(a: &str, b: &str) -> Ordering {
    let mut ia = a.bytes().map(|c| c.to_ascii_lowercase());
    let mut ib = b.bytes().map(|c| c.to_ascii_lowercase());
    loop {
        match (ia.next(), ib.next()) {
            (Some(ca), Some(cb)) => match ca.cmp(&cb) {
                Ordering::Equal => continue,
                ord => return ord,
            },
            (None, None) => return Ordering::Equal,
            (Some(_), None) => return Ordering::Greater,
            (None, Some(_)) => return Ordering::Less,
        }
    }
}
