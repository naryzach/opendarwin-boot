use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

const MH_MAGIC_64: u32 = 0xFEED_FACF;
const FAT_MAGIC: u32 = 0xCAFE_BABE;
const FAT_CIGAM: u32 = 0xBEBA_FECA;
const MH_FILESET: u32 = 0x0C;
const LC_FILESET_ENTRY: u32 = 0x8000_0035;
const LC_CODE_SIGNATURE: u32 = 0x1D;
const LC_BUILD_VERSION: u32 = 0x32;
const LC_DYLD_CHAINED_FIXUPS: u32 = 0x8000_0034;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FilesetEntryInfo {
    pub entry_id: String,
    pub vm_addr: String,
    pub file_offset: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MachOInspectResult {
    pub file_type: String,
    pub cpu_type: String,
    pub ncmds: u32,
    pub has_code_signature: bool,
    pub has_chained_fixups: bool,
    pub has_build_version: bool,
    pub fileset_entries: Vec<FilesetEntryInfo>,
}

fn read_u32_le(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

fn read_u64_le(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(b[off..off + 8].try_into().unwrap())
}

pub fn inspect_macho_bytes(data: &[u8]) -> Result<MachOInspectResult> {
    if data.len() < 32 {
        bail!("File too small to be a Mach-O binary");
    }
    let magic = read_u32_le(data, 0);
    let offset = if magic == FAT_MAGIC || magic == FAT_CIGAM {
        let nfat = u32::from_be_bytes(data[4..8].try_into()?) as usize;
        if data.len() < 8 + nfat * 20 || nfat == 0 {
            bail!("Invalid Universal FAT header");
        }
        u32::from_be_bytes(data[16..20].try_into()?) as usize
    } else {
        0
    };

    if offset + 32 > data.len() {
        bail!("Mach-O slice offset out of range");
    }
    let m = read_u32_le(data, offset);
    if m != MH_MAGIC_64 {
        bail!("Expected 64-bit Mach-O (0xFEEDFACF), found 0x{:08x}", m);
    }

    let cputype = read_u32_le(data, offset + 4);
    let filetype = read_u32_le(data, offset + 12);
    let ncmds = read_u32_le(data, offset + 16);

    let cpu_str = match cputype {
        0x0100_0007 => "x86_64",
        0x0100_000C => "arm64",
        _ => "other",
    };
    let ftype_str = match filetype {
        0x02 => "MH_EXECUTE",
        0x06 => "MH_DYLIB",
        0x08 => "MH_BUNDLE",
        0x0B => "MH_KEXT_BUNDLE",
        MH_FILESET => "MH_FILESET (KernelCollection)",
        _ => "MH_OTHER",
    };

    let mut pos = offset + 32;
    let mut has_cs = false;
    let mut has_chained = false;
    let mut has_bv = false;
    let mut fileset = Vec::new();

    for _ in 0..ncmds {
        if pos + 8 > data.len() {
            break;
        }
        let cmd = read_u32_le(data, pos);
        let cmdsize = read_u32_le(data, pos + 4) as usize;
        if cmdsize < 8 || pos + cmdsize > data.len() {
            break;
        }
        match cmd {
            LC_CODE_SIGNATURE => has_cs = true,
            LC_DYLD_CHAINED_FIXUPS => has_chained = true,
            LC_BUILD_VERSION => has_bv = true,
            LC_FILESET_ENTRY if cmdsize >= 32 => {
                let vmaddr = read_u64_le(data, pos + 8);
                let fileoff = read_u64_le(data, pos + 16);
                let str_off = read_u32_le(data, pos + 24) as usize;
                let entry_id = if str_off < cmdsize {
                    let s_slice = &data[pos + str_off..pos + cmdsize];
                    let end = s_slice.iter().position(|&b| b == 0).unwrap_or(s_slice.len());
                    String::from_utf8_lossy(&s_slice[..end]).to_string()
                } else {
                    String::new()
                };
                fileset.push(FilesetEntryInfo {
                    entry_id,
                    vm_addr: format!("0x{:016x}", vmaddr),
                    file_offset: fileoff,
                });
            }
            _ => {}
        }
        pos += cmdsize;
    }

    Ok(MachOInspectResult {
        file_type: ftype_str.to_string(),
        cpu_type: cpu_str.to_string(),
        ncmds,
        has_code_signature: has_cs,
        has_chained_fixups: has_chained,
        has_build_version: has_bv,
        fileset_entries: fileset,
    })
}

pub fn inspect_macho_file(path: &Path) -> Result<MachOInspectResult> {
    let bytes = std::fs::read(path)?;
    inspect_macho_bytes(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_inspect_fileset_kernel_collection() {
        let mut buf = vec![0u8; 128];
        buf[0..4].copy_from_slice(&MH_MAGIC_64.to_le_bytes());
        buf[4..8].copy_from_slice(&0x0100_0007u32.to_le_bytes()); // x86_64
        buf[12..16].copy_from_slice(&MH_FILESET.to_le_bytes());
        buf[16..20].copy_from_slice(&1u32.to_le_bytes()); // 1 cmd
        buf[20..24].copy_from_slice(&64u32.to_le_bytes());

        // LC_FILESET_ENTRY at offset 32 (size 64)
        buf[32..36].copy_from_slice(&LC_FILESET_ENTRY.to_le_bytes());
        buf[36..40].copy_from_slice(&64u32.to_le_bytes());
        buf[40..48].copy_from_slice(&0xffff_ff80_0010_0000u64.to_le_bytes());
        buf[48..56].copy_from_slice(&0x4000u64.to_le_bytes());
        buf[56..60].copy_from_slice(&32u32.to_le_bytes());
        let id = b"org.opendarwinboot.NVDATuring\0";
        buf[64..64 + id.len()].copy_from_slice(id);

        let res = inspect_macho_bytes(&buf).unwrap();
        assert_eq!(res.cpu_type, "x86_64");
        assert_eq!(res.fileset_entries.len(), 1);
        assert_eq!(res.fileset_entries[0].entry_id, "org.opendarwinboot.NVDATuring");
    }
}
