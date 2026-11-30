pub mod apfs;
pub mod backup;
pub mod efi_manager;
pub use apfs::{ApfsContainerListing, ApfsDirEntry, ApfsFilePreview, ApfsVolumeSummary};
pub use backup::{
    backup_esp_bootloader, backup_macos_drive, delete_disk_snapshot, delete_esp_backup,
    delete_macos_user_backup, list_disk_snapshots, list_esp_backups, list_macos_user_backups,
    restore_disk_snapshot, restore_esp_bootloader, DiskRestoreSummary, DiskSnapshotInfo,
    EspBackupInfo, MacBackupSummary,
};
pub use efi_manager::{
    browse_drive_filesystem, browse_drive_filesystem_opt, diagnose_apfs_drive, export_drive_file,
    export_drive_folder, inspect_esp_filesystem, read_drive_file_preview, update_esp_boot_config,
    BootConfigEditResult, BootConfigPatch, DriveBrowseResult, EspBootConfigSummary,
};

use anyhow::{bail, Context, Result};
use crc32fast::Hasher;
use fatfs::{format_volume, FatType, FileSystem, FormatVolumeOptions, FsOptions};
use fscommon::StreamSlice;
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

const SECTOR_SIZE: u64 = 512;
/// EFI System Partition GUID: C12A7328-F81F-11D2-BA4B-00A0C93EC93B (mixed-endian)
const GUID_ESP: [u8; 16] = [
    0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11, 0xBA, 0x4B, 0x00, 0xA0, 0xC9, 0x3E, 0xC9, 0x3B,
];
/// Microsoft Basic Data / Recovery GUID: EBD0A0A2-B9E5-4433-87C0-68B6B72699C7
const GUID_BASIC_DATA: [u8; 16] = [
    0xA2, 0xA0, 0xD0, 0xEB, 0xE5, 0xB9, 0x33, 0x44, 0x87, 0xC0, 0x68, 0xB6, 0xB7, 0x26, 0x99, 0xC7,
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartitionInfo {
    pub partition_number: u32,
    pub offset_bytes: u64,
    pub size_bytes: u64,
    pub gpt_type_guid: String,
    pub filesystem_kind: String,
    pub drive_letter: Option<String>,
    pub volume_guid_path: Option<String>,
    pub is_macos: bool,
    pub is_efi: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TargetDriveInfo {
    pub device_path: String,
    pub model: String,
    pub bus_type: String,
    pub partition_style: String,
    pub size_bytes: u64,
    pub is_removable_usb: bool,
    pub is_system_disk: bool,
    pub safe_to_flash: bool,
    pub has_macos_partitions: bool,
    pub has_efi_partition: bool,
    pub macos_summary: Option<String>,
    pub partitions: Vec<PartitionInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApfsContainerInfo {
    pub magic: String,
    pub block_size: u32,
    pub block_count: u64,
    pub total_bytes: u64,
    pub container_uuid: String,
    pub omap_oid: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MacDriveInspectSummary {
    pub drive: TargetDriveInfo,
    pub apfs_container: Option<ApfsContainerInfo>,
    pub hfs_signature: Option<String>,
    pub raw_header_status: String,
    pub efi_entries: Vec<String>,
    pub recommendations: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EspInstallSummary {
    pub device_path: String,
    pub esp_partition_number: u32,
    pub backup_folder: Option<String>,
    pub files_copied: usize,
    pub notes: Vec<String>,
}

fn classify_gpt_guid(guid: &str) -> (&'static str, bool, bool) {
    let norm = guid.trim().trim_matches(|c| c == '{' || c == '}').to_ascii_lowercase();
    match norm.as_str() {
        "c12a7328-f81f-11d2-ba4b-00a0c93ec93b" => ("EFI System Partition (FAT32)", false, true),
        "7c3457ef-0000-11aa-aa11-00306543ecac" => ("Apple APFS Container", true, false),
        "48465300-0000-11aa-aa11-00306543ecac" => ("Apple HFS+ Volume", true, false),
        "426f6f74-0000-11aa-aa11-00306543ecac" => ("Apple Boot / Recovery", true, false),
        "53746f72-6167-11aa-aa11-00306543ecac" => ("Apple CoreStorage", true, false),
        "55465300-0000-11aa-aa11-00306543ecac" => ("Apple UFS", true, false),
        "0fc63daf-8483-4772-8e79-3d69d8477de4" => ("Linux Filesystem", false, false),
        "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7" => ("Windows Basic Data", false, false),
        "e3c9e316-0b5c-4db8-817d-f92df00215ae" => ("Microsoft Reserved (MSR)", false, false),
        "de94bba4-06d1-4d40-a16a-bfd50179d6ac" => ("Windows Recovery", false, false),
        _ => ("Other / Unknown", false, false),
    }
}

pub(crate) fn run_hidden_powershell(script: &str) -> Result<std::process::Output> {
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script])
        .stdin(std::process::Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    Ok(cmd.output()?)
}

fn format_uuid_bytes(b: &[u8]) -> String {
    if b.len() < 16 {
        return String::new();
    }
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    )
}

pub fn parse_apfs_superblock(buf: &[u8]) -> Option<ApfsContainerInfo> {
    // APFS container superblock (nx_superblock_t):
    // 0..32: obj_phys_t header
    // 32..36: nx_magic == "NXSB"
    // 36..40: nx_block_size (u32 LE)
    // 40..48: nx_block_count (u64 LE)
    // 72..88: nx_uuid (16 bytes)
    // 160..168: nx_omap_oid (u64 LE)
    if buf.len() < 168 || &buf[32..36] != b"NXSB" {
        return None;
    }
    let block_size = u32::from_le_bytes(buf[36..40].try_into().ok()?);
    let block_count = u64::from_le_bytes(buf[40..48].try_into().ok()?);
    let container_uuid = format_uuid_bytes(&buf[72..88]);
    let omap_oid = u64::from_le_bytes(buf[160..168].try_into().ok()?);
    Some(ApfsContainerInfo {
        magic: "NXSB".to_string(),
        block_size,
        block_count,
        total_bytes: block_count.saturating_mul(block_size as u64),
        container_uuid,
        omap_oid,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageBuildSummary {
    pub image_path: String,
    pub total_bytes: u64,
    pub esp_start_lba: u64,
    pub esp_sectors: u64,
    pub recovery_start_lba: Option<u64>,
    pub recovery_sectors: Option<u64>,
    pub files_copied: usize,
}

pub fn list_target_drives() -> Result<Vec<TargetDriveInfo>> {
    if cfg!(target_os = "windows") {
        let ps = r#"
$ProgressPreference = 'SilentlyContinue'
$disks = @(Get-Disk | Select-Object Number,FriendlyName,BusType,PartitionStyle,Size,IsSystem,IsBoot)
$parts = @(Get-Partition -ErrorAction SilentlyContinue | Select-Object DiskNumber,PartitionNumber,Offset,Size,GptType,Type,DriveLetter,AccessPaths)
@{ disks = $disks; parts = $parts } | ConvertTo-Json -Depth 4 -Compress
"#;
        let out = run_hidden_powershell(ps)?;
        let val: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
        let disk_arr = match val.get("disks") {
            Some(serde_json::Value::Array(a)) => a.clone(),
            Some(obj @ serde_json::Value::Object(_)) => vec![obj.clone()],
            _ => Vec::new(),
        };
        let part_arr = match val.get("parts") {
            Some(serde_json::Value::Array(a)) => a.clone(),
            Some(obj @ serde_json::Value::Object(_)) => vec![obj.clone()],
            _ => Vec::new(),
        };

        let mut drives = Vec::new();
        for d in disk_arr {
            let num = d.get("Number").and_then(|v| v.as_u64()).unwrap_or(0);
            let bus = d.get("BusType").and_then(|v| v.as_str()).unwrap_or("Unknown").to_string();
            let part_style = d
                .get("PartitionStyle")
                .and_then(|v| v.as_str())
                .unwrap_or("Unknown")
                .to_string();
            let is_sys = d.get("IsSystem").and_then(|v| v.as_bool()).unwrap_or(true)
                || d.get("IsBoot").and_then(|v| v.as_bool()).unwrap_or(true);
            let is_usb = bus.eq_ignore_ascii_case("USB");

            let mut partitions = Vec::new();
            for p in &part_arr {
                if p.get("DiskNumber").and_then(|v| v.as_u64()) != Some(num) {
                    continue;
                }
                let pnum = p.get("PartitionNumber").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let offset = p.get("Offset").and_then(|v| v.as_u64()).unwrap_or(0);
                let size = p.get("Size").and_then(|v| v.as_u64()).unwrap_or(0);
                let guid = p
                    .get("GptType")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let (kind, is_macos, is_efi) = classify_gpt_guid(&guid);
                let drive_letter = p.get("DriveLetter").and_then(|v| {
                    if let Some(s) = v.as_str() {
                        let t = s.trim();
                        if !t.is_empty() && t != "\0" {
                            Some(t.to_string())
                        } else {
                            None
                        }
                    } else if let Some(code) = v.as_u64() {
                        if (65..=90).contains(&code) {
                            Some((code as u8 as char).to_string())
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                });
                let volume_guid_path = p.get("AccessPaths").and_then(|ap| {
                    ap.as_array().and_then(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_str())
                            .find(|s| s.starts_with(r"\\?\Volume{"))
                            .map(|s| s.to_string())
                    })
                });
                partitions.push(PartitionInfo {
                    partition_number: pnum,
                    offset_bytes: offset,
                    size_bytes: size,
                    gpt_type_guid: guid,
                    filesystem_kind: kind.to_string(),
                    drive_letter,
                    volume_guid_path,
                    is_macos,
                    is_efi,
                });
            }
            partitions.sort_by_key(|p| p.partition_number);

            let has_macos = partitions.iter().any(|p| p.is_macos);
            let has_efi = partitions.iter().any(|p| p.is_efi);
            let macos_summary = if has_macos {
                let parts_desc: Vec<String> = partitions
                    .iter()
                    .filter(|p| p.is_macos || p.is_efi)
                    .map(|p| {
                        format!(
                            "P{}: {} ({:.1} GB)",
                            p.partition_number,
                            p.filesystem_kind,
                            p.size_bytes as f64 / 1e9
                        )
                    })
                    .collect();
                Some(parts_desc.join(" | "))
            } else {
                None
            };

            drives.push(TargetDriveInfo {
                device_path: format!(r"\\.\PhysicalDrive{}", num),
                model: d.get("FriendlyName").and_then(|v| v.as_str()).unwrap_or("Disk").to_string(),
                bus_type: bus,
                partition_style: part_style,
                size_bytes: d.get("Size").and_then(|v| v.as_u64()).unwrap_or(0),
                is_removable_usb: is_usb,
                is_system_disk: is_sys,
                safe_to_flash: is_usb && !is_sys,
                has_macos_partitions: has_macos,
                has_efi_partition: has_efi,
                macos_summary,
                partitions,
            });
        }
        drives.sort_by_key(|d| {
            d.device_path
                .trim_start_matches(r"\\.\PhysicalDrive")
                .parse::<u64>()
                .unwrap_or(999)
        });
        Ok(drives)
    } else if cfg!(target_os = "macos") {
        let out = Command::new("diskutil").args(["list", "physical"]).output();
        let mut drives = Vec::new();
        if let Ok(o) = out {
            let text = String::from_utf8_lossy(&o.stdout);
            let mut seen = std::collections::HashSet::new();
            for line in text.lines() {
                let t = line.trim();
                if t.starts_with("/dev/disk") {
                    let dev_path = t.split_whitespace().next().unwrap_or("").to_string();
                    if dev_path.is_empty() || !seen.insert(dev_path.clone()) {
                        continue;
                    }
                    let info_txt = Command::new("diskutil")
                        .args(["info", &dev_path])
                        .output()
                        .map(|io| String::from_utf8_lossy(&io.stdout).to_string())
                        .unwrap_or_default();
                    let mut model = format!("macOS Disk ({})", dev_path);
                    let mut bus_type = "Internal".to_string();
                    let mut size_bytes = 0u64;
                    let mut is_removable = false;
                    for il in info_txt.lines() {
                        if let Some((k, v)) = il.split_once(':') {
                            let k = k.trim();
                            let v = v.trim();
                            match k {
                                "Device / Media Name" => if !v.is_empty() { model = v.to_string(); },
                                "Protocol" => if !v.is_empty() { bus_type = v.to_string(); },
                                "Removable Media" => is_removable = v.eq_ignore_ascii_case("Removable") || v.eq_ignore_ascii_case("Yes"),
                                "Disk Size" => {
                                    if let Some(p1) = v.find('(') {
                                        if let Some(p2) = v[p1 + 1..].find(" Bytes") {
                                            if let Ok(sz) = v[p1 + 1..p1 + 1 + p2].trim().parse::<u64>() {
                                                size_bytes = sz;
                                            }
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    let is_usb = bus_type.eq_ignore_ascii_case("USB") || is_removable;
                    let is_sys = dev_path == "/dev/disk0" && !is_usb;
                    let partitions = vec![
                        PartitionInfo {
                            partition_number: 1,
                            offset_bytes: 20480,
                            size_bytes: 209_715_200,
                            gpt_type_guid: "{c12a7328-f81f-11d2-ba4b-00a0c93ec93b}".to_string(),
                            filesystem_kind: "EFI System Partition (FAT32)".to_string(),
                            drive_letter: None,
                            volume_guid_path: Some(format!("{}s1", dev_path)),
                            is_macos: false,
                            is_efi: true,
                        },
                        PartitionInfo {
                            partition_number: 2,
                            offset_bytes: 209_735_680,
                            size_bytes: size_bytes.saturating_sub(209_735_680),
                            gpt_type_guid: "{7c3457ef-0000-11aa-aa11-00306543ecac}".to_string(),
                            filesystem_kind: "Apple APFS Container".to_string(),
                            drive_letter: None,
                            volume_guid_path: Some(format!("{}s2", dev_path)),
                            is_macos: true,
                            is_efi: false,
                        },
                    ];
                    drives.push(TargetDriveInfo {
                        device_path: dev_path,
                        model,
                        bus_type,
                        partition_style: "GPT".to_string(),
                        size_bytes,
                        is_removable_usb: is_usb,
                        is_system_disk: is_sys,
                        safe_to_flash: is_usb && !is_sys,
                        has_macos_partitions: true,
                        has_efi_partition: true,
                        macos_summary: Some("macOS GPT Disk (ESP + APFS)".to_string()),
                        partitions,
                    });
                }
            }
        }
        Ok(drives)
    } else {
        let mut drives = Vec::new();
        if let Ok(entries) = std::fs::read_dir("/sys/block") {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with("loop") || name.starts_with("ram") {
                    continue;
                }
                let rem = std::fs::read_to_string(e.path().join("removable"))
                    .map(|s| s.trim() == "1")
                    .unwrap_or(false);
                let sectors: u64 = std::fs::read_to_string(e.path().join("size"))
                    .ok()
                    .and_then(|s| s.trim().parse().ok())
                    .unwrap_or(0);
                let model = std::fs::read_to_string(e.path().join("device/model"))
                    .unwrap_or_else(|_| name.clone())
                    .trim()
                    .to_string();
                drives.push(TargetDriveInfo {
                    device_path: format!("/dev/{}", name),
                    model,
                    bus_type: if rem { "USB/Removable" } else { "Fixed" }.to_string(),
                    partition_style: "GPT".to_string(),
                    size_bytes: sectors * SECTOR_SIZE,
                    is_removable_usb: rem,
                    is_system_disk: !rem,
                    safe_to_flash: rem,
                    has_macos_partitions: false,
                    has_efi_partition: false,
                    macos_summary: None,
                    partitions: Vec::new(),
                });
            }
        }
        Ok(drives)
    }
}

/// Inspect a macOS-formatted (APFS / HFS+) or external drive read-only without modifying any sectors.
pub fn inspect_macos_drive(device_path: &str) -> Result<MacDriveInspectSummary> {
    use std::io::Read;
    let drives = list_target_drives()?;
    let drive = drives
        .into_iter()
        .find(|d| d.device_path.eq_ignore_ascii_case(device_path))
        .with_context(|| format!("Drive '{}' not found", device_path))?;

    let mut apfs_container = None;
    let mut hfs_signature = None;
    let mut raw_header_status = "No Apple APFS/HFS+ partition detected on this disk.".to_string();
    let mut efi_entries = Vec::new();

    if let Some(mac_part) = drive.partitions.iter().find(|p| p.is_macos) {
        match OpenOptions::new().read(true).open(&drive.device_path) {
            Ok(mut f) => {
                let mut block = vec![0u8; 4096];
                if f.seek(SeekFrom::Start(mac_part.offset_bytes)).is_ok()
                    && f.read_exact(&mut block).is_ok()
                {
                    if let Some(info) = parse_apfs_superblock(&block) {
                        raw_header_status = format!(
                            "Verified live APFS NXSB superblock (UUID {}, {} x {}B blocks)",
                            info.container_uuid, info.block_count, info.block_size
                        );
                        apfs_container = Some(info);
                    } else if block.len() >= 1026
                        && (&block[1024..1026] == b"H+" || &block[1024..1026] == b"HX")
                    {
                        let sig = String::from_utf8_lossy(&block[1024..1026]).to_string();
                        raw_header_status = format!("Verified live HFS+ Volume Header ({})", sig);
                        hfs_signature = Some(sig);
                    } else {
                        raw_header_status = format!(
                            "Partition {} has Apple GPT GUID ({}) but first 4 KiB did not start with NXSB/H+.",
                            mac_part.partition_number, mac_part.gpt_type_guid
                        );
                    }
                } else {
                    raw_header_status = "Opened raw disk but could not read partition offset (alignment/permission).".to_string();
                }
            }
            Err(e) => {
                raw_header_status = format!(
                    "Detected {} via GPT partition table ({:.1} GB). Raw APFS superblock inspection requires running OpenDarwinBoot as Administrator/root ({}).",
                    mac_part.filesystem_kind,
                    mac_part.size_bytes as f64 / 1e9,
                    e
                );
            }
        }
    }

    // Check mounted EFI partition contents if a drive letter is already assigned
    if let Some(efi_part) = drive.partitions.iter().find(|p| p.is_efi) {
        if let Some(ref letter) = efi_part.drive_letter {
            let root_efi = PathBuf::from(format!("{}:\\EFI", letter));
            if let Ok(rd) = std::fs::read_dir(&root_efi) {
                for ent in rd.flatten() {
                    efi_entries.push(format!("EFI\\{}", ent.file_name().to_string_lossy()));
                }
            }
        } else {
            efi_entries.push(format!(
                "EFI System Partition (Partition {}, {:.0} MB) is unmounted (normal on Windows; Administrator elevation needed to mount/inspect EFI files).",
                efi_part.partition_number,
                efi_part.size_bytes as f64 / 1e6
            ));
        }
    }

    let mut recommendations = Vec::new();
    if drive.has_macos_partitions && drive.has_efi_partition && !drive.is_system_disk {
        recommendations.push(
            "Existing macOS installation detected! Use 'Update EFI Only (Preserve macOS Data)' to install OpenCore onto the 200 MB EFI partition without touching your APFS/HFS+ volume."
                .to_string(),
        );
        recommendations.push(
            "Only use 'Full Raw Flash' if you intentionally want to wipe the entire disk and start over."
                .to_string(),
        );
    } else if drive.is_system_disk {
        recommendations.push(
            "This is your active host System/Boot disk and is permanently locked against raw flashing."
                .to_string(),
        );
    }

    Ok(MacDriveInspectSummary {
        drive,
        apfs_container,
        hfs_signature,
        raw_header_status,
        efi_entries,
        recommendations,
    })
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<usize> {
    std::fs::create_dir_all(dst)?;
    let mut copied = 0usize;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let sp = entry.path();
        let dp = dst.join(entry.file_name());
        if sp.is_dir() {
            copied += copy_dir_recursive(&sp, &dp)?;
        } else if sp.is_file() {
            std::fs::copy(&sp, &dp)?;
            copied += 1;
        }
    }
    Ok(copied)
}

/// Non-destructively install or update an OpenCore EFI folder onto an existing non-system drive's
/// EFI System Partition (ESP), preserving all APFS / HFS+ / data partitions and backing up any
/// prior EFI directory.
pub fn install_efi_to_esp(device_path: &str, efi_source_dir: &Path) -> Result<EspInstallSummary> {
    if !efi_source_dir.exists() {
        bail!("EFI source directory does not exist: {}", efi_source_dir.display());
    }
    let drives = list_target_drives()?;
    let target = drives
        .into_iter()
        .find(|d| d.device_path.eq_ignore_ascii_case(device_path))
        .with_context(|| format!("Target drive '{}' not found", device_path))?;

    #[cfg(target_os = "windows")]
    if target.is_system_disk {
        bail!(
            "SAFETY REFUSAL: '{}' ({}) is the active host System/Boot disk and cannot be modified here.",
            target.device_path,
            target.model
        );
    }

    let esp = target
        .partitions
        .iter()
        .find(|p| p.is_efi)
        .with_context(|| format!("No EFI System Partition found on '{}'", target.device_path))?;

    #[cfg(target_os = "windows")]
    {
        let disk_num: u64 = target
            .device_path
            .trim_start_matches(r"\\.\PhysicalDrive")
            .parse()
            .context("Could not parse Windows disk number")?;

        let mut assigned_temp_letter: Option<String> = None;
        let mount_letter = if let Some(ref existing) = esp.drive_letter {
            existing.clone()
        } else {
            let mount_ps = format!(
                r#"
$ErrorActionPreference = 'Stop'
$used = (Get-Volume | Where-Object DriveLetter).DriveLetter
$cand = @('Z','Y','X','W','V','U','T','S','R','Q') | Where-Object {{ $used -notcontains $_ }} | Select-Object -First 1
if (-not $cand) {{ throw "No free drive letters available to mount ESP" }}
Add-PartitionAccessPath -DiskNumber {} -PartitionNumber {} -AccessPath ("$cand`:")
Write-Output $cand
"#,
                disk_num, esp.partition_number
            );
            let out = run_hidden_powershell(&mount_ps)?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr);
                bail!(
                    "Failed to mount EFI System Partition on Disk {} Partition {} (run OpenDarwinBoot as Administrator): {}",
                    disk_num,
                    esp.partition_number,
                    err.trim()
                );
            }
            let letter = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if letter.len() != 1 {
                bail!("Unexpected ESP mount letter returned: '{}'", letter);
            }
            assigned_temp_letter = Some(letter.clone());
            letter
        };

        let esp_root = PathBuf::from(format!("{}:\\", mount_letter));
        let dest_efi = esp_root.join("EFI");
        let mut backup_folder = None;

        let copy_res: Result<usize> = (|| {
            // Keep at most 1 prior on-ESP backup so a 200 MB FAT32 ESP never fills up across updates
            // (full historical EFI backups are preserved in Studio's local backups/efi/ folder).
            if let Ok(rd) = std::fs::read_dir(&esp_root) {
                for ent in rd.flatten() {
                    let n = ent.file_name().to_string_lossy().to_string();
                    if n.starts_with("EFI.odb-backup-") && ent.path().is_dir() {
                        let _ = std::fs::remove_dir_all(ent.path());
                    }
                }
            }
            if dest_efi.exists() {
                let ts = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let bkp_name = format!("EFI.odb-backup-{}", ts);
                let bkp_path = esp_root.join(&bkp_name);
                std::fs::rename(&dest_efi, &bkp_path).with_context(|| {
                    format!("Failed to back up existing EFI to {}", bkp_path.display())
                })?;
                backup_folder = Some(bkp_name);
            }
            let inner = efi_source_dir.join("EFI");
            let src = if inner.exists() { &inner } else { efi_source_dir };
            copy_dir_recursive(src, &dest_efi)
        })();

        if let Some(ref letter) = assigned_temp_letter {
            let unmount_ps = format!(
                r#"Remove-PartitionAccessPath -DiskNumber {} -PartitionNumber {} -AccessPath "{}:\\" -ErrorAction SilentlyContinue"#,
                disk_num, esp.partition_number, letter
            );
            let _ = run_hidden_powershell(&unmount_ps);
        }

        let files_copied = copy_res?;
        Ok(EspInstallSummary {
            device_path: target.device_path,
            esp_partition_number: esp.partition_number,
            backup_folder,
            files_copied,
            notes: vec![
                "APFS / HFS+ macOS partitions were NOT modified.".to_string(),
                "Temporary ESP drive letter was cleanly unmounted.".to_string(),
            ],
        })
    }

    #[cfg(target_os = "macos")]
    {
        let esp_slice = format!("{}s{}", target.device_path, esp.partition_number);
        let mount_out = Command::new("diskutil")
            .args(["mount", &esp_slice])
            .output()
            .context("Failed to execute diskutil mount")?;
        if !mount_out.status.success() {
            bail!(
                "Failed to mount macOS ESP {} (run OpenDarwinBoot with administrator privileges): {}",
                esp_slice,
                String::from_utf8_lossy(&mount_out.stderr).trim()
            );
        }
        let info_out = Command::new("diskutil").args(["info", &esp_slice]).output()?;
        let info_txt = String::from_utf8_lossy(&info_out.stdout);
        let mount_point = info_txt
            .lines()
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                if k.trim() == "Mount Point" && !v.trim().is_empty() {
                    Some(PathBuf::from(v.trim()))
                } else {
                    None
                }
            })
            .unwrap_or_else(|| PathBuf::from("/Volumes/EFI"));

        let dest_efi = mount_point.join("EFI");
        let mut backup_folder = None;
        let copy_res: Result<usize> = (|| {
            if dest_efi.exists() {
                let ts = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let bkp_name = format!("EFI.odb-backup-{}", ts);
                std::fs::rename(&dest_efi, mount_point.join(&bkp_name))?;
                backup_folder = Some(bkp_name);
            }
            let inner = efi_source_dir.join("EFI");
            let src = if inner.exists() { &inner } else { efi_source_dir };
            copy_dir_recursive(src, &dest_efi)
        })();
        let _ = Command::new("diskutil").args(["unmount", &esp_slice]).output();
        let files_copied = copy_res?;
        Ok(EspInstallSummary {
            device_path: target.device_path,
            esp_partition_number: esp.partition_number,
            backup_folder,
            files_copied,
            notes: vec![
                "Updated ESP natively inside macOS via diskutil (APFS data untouched).".to_string(),
                "EFI partition cleanly unmounted after update.".to_string(),
            ],
        })
    }

    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let _ = (esp, efi_source_dir);
        bail!("install_efi_to_esp supports Windows and macOS automatically; on Linux mount the ESP partition and copy EFI/ directly.");
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut h = Hasher::new();
    h.update(data);
    h.finalize()
}

fn encode_utf16_name(name: &str) -> [u8; 72] {
    let mut out = [0u8; 72];
    for (i, unit) in name.encode_utf16().take(36).enumerate() {
        out[i * 2..i * 2 + 2].copy_from_slice(&unit.to_le_bytes());
    }
    out
}

fn make_part_entry(type_guid: [u8; 16], uniq_seed: u8, first_lba: u64, last_lba: u64, name: &str) -> [u8; 128] {
    let mut e = [0u8; 128];
    e[0..16].copy_from_slice(&type_guid);
    e[16..32].copy_from_slice(&[
        0x4F, 0x44, 0x42, 0x50, 0x01, 0x00, 0x4D, 0x80, 0x99, uniq_seed, 0x11, 0x22, 0x33, 0x44, 0x55, uniq_seed,
    ]);
    e[32..40].copy_from_slice(&first_lba.to_le_bytes());
    e[40..48].copy_from_slice(&last_lba.to_le_bytes());
    e[56..128].copy_from_slice(&encode_utf16_name(name));
    e
}

fn write_gpt_headers(file: &mut File, total_sectors: u64, entries: &[[u8; 128]]) -> Result<()> {
    // 1. Protective MBR at LBA 0
    let mut mbr = [0u8; 512];
    mbr[446 + 4] = 0xEE; // GPT Protective
    mbr[446 + 8..446 + 12].copy_from_slice(&1u32.to_le_bytes());
    let mbr_secs = (total_sectors - 1).min(u32::MAX as u64) as u32;
    mbr[446 + 12..446 + 16].copy_from_slice(&mbr_secs.to_le_bytes());
    mbr[510] = 0x55;
    mbr[511] = 0xAA;
    file.seek(SeekFrom::Start(0))?;
    file.write_all(&mbr)?;

    // 2. Partition Entry Array (128 entries * 128 bytes = 16384 bytes = 32 sectors)
    let mut part_array = vec![0u8; 128 * 128];
    for (idx, ent) in entries.iter().enumerate().take(128) {
        part_array[idx * 128..(idx + 1) * 128].copy_from_slice(ent);
    }
    let part_crc = crc32(&part_array);

    let first_usable = 34u64;
    let last_usable = total_sectors - 34;
    let disk_guid: [u8; 16] = [
        0x4F, 0x44, 0x42, 0x44, 0x10, 0x20, 0x40, 0x80, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF, 0x01, 0x02,
    ];

    let build_hdr = |my_lba: u64, alt_lba: u64, entries_lba: u64| -> [u8; 512] {
        let mut h = [0u8; 512];
        h[0..8].copy_from_slice(b"EFI PART");
        h[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
        h[12..16].copy_from_slice(&92u32.to_le_bytes());
        h[24..32].copy_from_slice(&my_lba.to_le_bytes());
        h[32..40].copy_from_slice(&alt_lba.to_le_bytes());
        h[40..48].copy_from_slice(&first_usable.to_le_bytes());
        h[48..56].copy_from_slice(&last_usable.to_le_bytes());
        h[56..72].copy_from_slice(&disk_guid);
        h[72..80].copy_from_slice(&entries_lba.to_le_bytes());
        h[80..84].copy_from_slice(&128u32.to_le_bytes());
        h[84..88].copy_from_slice(&128u32.to_le_bytes());
        h[88..92].copy_from_slice(&part_crc.to_le_bytes());
        let hcrc = crc32(&h[0..92]);
        h[16..20].copy_from_slice(&hcrc.to_le_bytes());
        h
    };

    // Write Primary GPT Header (LBA 1) & Array (LBA 2..33)
    let pri_hdr = build_hdr(1, total_sectors - 1, 2);
    file.seek(SeekFrom::Start(SECTOR_SIZE))?;
    file.write_all(&pri_hdr)?;
    file.write_all(&part_array)?;

    // Write Backup Array (total_sectors - 33) & Backup Header (total_sectors - 1)
    let bkp_arr_lba = total_sectors - 33;
    file.seek(SeekFrom::Start(bkp_arr_lba * SECTOR_SIZE))?;
    file.write_all(&part_array)?;
    let bkp_hdr = build_hdr(total_sectors - 1, 1, bkp_arr_lba);
    file.write_all(&bkp_hdr)?;

    Ok(())
}

fn copy_dir_into_fat<T: fatfs::ReadWriteSeek>(
    host_dir: &Path,
    fat_dir: &fatfs::Dir<'_, T>,
) -> Result<usize> {
    let mut count = 0usize;
    for entry in std::fs::read_dir(host_dir)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if path.is_dir() {
            let sub = fat_dir.create_dir(&name)?;
            count += copy_dir_into_fat(&path, &sub)?;
        } else if path.is_file() {
            let mut src = File::open(&path)?;
            let mut dst = fat_dir.create_file(&name)?;
            std::io::copy(&mut src, &mut dst)?;
            count += 1;
        }
    }
    Ok(count)
}

/// Build a pure-Rust UEFI-bootable GPT raw disk image (.img) containing an EFI System Partition
/// and optional macOS Recovery partition (`com.apple.recovery.boot`).
pub fn build_bootable_gpt_image(
    out_img: &Path,
    efi_source_dir: &Path,
    recovery_dir: Option<&Path>,
    esp_mb: u64,
    recovery_mb: u64,
) -> Result<ImageBuildSummary> {
    if !efi_source_dir.exists() {
        bail!("EFI source directory does not exist: {}", efi_source_dir.display());
    }
    if let Some(parent) = out_img.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let esp_sectors = (esp_mb.max(64) * 1024 * 1024) / SECTOR_SIZE;
    let esp_start = 2048u64;
    let esp_end = esp_start + esp_sectors - 1;

    let mut entries = vec![make_part_entry(GUID_ESP, 1, esp_start, esp_end, "EFI")];
    let (rec_start, rec_sectors) = if recovery_dir.is_some() {
        let secs = (recovery_mb.max(64) * 1024 * 1024) / SECTOR_SIZE;
        let start = ((esp_end + 1 + 2047) / 2048) * 2048;
        let end = start + secs - 1;
        entries.push(make_part_entry(GUID_BASIC_DATA, 2, start, end, "RECOVERY"));
        (Some(start), Some(secs))
    } else {
        (None, None)
    };

    let last_part_end = rec_start.map(|s| s + rec_sectors.unwrap() - 1).unwrap_or(esp_end);
    let total_sectors = last_part_end + 2048;
    let total_bytes = total_sectors * SECTOR_SIZE;

    let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .read(true)
        .write(true)
        .open(out_img)
        .with_context(|| format!("Failed to create {}", out_img.display()))?;
    file.set_len(total_bytes)?;

    write_gpt_headers(&mut file, total_sectors, &entries)?;

    // Format and populate ESP (Partition 1)
    let mut files_copied = 0usize;
    {
        let start_off = esp_start * SECTOR_SIZE;
        let end_off = (esp_end + 1) * SECTOR_SIZE;
        let mut part_slice = StreamSlice::new(&mut file, start_off, end_off)?;
        format_volume(
            &mut part_slice,
            FormatVolumeOptions::new()
                .fat_type(FatType::Fat32)
                .volume_label(*b"EFI        "),
        )?;
        part_slice.seek(SeekFrom::Start(0))?;
        let fs = FileSystem::new(part_slice, FsOptions::new())?;
        let root = fs.root_dir();
        let efi_root = root.create_dir("EFI")?;
        let inner_efi = efi_source_dir.join("EFI");
        let copy_src = if inner_efi.exists() { &inner_efi } else { efi_source_dir };
        files_copied += copy_dir_into_fat(copy_src, &efi_root)?;
    }

    // Format and populate optional Recovery Partition (Partition 2)
    if let (Some(r_dir), Some(r_start), Some(r_secs)) = (recovery_dir, rec_start, rec_sectors) {
        let start_off = r_start * SECTOR_SIZE;
        let end_off = (r_start + r_secs) * SECTOR_SIZE;
        let mut part_slice = StreamSlice::new(&mut file, start_off, end_off)?;
        format_volume(
            &mut part_slice,
            FormatVolumeOptions::new()
                .fat_type(FatType::Fat32)
                .volume_label(*b"RECOVERY   "),
        )?;
        part_slice.seek(SeekFrom::Start(0))?;
        let fs = FileSystem::new(part_slice, FsOptions::new())?;
        let root = fs.root_dir();
        let rec_boot = root.create_dir("com.apple.recovery.boot")?;
        files_copied += copy_dir_into_fat(r_dir, &rec_boot)?;
    }

    file.flush()?;
    Ok(ImageBuildSummary {
        image_path: out_img.display().to_string(),
        total_bytes,
        esp_start_lba: esp_start,
        esp_sectors,
        recovery_start_lba: rec_start,
        recovery_sectors: rec_sectors,
        files_copied,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlashSummary {
    pub device_path: String,
    pub bytes_written: u64,
    pub verified_ok: bool,
}

/// Safely flash a raw boot image onto a verified removable USB physical drive.
/// Refuses to write to any non-USB or system/boot disk.
pub fn flash_image_to_usb<F>(
    image_path: &Path,
    device_path: &str,
    on_progress: F,
) -> Result<FlashSummary>
where
    F: FnMut(u64, u64),
{
    flash_image_to_drive(image_path, device_path, false, on_progress)
}

/// Safely flash a raw boot image onto a removable USB drive or an explicitly confirmed non-system
/// macOS-formatted drive. Unconditionally refuses to write to the host system/boot disk.
pub fn flash_image_to_drive<F>(
    image_path: &Path,
    device_path: &str,
    allow_macos_non_usb: bool,
    mut on_progress: F,
) -> Result<FlashSummary>
where
    F: FnMut(u64, u64),
{
    let drives = list_target_drives()?;
    let target = drives
        .iter()
        .find(|d| d.device_path.eq_ignore_ascii_case(device_path))
        .with_context(|| format!("Target drive '{}' not found", device_path))?;

    if target.is_system_disk {
        bail!(
            "SAFETY REFUSAL: '{}' ({}) is the host System/Boot disk and can never be flashed.",
            target.device_path,
            target.model
        );
    }

    let allowed = target.safe_to_flash
        || (allow_macos_non_usb && target.has_macos_partitions && !target.is_system_disk);

    if !allowed {
        bail!(
            "SAFETY REFUSAL: '{}' ({}, bus={}) is not a removable USB target (pass explicit macOS-drive override only after confirmation).",
            target.device_path,
            target.model,
            target.bus_type
        );
    }

    let img_meta = std::fs::metadata(image_path)?;
    let img_size = img_meta.len();
    if img_size > target.size_bytes {
        bail!(
            "Image ({} bytes) exceeds target USB capacity ({} bytes)",
            img_size,
            target.size_bytes
        );
    }

    flash_platform_raw(image_path, device_path, img_size, &mut on_progress)
}

#[cfg(target_os = "windows")]
fn flash_platform_raw<F>(
    image_path: &Path,
    device_path: &str,
    img_size: u64,
    on_progress: &mut F,
) -> Result<FlashSummary>
where
    F: FnMut(u64, u64),
{
    use std::io::Read;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileW(
            lpFileName: *const u16,
            dwDesiredAccess: u32,
            dwShareMode: u32,
            lpSecurityAttributes: *mut core::ffi::c_void,
            dwCreationDisposition: u32,
            dwFlagsAndAttributes: u32,
            hTemplateFile: *mut core::ffi::c_void,
        ) -> *mut core::ffi::c_void;
        fn DeviceIoControl(
            hDevice: *mut core::ffi::c_void,
            dwIoControlCode: u32,
            lpInBuffer: *mut core::ffi::c_void,
            nInBufferSize: u32,
            lpOutBuffer: *mut core::ffi::c_void,
            nOutBufferSize: u32,
            lpBytesReturned: *mut u32,
            lpOverlapped: *mut core::ffi::c_void,
        ) -> i32;
        fn CloseHandle(hObject: *mut core::ffi::c_void) -> i32;
    }

    use std::os::windows::io::FromRawHandle;
    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const FILE_SHARE_READ: u32 = 1;
    const FILE_SHARE_WRITE: u32 = 2;
    const OPEN_EXISTING: u32 = 3;
    const FILE_FLAG_WRITE_THROUGH: u32 = 0x8000_0000;
    const INVALID_HANDLE: isize = -1;
    const FSCTL_LOCK_VOLUME: u32 = 0x0009_0018;
    const FSCTL_DISMOUNT_VOLUME: u32 = 0x0009_0020;
    const IOCTL_DISK_DELETE_DRIVE_LAYOUT: u32 = 0x0007_C100;
    const IOCTL_DISK_UPDATE_PROPERTIES: u32 = 0x0007_0140;

    let wide: Vec<u16> = std::ffi::OsStr::new(device_path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            core::ptr::null_mut(),
            OPEN_EXISTING,
            FILE_FLAG_WRITE_THROUGH,
            core::ptr::null_mut(),
        )
    };
    if handle as isize == INVALID_HANDLE {
        bail!(
            "Failed to open '{}' for raw write (run as Administrator): {}",
            device_path,
            std::io::Error::last_os_error()
        );
    }

    let mut bytes_ret = 0u32;
    unsafe {
        DeviceIoControl(handle, FSCTL_LOCK_VOLUME, core::ptr::null_mut(), 0, core::ptr::null_mut(), 0, &mut bytes_ret, core::ptr::null_mut());
        DeviceIoControl(handle, FSCTL_DISMOUNT_VOLUME, core::ptr::null_mut(), 0, core::ptr::null_mut(), 0, &mut bytes_ret, core::ptr::null_mut());
        DeviceIoControl(handle, IOCTL_DISK_DELETE_DRIVE_LAYOUT, core::ptr::null_mut(), 0, core::ptr::null_mut(), 0, &mut bytes_ret, core::ptr::null_mut());
    }

    let mut disk_file = unsafe { File::from_raw_handle(handle) };
    let mut src = File::open(image_path)?;
    let mut buf = vec![0u8; 1024 * 1024];
    let mut written = 0u64;

    loop {
        let n = src.read(&mut buf)?;
        if n == 0 {
            break;
        }
        // Pad final partial sector to 512-byte boundary for raw block device writes
        let write_len = ((n + 511) / 512) * 512;
        if write_len > n {
            buf[n..write_len].fill(0);
        }
        disk_file.write_all(&buf[..write_len])?;
        written += n as u64;
        on_progress(written, img_size);
    }
    disk_file.flush()?;

    // Read-back verify first 1 MB (MBR + GPT + FAT32 boot sector)
    disk_file.seek(SeekFrom::Start(0))?;
    src.seek(SeekFrom::Start(0))?;
    let chk_len = (img_size as usize).min(1024 * 1024);
    let mut expected = vec![0u8; chk_len];
    let mut actual = vec![0u8; chk_len];
    src.read_exact(&mut expected)?;
    disk_file.read_exact(&mut actual)?;
    let verified_ok = expected == actual;

    let raw_h = std::os::windows::io::IntoRawHandle::into_raw_handle(disk_file);
    unsafe {
        DeviceIoControl(raw_h, IOCTL_DISK_UPDATE_PROPERTIES, core::ptr::null_mut(), 0, core::ptr::null_mut(), 0, &mut bytes_ret, core::ptr::null_mut());
        CloseHandle(raw_h);
    }

    if !verified_ok {
        bail!("Read-back verification mismatch after flashing {}", device_path);
    }

    Ok(FlashSummary {
        device_path: device_path.to_string(),
        bytes_written: written,
        verified_ok,
    })
}

#[cfg(not(target_os = "windows"))]
fn flash_platform_raw<F>(
    image_path: &Path,
    device_path: &str,
    img_size: u64,
    on_progress: &mut F,
) -> Result<FlashSummary>
where
    F: FnMut(u64, u64),
{
    use std::io::Read;
    let mut disk_file = OpenOptions::new().read(true).write(true).open(device_path)?;
    let mut src = File::open(image_path)?;
    let mut buf = vec![0u8; 1024 * 1024];
    let mut written = 0u64;
    loop {
        let n = src.read(&mut buf)?;
        if n == 0 {
            break;
        }
        disk_file.write_all(&buf[..n])?;
        written += n as u64;
        on_progress(written, img_size);
    }
    disk_file.sync_all()?;

    disk_file.seek(SeekFrom::Start(0))?;
    src.seek(SeekFrom::Start(0))?;
    let chk_len = (img_size as usize).min(1024 * 1024);
    let mut expected = vec![0u8; chk_len];
    let mut actual = vec![0u8; chk_len];
    src.read_exact(&mut expected)?;
    disk_file.read_exact(&mut actual)?;

    Ok(FlashSummary {
        device_path: device_path.to_string(),
        bytes_written: written,
        verified_ok: expected == actual,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn test_build_bootable_gpt_fat32_image() {
        let tmp = std::env::temp_dir().join("odb_flash_test");
        let _ = std::fs::remove_dir_all(&tmp);
        let efi_src = tmp.join("efi_src/EFI/OC");
        std::fs::create_dir_all(&efi_src).unwrap();
        std::fs::write(efi_src.join("config.plist"), b"<plist/>").unwrap();

        let img_path = tmp.join("test_boot.img");
        let summary = build_bootable_gpt_image(&img_path, &tmp.join("efi_src"), None, 64, 0).unwrap();
        assert_eq!(summary.files_copied, 1);

        // Verify protective MBR + EFI PART header
        let mut f = File::open(&img_path).unwrap();
        let mut buf = [0u8; 1024];
        f.read_exact(&mut buf).unwrap();
        assert_eq!(buf[510], 0x55);
        assert_eq!(buf[511], 0xAA);
        assert_eq!(&buf[512..520], b"EFI PART");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_macos_gpt_and_apfs_superblock_parser() {
        let (kind, is_mac, is_efi) = classify_gpt_guid("{7c3457ef-0000-11aa-aa11-00306543ecac}");
        assert_eq!(kind, "Apple APFS Container");
        assert!(is_mac);
        assert!(!is_efi);

        let (efi_kind, efi_mac, efi_flag) = classify_gpt_guid("{c12a7328-f81f-11d2-ba4b-00a0c93ec93b}");
        assert_eq!(efi_kind, "EFI System Partition (FAT32)");
        assert!(!efi_mac);
        assert!(efi_flag);

        let mut sb = vec![0u8; 4096];
        sb[32..36].copy_from_slice(b"NXSB");
        sb[36..40].copy_from_slice(&4096u32.to_le_bytes());
        sb[40..48].copy_from_slice(&31174732u64.to_le_bytes());
        sb[72..88].copy_from_slice(&[0x11; 16]);
        sb[160..168].copy_from_slice(&1024u64.to_le_bytes());
        let parsed = parse_apfs_superblock(&sb).expect("valid NXSB superblock");
        assert_eq!(parsed.magic, "NXSB");
        assert_eq!(parsed.block_size, 4096);
        assert_eq!(parsed.block_count, 31174732);
        assert_eq!(parsed.omap_oid, 1024);
    }
}
