use crate::apfs::{ApfsReader, ApfsVolumeSummary};
use crate::efi_manager::SectorAlignedReader;
use crate::rawdisk::RawDisk;
use crate::safety::{self, PartialFile};
use crate::{replace_esp_efi, EspInstallSummary};
use anyhow::{bail, Context, Result};
use fatfs::{FileSystem, FsOptions};
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use fscommon::StreamSlice;
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

const ODBIMG_MAGIC: &[u8; 8] = b"ODBIMG01";
const ODBIMG_HEADER_SIZE: usize = 64;
const ODBIMG_CHUNK_SIZE: usize = 1024 * 1024; // 1 MiB sector-aligned chunks
const ODBIMG_BATCH_CHUNKS: usize = 8; // 8 MiB batched parallel compression
const ODBIMG_FLAG_APFS_SPACEMAN: u32 = 1 << 0;
const ODBIMG_FLAG_DEFLATE: u32 = 1 << 1;
/// All-zero chunks are recorded, so a restore knows to clear those areas of the target.
/// Snapshots made before this flag existed just left them out.
const ODBIMG_FLAG_ZERO_RECORDS: u32 = 1 << 2;
const ODBIMG_RECORD_SIZE: usize = 24;
const ODBIMG_MAX_CHUNK: usize = 16 * 1024 * 1024;
const CODEC_RAW: u8 = 0;
const CODEC_DEFLATE: u8 = 1;
const CODEC_ZERO: u8 = 2;

/// Whole-disk snapshots kept as plain sector copies.
const FORMAT_RAW_DISK: &str = "raw_img";
/// A copy of a single partition. Writing one to a whole disk would destroy its partition table.
const FORMAT_RAW_PARTITION: &str = "raw_partition";

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EspBackupInfo {
    pub id: String,
    pub created_at_epoch: u64,
    pub device_path: String,
    pub drive_model: String,
    pub esp_partition_number: u32,
    pub bootloader_kind: String, // "OpenCore" | "Clover" | "OpenCore + Clover" | "Apple EFI" | "Unknown"
    pub file_count: usize,
    pub total_bytes: u64,
    pub backup_dir: String,
    pub top_level_efi_dirs: Vec<String>,
    #[serde(default)]
    pub smbios_model: Option<String>,
    #[serde(default)]
    pub kext_count: Option<usize>,
    /// Identifies the drive this came from; see `TargetDriveInfo::fingerprint`.
    #[serde(default)]
    pub drive_fingerprint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MacBackupSummary {
    pub id: String,
    pub created_at_epoch: u64,
    pub device_path: String,
    pub drive_model: String,
    pub mode: String, // "user_data" | "raw_esp" | "raw_disk" | "smart_disk"
    pub backup_path: String,
    pub files_copied: usize,
    pub total_bytes: u64,
    /// The first items that were left out, with the reason for each.
    pub skipped_items: Vec<String>,
    /// How many items were left out in total.
    #[serde(default)]
    pub skipped_count: usize,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskSnapshotInfo {
    pub id: String,
    pub created_at_epoch: u64,
    pub device_path: String,
    pub drive_model: String,
    pub format: String, // "odbimg" | "raw_img"
    pub disk_size_bytes: u64,
    pub snapshot_size_bytes: u64,
    pub allocated_bytes_read: u64,
    pub skipped_free_bytes: u64,
    pub skipped_zero_bytes: u64,
    pub saved_chunks: u64,
    pub apfs_aware: bool,
    pub macos_summary: Option<String>,
    #[serde(default)]
    pub macos_version: Option<String>,
    #[serde(default)]
    pub macos_build: Option<String>,
    #[serde(default)]
    pub volume_names: Vec<String>,
    #[serde(default)]
    pub bootloader_kind: Option<String>,
    #[serde(default)]
    pub smbios_model: Option<String>,
    pub snapshot_path: String,
    pub notes: Vec<String>,
    /// Identifies the drive this came from; see `TargetDriveInfo::fingerprint`.
    #[serde(default)]
    pub drive_fingerprint: Option<String>,
    /// Whether this is a whole-disk snapshot that can be written back to a drive.
    #[serde(default = "default_true")]
    pub restorable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskRestoreSummary {
    pub device_path: String,
    pub snapshot_path: String,
    pub format: String,
    pub chunks_restored: u64,
    pub bytes_written: u64,
    pub elapsed_secs: f64,
    /// Every restored byte was read back from the drive and matched the snapshot.
    #[serde(default)]
    pub verified: bool,
    #[serde(default)]
    pub notes: Vec<String>,
}

fn sanitize_slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "drive".to_string()
    } else {
        trimmed.chars().take(36).collect()
    }
}

fn now_epoch() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn classify_bootloader(top_efi_dirs: &[String]) -> String {
    let has_oc = top_efi_dirs.iter().any(|d| d.eq_ignore_ascii_case("OC"));
    let has_clover = top_efi_dirs.iter().any(|d| d.eq_ignore_ascii_case("CLOVER"));
    let has_apple = top_efi_dirs.iter().any(|d| d.eq_ignore_ascii_case("APPLE"));
    match (has_oc, has_clover, has_apple) {
        (true, true, _) => "OpenCore + Clover".to_string(),
        (true, false, _) => "OpenCore".to_string(),
        (false, true, _) => "Clover".to_string(),
        (false, false, true) => "Apple EFI".to_string(),
        _ => "Unknown / Custom EFI".to_string(),
    }
}

fn copy_fat_dir_to_host<T: fatfs::ReadWriteSeek>(
    dir: &fatfs::Dir<'_, T>,
    dest: &Path,
    files: &mut usize,
    bytes: &mut u64,
    depth: u8,
) -> Result<()> {
    if depth > 12 {
        return Ok(());
    }
    std::fs::create_dir_all(dest)?;
    for entry in dir.iter() {
        let entry = entry.context("Couldn't read part of the EFI partition, so the backup would be incomplete")?;
        let name = entry.file_name();
        if name == "." || name == ".." || name.is_empty() {
            continue;
        }
        let target = dest.join(&name);
        if entry.is_dir() {
            let sub = entry.to_dir();
            copy_fat_dir_to_host(&sub, &target, files, bytes, depth + 1)?;
        } else if entry.is_file() {
            let mut f = entry.to_file();
            let mut out = File::create(&target)?;
            let mut buf = [0u8; 32768];
            loop {
                let n = f.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                out.write_all(&buf[..n])?;
                *bytes += n as u64;
            }
            *files += 1;
        }
    }
    Ok(())
}

fn copy_host_dir_counted(src: &Path, dst: &Path, files: &mut usize, bytes: &mut u64) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        // Windows keeps this folder for itself and denies access to it
        if entry.file_name().eq_ignore_ascii_case("System Volume Information") {
            continue;
        }
        let sp = entry.path();
        let dp = dst.join(entry.file_name());
        if sp.is_dir() {
            copy_host_dir_counted(&sp, &dp, files, bytes)?;
        } else if sp.is_file() {
            let n = std::fs::copy(&sp, &dp)?;
            *files += 1;
            *bytes += n;
        }
    }
    Ok(())
}

/// Read-only full backup of a drive's FAT32 EFI System Partition (Clover, OpenCore, Apple EFI, etc.)
/// into `<backup_root>/efi/<id>/files/` plus `manifest.json`.
pub fn backup_esp_bootloader(device_path: &str, backup_root: &Path) -> Result<EspBackupInfo> {
    let mut made = None;
    let result = copy_esp_to_backup(device_path, backup_root, &mut made);
    if let (Err(_), Some(dir)) = (&result, made) {
        let _ = std::fs::remove_dir_all(dir);
    }
    result
}

/// Sets `made` to the backup folder once it exists, so the caller can remove it on failure.
fn copy_esp_to_backup(
    device_path: &str,
    backup_root: &Path,
    made: &mut Option<PathBuf>,
) -> Result<EspBackupInfo> {
    let drive = safety::find_drive(device_path)?;
    let esp = drive
        .partitions
        .iter()
        .find(|p| p.is_efi)
        .with_context(|| format!("No EFI System Partition found on '{}'", drive.device_path))?;

    let ts = now_epoch();
    let id = format!("efi-{}-{}", sanitize_slug(&drive.model), ts);
    let bkp_dir = backup_root.join("efi").join(&id);
    let files_dir = bkp_dir.join("files");
    std::fs::create_dir_all(&files_dir)?;
    *made = Some(bkp_dir.clone());

    let mut file_count = 0usize;
    let mut total_bytes = 0u64;
    let mut top_efi_dirs = Vec::new();

    if let Some(ref letter) = esp.drive_letter {
        let root = if cfg!(target_os = "windows") {
            PathBuf::from(format!("{}:\\", letter))
        } else {
            PathBuf::from(letter)
        };
        if let Ok(rd) = std::fs::read_dir(root.join("EFI")) {
            for e in rd.flatten() {
                top_efi_dirs.push(e.file_name().to_string_lossy().to_string());
            }
        }
        copy_host_dir_counted(&root, &files_dir, &mut file_count, &mut total_bytes)?;
    } else {
        let f = OpenOptions::new().read(true).open(&drive.device_path).with_context(|| {
            format!(
                "Cannot open '{}' raw to back up ESP — relaunch OpenDarwinBoot as Administrator (or root on macOS/Linux).",
                drive.device_path
            )
        })?;
        let aligned = SectorAlignedReader::new(f, Some(drive.size_bytes));
        let slice = StreamSlice::new(aligned, esp.offset_bytes, esp.offset_bytes + esp.size_bytes)
            .context("Failed to slice ESP partition bounds")?;
        let fs = FileSystem::new(slice, FsOptions::new())
            .context("Failed to read FAT32 EFI System Partition")?;
        let root = fs.root_dir();
        if let Ok(efi) = root.open_dir("EFI") {
            for ent in efi.iter().flatten() {
                let n = ent.file_name();
                if n != "." && n != ".." {
                    top_efi_dirs.push(n);
                }
            }
        }
        copy_fat_dir_to_host(&root, &files_dir, &mut file_count, &mut total_bytes, 0)?;
    }

    top_efi_dirs.sort();
    let (smbios_model, kext_count) = inspect_local_efi_files_meta(&files_dir);
    let info = EspBackupInfo {
        id,
        created_at_epoch: ts,
        device_path: drive.device_path,
        drive_model: drive.model,
        esp_partition_number: esp.partition_number,
        bootloader_kind: classify_bootloader(&top_efi_dirs),
        file_count,
        total_bytes,
        backup_dir: bkp_dir.display().to_string(),
        top_level_efi_dirs: top_efi_dirs,
        smbios_model,
        kext_count,
        drive_fingerprint: Some(drive.fingerprint),
    };
    std::fs::write(bkp_dir.join("manifest.json"), serde_json::to_string_pretty(&info)?)?;
    Ok(info)
}

