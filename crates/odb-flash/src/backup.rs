use crate::apfs::{ApfsReader, ApfsVolumeSummary};
use crate::efi_manager::SectorAlignedReader;
use crate::{install_efi_to_esp, list_target_drives, EspInstallSummary};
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
    pub skipped_items: Vec<String>,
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskRestoreSummary {
    pub device_path: String,
    pub snapshot_path: String,
    pub format: String,
    pub chunks_restored: u64,
    pub bytes_written: u64,
    pub elapsed_secs: f64,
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
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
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
    let drives = list_target_drives()?;
    let drive = drives
        .into_iter()
        .find(|d| d.device_path.eq_ignore_ascii_case(device_path))
        .with_context(|| format!("Drive '{}' not found", device_path))?;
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

/// Restore a previously saved EFI bootloader backup back onto a non-system drive's ESP.
pub fn restore_esp_bootloader(device_path: &str, backup_dir: &Path) -> Result<EspInstallSummary> {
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
    install_efi_to_esp(device_path, &src)
}

fn sanitize_rel_filename(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '\0'..='\x1f' => '_',
            _ => c,
        })
        .collect()
}

fn export_apfs_dir_recursive<R: Read + Seek, F: FnMut(&str)>(
    apfs: &mut ApfsReader<R>,
    vol: &ApfsVolumeSummary,
    apfs_path: &str,
    host_dest: &Path,
    files_copied: &mut usize,
    total_bytes: &mut u64,
    skipped: &mut Vec<String>,
    max_file_bytes: usize,
    max_total_bytes: u64,
    depth: u8,
    on_progress: &mut F,
) {
    if depth > 8 || *total_bytes >= max_total_bytes {
        return;
    }
    let entries = match apfs.list_dir_by_path(vol, apfs_path) {
        Ok(e) => e,
        Err(_) => return,
    };
    let _ = std::fs::create_dir_all(host_dest);

    for ent in entries {
        if *total_bytes >= max_total_bytes {
            skipped.push(format!("Stopped at {} MB safety cap", max_total_bytes / (1024 * 1024)));
            return;
        }
        // Skip massive transient macOS caches & Trash directories during user-data backup
        let lo = ent.name.to_ascii_lowercase();
        if matches!(
            lo.as_str(),
            "caches" | ".trash" | ".trashes" | "cache" | "node_modules" | ".spotlight-v100" | ".fseventsd"
        ) {
            skipped.push(format!("{}/{} (cache/trash skipped)", apfs_path, ent.name));
            continue;
        }
        let child_apfs = if apfs_path == "/" {
            format!("/{}", ent.name)
        } else {
            format!("{}/{}", apfs_path, ent.name)
        };
        let safe_name = sanitize_rel_filename(&ent.name);
        if safe_name.is_empty() || safe_name == "." || safe_name == ".." {
            continue;
        }
        let child_host = host_dest.join(&safe_name);

        if ent.kind == "dir" {
            export_apfs_dir_recursive(
                apfs,
                vol,
                &child_apfs,
                &child_host,
                files_copied,
                total_bytes,
                skipped,
                max_file_bytes,
                max_total_bytes,
                depth + 1,
                on_progress,
            );
        } else if ent.kind == "file" {
            match apfs.read_file_bytes_by_path(vol, &child_apfs, max_file_bytes) {
                Ok((_, actual_size, bytes)) => {
                    if actual_size > max_file_bytes as u64 {
                        skipped.push(format!(
                            "{} ({:.1} MB > {} MB single-file cap)",
                            child_apfs,
                            actual_size as f64 / 1e6,
                            max_file_bytes / (1024 * 1024)
                        ));
                        continue;
                    }
                    if std::fs::write(&child_host, &bytes).is_ok() {
                        *files_copied += 1;
                        *total_bytes += bytes.len() as u64;
                        if *files_copied % 25 == 0 {
                            on_progress(&format!(
                                "Backed up {} files ({:.1} MB): {}",
                                *files_copied,
                                *total_bytes as f64 / 1e6,
                                child_apfs
                            ));
                        }
                    }
                }
                Err(_) => {
                    skipped.push(format!("{} (unreadable/compressed)", child_apfs));
                }
            }
        }
    }
}

