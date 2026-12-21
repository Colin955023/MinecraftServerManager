//! 純 Rust PE 標頭位元數檢查器（無需載入整份執行檔映像）。

use std::fs::File;
use std::io::Read;
use std::path::Path;

/// PE COFF Machine 常數。
pub const IMAGE_FILE_MACHINE_I386: u16 = 0x014C;
pub const IMAGE_FILE_MACHINE_IA64: u16 = 0x0200;
pub const IMAGE_FILE_MACHINE_AMD64: u16 = 0x8664;
pub const IMAGE_FILE_MACHINE_ARM64: u16 = 0xAA64;

/// 讀取 PE 標頭的目標機器類型。
pub struct PortableExecutableInspector;

impl PortableExecutableInspector {
    /// 從位元組切片解析 PE 機器類型；非合法 PE（缺少 MZ 或 PE\0\0 簽章）回傳 None。
    pub fn read_machine_from_bytes(bytes: &[u8]) -> Option<u16> {
        if bytes.len() < 0x40 || &bytes[0..2] != b"MZ" {
            return None;
        }
        let pe_offset =
            u32::from_le_bytes([bytes[0x3C], bytes[0x3D], bytes[0x3E], bytes[0x3F]]) as usize;
        if pe_offset.checked_add(6)? > bytes.len() {
            return None;
        }
        if &bytes[pe_offset..pe_offset + 4] != b"PE\0\0" {
            return None;
        }
        let machine = u16::from_le_bytes([bytes[pe_offset + 4], bytes[pe_offset + 5]]);
        Some(machine)
    }

    /// 讀取檔案前段標頭並回傳目標機器類型。
    pub fn try_read_machine(path: &Path) -> Option<u16> {
        let mut file = File::open(path).ok()?;
        let mut buf = [0u8; 4096];
        let n = file.read(&mut buf).ok()?;
        Self::read_machine_from_bytes(&buf[..n])
    }

    /// 判斷 Machine 欄位是否屬於 64 位元架構。
    pub const fn is_64_bit(machine: u16) -> bool {
        matches!(
            machine,
            IMAGE_FILE_MACHINE_AMD64 | IMAGE_FILE_MACHINE_ARM64 | IMAGE_FILE_MACHINE_IA64
        )
    }
}