fn extract_plist_string_val(xml: &str, key: &str) -> Option<String> {
    let needle = format!("<key>{}</key>", key);
    let idx = xml.find(&needle)?;
    let rest = &xml[idx + needle.len()..];
    let s1 = rest.find("<string>")?;
    let s2 = rest[s1 + 8..].find("</string>")?;
    let val = rest[s1 + 8..s1 + 8 + s2].trim();
    if val.is_empty() {
        None
    } else {
        Some(val.to_string())
    }
}

fn inspect_local_efi_files_meta(files_dir: &Path) -> (Option<String>, Option<usize>) {
    let oc_plist = files_dir.join("EFI").join("OC").join("config.plist");
    let clover_plist = files_dir.join("EFI").join("CLOVER").join("config.plist");
    let smbios = std::fs::read_to_string(&oc_plist)
        .ok()
        .and_then(|xml| extract_plist_string_val(&xml, "SystemProductName"))
        .or_else(|| {
            std::fs::read_to_string(&clover_plist)
                .ok()
                .and_then(|xml| extract_plist_string_val(&xml, "ProductName"))
        });
    let oc_kexts_dir = files_dir.join("EFI").join("OC").join("Kexts");
    let kext_count = std::fs::read_dir(&oc_kexts_dir).ok().map(|rd| {
        rd.flatten()
            .filter(|e| e.file_name().to_string_lossy().to_ascii_lowercase().ends_with(".kext"))
            .count()
    });
    (smbios, kext_count)
}

/// List all saved EFI bootloader backups in `<backup_root>/efi/`, newest first.
pub fn list_esp_backups(backup_root: &Path) -> Result<Vec<EspBackupInfo>> {
    let efi_root = backup_root.join("efi");
    if !efi_root.exists() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for ent in std::fs::read_dir(&efi_root)? {
        let ent = match ent {
            Ok(e) => e,
            Err(_) => continue,
        };
        let manifest = ent.path().join("manifest.json");
        if manifest.is_file() {
            if let Ok(text) = std::fs::read_to_string(&manifest) {
                if let Ok(mut info) = serde_json::from_str::<EspBackupInfo>(&text) {
                    if info.smbios_model.is_none() && info.kext_count.is_none() {
                        let (sm, kc) = inspect_local_efi_files_meta(&ent.path().join("files"));
                        info.smbios_model = sm;
                        info.kext_count = kc;
                    }
                    out.push(info);
                }
            }
        }
    }
    out.sort_by(|a, b| b.created_at_epoch.cmp(&a.created_at_epoch));
    Ok(out)
}

/// Restore a saved EFI bootloader backup onto a non-system drive's ESP.
/// `expected` is the fingerprint of the drive the user confirmed.
pub fn restore_esp_bootloader(
    device_path: &str,
    backup_dir: &Path,
    expected: Option<&str>,
) -> Result<EspInstallSummary> {
    let files_root = backup_dir.join("files");
    let src = if files_root.join("EFI").exists() {
        files_root
    } else if backup_dir.join("EFI").exists() {
        backup_dir.to_path_buf()
    } else {
        bail!(
            "Backup directory '{}' does not contain an EFI/ folder to restore.",
            backup_dir.display()
        );
    };
    replace_esp_efi(device_path, &src, expected, false)
}

/// Running totals for a file-by-file copy out of an APFS volume.
#[derive(Default)]
struct CopyTally {
    files: usize,
    bytes: u64,
    skipped: Vec<String>,
}

/// Copy one file, recording it as skipped if it can't be read in full.
/// Only problems with the destination (such as a full disk) are returned as errors.
fn copy_apfs_file<R: Read + Seek>(
    apfs: &mut ApfsReader<R>,
    vol: &ApfsVolumeSummary,
    apfs_path: &str,
    host_path: &Path,
    tally: &mut CopyTally,
) -> Result<()> {
    match crate::efi_manager::export_apfs_file(apfs, vol, apfs_path, host_path)? {
        Ok(bytes) => {
            tally.files += 1;
            tally.bytes += bytes;
        }
        Err(reason) => tally.skipped.push(format!("{} ({})", apfs_path, reason)),
    }
    Ok(())
}

fn export_apfs_dir_recursive<R: Read + Seek, F: FnMut(&str)>(
    apfs: &mut ApfsReader<R>,
    vol: &ApfsVolumeSummary,
    apfs_path: &str,
    host_dest: &Path,
    tally: &mut CopyTally,
    depth: u8,
    on_progress: &mut F,
) -> Result<()> {
    if depth > 64 {
        tally.skipped.push(format!("{} (folders nested too deeply)", apfs_path));
        return Ok(());
    }
    let entries = match apfs.list_dir_by_path(vol, apfs_path) {
        Ok(e) => e,
        Err(e) => {
            tally.skipped.push(format!("{} (folder couldn't be read: {})", apfs_path, e));
            return Ok(());
        }
    };
    std::fs::create_dir_all(host_dest)?;

    for ent in entries {
        // Caches and Trash can be huge and are recreated by macOS
        let lo = ent.name.to_ascii_lowercase();
        if matches!(
            lo.as_str(),
            "caches" | ".trash" | ".trashes" | "cache" | "node_modules" | ".spotlight-v100" | ".fseventsd"
        ) {
            tally.skipped.push(format!("{}/{} (cache or trash)", apfs_path, ent.name));
            continue;
        }
        let child_apfs = format!("{}/{}", apfs_path.trim_end_matches('/'), ent.name);
        let safe_name = crate::efi_manager::sanitize_export_name(&ent.name);
        if safe_name.is_empty() || safe_name == "." || safe_name == ".." {
            continue;
        }
        // macOS allows names that Windows can't tell apart, such as "a:b" and "a/b"
        let child_host = safety::unique_path(&host_dest.join(&safe_name));

        match ent.kind.as_str() {
            "dir" => {
                export_apfs_dir_recursive(apfs, vol, &child_apfs, &child_host, tally, depth + 1, on_progress)?
            }
            "file" => {
                copy_apfs_file(apfs, vol, &child_apfs, &child_host, tally)?;
                if tally.files % 25 == 0 {
                    on_progress(&format!(
                        "Backed up {} files ({:.1} MB): {}",
                        tally.files,
                        tally.bytes as f64 / 1e6,
                        child_apfs
                    ));
                }
            }
            other => tally.skipped.push(format!("{} ({})", child_apfs, other)),
        }
    }
    Ok(())
}

/// Whether an image starts with a partition table, as a whole-disk image does.
/// A FAT32 partition image also ends sector 0 in 55 AA, so only a GPT header counts.
fn is_whole_disk_image<R: Read + Seek>(img: &mut R) -> bool {
    let mut sig = [0u8; 8];
    img.seek(SeekFrom::Start(512)).is_ok() && img.read_exact(&mut sig).is_ok() && &sig == b"EFI PART"
}

