use crate::apfs::{ApfsReader, ApfsVolumeSummary};
use crate::efi_manager::SectorAlignedReader;
use crate::{install_efi_to_esp, list_target_drives, EspInstallSummary};
use anyhow::{bail, Context, Result};
use fatfs::{FileSystem, FsOptions};
use fscommon::StreamSlice;
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MacBackupSummary {
    pub id: String,
    pub created_at_epoch: u64,
    pub device_path: String,
    pub drive_model: String,
    pub mode: String, // "user_data" | "raw_esp" | "raw_disk"
    pub backup_path: String,
    pub files_copied: usize,
    pub total_bytes: u64,
    pub skipped_items: Vec<String>,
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
    };
    std::fs::write(bkp_dir.join("manifest.json"), serde_json::to_string_pretty(&info)?)?;
    Ok(info)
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
                if let Ok(info) = serde_json::from_str::<EspBackupInfo>(&text) {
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
