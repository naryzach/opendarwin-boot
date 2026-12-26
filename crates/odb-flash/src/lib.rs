pub mod apfs;
pub mod backup;
pub mod efi_manager;
pub mod esp;
pub mod rawdisk;
pub mod safety;
pub use apfs::{ApfsContainerListing, ApfsDirEntry, ApfsFilePreview, ApfsVolumeSummary};
pub use backup::{
    backup_esp_bootloader, backup_macos_drive, delete_disk_snapshot, delete_esp_backup,
    delete_macos_user_backup, list_disk_snapshots, list_esp_backups, list_macos_user_backups,
    restore_disk_snapshot, restore_esp_bootloader, DiskRestoreSummary, DiskSnapshotInfo,
    EspBackupInfo, MacBackupSummary,
};
pub use efi_manager::{
    browse_drive_filesystem, browse_drive_filesystem_opt, diagnose_apfs_drive, export_drive_file,
    export_drive_folder, inspect_esp_filesystem, read_drive_file_preview, sanitize_export_name, update_esp_boot_config,
    BootConfigEditResult, BootConfigPatch, DriveBrowseResult, EspBootConfigSummary, ExportReport,
};
pub use safety::{available_space, drive_fingerprint, find_drive, unique_path};

use anyhow::{bail, Context, Result};
use crc32fast::Hasher;
use fatfs::{format_volume, FatType, FileSystem, FormatVolumeOptions, FsOptions};
use fscommon::StreamSlice;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