/// Back up a macOS drive safely before bootloader or OS upgrade operations.
/// Modes:
/// - `"user_data"`: Exports `/Users/<user>` (Desktop, Documents, Downloads, dotfiles, Clover/EFI backups, etc.),
///   plus `/System/Library/CoreServices/SystemVersion.plist`, from APFS read-only. Everything left out is
///   listed in `skipped-items.txt`.
/// - `"raw_esp"`: Byte-for-byte `.img` snapshot of the drive's EFI System Partition.
/// - `"raw_disk"`: Full sector-by-sector `.img` image of the drive (requires destination space >= drive size).
pub fn backup_macos_drive<F: FnMut(&str)>(
    device_path: &str,
    mode: &str,
    dest_root: &Path,
    mut on_progress: F,
) -> Result<MacBackupSummary> {
    let drive = safety::find_drive(device_path)?;

    if mode != "user_data" {
        safety::ensure_path_not_on_drive(&drive, dest_root, "The backup folder")?;
    }

    let ts = now_epoch();
    let slug = sanitize_slug(&drive.model);
    let id = format!("macos-{}-{}-{}", mode, slug, ts);

    match mode {
        "smart_disk" => {
            let out_dir = dest_root.join("macos");
            std::fs::create_dir_all(&out_dir)?;
            let out_path = out_dir.join(format!("{}.odbimg", id));
            let manifest_path = out_dir.join(format!("{}.json", id));

            // Attempt APFS Space Manager bitmap scan + OS/volume metadata capture
            let mut apfs_aware = false;
            let mut notes: Vec<String> = Vec::new();
            let mut read_ranges: Vec<(u64, u64)> = Vec::new();
            let mut macos_version: Option<String> = None;
            let mut macos_build: Option<String> = None;
            let mut volume_names: Vec<String> = Vec::new();

            if let Some(apfs_part) = drive
                .partitions
                .iter()
                .find(|p| p.is_macos && p.filesystem_kind.to_ascii_lowercase().contains("apfs"))
            {
                on_progress("Scanning APFS Space Manager allocation bitmap & macOS version...");
                if let Ok(scan_f) = OpenOptions::new().read(true).open(&drive.device_path) {
                    let aligned = SectorAlignedReader::new(scan_f, Some(drive.size_bytes));
                    if let Ok(mut apfs) = ApfsReader::open(aligned, apfs_part.offset_bytes) {
                        if let Ok(listing) = apfs.list_volumes() {
                            for v in &listing.volumes {
                                if !v.name.is_empty()
                                    && !matches!(v.role.as_str(), "Preboot" | "Recovery" | "VM")
                                {
                                    volume_names.push(v.name.clone());
                                }
                                if macos_version.is_none() && v.detected_macos_version.is_some() {
                                    macos_version = v.detected_macos_version.clone();
                                    macos_build = v.detected_macos_build.clone();
                                }
                            }
                        }
                        match apfs.read_allocated_byte_ranges(64 * 1024) {
                            Ok(plan) => {
                                apfs_aware = true;
                                let part_start = apfs_part.offset_bytes;
                                let part_end = apfs_part
                                    .offset_bytes
                                    .saturating_add(apfs_part.size_bytes)
                                    .min(drive.size_bytes);
                                if part_start > 0 {
                                    read_ranges.push((0, part_start));
                                }
                                for (s, e) in plan.byte_ranges {
                                    let cs = s.max(part_start).min(part_end);
                                    let ce = e.max(part_start).min(part_end);
                                    if ce > cs {
                                        read_ranges.push((cs, ce));
                                    }
                                }
                                if part_end < drive.size_bytes {
                                    read_ranges.push((part_end, drive.size_bytes));
                                }
                                let alloc_gb =
                                    (plan.allocated_blocks as f64 * plan.block_size as f64) / 1e9;
                                let free_gb =
                                    (plan.free_blocks as f64 * plan.block_size as f64) / 1e9;
                                notes.push(format!(
                                    "APFS Space Manager verified: {:.2} GB allocated, {:.2} GB free space skipped without reading.",
                                    alloc_gb, free_gb
                                ));
                                on_progress(&format!(
                                    "APFS bitmap verified: {:.2} GB used, skipping {:.2} GB of free space...",
                                    alloc_gb, free_gb
                                ));
                            }
                            Err(e) => {
                                notes.push(format!(
                                    "APFS bitmap scan fallback ({}); using zero-skipping + parallel compression.",
                                    e
                                ));
                            }
                        }
                    }
                }
            }

            if !apfs_aware || read_ranges.is_empty() {
                read_ranges = vec![(0, drive.size_bytes)];
            }
            let read_ranges = align_and_merge_ranges(read_ranges, drive.size_bytes);

            let mut src = OpenOptions::new().read(true).open(&drive.device_path).with_context(|| {
                format!(
                    "Cannot open '{}' raw for snapshot — relaunch OpenDarwinBoot as Administrator.",
                    drive.device_path
                )
            })?;
            let planned: u64 = read_ranges.iter().map(|(s, e)| e - s).sum();
            if let Some(free) = safety::available_space(&out_dir) {
                if free < planned {
                    on_progress(&format!(
                        "Up to {:.1} GB may be needed and {:.1} GB is free. Compression usually makes it fit; if it doesn't, the snapshot is discarded.",
                        planned as f64 / 1e9,
                        free as f64 / 1e9
                    ));
                }
            }
            let (partial, mut dst) = PartialFile::create(&out_path)?;
            let stats = write_smart_disk_snapshot(
                &mut src,
                &mut dst,
                drive.size_bytes,
                &read_ranges,
                apfs_aware,
                &mut on_progress,
            )?;
            dst.sync_all()?;
            drop(dst);
            partial.keep(&out_path)?;
            let snapshot_size = std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
            notes.push(format!(
                "Compressed {:.2} GB disk -> {:.2} GB .odbimg ({} checksummed chunks, {:.1}s).",
                drive.size_bytes as f64 / 1e9,
                snapshot_size as f64 / 1e9,
                stats.saved_chunks,
                stats.elapsed_secs
            ));

            let (bootloader_kind, smbios_model) =
                match crate::inspect_esp_filesystem(&drive.device_path) {
                    Ok(esp_cfg) => (
                        Some(classify_bootloader(&esp_cfg.top_level_efi_dirs)),
                        esp_cfg.smbios_model,
                    ),
                    Err(_) => (None, None),
                };

            let snap_info = DiskSnapshotInfo {
                id: id.clone(),
                created_at_epoch: ts,
                device_path: drive.device_path.clone(),
                drive_model: drive.model.clone(),
                format: "odbimg".to_string(),
                disk_size_bytes: drive.size_bytes,
                snapshot_size_bytes: snapshot_size,
                allocated_bytes_read: stats.bytes_read,
                skipped_free_bytes: stats.skipped_free_bytes,
                skipped_zero_bytes: stats.skipped_zero_bytes,
                saved_chunks: stats.saved_chunks,
                apfs_aware,
                macos_summary: drive.macos_summary.clone(),
                macos_version,
                macos_build,
                volume_names,
                bootloader_kind,
                smbios_model,
                snapshot_path: out_path.display().to_string(),
                notes: notes.clone(),
                drive_fingerprint: Some(drive.fingerprint.clone()),
                restorable: true,
            };
            // Without this file the snapshot would never show up in the list
            std::fs::write(&manifest_path, serde_json::to_string_pretty(&snap_info)?)
                .context("The snapshot was saved but its description couldn't be")?;

            Ok(MacBackupSummary {
                id,
                created_at_epoch: ts,
                device_path: drive.device_path,
                drive_model: drive.model,
                mode: "smart_disk".to_string(),
                backup_path: out_path.display().to_string(),
                files_copied: 1,
                total_bytes: snapshot_size,
                skipped_items: Vec::new(),
                skipped_count: 0,
                notes,
            })
        }
        "raw_esp" | "raw_disk" => {
            let (start_off, total_len) = if mode == "raw_esp" {
                let esp = drive
                    .partitions
                    .iter()
                    .find(|p| p.is_efi)
                    .with_context(|| format!("No EFI System Partition on '{}'", drive.device_path))?;
                (esp.offset_bytes, esp.size_bytes)
            } else {
                (0u64, drive.size_bytes)
            };

            let out_dir = dest_root.join("macos");
            std::fs::create_dir_all(&out_dir)?;
            let out_img = out_dir.join(format!("{}.img", id));
            safety::ensure_space(&out_dir, total_len, "this snapshot")?;

            let mut src = OpenOptions::new().read(true).open(&drive.device_path).with_context(|| {
                format!(
                    "Cannot open '{}' raw for snapshot — relaunch OpenDarwinBoot as Administrator.",
                    drive.device_path
                )
            })?;
            src.seek(SeekFrom::Start(start_off))?;
            let (partial, mut dst) = PartialFile::create(&out_img)?;
            let mut buf = vec![0u8; 4 * 1024 * 1024]; // 4 MiB sector-aligned chunks
            let mut written = 0u64;
            let mut last_pct = 999u64;

            while written < total_len {
                let want = (buf.len() as u64).min(total_len - written) as usize;
                let n = src.read(&mut buf[..want])?;
                if n == 0 {
                    bail!(
                        "The drive stopped returning data at {:.1} of {:.1} MB. The incomplete snapshot was discarded.",
                        written as f64 / 1e6,
                        total_len as f64 / 1e6
                    );
                }
                dst.write_all(&buf[..n])?;
                written += n as u64;
                let pct = if total_len > 0 { (written * 100) / total_len } else { 100 };
                if pct != last_pct && (pct % 5 == 0 || pct == 100) {
                    last_pct = pct;
                    on_progress(&format!(
                        "Raw {} snapshot: {}% ({:.1} / {:.1} MB)",
                        mode,
                        pct,
                        written as f64 / 1e6,
                        total_len as f64 / 1e6
                    ));
                }
            }
            dst.sync_all()?;
            drop(dst);
            partial.keep(&out_img)?;

            let whole_disk = mode == "raw_disk";
            let (macos_version, macos_build, volume_names, bootloader_kind, smbios_model) =
                if whole_disk { probe_raw_img_metadata(&out_img) } else { Default::default() };
            let info = DiskSnapshotInfo {
                id: id.clone(),
                created_at_epoch: ts,
                device_path: drive.device_path.clone(),
                drive_model: drive.model.clone(),
                format: if whole_disk { FORMAT_RAW_DISK } else { FORMAT_RAW_PARTITION }.to_string(),
                disk_size_bytes: written,
                snapshot_size_bytes: written,
                allocated_bytes_read: written,
                skipped_free_bytes: 0,
                skipped_zero_bytes: 0,
                saved_chunks: 0,
                apfs_aware: false,
                macos_summary: macos_version.as_ref().map(|v| format!("macOS {}", v)),
                macos_version,
                macos_build,
                volume_names,
                bootloader_kind,
                smbios_model,
                snapshot_path: out_img.display().to_string(),
                notes: Vec::new(),
                drive_fingerprint: Some(drive.fingerprint.clone()),
                restorable: whole_disk,
            };
            std::fs::write(
                out_dir.join(format!("{}.json", id)),
                serde_json::to_string_pretty(&info)?,
            )?;

            Ok(MacBackupSummary {
                id,
                created_at_epoch: ts,
                device_path: drive.device_path,
                drive_model: drive.model,
                mode: mode.to_string(),
                backup_path: out_img.display().to_string(),
                files_copied: 1,
                total_bytes: written,
                skipped_items: Vec::new(),
                skipped_count: 0,
                notes: vec![if whole_disk {
                    "Exact copy of every sector on the drive.".to_string()
                } else {
                    "Exact copy of the EFI partition only. It can't be restored as a whole disk.".to_string()
                }],
            })
        }
        _ => {
            // "user_data": Safe APFS user home + macOS config/kext backup
            let mac_part = drive
                .partitions
                .iter()
                .find(|p| p.is_macos)
                .with_context(|| format!("No APFS macOS partition found on '{}'", drive.device_path))?;
            let f = OpenOptions::new().read(true).open(&drive.device_path).with_context(|| {
                format!(
                    "Cannot open '{}' raw to read APFS — relaunch OpenDarwinBoot as Administrator.",
                    drive.device_path
                )
            })?;
            let aligned = SectorAlignedReader::new(f, Some(drive.size_bytes));
            let mut apfs = ApfsReader::open(aligned, mac_part.offset_bytes)?;
            let listing = apfs.list_volumes()?;

            let out_dir = dest_root.join("macos").join(&id);
            std::fs::create_dir_all(&out_dir)?;

            let mut tally = CopyTally::default();
            let mut notes = Vec::new();

            // Save SystemVersion.plist if present
            if let Some(sys_vol) = listing.volumes.iter().find(|v| v.role == "System").cloned() {
                if let Ok((_, _, bytes)) =
                    apfs.read_file_bytes_by_path(&sys_vol, "/System/Library/CoreServices/SystemVersion.plist", 65536)
                {
                    std::fs::write(out_dir.join("SystemVersion.plist"), &bytes)?;
                    tally.files += 1;
                    tally.bytes += bytes.len() as u64;
                    if let Some(ref ver) = sys_vol.detected_macos_version {
                        notes.push(format!("Captured macOS {} system metadata from '{}'.", ver, sys_vol.name));
                    }
                }
            }

            // Back up key user directories from the Data (or Standard) volume
            let data_vol = listing
                .volumes
                .iter()
                .find(|v| v.role == "Data" && !v.encrypted)
                .or_else(|| listing.volumes.iter().find(|v| v.role == "Standard" && !v.encrypted))
                .cloned()
                .context("No unencrypted APFS Data volume found to back up")?;

            on_progress(&format!("Scanning /Users on '{}'...", data_vol.name));
            let users = apfs
                .list_dir_by_path(&data_vol, "/Users")
                .with_context(|| format!("Couldn't read /Users on '{}'", data_vol.name))?;
            for u in users {
                if u.kind != "dir" || u.name == "Shared" || u.name.starts_with('.') {
                    continue;
                }
                let home_apfs = format!("/Users/{}", u.name);
                let home_host = out_dir.join("Users").join(crate::efi_manager::sanitize_export_name(&u.name));
                std::fs::create_dir_all(&home_host)?;
                on_progress(&format!("Backing up home directory {}...", home_apfs));

                // Export top-level dotfiles + high-value folders (Desktop, Documents, Downloads, .ssh, Clover/EFI backups, Sites)
                let home_entries = match apfs.list_dir_by_path(&data_vol, &home_apfs) {
                    Ok(e) => e,
                    Err(e) => {
                        tally.skipped.push(format!("{} (home folder couldn't be read: {})", home_apfs, e));
                        continue;
                    }
                };
                for he in home_entries {
                    let lo = he.name.to_ascii_lowercase();
                    let child_apfs = format!("{}/{}", home_apfs, he.name);
                    let child_host = home_host.join(crate::efi_manager::sanitize_export_name(&he.name));
                    if he.kind == "file" {
                        copy_apfs_file(&mut apfs, &data_vol, &child_apfs, &child_host, &mut tally)?;
                    } else if he.kind == "dir" {
                        let important = matches!(
                            lo.as_str(),
                            "desktop" | "documents" | "downloads" | ".ssh" | ".config" | "sites"
                        ) || lo.contains("efi")
                            || lo.contains("clover")
                            || lo.contains("opencore");
                        if important {
                            on_progress(&format!("Exporting {}...", child_apfs));
                            export_apfs_dir_recursive(
                                &mut apfs,
                                &data_vol,
                                &child_apfs,
                                &child_host,
                                &mut tally,
                                0,
                                &mut on_progress,
                            )?;
                        } else {
                            tally.skipped.push(format!("{}/ (folder not included in a user-data backup)", child_apfs));
                        }
                    }
                }
                notes.push(format!("Backed up key user files & configs from {}.", home_apfs));
            }

            let summary = MacBackupSummary {
                id,
                created_at_epoch: ts,
                device_path: drive.device_path,
                drive_model: drive.model,
                mode: "user_data".to_string(),
                backup_path: out_dir.display().to_string(),
                files_copied: tally.files,
                total_bytes: tally.bytes,
                skipped_count: tally.skipped.len(),
                skipped_items: tally.skipped.iter().take(50).cloned().collect(),
                notes,
            };
            if !tally.skipped.is_empty() {
                std::fs::write(out_dir.join("skipped-items.txt"), tally.skipped.join("\n"))?;
            }
            std::fs::write(
                out_dir.join("backup-manifest.json"),
                serde_json::to_string_pretty(&summary)?,
            )?;
            Ok(summary)
        }
    }
}