/// Back up a macOS drive safely before bootloader or OS upgrade operations.
/// Modes:
/// - `"user_data"`: Exports `/Users/<user>` (Desktop, Documents, Downloads, dotfiles, Clover/EFI backups, etc.),
///   plus `/System/Library/CoreServices/SystemVersion.plist` and `/Library/Extensions` from APFS read-only.
/// - `"raw_esp"`: Byte-for-byte `.img` snapshot of the drive's EFI System Partition.
/// - `"raw_disk"`: Full sector-by-sector `.img` image of the drive (requires destination space >= drive size).
pub fn backup_macos_drive<F: FnMut(&str)>(
    device_path: &str,
    mode: &str,
    dest_root: &Path,
    mut on_progress: F,
) -> Result<MacBackupSummary> {
    let drives = list_target_drives()?;
    let drive = drives
        .into_iter()
        .find(|d| d.device_path.eq_ignore_ascii_case(device_path))
        .with_context(|| format!("Drive '{}' not found", device_path))?;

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
            let mut dst = File::create(&out_path)?;
            let stats = write_smart_disk_snapshot(
                &mut src,
                &mut dst,
                drive.size_bytes,
                &read_ranges,
                apfs_aware,
                &mut on_progress,
            )?;
            let snapshot_size = std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
            notes.push(format!(
                "Compressed {:.2} GB disk -> {:.2} GB .odbimg ({} CRC32-verified chunks, {:.1}s).",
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
            };
            let _ = std::fs::write(&manifest_path, serde_json::to_string_pretty(&snap_info)?);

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

            let mut src = OpenOptions::new().read(true).open(&drive.device_path).with_context(|| {
                format!(
                    "Cannot open '{}' raw for snapshot — relaunch OpenDarwinBoot as Administrator.",
                    drive.device_path
                )
            })?;
            src.seek(SeekFrom::Start(start_off))?;
            let mut dst = File::create(&out_img)?;
            let mut buf = vec![0u8; 4 * 1024 * 1024]; // 4 MiB sector-aligned chunks
            let mut written = 0u64;
            let mut last_pct = 999u64;

            while written < total_len {
                let want = (buf.len() as u64).min(total_len - written) as usize;
                let n = src.read(&mut buf[..want])?;
                if n == 0 {
                    break;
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
            dst.flush()?;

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
                notes: vec![format!("Exact byte-for-byte {} snapshot saved.", mode)],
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

            let mut files_copied = 0usize;
            let mut total_bytes = 0u64;
            let mut skipped = Vec::new();
            let mut notes = Vec::new();
            let max_file_bytes = 64 * 1024 * 1024; // 64 MiB per-file safety cap
            let max_total_bytes = 4 * 1024 * 1024 * 1024u64; // 4 GiB total safety cap

            // Save SystemVersion.plist if present
            if let Some(sys_vol) = listing.volumes.iter().find(|v| v.role == "System").cloned() {
                if let Ok((_, _, bytes)) =
                    apfs.read_file_bytes_by_path(&sys_vol, "/System/Library/CoreServices/SystemVersion.plist", 65536)
                {
                    let _ = std::fs::write(out_dir.join("SystemVersion.plist"), &bytes);
                    files_copied += 1;
                    total_bytes += bytes.len() as u64;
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
            let users = apfs.list_dir_by_path(&data_vol, "/Users").unwrap_or_default();
            for u in users {
                if u.kind != "dir" || u.name == "Shared" || u.name.starts_with('.') {
                    continue;
                }
                let home_apfs = format!("/Users/{}", u.name);
                let home_host = out_dir.join("Users").join(sanitize_rel_filename(&u.name));
                let _ = std::fs::create_dir_all(&home_host);
                on_progress(&format!("Backing up home directory {}...", home_apfs));

                // Export top-level dotfiles + high-value folders (Desktop, Documents, Downloads, .ssh, Clover/EFI backups, Sites)
                let home_entries = apfs.list_dir_by_path(&data_vol, &home_apfs).unwrap_or_default();
                for he in home_entries {
                    let lo = he.name.to_ascii_lowercase();
                    let child_apfs = format!("{}/{}", home_apfs, he.name);
                    let child_host = home_host.join(sanitize_rel_filename(&he.name));
                    if he.kind == "file" {
                        if let Ok((_, sz, bytes)) = apfs.read_file_bytes_by_path(&data_vol, &child_apfs, max_file_bytes) {
                            if sz <= max_file_bytes as u64 && std::fs::write(&child_host, &bytes).is_ok() {
                                files_copied += 1;
                                total_bytes += bytes.len() as u64;
                            }
                        }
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
                                &mut files_copied,
                                &mut total_bytes,
                                &mut skipped,
                                max_file_bytes,
                                max_total_bytes,
                                0,
                                &mut on_progress,
                            );
                        } else {
                            skipped.push(format!("{}/ (non-essential bulk folder skipped in quick user backup)", child_apfs));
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
                files_copied,
                total_bytes,
                skipped_items: skipped.into_iter().take(50).collect(),
                notes,
            };
            let _ = std::fs::write(
                out_dir.join("backup-manifest.json"),
                serde_json::to_string_pretty(&summary)?,
            );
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
    codec: u8, // 0 = raw, 1 = deflate
    payload: Vec<u8>,
    was_zero: bool,
}

fn compress_chunk_worker(disk_offset: u64, raw: Vec<u8>) -> CompressedChunk {
    let raw_len = raw.len() as u32;
    if is_all_zero(&raw) {
        return CompressedChunk {
            disk_offset,
            raw_len,
            raw_crc32: 0,
            codec: 0,
            payload: Vec::new(),
            was_zero: true,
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
                    codec: 1,
                    payload: compressed,
                    was_zero: false,
                };
            }
        }
    }
    CompressedChunk {
        disk_offset,
        raw_len,
        raw_crc32,
        codec: 0,
        payload: raw,
        was_zero: false,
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
    let flags = ODBIMG_FLAG_DEFLATE | if apfs_aware { ODBIMG_FLAG_APFS_SPACEMAN } else { 0 };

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
            if ch.was_zero {
                *skipped_zero_bytes += ch.raw_len as u64;
                continue;
            }
            let mut rec_hdr = [0u8; 24];
            rec_hdr[0..8].copy_from_slice(&ch.disk_offset.to_le_bytes());
            rec_hdr[8..12].copy_from_slice(&ch.raw_len.to_le_bytes());
            rec_hdr[12..16].copy_from_slice(&(ch.payload.len() as u32).to_le_bytes());
            rec_hdr[16] = ch.codec;
            rec_hdr[20..24].copy_from_slice(&ch.raw_crc32.to_le_bytes());
            out.write_all(&rec_hdr)?;
            out.write_all(&ch.payload)?;
            *saved_chunks += 1;
            *raw_saved_bytes += ch.raw_len as u64;
            *bytes_compressed_written += 24 + ch.payload.len() as u64;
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
            if filled == 0 {
                break;
            }
            buf.truncate(filled);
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

fn restore_odbimg_to_stream<R: Read, W: Write + Seek, F: FnMut(&str)>(
    src: &mut R,
    dst: &mut W,
    target_disk_size: u64,
    on_progress: &mut F,
) -> Result<(u64, u64)> {
    let mut hdr = [0u8; ODBIMG_HEADER_SIZE];
    src.read_exact(&mut hdr)
        .context("Failed to read ODBIMG01 snapshot header")?;
    if &hdr[0..8] != ODBIMG_MAGIC {
        bail!("Invalid snapshot header (expected ODBIMG01 magic)");
    }
    let snap_disk_size = u64::from_le_bytes(hdr[8..16].try_into().unwrap());
    let expected_chunks = u64::from_le_bytes(hdr[24..32].try_into().unwrap());
    let expected_raw_bytes = u64::from_le_bytes(hdr[32..40].try_into().unwrap());

    if target_disk_size > 0 && target_disk_size < snap_disk_size {
        bail!(
            "Target drive ({:.2} GB) is smaller than snapshot source disk ({:.2} GB)",
            target_disk_size as f64 / 1e9,
            snap_disk_size as f64 / 1e9
        );
    }

    let started = Instant::now();
    let mut last_report = Instant::now();
    let mut chunks_restored: u64 = 0;
    let mut bytes_written: u64 = 0;
    let mut rec_hdr = [0u8; 24];

    loop {
        match src.read_exact(&mut rec_hdr) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.into()),
        }
        let disk_offset = u64::from_le_bytes(rec_hdr[0..8].try_into().unwrap());
        let raw_len = u32::from_le_bytes(rec_hdr[8..12].try_into().unwrap()) as usize;
        let stored_len = u32::from_le_bytes(rec_hdr[12..16].try_into().unwrap()) as usize;
        let codec = rec_hdr[16];
        let expected_crc = u32::from_le_bytes(rec_hdr[20..24].try_into().unwrap());

        if raw_len == 0 || raw_len > 16 * 1024 * 1024 || stored_len > 16 * 1024 * 1024 {
            bail!("Corrupt snapshot chunk header at disk offset 0x{:x}", disk_offset);
        }

        let mut stored = vec![0u8; stored_len];
        src.read_exact(&mut stored)?;

        let raw_buf = match codec {
            0 => stored,
            1 => {
                let mut dec = DeflateDecoder::new(&stored[..]);
                let mut out = Vec::with_capacity(raw_len);
                dec.read_to_end(&mut out)?;
                out
            }
            other => bail!("Unsupported snapshot chunk codec: {}", other),
        };
        if raw_buf.len() != raw_len {
            bail!(
                "Snapshot chunk length mismatch at 0x{:x}: got {} expected {}",
                disk_offset,
                raw_buf.len(),
                raw_len
            );
        }
        let actual_crc = crc32fast::hash(&raw_buf);
        if actual_crc != expected_crc {
            bail!(
                "Snapshot CRC32 mismatch at 0x{:x}: got 0x{:08x} expected 0x{:08x} (snapshot may be corrupted)",
                disk_offset,
                actual_crc,
                expected_crc
            );
        }

        dst.seek(SeekFrom::Start(disk_offset))?;
        dst.write_all(&raw_buf)?;
        chunks_restored += 1;
        bytes_written += raw_buf.len() as u64;

        if last_report.elapsed().as_millis() >= 400 {
            last_report = Instant::now();
            let pct = if expected_raw_bytes > 0 {
                ((bytes_written * 100) / expected_raw_bytes).min(99)
            } else if expected_chunks > 0 {
                ((chunks_restored * 100) / expected_chunks).min(99)
            } else {
                0
            };
            let mb_s = (bytes_written as f64 / 1e6) / started.elapsed().as_secs_f64().max(0.01);
            on_progress(&format!(
                "Restoring snapshot: {}% — {:.2}/{:.2} GB written ({:.0} MB/s, CRC32 verified)",
                pct,
                bytes_written as f64 / 1e9,
                expected_raw_bytes as f64 / 1e9,
                mb_s
            ));
        }
    }

    if expected_chunks > 0 && chunks_restored != expected_chunks {
        bail!(
            "Snapshot appears truncated: restored {} chunks, header expected {}",
            chunks_restored,
            expected_chunks
        );
    }

    dst.flush()?;
    Ok((chunks_restored, bytes_written))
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
            let info = DiskSnapshotInfo {
                id: stem.clone(),
                created_at_epoch: modified,
                device_path: String::new(),
                drive_model: stem.clone(),
                format: "raw_img".to_string(),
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
                notes: vec!["Legacy uncompressed raw .img disk snapshot.".to_string()],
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

#[cfg(target_os = "windows")]
fn open_raw_disk_for_restore(device_path: &str) -> Result<File> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::FromRawHandle;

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
    }

    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const FILE_SHARE_READ: u32 = 0x0000_0001;
    const FILE_SHARE_WRITE: u32 = 0x0000_0002;
    const OPEN_EXISTING: u32 = 3;
    const FILE_FLAG_WRITE_THROUGH: u32 = 0x8000_0000;
    const INVALID_HANDLE: isize = -1;
    const FSCTL_LOCK_VOLUME: u32 = 0x0009_0018;
    const FSCTL_DISMOUNT_VOLUME: u32 = 0x0009_0020;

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
            "Failed to open '{}' for raw restore (run as Administrator): {}",
            device_path,
            std::io::Error::last_os_error()
        );
    }
    let mut bytes_ret = 0u32;
    unsafe {
        DeviceIoControl(
            handle,
            FSCTL_LOCK_VOLUME,
            core::ptr::null_mut(),
            0,
            core::ptr::null_mut(),
            0,
            &mut bytes_ret,
            core::ptr::null_mut(),
        );
        DeviceIoControl(
            handle,
            FSCTL_DISMOUNT_VOLUME,
            core::ptr::null_mut(),
            0,
            core::ptr::null_mut(),
            0,
            &mut bytes_ret,
            core::ptr::null_mut(),
        );
    }
    Ok(unsafe { File::from_raw_handle(handle) })
}

#[cfg(target_os = "windows")]
fn finalize_raw_disk_restore(disk_file: File) {
    use std::os::windows::io::IntoRawHandle;
    #[link(name = "kernel32")]
    extern "system" {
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
    const IOCTL_DISK_UPDATE_PROPERTIES: u32 = 0x0007_0140;
    let raw_h = disk_file.into_raw_handle();
    let mut bytes_ret = 0u32;
    unsafe {
        DeviceIoControl(
            raw_h,
            IOCTL_DISK_UPDATE_PROPERTIES,
            core::ptr::null_mut(),
            0,
            core::ptr::null_mut(),
            0,
            &mut bytes_ret,
            core::ptr::null_mut(),
        );
        CloseHandle(raw_h);
    }
}

#[cfg(not(target_os = "windows"))]
fn open_raw_disk_for_restore(device_path: &str) -> Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(device_path)
        .with_context(|| format!("Failed to open '{}' for raw restore (run as root)", device_path))
}

#[cfg(not(target_os = "windows"))]
fn finalize_raw_disk_restore(disk_file: File) {
    let _ = disk_file.sync_all();
}

/// Restores a saved `.odbimg` (CRC32-verified sparse compressed) or legacy `.img` snapshot
/// back onto a non-system target physical drive.
pub fn restore_disk_snapshot<F: FnMut(&str)>(
    device_path: &str,
    snapshot_path: &Path,
    mut on_progress: F,
) -> Result<DiskRestoreSummary> {
    let drives = list_target_drives()?;
    let drive = drives
        .into_iter()
        .find(|d| d.device_path.eq_ignore_ascii_case(device_path))
        .with_context(|| format!("Target drive '{}' not found", device_path))?;
    if drive.is_system_disk {
        bail!(
            "SAFETY BLOCK: Refusing to restore a disk snapshot onto host system disk '{}' ({}).",
            drive.device_path,
            drive.model
        );
    }
    if !snapshot_path.is_file() {
        bail!("Snapshot file '{}' not found", snapshot_path.display());
    }

    let started = Instant::now();
    let mut probe = File::open(snapshot_path)?;
    let mut magic = [0u8; 8];
    let is_odbimg = probe.read_exact(&mut magic).is_ok() && &magic == ODBIMG_MAGIC;
    drop(probe);

    on_progress(&format!(
        "Locking {} ({}) for snapshot restore...",
        drive.device_path, drive.model
    ));
    let mut disk_file = open_raw_disk_for_restore(&drive.device_path)?;

    let (format, chunks_restored, bytes_written) = if is_odbimg {
        let mut src = BufReader::with_capacity(4 * 1024 * 1024, File::open(snapshot_path)?);
        let (chunks, bytes) =
            restore_odbimg_to_stream(&mut src, &mut disk_file, drive.size_bytes, &mut on_progress)?;
        ("odbimg".to_string(), chunks, bytes)
    } else {
        let snap_len = std::fs::metadata(snapshot_path)?.len();
        if snap_len > drive.size_bytes {
            bail!(
                "Raw snapshot ({:.2} GB) exceeds target drive size ({:.2} GB)",
                snap_len as f64 / 1e9,
                drive.size_bytes as f64 / 1e9
            );
        }
        let mut src = File::open(snapshot_path)?;
        let mut buf = vec![0u8; 4 * 1024 * 1024];
        let mut written = 0u64;
        let mut chunks = 0u64;
        let mut last_report = Instant::now();
        disk_file.seek(SeekFrom::Start(0))?;
        loop {
            let n = src.read(&mut buf)?;
            if n == 0 {
                break;
            }
            let write_len = ((n + 511) / 512) * 512;
            if write_len > n {
                buf[n..write_len].fill(0);
            }
            disk_file.write_all(&buf[..write_len])?;
            written += n as u64;
            chunks += 1;
            if last_report.elapsed().as_millis() >= 400 {
                last_report = Instant::now();
                let pct = if snap_len > 0 { ((written * 100) / snap_len).min(99) } else { 100 };
                on_progress(&format!(
                    "Restoring raw .img: {}% ({:.2}/{:.2} GB)",
                    pct,
                    written as f64 / 1e9,
                    snap_len as f64 / 1e9
                ));
            }
        }
        disk_file.flush()?;
        ("raw_img".to_string(), chunks, written)
    };

    finalize_raw_disk_restore(disk_file);
    let elapsed_secs = started.elapsed().as_secs_f64();
    on_progress(&format!(
        "Restore complete: {:.2} GB written to {} in {:.1}s",
        bytes_written as f64 / 1e9,
        drive.device_path,
        elapsed_secs
    ));

    Ok(DiskRestoreSummary {
        device_path: drive.device_path,
        snapshot_path: snapshot_path.display().to_string(),
        format,
        chunks_restored,
        bytes_written,
        elapsed_secs,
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

        // Restore into a fresh buffer and verify every allocated range matches bit-for-bit
        let mut restored = Cursor::new(vec![0u8; disk_size as usize]);
        let mut reader = Cursor::new(archive_bytes);
        let (chunks, bytes) =
            restore_odbimg_to_stream(&mut reader, &mut restored, disk_size, &mut |_| {}).unwrap();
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