const SECTOR_SIZE: u64 = 512;
/// Longest wait for the list of drives. A sleeping disk can take a while to spin up.
const LIST_LIMIT: Duration = Duration::from_secs(60);
/// Longest wait for a question about one drive or volume.
pub(crate) const QUERY_LIMIT: Duration = Duration::from_secs(30);
/// Longest wait for a volume to be mounted or unmounted.
#[cfg_attr(not(any(target_os = "windows", target_os = "macos")), allow(dead_code))]
pub(crate) const MOUNT_LIMIT: Duration = Duration::from_secs(90);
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
    #[serde(default)]
    pub serial_number: Option<String>,
    #[serde(default)]
    pub unique_id: Option<String>,
    /// Identifies this physical drive even if its device path changes. Pass it back when writing.
    #[serde(default)]
    pub fingerprint: String,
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
    /// Other systems' boot folders that were carried over, such as `Microsoft`.
    #[serde(default)]
    pub preserved_loaders: Vec<String>,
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
$disks = @(Get-Disk | Select-Object Number,FriendlyName,BusType,PartitionStyle,Size,IsSystem,IsBoot,SerialNumber,UniqueId)
$parts = @(Get-Partition -ErrorAction SilentlyContinue | Select-Object DiskNumber,PartitionNumber,Offset,Size,GptType,Type,DriveLetter,AccessPaths)
@{ disks = $disks; parts = $parts } | ConvertTo-Json -Depth 4 -Compress
"#;
        let out = odb_host::powershell(ps, LIST_LIMIT).context("The list of drives couldn't be read")?;
        let val: serde_json::Value = serde_json::from_str(&String::from_utf8_lossy(&out.stdout)).map_err(|e| {
            let stderr = String::from_utf8_lossy(&out.stderr);
            anyhow::anyhow!("Windows didn't return a readable list of disks ({}). {}", e, stderr.trim())
        })?;
        let disk_arr = match val.get("disks") {
            Some(serde_json::Value::Array(a)) => a.clone(),
            Some(obj @ serde_json::Value::Object(_)) => vec![obj.clone()],
            _ => Vec::new(),
        };
        // There is always the one Windows runs from
        if disk_arr.is_empty() {
            bail!("Windows didn't list any disks. {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        let part_arr = match val.get("parts") {
            Some(serde_json::Value::Array(a)) => a.clone(),
            Some(obj @ serde_json::Value::Object(_)) => vec![obj.clone()],
            _ => Vec::new(),
        };

        let mut drives = Vec::new();
        for d in disk_arr {
            // Never guess a disk number: a wrong one would point at someone else's data
            let Some(num) = d.get("Number").and_then(|v| v.as_u64()) else {
                continue;
            };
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
            let macos_summary = summarize_macos_partitions(&partitions);

            let text = |key: &str| {
                d.get(key)
                    .and_then(|v| v.as_str())
                    .map(|t| t.trim().to_string())
                    .filter(|t| !t.is_empty())
            };
            let model = text("FriendlyName").unwrap_or_else(|| "Disk".to_string());
            let size_bytes = d.get("Size").and_then(|v| v.as_u64()).unwrap_or(0);
            let serial_number = text("SerialNumber");
            let unique_id = text("UniqueId");
            drives.push(TargetDriveInfo {
                device_path: format!(r"\\.\PhysicalDrive{}", num),
                fingerprint: drive_fingerprint(&model, size_bytes, serial_number.as_deref(), unique_id.as_deref()),
                model,
                serial_number,
                unique_id,
                bus_type: bus,
                partition_style: part_style,
                size_bytes,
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
        let run = |args: &[&str]| -> Result<String> {
            let out = odb_host::run_tool("diskutil", args, QUERY_LIMIT)?;
            Ok(String::from_utf8_lossy(&out.stdout).to_string())
        };
        let startup_disk = startup_whole_disk(&run(&["info", "/"])?);
        let serials = mac_disk_serials();
        let mut drives = Vec::new();
        for disk in parse_diskutil_list(&run(&["list", "physical"])?) {
            let info = run(&["info", &disk.device_path])?;
            let model = diskutil_field(&info, "Device / Media Name")
                .unwrap_or_else(|| format!("macOS Disk ({})", disk.device_path));
            let bus_type = diskutil_field(&info, "Protocol").unwrap_or_else(|| "Internal".to_string());
            let size_bytes = diskutil_field(&info, "Disk Size").and_then(|v| diskutil_bytes(&v)).unwrap_or(0);
            let removable = diskutil_field(&info, "Removable Media")
                .is_some_and(|v| v.eq_ignore_ascii_case("Removable") || v.eq_ignore_ascii_case("Yes"));
            let is_usb = bus_type.eq_ignore_ascii_case("USB") || removable;
            // If the startup disk can't be identified, treat every disk as if it could be the one
            let is_sys = match &startup_disk {
                Some(name) => disk.device_path == format!("/dev/{}", name),
                None => true,
            };

            let mut partitions = Vec::new();
            for (number, kind) in &disk.partitions {
                let slice = format!("{}s{}", disk.device_path, number);
                let part_info = run(&["info", &slice])?;
                let guid = gpt_guid_for_diskutil_type(kind);
                let (label, is_macos, is_efi) = classify_gpt_guid(guid);
                partitions.push(PartitionInfo {
                    partition_number: *number,
                    offset_bytes: diskutil_field(&part_info, "Partition Offset")
                        .and_then(|v| diskutil_bytes(&v))
                        .unwrap_or(0),
                    size_bytes: diskutil_field(&part_info, "Disk Size")
                        .and_then(|v| diskutil_bytes(&v))
                        .unwrap_or(0),
                    gpt_type_guid: guid.to_string(),
                    filesystem_kind: if guid.is_empty() { kind.clone() } else { label.to_string() },
                    drive_letter: None,
                    volume_guid_path: Some(slice),
                    is_macos,
                    is_efi,
                });
            }
            let has_macos = partitions.iter().any(|p| p.is_macos);
            let serial_number = whole_disk_name(&disk.device_path).and_then(|name| serials.get(&name).cloned());
            drives.push(TargetDriveInfo {
                fingerprint: drive_fingerprint(&model, size_bytes, serial_number.as_deref(), None),
                device_path: disk.device_path,
                model,
                serial_number,
                unique_id: None,
                bus_type,
                partition_style: disk.scheme,
                size_bytes,
                is_removable_usb: is_usb,
                is_system_disk: is_sys,
                safe_to_flash: is_usb && !is_sys,
                has_macos_partitions: has_macos,
                has_efi_partition: partitions.iter().any(|p| p.is_efi),
                macos_summary: summarize_macos_partitions(&partitions),
                partitions,
            });
        }
        Ok(drives)
    } else {
        let mut drives = Vec::new();
        let mounts = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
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
                let read_id = |rel: &str| {
                    std::fs::read_to_string(e.path().join(rel))
                        .ok()
                        .map(|t| t.trim().to_string())
                        .filter(|t| !t.is_empty())
                };
                let serial_number = read_id("device/serial");
                let unique_id = read_id("wwid").or_else(|| read_id("device/wwid"));
                // A live USB system runs from a removable disk, so removable alone isn't "safe"
                let in_use = linux_disk_in_use(&name, &mounts) || linux_disk_has_holders(&e.path());
                let is_sys = !rem || in_use;
                let size_bytes = sectors * SECTOR_SIZE;
                drives.push(TargetDriveInfo {
                    device_path: format!("/dev/{}", name),
                    fingerprint: drive_fingerprint(&model, size_bytes, serial_number.as_deref(), unique_id.as_deref()),
                    model,
                    serial_number,
                    unique_id,
                    bus_type: if rem { "USB/Removable" } else { "Fixed" }.to_string(),
                    partition_style: "GPT".to_string(),
                    size_bytes,
                    is_removable_usb: rem,
                    is_system_disk: is_sys,
                    safe_to_flash: rem && !is_sys,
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

fn summarize_macos_partitions(partitions: &[PartitionInfo]) -> Option<String> {
    if !partitions.iter().any(|p| p.is_macos) {
        return None;
    }
    let parts: Vec<String> = partitions
        .iter()
        .filter(|p| p.is_macos || p.is_efi)
        .map(|p| format!("P{}: {} ({:.1} GB)", p.partition_number, p.filesystem_kind, p.size_bytes as f64 / 1e9))
        .collect();
    Some(parts.join(" | "))
}

/// Serial numbers of connected Mac disks by name, such as `disk4`. `diskutil` doesn't report them.
/// A disk that isn't in here is treated as one that can't be told apart from others like it.
fn mac_disk_serials() -> HashMap<String, String> {
    let mut serials = HashMap::new();
    for class in ["IOBlockStorageDevice", "IOUSBHostDevice"] {
        if let Ok(out) = odb_host::run_tool("ioreg", &["-r", "-c", class, "-l", "-w", "0"], QUERY_LIMIT) {
            for (disk, serial) in parse_ioreg_serials(&String::from_utf8_lossy(&out.stdout)) {
                serials.entry(disk).or_insert(serial);
            }
        }
    }
    serials
}

/// Match each `BSD Name` in `ioreg -l` output with the serial number of the device it's part of.
fn parse_ioreg_serials(text: &str) -> HashMap<String, String> {
    struct Node {
        depth: usize,
        is_usb_device: bool,
        serial: Option<String>,
    }
    let quoted = |s: &str| s.split('"').nth(1).map(|t| t.trim().to_string()).filter(|t| !t.is_empty());

    let mut serials = HashMap::new();
    // From the outermost device to the one whose properties are being read
    let mut path: Vec<Node> = Vec::new();
    for line in text.lines() {
        if let Some(depth) = line.find("+-o ") {
            while path.last().is_some_and(|node| node.depth >= depth) {
                path.pop();
            }
            let is_usb_device = line.contains("class IOUSBHostDevice") || line.contains("class IOUSBDevice");
            path.push(Node { depth, is_usb_device, serial: None });
            continue;
        }
        let Some((key, value)) = line.split_once(" = ") else { continue };
        let (Some(key), Some(node)) = (quoted(key), path.last_mut()) else { continue };
        match key.as_str() {
            "USB Serial Number" => node.serial = quoted(value),
            "Device Characteristics" => {
                let serial = value.split_once("\"Serial Number\"=").and_then(|(_, rest)| quoted(rest));
                node.serial = serial.or(node.serial.take());
            }
            "BSD Name" => {
                let Some(name) = quoted(value).filter(|n| whole_disk_name(n).as_deref() == Some(n)) else { continue };
                for node in path.iter().rev() {
                    if let Some(serial) = &node.serial {
                        serials.insert(name, serial.clone());
                        break;
                    }
                    // Further out are hubs, whose serial numbers say nothing about this drive
                    if node.is_usb_device {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    serials
}

/// Value of a `Key:   value` line in `diskutil info` output.
pub(crate) fn diskutil_field(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (k, v) = line.split_once(':')?;
        (k.trim() == key && !v.trim().is_empty()).then(|| v.trim().to_string())
    })
}

/// Byte count in values like `209.7 MB (209715200 Bytes)` or `20480 Bytes (40 512-Byte-Device-Blocks)`.
fn diskutil_bytes(value: &str) -> Option<u64> {
    let before = &value[..value.find(" Bytes")?];
    before.rsplit(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

/// `disk3s1` -> `disk3`
fn whole_disk_name(slice: &str) -> Option<String> {
    let rest = slice.trim().trim_start_matches("/dev/").strip_prefix("disk")?;
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    (!digits.is_empty()).then(|| format!("disk{}", digits))
}

/// Physical disk that macOS is running from, given `diskutil info /`.
fn startup_whole_disk(info: &str) -> Option<String> {
    // On APFS "Part of Whole" is a synthesized disk; the physical store names the real one
    diskutil_field(info, "APFS Physical Store")
        .or_else(|| diskutil_field(info, "Part of Whole"))
        .and_then(|v| whole_disk_name(&v))
}

struct DiskutilDisk {
    device_path: String,
    scheme: String,
    partitions: Vec<(u32, String)>, // (number, diskutil type name)
}

/// Read the real partition layout out of `diskutil list physical`.
fn parse_diskutil_list(text: &str) -> Vec<DiskutilDisk> {
    let mut disks: Vec<DiskutilDisk> = Vec::new();
    for line in text.lines() {
        if line.starts_with("/dev/disk") {
            if let Some(path) = line.split_whitespace().next() {
                disks.push(DiskutilDisk {
                    device_path: path.trim_end_matches(':').to_string(),
                    scheme: "Unknown".to_string(),
                    partitions: Vec::new(),
                });
            }
            continue;
        }
        let (Some(disk), Some((index, rest))) = (disks.last_mut(), line.trim().split_once(':')) else {
            continue;
        };
        if index.parse::<u32>().is_err() {
            continue;
        }
        let kind = rest.split_whitespace().next().unwrap_or("");
        match kind {
            "GUID_partition_scheme" => disk.scheme = "GPT".to_string(),
            "FDisk_partition_scheme" => disk.scheme = "MBR".to_string(),
            _ => {
                let identifier = rest.split_whitespace().last().unwrap_or("");
                let whole = disk.device_path.trim_start_matches("/dev/");
                if let Some(number) = identifier
                    .strip_prefix(whole)
                    .and_then(|r| r.strip_prefix('s'))
                    .and_then(|n| n.parse().ok())
                {
                    let kind = if rest.trim_start().starts_with("Microsoft Basic Data") {
                        "Microsoft Basic Data"
                    } else {
                        kind
                    };
                    disk.partitions.push((number, kind.to_string()));
                }
            }
        }
    }
    disks
}

fn gpt_guid_for_diskutil_type(kind: &str) -> &'static str {
    match kind {
        "EFI" => "{c12a7328-f81f-11d2-ba4b-00a0c93ec93b}",
        "Apple_APFS" => "{7c3457ef-0000-11aa-aa11-00306543ecac}",
        "Apple_HFS" => "{48465300-0000-11aa-aa11-00306543ecac}",
        "Apple_Boot" => "{426f6f74-0000-11aa-aa11-00306543ecac}",
        "Apple_CoreStorage" => "{53746f72-6167-11aa-aa11-00306543ecac}",
        "Microsoft Basic Data" => "{ebd0a0a2-b9e5-4433-87c0-68b6b72699c7}",
        _ => "",
    }
}

/// Whether anything on a Linux disk is mounted outside the usual places for plugged-in media.
fn linux_disk_in_use(disk: &str, mounts: &str) -> bool {
    mounts.lines().any(|line| {
        let mut fields = line.split_whitespace();
        let (Some(source), Some(target)) = (fields.next(), fields.next()) else {
            return false;
        };
        let Some(rest) = source.strip_prefix("/dev/").and_then(|s| s.strip_prefix(disk)) else {
            return false;
        };
        // sdb, sdb1 and nvme0n1p2 belong to the disk; sdba does not
        let ours = rest.trim_start_matches('p').chars().all(|c| c.is_ascii_digit());
        let user_media = ["/media/", "/run/media/", "/mnt"].iter().any(|p| target.starts_with(p));
        ours && !user_media
    })
}

/// Whether LUKS, LVM or RAID is layered on top of a Linux disk or one of its partitions.
fn linux_disk_has_holders(sys_block: &Path) -> bool {
    let occupied = |dir: PathBuf| std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_some());
    occupied(sys_block.join("holders"))
        || std::fs::read_dir(sys_block)
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| occupied(e.path().join("holders")))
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

/// Install or update an OpenCore EFI folder on an existing drive's EFI System Partition.
///
/// Data partitions aren't touched, the previous `EFI` folder is kept on the partition, and other
/// systems' boot folders (`Microsoft`, `ubuntu`...) are carried over. `expected` is the fingerprint
/// of the drive the user confirmed.
pub fn install_efi_to_esp(
    device_path: &str,
    efi_source_dir: &Path,
    expected: Option<&str>,
) -> Result<EspInstallSummary> {
    replace_esp_efi(device_path, efi_source_dir, expected, true)
}

pub(crate) fn replace_esp_efi(
    device_path: &str,
    efi_source_dir: &Path,
    expected: Option<&str>,
    keep_other_loaders: bool,
) -> Result<EspInstallSummary> {
    if !efi_source_dir.exists() {
        bail!("EFI source directory does not exist: {}", efi_source_dir.display());
    }
    let target = safety::find_confirmed_drive(device_path, expected)?;
    // From inside macOS, updating the startup disk's own EFI partition is a normal thing to do
    #[cfg(target_os = "windows")]
    if target.is_system_disk {
        bail!(
            "SAFETY REFUSAL: '{}' ({}) is the active host System/Boot disk and cannot be modified here.",
            target.device_path,
            target.model
        );
    }
    let esp_number = target
        .partitions
        .iter()
        .find(|p| p.is_efi)
        .map(|p| p.partition_number)
        .with_context(|| format!("No EFI System Partition found on '{}'", target.device_path))?;

    let inner = efi_source_dir.join("EFI");
    let source = if inner.is_dir() { inner } else { efi_source_dir.to_path_buf() };
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let mounted = esp::MountedEsp::mount(&target)?;
    let root = mounted.root().to_path_buf();
    let swapped = esp::swap_efi_folder(&root, &source, keep_other_loaders, timestamp, || available_space(&root));
    let unmount_note = mounted.close();
    let swap = swapped?;

    let mut notes = vec!["macOS and data partitions were not modified.".to_string()];
    if !swap.preserved.is_empty() {
        notes.push(format!("Kept existing boot folders: {}.", swap.preserved.join(", ")));
    }
    notes.push(unmount_note);
    Ok(EspInstallSummary {
        device_path: target.device_path,
        esp_partition_number: esp_number,
        backup_folder: swap.backup_folder,
        files_copied: swap.files_copied,
        preserved_loaders: swap.preserved,
        notes,
    })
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

/// A random (version 4) GUID, so two images or sticks never look like the same disk.
fn random_guid() -> [u8; 16] {
    use std::hash::{BuildHasher, Hasher as _};
    let word = || std::collections::hash_map::RandomState::new().build_hasher().finish().to_le_bytes();
    let mut g = [0u8; 16];
    g[..8].copy_from_slice(&word());
    g[8..].copy_from_slice(&word());
    g[7] = (g[7] & 0x0F) | 0x40; // version, in the little-endian third field
    g[8] = (g[8] & 0x3F) | 0x80; // variant
    g
}

fn make_part_entry(type_guid: [u8; 16], first_lba: u64, last_lba: u64, name: &str) -> [u8; 128] {
    let mut e = [0u8; 128];
    e[0..16].copy_from_slice(&type_guid);
    e[16..32].copy_from_slice(&random_guid());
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
    let disk_guid = random_guid();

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

    // Recovery images grow with every macOS release, so never trust a fixed size to be enough
    let room_for = |dir: &Path| -> Result<u64> { Ok(esp::dir_stats(dir)?.1 / (1024 * 1024) + 64) };
    let inner_efi = efi_source_dir.join("EFI");
    let efi_files = if inner_efi.exists() { inner_efi } else { efi_source_dir.to_path_buf() };
    let esp_mb = esp_mb.max(room_for(&efi_files)?);
    let recovery_mb = match recovery_dir {
        Some(dir) => recovery_mb.max(room_for(dir)?),
        None => recovery_mb,
    };

    let esp_sectors = (esp_mb.max(64) * 1024 * 1024) / SECTOR_SIZE;
    let esp_start = 2048u64;
    let esp_end = esp_start + esp_sectors - 1;

    let mut entries = vec![make_part_entry(GUID_ESP, esp_start, esp_end, "EFI")];
    let (rec_start, rec_sectors) = if recovery_dir.is_some() {
        let secs = (recovery_mb.max(64) * 1024 * 1024) / SECTOR_SIZE;
        let start = ((esp_end + 1 + 2047) / 2048) * 2048;
        let end = start + secs - 1;
        entries.push(make_part_entry(GUID_BASIC_DATA, start, end, "RECOVERY"));
        (Some(start), Some(secs))
    } else {
        (None, None)
    };

    let last_part_end = rec_start.map(|s| s + rec_sectors.unwrap() - 1).unwrap_or(esp_end);
    let total_sectors = last_part_end + 2048;
    let total_bytes = total_sectors * SECTOR_SIZE;

    if let Some(parent) = out_img.parent().filter(|p| !p.as_os_str().is_empty()) {
        safety::ensure_space(parent, total_bytes, "the boot image")?;
    }
    // An image that failed partway must never be left where it could be flashed
    let (partial, mut file) = safety::PartialFile::create(out_img)?;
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
        files_copied += copy_dir_into_fat(&efi_files, &efi_root)?;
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

    file.sync_all()?;
    drop(file);
    partial.keep(out_img)?;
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

/// Which part of a flash is running, for progress display.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FlashPhase {
    Writing,
    Verifying,
}

/// Write a boot image onto a USB drive, or onto a non-system macOS drive when `allow_macos_non_usb`
/// is set, then read every byte back to check it.
///
/// The host system disk is always refused. `expected` is the fingerprint of the drive the user
/// confirmed; if the device path now belongs to another drive, nothing is written.
pub fn flash_image_to_drive<F>(
    image_path: &Path,
    device_path: &str,
    allow_macos_non_usb: bool,
    expected: Option<&str>,
    mut on_progress: F,
) -> Result<FlashSummary>
where
    F: FnMut(FlashPhase, u64, u64),
{
    let target = preflight_flash(image_path, device_path, allow_macos_non_usb, expected)?;

    let mut src = File::open(image_path)
        .with_context(|| format!("Can't open image {}", image_path.display()))?;
    let img_size = src.metadata()?.len();
    if img_size == 0 {
        bail!("The image {} is empty", image_path.display());
    }
    if img_size > target.size_bytes {
        bail!(
            "The image ({:.2} GB) is larger than {} ({:.2} GB)",
            img_size as f64 / 1e9,
            target.model,
            target.size_bytes as f64 / 1e9
        );
    }

    let mut disk = rawdisk::RawDisk::open(&target)?;
    rawdisk::write_image(&mut src, disk.file(), img_size, &mut |done, total| {
        on_progress(FlashPhase::Writing, done, total)
    })?;
    disk.sync()?;
    rawdisk::verify_image(&mut src, disk.file(), img_size, &mut |done, total| {
        on_progress(FlashPhase::Verifying, done, total)
    })?;
    disk.finish();

    Ok(FlashSummary {
        device_path: target.device_path,
        bytes_written: img_size,
        verified_ok: true,
    })
}

/// Check that a drive may be flashed, without touching it. Lets a long build fail at the start
/// rather than after everything has been downloaded.
pub fn preflight_flash(
    image_path: &Path,
    device_path: &str,
    allow_macos_non_usb: bool,
    expected: Option<&str>,
) -> Result<TargetDriveInfo> {
    let target = safety::find_confirmed_drive(device_path, expected)?;
    check_flash_target(&target, allow_macos_non_usb)?;
    safety::ensure_path_not_on_drive(&target, image_path, "The image")?;
    Ok(target)
}

fn check_flash_target(target: &TargetDriveInfo, allow_macos_non_usb: bool) -> Result<()> {
    if target.is_system_disk {
        bail!(
            "SAFETY REFUSAL: '{}' ({}) is the host System/Boot disk and can never be flashed.",
            target.device_path,
            target.model
        );
    }
    if !(target.safe_to_flash || (allow_macos_non_usb && target.has_macos_partitions)) {
        bail!(
            "SAFETY REFUSAL: '{}' ({}, bus={}) is not a removable USB target (pass explicit macOS-drive override only after confirmation).",
            target.device_path,
            target.model,
            target.bus_type
        );
    }
    Ok(())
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
    fn only_allowed_drives_can_be_flashed() {
        let usb = safety::tests::sample_drive("/dev/sdb", "Stick", 64_000_000_000, "1");
        assert!(check_flash_target(&usb, false).is_ok());

        let mut system = usb.clone();
        system.is_system_disk = true;
        system.has_macos_partitions = true;
        assert!(check_flash_target(&system, true).is_err(), "no override unlocks the system disk");

        let mut internal = usb.clone();
        internal.safe_to_flash = false;
        assert!(check_flash_target(&internal, true).is_err());
        internal.has_macos_partitions = true;
        assert!(check_flash_target(&internal, false).is_err());
        assert!(check_flash_target(&internal, true).is_ok());
    }

    #[test]
    fn every_image_gets_its_own_guids() {
        let (a, b) = (random_guid(), random_guid());
        assert_ne!(a, b);
        assert_eq!(a[7] >> 4, 4);
        assert_eq!(a[8] >> 6, 0b10);
    }

    #[test]
    fn diskutil_layout_is_read_rather_than_assumed() {
        let list = "\
/dev/disk0 (internal, physical):
   #:                       TYPE NAME                    SIZE       IDENTIFIER
   0:      GUID_partition_scheme                        *500.3 GB   disk0
   1:                        EFI EFI                     209.7 MB   disk0s1
   2:                 Apple_APFS Container disk1         500.1 GB   disk0s2

/dev/disk4 (external, physical):
   #:                       TYPE NAME                    SIZE       IDENTIFIER
   0:     FDisk_partition_scheme                        *64.0 GB    disk4
   1:               Windows_NTFS My Stick                64.0 GB    disk4s1
";
        let disks = parse_diskutil_list(list);
        assert_eq!(disks.len(), 2);
        assert_eq!(disks[0].scheme, "GPT");
        assert_eq!(disks[0].partitions, [(1, "EFI".to_string()), (2, "Apple_APFS".to_string())]);
        assert_eq!(disks[1].scheme, "MBR");
        assert_eq!(disks[1].partitions, [(1, "Windows_NTFS".to_string())]);
        assert!(gpt_guid_for_diskutil_type("Windows_NTFS").is_empty());
    }

    #[test]
    fn mac_serial_numbers_come_from_the_right_device() {
        let text = r#"+-o USB3 Hub@01100000  <class IOUSBHostDevice, id 0x1, registered, matched, active>
  | {
  |   "USB Serial Number" = "HUB0001"
  | }
  |
  +-o Ultra Fit@01110000  <class IOUSBHostDevice, id 0x2, registered, matched, active>
  | | {
  | |   "USB Serial Number" = "4C530001"
  | |   "USB Product Name" = "Ultra Fit"
  | | }
  | |
  | +-o IOBlockStorageDriver  <class IOBlockStorageDriver, id 0x3>
  |   +-o SanDisk Media  <class IOMedia, id 0x4>
  |     | {
  |     |   "BSD Name" = "disk4"
  |     | }
  |     |
  |     +-o EFI@1  <class IOMedia, id 0x5>
  |         {
  |           "BSD Name" = "disk4s1"
  |         }
  |
  +-o No Name Stick@01120000  <class IOUSBHostDevice, id 0x6, registered, matched, active>
    | {
    |   "USB Product Name" = "No Name Stick"
    | }
    |
    +-o Generic Media  <class IOMedia, id 0x7>
        {
          "BSD Name" = "disk5"
        }
"#;
        let serials = parse_ioreg_serials(text);
        assert_eq!(serials.get("disk4").map(String::as_str), Some("4C530001"));
        assert_eq!(serials.get("disk5"), None, "the hub's serial number isn't the drive's");
        assert_eq!(serials.len(), 1);

        let internal = r#"+-o IONVMeBlockStorageDevice@1  <class IONVMeBlockStorageDevice, id 0x8>
  | {
  |   "Device Characteristics" = {"Product Name"="APPLE SSD","Serial Number"="  0ba01234  ","Medium Type"="Solid State"}
  | }
  |
  +-o APPLE SSD Media  <class IOMedia, id 0x9>
      {
        "BSD Name" = "disk0"
      }
"#;
        assert_eq!(parse_ioreg_serials(internal).get("disk0").map(String::as_str), Some("0ba01234"));
        assert!(parse_ioreg_serials("").is_empty());
    }

    #[test]
    fn diskutil_values_are_parsed() {
        let info = "   Part of Whole:              disk3\n   APFS Physical Store:       disk0s2\n   Disk Size:                 209.7 MB (209715200 Bytes) (exactly 409600 512-Byte-Units)\n   Partition Offset:          20480 Bytes (40 512-Byte-Device-Blocks)\n";
        assert_eq!(startup_whole_disk(info).as_deref(), Some("disk0"));
        assert_eq!(startup_whole_disk("   Part of Whole:   disk2\n").as_deref(), Some("disk2"));
        assert_eq!(startup_whole_disk(""), None);
        assert_eq!(diskutil_field(info, "Disk Size").and_then(|v| diskutil_bytes(&v)), Some(209_715_200));
        assert_eq!(diskutil_field(info, "Partition Offset").and_then(|v| diskutil_bytes(&v)), Some(20_480));
    }

    #[test]
    fn a_live_usb_system_is_not_a_safe_target() {
        let mounts = "/dev/sdb1 / ext4 rw 0 0\n/dev/sdc1 /media/me/STICK vfat rw 0 0\n/dev/sdba1 /srv ext4 rw 0 0\n";
        assert!(linux_disk_in_use("sdb", mounts));
        assert!(!linux_disk_in_use("sdc", mounts), "a plugged-in stick is fine");
        assert!(!linux_disk_in_use("sdd", mounts));
        assert!(linux_disk_in_use("nvme0n1", "/dev/nvme0n1p2 /home ext4 rw 0 0\n"));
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