struct SmartSnapshotStats {
    bytes_read: u64,
    saved_chunks: u64,
    skipped_free_bytes: u64,
    skipped_zero_bytes: u64,
    elapsed_secs: f64,
}

fn align_and_merge_ranges(ranges: Vec<(u64, u64)>, disk_size: u64) -> Vec<(u64, u64)> {
    let mut aligned: Vec<(u64, u64)> = ranges
        .into_iter()
        .filter(|(s, e)| e > s && *s < disk_size)
        .map(|(s, e)| {
            let s_al = (s / 512) * 512;
            let e_al = (((e.min(disk_size)) + 511) / 512) * 512;
            (s_al, e_al.min(disk_size))
        })
        .filter(|(s, e)| e > s)
        .collect();
    aligned.sort_by_key(|r| r.0);

    let mut merged: Vec<(u64, u64)> = Vec::with_capacity(aligned.len());
    for (s, e) in aligned {
        if let Some(last) = merged.last_mut() {
            if s <= last.1 {
                if e > last.1 {
                    last.1 = e;
                }
                continue;
            }
        }
        merged.push((s, e));
    }
    merged
}

fn is_all_zero(buf: &[u8]) -> bool {
    let (prefix, aligned, suffix) = unsafe { buf.align_to::<u128>() };
    prefix.iter().all(|&b| b == 0)
        && aligned.iter().all(|&v| v == 0)
        && suffix.iter().all(|&b| b == 0)
}

struct CompressedChunk {
    disk_offset: u64,
    raw_len: u32,
    raw_crc32: u32,
    codec: u8,
    payload: Vec<u8>,
}

fn compress_chunk_worker(disk_offset: u64, raw: Vec<u8>) -> CompressedChunk {
    let raw_len = raw.len() as u32;
    if is_all_zero(&raw) {
        return CompressedChunk {
            disk_offset,
            raw_len,
            raw_crc32: 0,
            codec: CODEC_ZERO,
            payload: Vec::new(),
        };
    }
    let raw_crc32 = crc32fast::hash(&raw);
    let mut enc = DeflateEncoder::new(Vec::with_capacity(raw.len() / 2), Compression::fast());
    if enc.write_all(&raw).is_ok() {
        if let Ok(compressed) = enc.finish() {
            // Only use compressed form if it saves at least 2%
            if compressed.len() + (raw.len() / 50) < raw.len() {
                return CompressedChunk {
                    disk_offset,
                    raw_len,
                    raw_crc32,
                    codec: CODEC_DEFLATE,
                    payload: compressed,
                };
            }
        }
    }
    CompressedChunk {
        disk_offset,
        raw_len,
        raw_crc32,
        codec: CODEC_RAW,
        payload: raw,
    }
}

fn encode_odbimg_header(
    disk_size_bytes: u64,
    chunk_size: u32,
    flags: u32,
    saved_chunks: u64,
    raw_saved_bytes: u64,
    skipped_free_bytes: u64,
    skipped_zero_bytes: u64,
) -> [u8; ODBIMG_HEADER_SIZE] {
    let mut hdr = [0u8; ODBIMG_HEADER_SIZE];
    hdr[0..8].copy_from_slice(ODBIMG_MAGIC);
    hdr[8..16].copy_from_slice(&disk_size_bytes.to_le_bytes());
    hdr[16..20].copy_from_slice(&chunk_size.to_le_bytes());
    hdr[20..24].copy_from_slice(&flags.to_le_bytes());
    hdr[24..32].copy_from_slice(&saved_chunks.to_le_bytes());
    hdr[32..40].copy_from_slice(&raw_saved_bytes.to_le_bytes());
    hdr[40..48].copy_from_slice(&skipped_free_bytes.to_le_bytes());
    hdr[48..56].copy_from_slice(&skipped_zero_bytes.to_le_bytes());
    hdr
}

