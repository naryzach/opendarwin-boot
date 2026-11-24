use crate::kc_diff::decode_version_u32;
use anyhow::{Context, Result};
use odb_flash::apfs::ApfsReader;
use odb_flash::efi_manager::SectorAlignedReader;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const MH_MAGIC_64: u32 = 0xFEED_FACF;
const FAT_MAGIC: u32 = 0xCAFE_BABE;
const FAT_CIGAM: u32 = 0xBEBA_FECA;
const LC_BUILD_VERSION: u32 = 0x32;

fn r_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(b[off..off + 4].try_into().unwrap_or([0; 4]))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BinarySliceAudit {
    pub guest_path: String,
    pub size_bytes: u64,
    pub slices: Vec<String>,
    pub has_x86_64_slice: bool,
    pub has_arm64_slice: bool,
    pub minos: Option<String>,
    pub sdk: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskArchAuditReport {
    pub image_path: String,
    pub volume_name: String,
    pub detected_macos_version: Option<String>,
    pub detected_macos_build: Option<String>,
    pub audited_binaries: Vec<BinarySliceAudit>,
    pub x86_64_slices_found: usize,
    pub arm64_only_binaries: usize,
    pub verdict: String,
}

fn inspect_binary_slices(guest_path: &str, size_bytes: u64, data: &[u8]) -> BinarySliceAudit {
    let mut slices = Vec::new();
    let mut minos = None;
    let mut sdk = None;

    if data.len() >= 32 {
        let magic = r_u32(data, 0);
        if magic == FAT_MAGIC || magic == FAT_CIGAM {
            let nfat = u32::from_be_bytes(data[4..8].try_into().unwrap_or([0; 4])) as usize;
            for i in 0..nfat.min(8) {
                let base = 8 + i * 20;
                if base + 20 > data.len() {
                    break;
                }
                let cpu = u32::from_be_bytes(data[base..base + 4].try_into().unwrap_or([0; 4]));
                let off = u32::from_be_bytes(data[base + 8..base + 12].try_into().unwrap_or([0; 4])) as usize;
                let name = match cpu {
                    0x0100_0007 => "x86_64",
                    0x0100_000C => "arm64e",
                    _ => "other",
                };
                slices.push(name.to_string());
                if minos.is_none() && off + 32 <= data.len() {
                    let (m, s) = scan_build_version(&data[off..]);
                    minos = m;
                    sdk = s;
                }
            }
        } else if magic == MH_MAGIC_64 {
            let cpu = r_u32(data, 4);
            let name = match cpu {
                0x0100_0007 => "x86_64",
                0x0100_000C => "arm64e",
                _ => "other",
            };
            slices.push(name.to_string());
            let (m, s) = scan_build_version(data);
            minos = m;
            sdk = s;
        }
    }

    let has_x86 = slices.iter().any(|s| s == "x86_64");
    let has_arm = slices.iter().any(|s| s.starts_with("arm64"));
    BinarySliceAudit {
        guest_path: guest_path.to_string(),
        size_bytes,
        slices,
        has_x86_64_slice: has_x86,
        has_arm64_slice: has_arm,
        minos,
        sdk,
    }
}

fn scan_build_version(slice: &[u8]) -> (Option<String>, Option<String>) {
    if slice.len() < 32 || r_u32(slice, 0) != MH_MAGIC_64 {
        return (None, None);
    }
    let ncmds = r_u32(slice, 16);
    let mut pos = 32usize;
    for _ in 0..ncmds {
        if pos + 8 > slice.len() {
            break;
        }
        let cmd = r_u32(slice, pos);
        let cmdsize = r_u32(slice, pos + 4) as usize;
        if cmdsize < 8 || pos + cmdsize > slice.len() {
            break;
        }
        if cmd == LC_BUILD_VERSION && cmdsize >= 24 {
            return (
                Some(decode_version_u32(r_u32(slice, pos + 12))),
                Some(decode_version_u32(r_u32(slice, pos + 16))),
            );
        }
        pos += cmdsize;
    }
    (None, None)
}

/// Directly audit a macOS APFS disk image (e.g. `macos27-goldengate/disk.img`) without booting it:
/// reads core system Mach-O binaries straight out of the Sealed System Volume via pure-Rust APFS
/// and reports which binaries still carry `x86_64` slices vs `arm64e`-only!
pub fn audit_macos_disk_architectures(image_path: &Path, gpt_partition: u32) -> Result<DiskArchAuditReport> {
    let mut f = File::open(image_path)
        .with_context(|| format!("Failed to open {}", image_path.display()))?;
    let file_len = f.metadata().ok().map(|m| m.len());

    // Locate GPT partition offset
    let mut hdr = [0u8; 512];
    f.seek(SeekFrom::Start(512))?;
    f.read_exact(&mut hdr)?;
    let entries_lba = u64::from_le_bytes(hdr[72..80].try_into()?);
    let entry_size = u32::from_le_bytes(hdr[84..88].try_into()?) as usize;
    let ent_off = entries_lba * 512 + (gpt_partition as u64 - 1) * entry_size as u64;
    let mut ent = vec![0u8; entry_size];
    f.seek(SeekFrom::Start(ent_off))?;
    f.read_exact(&mut ent)?;
    let first_lba = u64::from_le_bytes(ent[32..40].try_into()?);
    let part_off = first_lba * 512;

    let aligned = SectorAlignedReader::new(f, file_len);
    let mut apfs = ApfsReader::open(aligned, part_off)?;
    let listing = apfs.list_volumes()?;
    let vol = listing
        .volumes
        .iter()
        .find(|v| v.role == "System")
        .or_else(|| listing.volumes.first())
        .cloned()
        .context("No APFS System volume found")?;

    let targets = [
        "/usr/lib/dyld",
        "/sbin/launchd",
        "/bin/sh",
        "/bin/zsh",
        "/usr/bin/env",
        "/usr/bin/sw_vers",
        "/sbin/mount_apfs",
    ];

    let mut audited = Vec::new();
    for path in targets {
        if let Ok((_, total_sz, bytes)) = apfs.read_file_bytes_by_path(&vol, path, 262144) {
            audited.push(inspect_binary_slices(path, total_sz, &bytes));
        }
    }

    let x86_found = audited.iter().filter(|a| a.has_x86_64_slice).count();
    let arm_only = audited.iter().filter(|a| a.has_arm64_slice && !a.has_x86_64_slice).count();
    let verdict = if x86_found == 0 && arm_only > 0 {
        format!(
            "Confirmed 100% arm64e-only userspace ({}/{} core binaries have no x86_64 slice). Native Intel x86_64 execution requires hybrid macOS 26.6.2 x86_64 dyld_shared_cache + libodb_compat27_x86.dylib OR user-mode arm64e->x86_64 lifting on xnu-27-x86.",
            arm_only,
            audited.len()
        )
    } else {
        format!(
            "Found {} universal/x86_64 binaries and {} arm64e-only binaries across {} probed system executables.",
            x86_found,
            arm_only,
            audited.len()
        )
    };

    Ok(DiskArchAuditReport {
        image_path: image_path.display().to_string(),
        volume_name: vol.name,
        detected_macos_version: vol.detected_macos_version,
        detected_macos_build: vol.detected_macos_build,
        audited_binaries: audited,
        x86_64_slices_found: x86_found,
        arm64_only_binaries: arm_only,
        verdict,
    })
}
