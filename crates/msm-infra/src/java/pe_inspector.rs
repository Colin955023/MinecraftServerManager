use std::fs::File;
use std::io::Read;
use std::path::Path;

pub const IMAGE_FILE_MACHINE_IA64: u16 = 0x0200;
pub const IMAGE_FILE_MACHINE_AMD64: u16 = 0x8664;
pub const IMAGE_FILE_MACHINE_ARM64: u16 = 0xAA64;

pub struct PortableExecutableInspector;

impl PortableExecutableInspector {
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

    pub fn try_read_machine(path: &Path) -> Option<u16> {
        let mut file = File::open(path).ok()?;
        let mut buf = [0u8; 4096];
        let n = file.read(&mut buf).ok()?;
        Self::read_machine_from_bytes(&buf[..n])
    }

    pub const fn is_64_bit(machine: u16) -> bool {
        matches!(
            machine,
            IMAGE_FILE_MACHINE_AMD64 | IMAGE_FILE_MACHINE_ARM64 | IMAGE_FILE_MACHINE_IA64
        )
    }
}