fn write_smart_disk_snapshot<R: Read + Seek, W: Write + Seek, F: FnMut(&str)>(
    src: &mut R,
    dst: &mut W,
    disk_size: u64,
    ranges: &[(u64, u64)],
    apfs_aware: bool,
    on_progress: &mut F,
) -> Result<SmartSnapshotStats> {
    let started = Instant::now();
    let total_planned_read: u64 = ranges.iter().map(|(s, e)| e - s).sum();
    let skipped_free_bytes = disk_size.saturating_sub(total_planned_read);
    let flags = ODBIMG_FLAG_DEFLATE
        | ODBIMG_FLAG_ZERO_RECORDS
        | if apfs_aware { ODBIMG_FLAG_APFS_SPACEMAN } else { 0 };

    let mut out = BufWriter::with_capacity(4 * 1024 * 1024, dst);
    let placeholder_hdr = encode_odbimg_header(
        disk_size,
        ODBIMG_CHUNK_SIZE as u32,
        flags,
        0,
        0,
        skipped_free_bytes,
        0,
    );
    out.write_all(&placeholder_hdr)?;

    let mut bytes_read: u64 = 0;
    let mut bytes_compressed_written: u64 = ODBIMG_HEADER_SIZE as u64;
    let mut raw_saved_bytes: u64 = 0;
    let mut saved_chunks: u64 = 0;
    let mut skipped_zero_bytes: u64 = 0;
    let mut last_report = Instant::now();
    let mut batch: Vec<(u64, Vec<u8>)> = Vec::with_capacity(ODBIMG_BATCH_CHUNKS);

    let flush_batch = |batch: &mut Vec<(u64, Vec<u8>)>,
                       out: &mut BufWriter<&mut W>,
                       saved_chunks: &mut u64,
                       raw_saved_bytes: &mut u64,
                       skipped_zero_bytes: &mut u64,
                       bytes_compressed_written: &mut u64|
     -> Result<()> {
        if batch.is_empty() {
            return Ok(());
        }
        let items = std::mem::take(batch);
        let compressed_batch: Vec<CompressedChunk> = if items.len() <= 1 {
            items
                .into_iter()
                .map(|(off, raw)| compress_chunk_worker(off, raw))
                .collect()
        } else {
            std::thread::scope(|s| {
                let handles: Vec<_> = items
                    .into_iter()
                    .map(|(off, raw)| s.spawn(move || compress_chunk_worker(off, raw)))
                    .collect();
                handles
                    .into_iter()
                    .map(|h| h.join().expect("compression worker panicked"))
                    .collect()
            })
        };

        for ch in compressed_batch {
            if ch.codec == CODEC_ZERO {
                *skipped_zero_bytes += ch.raw_len as u64;
            }
            let mut rec_hdr = [0u8; ODBIMG_RECORD_SIZE];
            rec_hdr[0..8].copy_from_slice(&ch.disk_offset.to_le_bytes());
            rec_hdr[8..12].copy_from_slice(&ch.raw_len.to_le_bytes());
            rec_hdr[12..16].copy_from_slice(&(ch.payload.len() as u32).to_le_bytes());
            rec_hdr[16] = ch.codec;
            rec_hdr[20..24].copy_from_slice(&ch.raw_crc32.to_le_bytes());
            out.write_all(&rec_hdr)?;
            out.write_all(&ch.payload)?;
            *saved_chunks += 1;
            *raw_saved_bytes += ch.raw_len as u64;
            *bytes_compressed_written += (ODBIMG_RECORD_SIZE + ch.payload.len()) as u64;
        }
        Ok(())
    };

    for &(range_start, range_end) in ranges {
        let mut cursor = range_start;
        src.seek(SeekFrom::Start(cursor))?;
        while cursor < range_end {
            let want = ((range_end - cursor).min(ODBIMG_CHUNK_SIZE as u64)) as usize;
            let mut buf = vec![0u8; want];
            let mut filled = 0usize;
            while filled < want {
                let n = src.read(&mut buf[filled..])?;
                if n == 0 {
                    break;
                }
                filled += n;
            }
            if filled < want {
                bail!(
                    "The drive stopped returning data at {:.2} GB. The incomplete snapshot was discarded.",
                    (cursor + filled as u64) as f64 / 1e9
                );
            }
            batch.push((cursor, buf));
            cursor += filled as u64;
            bytes_read += filled as u64;

            if batch.len() >= ODBIMG_BATCH_CHUNKS {
                flush_batch(
                    &mut batch,
                    &mut out,
                    &mut saved_chunks,
                    &mut raw_saved_bytes,
                    &mut skipped_zero_bytes,
                    &mut bytes_compressed_written,
                )?;
                if last_report.elapsed().as_millis() >= 400 {
                    last_report = Instant::now();
                    let pct = if total_planned_read > 0 {
                        ((bytes_read * 100) / total_planned_read).min(99)
                    } else {
                        100
                    };
                    let elapsed = started.elapsed().as_secs_f64().max(0.01);
                    let mb_s = (bytes_read as f64 / 1e6) / elapsed;
                    on_progress(&format!(
                        "Smart snapshot: {}% — read {:.2}/{:.2} GB -> {:.2} GB compressed ({:.1} GB free skipped, {:.0} MB/s)",
                        pct,
                        bytes_read as f64 / 1e9,
                        total_planned_read as f64 / 1e9,
                        bytes_compressed_written as f64 / 1e9,
                        (skipped_free_bytes + skipped_zero_bytes) as f64 / 1e9,
                        mb_s
                    ));
                }
            }
        }
    }

    flush_batch(
        &mut batch,
        &mut out,
        &mut saved_chunks,
        &mut raw_saved_bytes,
        &mut skipped_zero_bytes,
        &mut bytes_compressed_written,
    )?;
    out.flush()?;
    let inner_dst = out
        .into_inner()
        .map_err(|e| anyhow::anyhow!("Failed to flush snapshot buffer: {}", e))?;
    inner_dst.seek(SeekFrom::Start(0))?;
    let final_hdr = encode_odbimg_header(
        disk_size,
        ODBIMG_CHUNK_SIZE as u32,
        flags,
        saved_chunks,
        raw_saved_bytes,
        skipped_free_bytes,
        skipped_zero_bytes,
    );
    inner_dst.write_all(&final_hdr)?;
    inner_dst.flush()?;

    let elapsed_secs = started.elapsed().as_secs_f64();
    on_progress(&format!(
        "Smart snapshot: 100% — {:.2} GB disk -> {:.2} GB compressed in {:.1}s ({:.1} GB free/zero skipped)",
        disk_size as f64 / 1e9,
        bytes_compressed_written as f64 / 1e9,
        elapsed_secs,
        (skipped_free_bytes + skipped_zero_bytes) as f64 / 1e9
    ));

    Ok(SmartSnapshotStats {
        bytes_read,
        saved_chunks,
        skipped_free_bytes,
        skipped_zero_bytes,
        elapsed_secs,
    })
}

struct OdbimgHeader {
    disk_size: u64,
    flags: u32,
    records: u64,
    raw_bytes: u64,
    skipped_zero_bytes: u64,
}

fn read_odbimg_header<R: Read>(src: &mut R) -> Result<OdbimgHeader> {
    let mut hdr = [0u8; ODBIMG_HEADER_SIZE];
    src.read_exact(&mut hdr).context("Failed to read the snapshot header")?;
    if &hdr[0..8] != ODBIMG_MAGIC {
        bail!("Invalid snapshot header (expected ODBIMG01)");
    }
    let field = |at: usize| u64::from_le_bytes(hdr[at..at + 8].try_into().unwrap());
    let header = OdbimgHeader {
        disk_size: field(8),
        flags: u32::from_le_bytes(hdr[20..24].try_into().unwrap()),
        records: field(24),
        raw_bytes: field(32),
        skipped_zero_bytes: field(48),
    };
    // The real count is filled in last, so zero means the snapshot was interrupted
    if header.records == 0 {
        bail!("This snapshot was never finished, so it can't be restored");
    }
    Ok(header)
}

enum ChunkData<'a> {
    Bytes(&'a [u8]),
    Zeros(u64),
}

/// Decode every chunk in order, checking its checksum and position before handing it to `visit`.
fn walk_odbimg<R, V>(src: &mut R, header: &OdbimgHeader, mut visit: V) -> Result<()>
where
    R: Read,
    V: FnMut(u64, ChunkData<'_>) -> Result<()>,
{
    let mut rec = [0u8; ODBIMG_RECORD_SIZE];
    let mut cursor = 0u64;
    for index in 0..header.records {
        src.read_exact(&mut rec).with_context(|| {
            format!("The snapshot is cut short: chunk {} of {} is missing", index + 1, header.records)
        })?;
        let offset = u64::from_le_bytes(rec[0..8].try_into().unwrap());
        let raw_len = u32::from_le_bytes(rec[8..12].try_into().unwrap()) as usize;
        let stored_len = u32::from_le_bytes(rec[12..16].try_into().unwrap()) as usize;
        let codec = rec[16];
        let expected_crc = u32::from_le_bytes(rec[20..24].try_into().unwrap());

        let end = offset.checked_add(raw_len as u64).filter(|e| *e <= header.disk_size);
        let (Some(end), true) = (
            end,
            raw_len > 0 && raw_len <= ODBIMG_MAX_CHUNK && stored_len <= ODBIMG_MAX_CHUNK && offset >= cursor,
        ) else {
            bail!("The snapshot is damaged: chunk {} has an impossible position or size", index + 1);
        };
        cursor = end;

        let mut stored = vec![0u8; stored_len];
        src.read_exact(&mut stored)
            .with_context(|| format!("The snapshot is cut short inside chunk {}", index + 1))?;
        let raw = match codec {
            CODEC_ZERO => {
                visit(offset, ChunkData::Zeros(raw_len as u64))?;
                continue;
            }
            CODEC_RAW => stored,
            CODEC_DEFLATE => {
                let mut out = Vec::with_capacity(raw_len);
                // One extra byte is enough to notice a chunk that unpacks to more than it claims
                DeflateDecoder::new(&stored[..])
                    .take(raw_len as u64 + 1)
                    .read_to_end(&mut out)
                    .with_context(|| format!("The snapshot is damaged: chunk {} can't be unpacked", index + 1))?;
                out
            }
            other => bail!("This snapshot uses chunk type {}, which needs a newer version of OpenDarwinBoot", other),
        };
        if raw.len() != raw_len || crc32fast::hash(&raw) != expected_crc {
            bail!("The snapshot is damaged: chunk {} (at 0x{:x}) fails its checksum", index + 1, offset);
        }
        visit(offset, ChunkData::Bytes(&raw))?;
    }
    Ok(())
}

/// Throttled "label: 42% (1.2/3.4 GB, 210 MB/s)" messages.
struct Meter<'a, F: FnMut(&str)> {
    label: &'static str,
    total: u64,
    done: u64,
    started: Instant,
    last: Instant,
    report: &'a mut F,
}

impl<'a, F: FnMut(&str)> Meter<'a, F> {
    fn new(label: &'static str, total: u64, report: &'a mut F) -> Self {
        report(&format!("{}: 0%", label));
        Self { label, total, done: 0, started: Instant::now(), last: Instant::now(), report }
    }

    fn add(&mut self, bytes: u64) {
        self.done += bytes;
        if self.last.elapsed().as_millis() < 400 {
            return;
        }
        self.last = Instant::now();
        let pct = (self.done * 100).checked_div(self.total).unwrap_or(0).min(99);
        let mb_s = (self.done as f64 / 1e6) / self.started.elapsed().as_secs_f64().max(0.01);
        (self.report)(&format!(
            "{}: {}% ({:.2}/{:.2} GB, {:.0} MB/s)",
            self.label,
            pct,
            self.done as f64 / 1e9,
            self.total as f64 / 1e9,
            mb_s
        ));
    }
}

/// Read a whole snapshot and check it, without writing anywhere.
fn check_odbimg<R: Read + Seek, F: FnMut(&str)>(src: &mut R, on_progress: &mut F) -> Result<OdbimgHeader> {
    src.seek(SeekFrom::Start(0))?;
    let header = read_odbimg_header(src)?;
    let mut meter = Meter::new("Checking snapshot", header.raw_bytes, on_progress);
    walk_odbimg(src, &header, |_, chunk| {
        meter.add(match chunk {
            ChunkData::Bytes(b) => b.len() as u64,
            ChunkData::Zeros(n) => n,
        });
        Ok(())
    })?;
    Ok(header)
}

/// Write a snapshot to `dst`. Returns `(chunks, bytes written)`.
///
/// Older snapshots left out all-zero areas without recording them. For those, everything between
/// chunks is cleared so data already on the target can't show through.
fn write_odbimg<R, W, F>(src: &mut R, dst: &mut W, on_progress: &mut F) -> Result<(u64, u64)>
where
    R: Read + Seek,
    W: Write + Seek,
    F: FnMut(&str),
{
    src.seek(SeekFrom::Start(0))?;
    let header = read_odbimg_header(src)?;
    let fill_gaps = header.flags & ODBIMG_FLAG_ZERO_RECORDS == 0 && header.skipped_zero_bytes > 0;
    let total = if fill_gaps { header.disk_size } else { header.raw_bytes };
    let mut meter = Meter::new("Writing", total, on_progress);
    let mut cursor = 0u64;
    let mut written = 0u64;

    let zero_range = |dst: &mut W, from: u64, len: u64, meter: &mut Meter<'_, F>| -> Result<()> {
        let zeros = vec![0u8; ODBIMG_CHUNK_SIZE.min(len as usize)];
        dst.seek(SeekFrom::Start(from))?;
        let mut left = len;
        while left > 0 {
            let n = left.min(zeros.len() as u64) as usize;
            dst.write_all(&zeros[..n])?;
            meter.add(n as u64);
            left -= n as u64;
        }
        Ok(())
    };

    walk_odbimg(src, &header, |offset, chunk| {
        if fill_gaps && offset > cursor {
            zero_range(dst, cursor, offset - cursor, &mut meter)?;
            written += offset - cursor;
        }
        let len = match chunk {
            ChunkData::Bytes(bytes) => {
                dst.seek(SeekFrom::Start(offset))?;
                dst.write_all(bytes)
                    .with_context(|| format!("Write failed at {:.2} GB", offset as f64 / 1e9))?;
                meter.add(bytes.len() as u64);
                bytes.len() as u64
            }
            ChunkData::Zeros(n) => {
                zero_range(dst, offset, n, &mut meter)?;
                n
            }
        };
        written += len;
        cursor = offset + len;
        Ok(())
    })?;
    if fill_gaps && cursor < header.disk_size {
        zero_range(dst, cursor, header.disk_size - cursor, &mut meter)?;
        written += header.disk_size - cursor;
    }
    dst.flush()?;
    Ok((header.records, written))
}

/// Read back every chunk of a restored snapshot and compare it with the original.
fn verify_odbimg_on<R, D, F>(src: &mut R, dst: &mut D, on_progress: &mut F) -> Result<()>
where
    R: Read + Seek,
    D: Read + Seek,
    F: FnMut(&str),
{
    src.seek(SeekFrom::Start(0))?;
    let header = read_odbimg_header(src)?;
    let mut meter = Meter::new("Verifying drive", header.raw_bytes, on_progress);
    let mut actual = Vec::new();
    walk_odbimg(src, &header, |offset, chunk| {
        let len = match chunk {
            ChunkData::Bytes(b) => b.len(),
            ChunkData::Zeros(n) => n as usize,
        };
        actual.resize(len, 0);
        dst.seek(SeekFrom::Start(offset))?;
        dst.read_exact(&mut actual)
            .with_context(|| format!("Couldn't read the drive back at {:.2} GB", offset as f64 / 1e9))?;
        let matches = match chunk {
            ChunkData::Bytes(b) => actual == b,
            ChunkData::Zeros(_) => is_all_zero(&actual),
        };
        if !matches {
            bail!(
                "The drive did not store what was written at {:.2} GB. Don't rely on this drive.",
                offset as f64 / 1e9
            );
        }
        meter.add(len as u64);
        Ok(())
    })
}

/// Fast read-only GPT + APFS + ESP metadata probe for legacy uncompressed `.img` snapshots.
fn probe_raw_img_metadata(
    img_path: &Path,
) -> (Option<String>, Option<String>, Vec<String>, Option<String>, Option<String>) {
    let mut macos_version: Option<String> = None;
    let mut macos_build: Option<String> = None;
    let mut volume_names: Vec<String> = Vec::new();
    let mut bootloader_kind: Option<String> = None;
    let mut smbios_model: Option<String> = None;

    let mut f = match File::open(img_path) {
        Ok(f) => f,
        Err(_) => return (None, None, Vec::new(), None, None),
    };
    let file_len = f.metadata().map(|m| m.len()).unwrap_or(0);
    if file_len < 34 * 512 {
        return (None, None, Vec::new(), None, None);
    }

    // Read GPT header at LBA 1 (offset 512)
    let mut gpt_hdr = [0u8; 512];
    if f.seek(SeekFrom::Start(512)).is_err() || f.read_exact(&mut gpt_hdr).is_err() {
        return (None, None, Vec::new(), None, None);
    }
    if &gpt_hdr[0..8] != b"EFI PART" {
        return (None, None, Vec::new(), None, None);
    }
    let part_lba = u64::from_le_bytes(gpt_hdr[72..80].try_into().unwrap_or([0; 8]));
    let num_parts = u32::from_le_bytes(gpt_hdr[80..84].try_into().unwrap_or([0; 4])).min(128) as usize;
    let entry_size = u32::from_le_bytes(gpt_hdr[84..88].try_into().unwrap_or([0; 4])) as usize;
    if entry_size < 128 || entry_size > 1024 {
        return (None, None, Vec::new(), None, None);
    }

    let mut table = vec![0u8; num_parts * entry_size];
    if f.seek(SeekFrom::Start(part_lba.saturating_mul(512))).is_err()
        || f.read_exact(&mut table).is_err()
    {
        return (None, None, Vec::new(), None, None);
    }

    // GPT type GUIDs (mixed-endian on disk)
    const GUID_ESP: [u8; 16] = [
        0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11, 0xBA, 0x4B, 0x00, 0xA0, 0xC9, 0x3E, 0xC9, 0x3B,
    ];
    const GUID_APFS: [u8; 16] = [
        0xEF, 0x57, 0x34, 0x7C, 0x00, 0x00, 0xAA, 0x11, 0xAA, 0x11, 0x00, 0x30, 0x65, 0x43, 0xEC, 0xAC,
    ];

    let mut esp_bounds: Option<(u64, u64)> = None;
    let mut apfs_off: Option<u64> = None;

    for i in 0..num_parts {
        let e = &table[i * entry_size..(i + 1) * entry_size];
        let guid = &e[0..16];
        let first_lba = u64::from_le_bytes(e[32..40].try_into().unwrap_or([0; 8]));
        let last_lba = u64::from_le_bytes(e[40..48].try_into().unwrap_or([0; 8]));
        if first_lba == 0 || last_lba < first_lba {
            continue;
        }
        let off = first_lba.saturating_mul(512);
        let len = (last_lba - first_lba + 1).saturating_mul(512);
        if guid == GUID_ESP && esp_bounds.is_none() {
            esp_bounds = Some((off, len));
        } else if guid == GUID_APFS && apfs_off.is_none() {
            apfs_off = Some(off);
        }
    }

    if let Some((esp_off, esp_len)) = esp_bounds {
        if let Ok(ef) = File::open(img_path) {
            if let Ok(slice) = StreamSlice::new(ef, esp_off, (esp_off + esp_len).min(file_len)) {
                if let Ok(fs) = FileSystem::new(slice, FsOptions::new()) {
                    let root = fs.root_dir();
                    if let Ok(efi) = root.open_dir("EFI") {
                        let mut dirs = Vec::new();
                        for ent in efi.iter().flatten() {
                            let n = ent.file_name();
                            if n != "." && n != ".." {
                                dirs.push(n);
                            }
                        }
                        if !dirs.is_empty() {
                            bootloader_kind = Some(classify_bootloader(&dirs));
                        }
                        if let Ok(oc) = efi.open_dir("OC") {
                            if let Ok(mut cfg) = oc.open_file("config.plist") {
                                let mut xml = String::new();
                                if cfg.read_to_string(&mut xml).is_ok() {
                                    smbios_model = extract_plist_string_val(&xml, "SystemProductName");
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    if let Some(off) = apfs_off {
        if let Ok(af) = File::open(img_path) {
            if let Ok(mut apfs) = ApfsReader::open(af, off) {
                if let Ok(listing) = apfs.list_volumes() {
                    for v in &listing.volumes {
                        if !v.name.is_empty()
                            && !matches!(v.role.as_str(), "Preboot" | "Recovery" | "VM")
                        {
                            volume_names.push(v.name.clone());
                        }
                        if macos_version.is_none() && v.detected_macos_version.is_some() {
                            macos_version = v.detected_macos_version.clone();
                            macos_build = v.detected_macos_build.clone();
                        }
                    }
                }
            }
        }
    }

    (macos_version, macos_build, volume_names, bootloader_kind, smbios_model)
}

/// Lists all saved disk snapshots (`.odbimg` smart snapshots and legacy `.img` raw snapshots)
/// inside `<backup_root>/macos/`, newest first.
pub fn list_disk_snapshots(backup_root: &Path) -> Result<Vec<DiskSnapshotInfo>> {
    let macos_dir = backup_root.join("macos");
    if !macos_dir.exists() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    let mut seen_paths = std::collections::HashSet::new();

    for ent in std::fs::read_dir(&macos_dir)? {
        let ent = match ent {
            Ok(e) => e,
            Err(_) => continue,
        };
        let p = ent.path();
        if p.extension().and_then(|s| s.to_str()) == Some("json") {
            if let Ok(text) = std::fs::read_to_string(&p) {
                if let Ok(mut info) = serde_json::from_str::<DiskSnapshotInfo>(&text) {
                    if Path::new(&info.snapshot_path).is_file() {
                        if let Ok(m) = std::fs::metadata(&info.snapshot_path) {
                            info.snapshot_size_bytes = m.len();
                        }
                        // Older versions listed EFI-partition images as whole-disk snapshots
                        if info.format == FORMAT_RAW_DISK
                            && !File::open(&info.snapshot_path).is_ok_and(|mut f| is_whole_disk_image(&mut f))
                        {
                            info.format = FORMAT_RAW_PARTITION.to_string();
                            info.restorable = false;
                        }
                        seen_paths.insert(info.snapshot_path.to_ascii_lowercase());
                        out.push(info);
                    }
                }
            }
        }
    }

    // Also discover any legacy raw `.img` snapshots that do not have a `.json` manifest
    for ent in std::fs::read_dir(&macos_dir)? {
        let ent = match ent {
            Ok(e) => e,
            Err(_) => continue,
        };
        let p = ent.path();
        let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
        if ext.eq_ignore_ascii_case("img") && p.is_file() {
            let disp = p.display().to_string();
            if seen_paths.contains(&disp.to_ascii_lowercase()) {
                continue;
            }
            let sz = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            if sz == 0 {
                continue;
            }
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("snapshot").to_string();
            let modified = std::fs::metadata(&p)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let (macos_version, macos_build, volume_names, bootloader_kind, smbios_model) =
                probe_raw_img_metadata(&p);
            let whole_disk = File::open(&p).is_ok_and(|mut f| is_whole_disk_image(&mut f));
            let info = DiskSnapshotInfo {
                id: stem.clone(),
                created_at_epoch: modified,
                device_path: String::new(),
                drive_model: stem.clone(),
                format: if whole_disk { FORMAT_RAW_DISK } else { FORMAT_RAW_PARTITION }.to_string(),
                disk_size_bytes: sz,
                snapshot_size_bytes: sz,
                allocated_bytes_read: sz,
                skipped_free_bytes: 0,
                skipped_zero_bytes: 0,
                saved_chunks: 0,
                apfs_aware: false,
                macos_summary: macos_version.as_ref().map(|v| format!("macOS {}", v)),
                macos_version,
                macos_build,
                volume_names,
                bootloader_kind,
                smbios_model,
                snapshot_path: disp,
                notes: vec!["Uncompressed .img file saved without details of the original drive.".to_string()],
                drive_fingerprint: None,
                restorable: whole_disk,
            };
            // Cache probed metadata in a companion .json manifest so future refreshes are instant
            let manifest_path = macos_dir.join(format!("{}.json", stem));
            if !manifest_path.exists() {
                if let Ok(json) = serde_json::to_string_pretty(&info) {
                    let _ = std::fs::write(&manifest_path, json);
                }
            }
            out.push(info);
        }
    }

    out.sort_by(|a, b| b.created_at_epoch.cmp(&a.created_at_epoch));
    Ok(out)
}

/// Lists all saved macOS user-data folder backups (`<backup_root>/macos/<id>/backup-manifest.json`), newest first.
pub fn list_macos_user_backups(backup_root: &Path) -> Result<Vec<MacBackupSummary>> {
    let macos_dir = backup_root.join("macos");
    if !macos_dir.exists() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for ent in std::fs::read_dir(&macos_dir)? {
        let ent = match ent {
            Ok(e) => e,
            Err(_) => continue,
        };
        let p = ent.path();
        if p.is_dir() {
            let manifest = p.join("backup-manifest.json");
            if manifest.is_file() {
                if let Ok(text) = std::fs::read_to_string(&manifest) {
                    if let Ok(info) = serde_json::from_str::<MacBackupSummary>(&text) {
                        out.push(info);
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| b.created_at_epoch.cmp(&a.created_at_epoch));
    Ok(out)
}

fn dir_size_bytes(path: &Path) -> u64 {
    let mut total = 0u64;
    if let Ok(rd) = std::fs::read_dir(path) {
        for ent in rd.flatten() {
            let p = ent.path();
            if p.is_dir() {
                total = total.saturating_add(dir_size_bytes(&p));
            } else if let Ok(m) = ent.metadata() {
                total = total.saturating_add(m.len());
            }
        }
    }
    total
}

fn validate_backup_id(id: &str) -> Result<()> {
    if id.is_empty()
        || id.contains('/')
        || id.contains('\\')
        || id.contains("..")
        || id == "."
    {
        bail!("Invalid backup identifier '{}'", id);
    }
    Ok(())
}

/// Safely deletes an EFI bootloader backup folder strictly inside `<backup_root>/efi/`.
/// Returns approximate bytes freed.
pub fn delete_esp_backup(backup_root: &Path, backup_id: &str) -> Result<u64> {
    validate_backup_id(backup_id)?;
    let efi_root = backup_root.join("efi");
    let target = efi_root.join(backup_id);
    if !target.is_dir() {
        bail!("EFI backup '{}' not found", backup_id);
    }
    let canon_root = std::fs::canonicalize(&efi_root)?;
    let canon_target = std::fs::canonicalize(&target)?;
    if !canon_target.starts_with(&canon_root) || canon_target == canon_root {
        bail!("Refusing to delete path outside EFI backup directory");
    }
    let freed = dir_size_bytes(&canon_target);
    std::fs::remove_dir_all(&canon_target)?;
    Ok(freed)
}

/// Safely deletes a disk snapshot file (`.odbimg` or `.img`) and its companion `.json` manifest
/// strictly inside `<backup_root>/macos/`. Returns bytes freed.
pub fn delete_disk_snapshot(backup_root: &Path, snapshot_path: &Path) -> Result<u64> {
    let macos_root = backup_root.join("macos");
    if !snapshot_path.is_file() {
        bail!("Snapshot file '{}' not found", snapshot_path.display());
    }
    let canon_root = std::fs::canonicalize(&macos_root)?;
    let canon_target = std::fs::canonicalize(snapshot_path)?;
    if !canon_target.starts_with(&canon_root) || canon_target == canon_root {
        bail!("Refusing to delete snapshot outside Studio backups directory");
    }
    let mut freed = std::fs::metadata(&canon_target).map(|m| m.len()).unwrap_or(0);
    std::fs::remove_file(&canon_target)?;
    // Also remove companion .json manifest if present
    if let Some(stem) = canon_target.file_stem().and_then(|s| s.to_str()) {
        let manifest = canon_root.join(format!("{}.json", stem));
        if manifest.is_file() {
            freed = freed.saturating_add(std::fs::metadata(&manifest).map(|m| m.len()).unwrap_or(0));
            let _ = std::fs::remove_file(&manifest);
        }
    }
    Ok(freed)
}

/// Safely deletes a macOS user-data backup folder strictly inside `<backup_root>/macos/`.
/// Returns bytes freed.
pub fn delete_macos_user_backup(backup_root: &Path, backup_id: &str) -> Result<u64> {
    validate_backup_id(backup_id)?;
    let macos_root = backup_root.join("macos");
    let target = macos_root.join(backup_id);
    if !target.is_dir() {
        bail!("macOS user backup '{}' not found", backup_id);
    }
    let canon_root = std::fs::canonicalize(&macos_root)?;
    let canon_target = std::fs::canonicalize(&target)?;
    if !canon_target.starts_with(&canon_root) || canon_target == canon_root {
        bail!("Refusing to delete path outside macOS backup directory");
    }
    let freed = dir_size_bytes(&canon_target);
    std::fs::remove_dir_all(&canon_target)?;
    Ok(freed)
}

/// Write a whole-disk snapshot (`.odbimg` or raw `.img`) back onto a non-system drive.
///
/// The snapshot is checked from start to finish before the drive is opened, so a damaged file can't
/// leave a half-written disk. `expected` is the fingerprint of the drive the user confirmed. With
/// `verify`, everything is read back from the drive afterwards.
pub fn restore_disk_snapshot<F: FnMut(&str)>(
    device_path: &str,
    snapshot_path: &Path,
    expected: Option<&str>,
    verify: bool,
    mut on_progress: F,
) -> Result<DiskRestoreSummary> {
    let drive = safety::find_confirmed_drive(device_path, expected)?;
    if drive.is_system_disk {
        bail!(
            "SAFETY BLOCK: Refusing to restore a disk snapshot onto host system disk '{}' ({}).",
            drive.device_path,
            drive.model
        );
    }
    safety::ensure_path_not_on_drive(&drive, snapshot_path, "The snapshot")?;

    let started = Instant::now();
    let mut src = BufReader::with_capacity(
        4 * 1024 * 1024,
        File::open(snapshot_path).with_context(|| format!("Can't open snapshot {}", snapshot_path.display()))?,
    );
    let mut magic = [0u8; 8];
    let is_odbimg = src.read_exact(&mut magic).is_ok() && &magic == ODBIMG_MAGIC;

    let source_size = if is_odbimg {
        check_odbimg(&mut src, &mut on_progress)?.disk_size
    } else {
        if !is_whole_disk_image(&mut src) {
            bail!("'{}' has no partition table, so it isn't a whole-disk image. It may be a copy of a single partition. Nothing was written.", snapshot_path.display());
        }
        std::fs::metadata(snapshot_path)?.len()
    };
    if source_size > drive.size_bytes {
        bail!(
            "{} ({:.2} GB) is smaller than the disk in this snapshot ({:.2} GB). Nothing was written.",
            drive.model,
            drive.size_bytes as f64 / 1e9,
            source_size as f64 / 1e9
        );
    }

    on_progress(&format!("Locking {} ({})...", drive.device_path, drive.model));
    let mut disk = RawDisk::open(&drive)?;

    let (chunks_restored, bytes_written) = if is_odbimg {
        let written = write_odbimg(&mut src, disk.file(), &mut on_progress)?;
        disk.sync()?;
        if verify {
            verify_odbimg_on(&mut src, disk.file(), &mut on_progress)?;
        }
        written
    } else {
        let mut meter = Meter::new("Writing", source_size, &mut on_progress);
        let mut last = 0;
        crate::rawdisk::write_image(&mut src, disk.file(), source_size, &mut |done, _| {
            meter.add(done - last);
            last = done;
        })?;
        disk.sync()?;
        if verify {
            let mut meter = Meter::new("Verifying drive", source_size, &mut on_progress);
            let mut last = 0;
            crate::rawdisk::verify_image(&mut src, disk.file(), source_size, &mut |done, _| {
                meter.add(done - last);
                last = done;
            })?;
        }
        (source_size.div_ceil(4 * 1024 * 1024), source_size)
    };
    disk.finish();

    let mut notes = Vec::new();
    if !verify {
        notes.push("The drive was not read back to check it.".to_string());
    }
    if drive.size_bytes > source_size {
        notes.push(format!(
            "This drive is {:.1} GB larger than the original. The extra space is unused, and the backup partition table needs moving to the end of the drive (Disk Utility's First Aid or 'gdisk' can do this).",
            (drive.size_bytes - source_size) as f64 / 1e9
        ));
    }
    let elapsed_secs = started.elapsed().as_secs_f64();
    on_progress(&format!(
        "Restore complete: {:.2} GB written to {} in {:.1}s",
        bytes_written as f64 / 1e9,
        drive.model,
        elapsed_secs
    ));

    Ok(DiskRestoreSummary {
        device_path: drive.device_path,
        snapshot_path: snapshot_path.display().to_string(),
        format: if is_odbimg { "odbimg" } else { FORMAT_RAW_DISK }.to_string(),
        chunks_restored,
        bytes_written,
        elapsed_secs,
        verified: verify,
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn smart_odbimg_roundtrip_skips_free_and_zeros_and_verifies_crc() {
        let disk_size = 16 * 1024 * 1024u64; // 16 MiB virtual disk
        let mut orig = vec![0u8; disk_size as usize];
        // Region 1: 0..2 MiB (compressible pattern)
        for i in 0..(2 * 1024 * 1024) {
            orig[i] = ((i / 64) % 251) as u8;
        }
        // Region 2: 2..10 MiB = "unallocated APFS free space" containing stale non-zero garbage
        for i in (2 * 1024 * 1024)..(10 * 1024 * 1024) {
            orig[i] = 0xAA;
        }
        // Region 3: 10..12 MiB = allocated but all zeroes (should be zero-skipped!)
        // Region 4: 12..14 MiB = pseudo-random incompressible allocated data
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        for b in &mut orig[(12 * 1024 * 1024)..(14 * 1024 * 1024)] {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            *b = (seed >> 56) as u8;
        }
        // Region 5: 15..16 MiB = backup GPT / tail
        orig[(16 * 1024 * 1024) - 512..].fill(0x55);

        let ranges = align_and_merge_ranges(
            vec![
                (0, 2 * 1024 * 1024),
                (10 * 1024 * 1024, 14 * 1024 * 1024),
                (15 * 1024 * 1024, 16 * 1024 * 1024),
            ],
            disk_size,
        );

        let mut src = Cursor::new(orig.clone());
        let mut archive = Cursor::new(Vec::<u8>::new());
        let stats = write_smart_disk_snapshot(
            &mut src,
            &mut archive,
            disk_size,
            &ranges,
            true,
            &mut |_| {},
        )
        .unwrap();

        let archive_bytes = archive.into_inner();
        assert_eq!(stats.skipped_free_bytes, 9 * 1024 * 1024);
        assert_eq!(stats.skipped_zero_bytes, 2 * 1024 * 1024);
        // Compressed archive must be far smaller than the 16 MiB virtual disk
        assert!(
            archive_bytes.len() < 3 * 1024 * 1024,
            "expected < 3 MiB archive, got {} bytes",
            archive_bytes.len()
        );

        // Restore onto a used disk: old data must not show through where the original held zeros
        let mut restored = Cursor::new(vec![0xCCu8; disk_size as usize]);
        let mut reader = Cursor::new(archive_bytes);
        check_odbimg(&mut reader, &mut |_| {}).unwrap();
        let (chunks, bytes) = write_odbimg(&mut reader, &mut restored, &mut |_| {}).unwrap();
        verify_odbimg_on(&mut reader, &mut restored, &mut |_| {}).unwrap();
        assert_eq!(chunks, stats.saved_chunks);
        assert!(bytes > 0);

        let out = restored.into_inner();
        assert_eq!(&out[0..2 * 1024 * 1024], &orig[0..2 * 1024 * 1024]);
        assert_eq!(
            &out[10 * 1024 * 1024..14 * 1024 * 1024],
            &orig[10 * 1024 * 1024..14 * 1024 * 1024]
        );
        assert_eq!(
            &out[15 * 1024 * 1024..16 * 1024 * 1024],
            &orig[15 * 1024 * 1024..16 * 1024 * 1024]
        );
    }

    const MIB: u64 = 1024 * 1024;

    /// 4 MiB disk: data, zeros, data, zeros.
    fn sample_disk() -> Vec<u8> {
        let mut disk = vec![0u8; 4 * MIB as usize];
        disk[..MIB as usize].fill(0x5A);
        disk[2 * MIB as usize..3 * MIB as usize].fill(0xA5);
        disk
    }

    fn capture(disk: &[u8]) -> Vec<u8> {
        let size = disk.len() as u64;
        let mut out = Cursor::new(Vec::new());
        write_smart_disk_snapshot(&mut Cursor::new(disk), &mut out, size, &[(0, size)], false, &mut |_| {})
            .unwrap();
        out.into_inner()
    }

    /// Rewrite a snapshot the way versions before `ODBIMG_FLAG_ZERO_RECORDS` stored it.
    fn as_old_format(archive: &[u8]) -> Vec<u8> {
        let header = read_odbimg_header(&mut Cursor::new(archive)).unwrap();
        let mut body = Vec::new();
        let (mut at, mut kept, mut raw) = (ODBIMG_HEADER_SIZE, 0u64, 0u64);
        for _ in 0..header.records {
            let rec = &archive[at..at + ODBIMG_RECORD_SIZE];
            let raw_len = u32::from_le_bytes(rec[8..12].try_into().unwrap()) as u64;
            let len = ODBIMG_RECORD_SIZE + u32::from_le_bytes(rec[12..16].try_into().unwrap()) as usize;
            if rec[16] != CODEC_ZERO {
                body.extend_from_slice(&archive[at..at + len]);
                kept += 1;
                raw += raw_len;
            }
            at += len;
        }
        let mut out = encode_odbimg_header(
            header.disk_size,
            ODBIMG_CHUNK_SIZE as u32,
            ODBIMG_FLAG_DEFLATE,
            kept,
            raw,
            0,
            header.skipped_zero_bytes,
        )
        .to_vec();
        out.extend(body);
        out
    }

    #[test]
    fn restoring_over_a_used_disk_is_exact_for_new_and_old_snapshots() {
        let disk = sample_disk();
        let archive = capture(&disk);
        for (label, bytes) in [("new", archive.clone()), ("old", as_old_format(&archive))] {
            let mut target = Cursor::new(vec![0xCCu8; disk.len()]);
            write_odbimg(&mut Cursor::new(&bytes), &mut target, &mut |_| {}).unwrap();
            assert!(target.get_ref() == &disk, "{label} snapshot left stale data behind");
        }
    }

    #[test]
    fn damaged_or_unfinished_snapshots_are_caught_before_writing() {
        let archive = capture(&sample_disk());
        assert!(check_odbimg(&mut Cursor::new(&archive), &mut |_| {}).is_ok());

        let mut flipped = archive.clone();
        flipped[ODBIMG_HEADER_SIZE + ODBIMG_RECORD_SIZE + 4] ^= 0xFF;
        assert!(check_odbimg(&mut Cursor::new(&flipped), &mut |_| {}).is_err());

        let cut = &archive[..archive.len() - 10];
        assert!(check_odbimg(&mut Cursor::new(cut), &mut |_| {}).is_err());

        let mut out_of_range = archive.clone();
        out_of_range[ODBIMG_HEADER_SIZE..ODBIMG_HEADER_SIZE + 8].copy_from_slice(&(1u64 << 40).to_le_bytes());
        assert!(check_odbimg(&mut Cursor::new(&out_of_range), &mut |_| {}).is_err());

        let mut unfinished = archive;
        unfinished[24..32].fill(0);
        assert!(check_odbimg(&mut Cursor::new(&unfinished), &mut |_| {}).is_err());
    }

    #[test]
    fn read_back_check_notices_a_bad_drive() {
        let archive = capture(&sample_disk());
        let mut target = Cursor::new(vec![0u8; 4 * MIB as usize]);
        write_odbimg(&mut Cursor::new(&archive), &mut target, &mut |_| {}).unwrap();
        verify_odbimg_on(&mut Cursor::new(&archive), &mut target, &mut |_| {}).unwrap();
        // In an area that should be zeros
        target.get_mut()[MIB as usize + 5] = 1;
        assert!(verify_odbimg_on(&mut Cursor::new(&archive), &mut target, &mut |_| {}).is_err());
    }

    #[test]
    fn a_drive_that_stops_early_fails_the_snapshot() {
        let mut short = Cursor::new(vec![1u8; MIB as usize]);
        let mut out = Cursor::new(Vec::new());
        let r = write_smart_disk_snapshot(&mut short, &mut out, 2 * MIB, &[(0, 2 * MIB)], false, &mut |_| {});
        assert!(r.is_err());
    }

    #[test]
    fn an_efi_partition_image_is_never_offered_as_a_disk() {
        let root = std::env::temp_dir().join(format!("odb_partition_img_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("macos");
        std::fs::create_dir_all(&dir).unwrap();

        // A FAT32 boot sector ends in 55 AA just like an MBR does
        let mut fat = vec![0u8; 8192];
        fat[510] = 0x55;
        fat[511] = 0xAA;
        std::fs::write(dir.join("macos-raw_esp-stick-1.img"), &fat).unwrap();
        let mut gpt = fat.clone();
        gpt[512..520].copy_from_slice(b"EFI PART");
        std::fs::write(dir.join("macos-raw_disk-stick-2.img"), &gpt).unwrap();

        // Twice: the first pass writes manifests, the second reads them back
        for _ in 0..2 {
            let found = list_disk_snapshots(&root).unwrap();
            assert_eq!(found.len(), 2);
            for snap in found {
                assert_eq!(snap.restorable, snap.id.contains("raw_disk"), "{}", snap.id);
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn failed_backups_leave_nothing_behind() {
        let path = std::env::temp_dir().join(format!("odb_partial_{}.img", std::process::id()));
        let temp = {
            let (partial, _file) = PartialFile::create(&path).unwrap();
            assert!(partial.temp_path().exists());
            partial.temp_path().to_path_buf()
        };
        assert!(!temp.exists() && !path.exists());

        let (partial, file) = PartialFile::create(&path).unwrap();
        drop(file);
        partial.keep(&path).unwrap();
        assert!(path.exists() && !temp.exists());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn sandboxed_backup_deletion_works_and_blocks_traversal() {
        let root = std::env::temp_dir().join("odb_backup_del_test");
        let _ = std::fs::remove_dir_all(&root);
        let efi_dir = root.join("efi/efi-test-123");
        let mac_dir = root.join("macos");
        std::fs::create_dir_all(&efi_dir).unwrap();
        std::fs::create_dir_all(&mac_dir).unwrap();
        std::fs::write(efi_dir.join("manifest.json"), b"{}").unwrap();

        let snap = mac_dir.join("snap-1.odbimg");
        let snap_json = mac_dir.join("snap-1.json");
        std::fs::write(&snap, vec![1u8; 4096]).unwrap();
        std::fs::write(&snap_json, b"{}").unwrap();

        // Path traversal must be rejected
        assert!(delete_esp_backup(&root, "../macos").is_err());
        assert!(delete_disk_snapshot(&root, &efi_dir.join("manifest.json")).is_err());

        // Valid deletions succeed and free bytes
        let freed_efi = delete_esp_backup(&root, "efi-test-123").unwrap();
        assert!(freed_efi > 0 && !efi_dir.exists());

        let freed_snap = delete_disk_snapshot(&root, &snap).unwrap();
        assert!(freed_snap >= 4096 && !snap.exists() && !snap_json.exists());

        let _ = std::fs::remove_dir_all(&root);
    }
}
