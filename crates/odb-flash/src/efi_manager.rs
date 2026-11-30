use crate::apfs::{format_hex_dump, ApfsContainerListing, ApfsDirEntry, ApfsFilePreview, ApfsReader};
use crate::{list_target_drives, run_hidden_powershell};
use anyhow::{bail, Context, Result};
use fatfs::{FileSystem, FsOptions};
use fscommon::StreamSlice;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// 4096-byte sector-aligned, 64 KiB block-cached reader wrapper so Windows raw disk handles
/// (`\\.\PhysicalDriveN`) never fail with `ERROR_INVALID_PARAMETER` (os error 87) on unaligned
/// or sub-sector reads from `fatfs` or `ApfsReader`.
pub struct SectorAlignedReader<R: Read + Seek> {
    inner: R,
    pos: u64,
    total_len: Option<u64>,
    cache: HashMap<u64, Vec<u8>>,
}

const ALIGN_BLOCK: u64 = 65536; // 64 KiB (exact multiple of both 512 and 4096 bytes)

impl<R: Read + Seek> SectorAlignedReader<R> {
    pub fn new(inner: R, total_len: Option<u64>) -> Self {
        Self {
            inner,
            pos: 0,
            total_len,
            cache: HashMap::new(),
        }
    }

    fn fetch_block(&mut self, blk_idx: u64) -> std::io::Result<&[u8]> {
        if !self.cache.contains_key(&blk_idx) {
            if self.cache.len() >= 128 {
                self.cache.clear();
            }
            let off = blk_idx * ALIGN_BLOCK;
            self.inner.seek(SeekFrom::Start(off))?;
            let mut buf = vec![0u8; ALIGN_BLOCK as usize];
            let mut got = 0usize;
            while got < buf.len() {
                match self.inner.read(&mut buf[got..]) {
                    Ok(0) => break,
                    Ok(n) => got += n,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => {
                        if got > 0 {
                            break;
                        }
                        return Err(e);
                    }
                }
            }
            buf.truncate(got);
            self.cache.insert(blk_idx, buf);
        }
        Ok(self.cache.get(&blk_idx).map(|v| v.as_slice()).unwrap_or(&[]))
    }
}

impl<R: Read + Seek> Read for SectorAlignedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let cur_pos = self.pos;
        let total_len = self.total_len;
        if let Some(lim) = total_len {
            if cur_pos >= lim {
                return Ok(0);
            }
        }
        let blk_idx = cur_pos / ALIGN_BLOCK;
        let in_blk = (cur_pos % ALIGN_BLOCK) as usize;
        let blk = self.fetch_block(blk_idx)?;
        if in_blk >= blk.len() {
            return Ok(0);
        }
        let avail = blk.len() - in_blk;
        let mut to_copy = avail.min(buf.len());
        if let Some(lim) = total_len {
            to_copy = to_copy.min((lim - cur_pos) as usize);
        }
        buf[..to_copy].copy_from_slice(&blk[in_blk..in_blk + to_copy]);
        self.pos = cur_pos + to_copy as u64;
        Ok(to_copy)
    }
}

impl<R: Read + Seek> Seek for SectorAlignedReader<R> {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let next: i128 = match pos {
            SeekFrom::Start(o) => o as i128,
            SeekFrom::Current(d) => self.pos as i128 + d as i128,
            SeekFrom::End(d) => {
                let end = self.total_len.ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::Unsupported, "Unknown raw disk end")
                })?;
                end as i128 + d as i128
            }
        };
        if next < 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Negative seek",
            ));
        }
        self.pos = next as u64;
        Ok(self.pos)
    }
}

impl<R: Read + Seek> Write for SectorAlignedReader<R> {
    fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "Read-only aligned disk reader",
        ))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EspBootConfigSummary {
    pub has_opencore: bool,
    pub has_apple_efi: bool,
    pub smbios_model: Option<String>,
    pub boot_args: Option<String>,
    pub csr_active_config_b64: Option<String>,
    pub secure_boot_model: Option<String>,
    pub kexts: Vec<String>,
    pub ssdts: Vec<String>,
    pub drivers: Vec<String>,
    pub top_level_efi_dirs: Vec<String>,
    pub raw_config_plist_preview: Option<String>,
    pub access_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BootConfigPatch {
    pub boot_args: Option<String>,
    pub smbios_model: Option<String>,
    pub secure_boot_model: Option<String>,
    pub csr_active_config_b64: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BootConfigEditResult {
    pub device_path: String,
    pub backup_path: String,
    pub updated_fields: Vec<String>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriveBrowseResult {
    pub device_path: String,
    pub partition_number: u32,
    pub filesystem_kind: String,
    pub path: String,
    pub entries: Vec<ApfsDirEntry>,
    pub apfs_container: Option<ApfsContainerListing>,
    #[serde(default)]
    pub selected_volume_index: Option<usize>,
    pub note: String,
}

fn extract_xml_tag_after_key(xml: &str, key: &str, tag: &str) -> Option<String> {
    let needle = format!("<key>{}</key>", key);
    let idx = xml.find(&needle)?;
    let rest = &xml[idx + needle.len()..];
    let open = format!("<{}>", tag);
    let close = format!("</{}>", tag);
    let s1 = rest.find(&open)?;
    let s2 = rest[s1 + open.len()..].find(&close)?;
    Some(rest[s1 + open.len()..s1 + open.len() + s2].trim().to_string())
}

fn replace_xml_tag_after_key(xml: &str, key: &str, tag: &str, new_val: &str) -> Option<String> {
    let needle = format!("<key>{}</key>", key);
    let idx = xml.find(&needle)?;
    let rest_start = idx + needle.len();
    let rest = &xml[rest_start..];
    let open = format!("<{}>", tag);
    let close = format!("</{}>", tag);
    let s1 = rest.find(&open)?;
    let val_start = rest_start + s1 + open.len();
    let s2 = xml[val_start..].find(&close)?;
    let val_end = val_start + s2;
    let mut out = String::with_capacity(xml.len() + new_val.len());
    out.push_str(&xml[..val_start]);
    out.push_str(new_val);
    out.push_str(&xml[val_end..]);
    Some(out)
}

pub fn parse_opencore_plist_summary(xml: &str) -> (Option<String>, Option<String>, Option<String>, Option<String>) {
    let smbios = extract_xml_tag_after_key(xml, "SystemProductName", "string");
    let boot_args = extract_xml_tag_after_key(xml, "boot-args", "string");
    let csr = extract_xml_tag_after_key(xml, "csr-active-config", "data");
    let sbm = extract_xml_tag_after_key(xml, "SecureBootModel", "string");
    (smbios, boot_args, csr, sbm)
}

fn list_fat_dir_names<T: fatfs::ReadWriteSeek>(dir: &fatfs::Dir<'_, T>) -> Vec<String> {
    let mut out = Vec::new();
    for entry in dir.iter().flatten() {
        let name = entry.file_name();
        if name != "." && name != ".." {
            out.push(name);
        }
    }
    out.sort();
    out
}

/// Read-only inspection of a drive's FAT32 EFI System Partition (ESP), parsing OpenCore's
/// `config.plist`, installed kexts, ACPI SSDTs, and UEFI drivers.
pub fn inspect_esp_filesystem(device_path: &str) -> Result<EspBootConfigSummary> {
    let drives = list_target_drives()?;
    let drive = drives
        .into_iter()
        .find(|d| d.device_path.eq_ignore_ascii_case(device_path))
        .with_context(|| format!("Drive '{}' not found", device_path))?;

    let esp = drive
        .partitions
        .iter()
        .find(|p| p.is_efi)
        .with_context(|| format!("No EFI System Partition found on '{}'", device_path))?;

    // Path 1: Mounted drive letter if already mounted
    if let Some(ref letter) = esp.drive_letter {
        let root = PathBuf::from(format!("{}:\\", letter));
        return inspect_mounted_esp_dir(&root, format!("Read mounted ESP at {}:\\", letter));
    }

    // Path 2: Direct read-only raw FAT32 read via SectorAlignedReader + StreamSlice (requires Admin/root)
    match OpenOptions::new().read(true).open(&drive.device_path) {
        Ok(file) => {
            let aligned = SectorAlignedReader::new(file, Some(drive.size_bytes));
            let slice = StreamSlice::new(aligned, esp.offset_bytes, esp.offset_bytes + esp.size_bytes)
                .context("Failed to slice ESP partition bounds")?;
            let fs = FileSystem::new(slice, FsOptions::new())
                .context("Failed to mount FAT32 EFI System Partition read-only")?;
            let root = fs.root_dir();

            let mut top_dirs = Vec::new();
            let mut has_oc = false;
            let mut has_apple = false;
            let mut kexts = Vec::new();
            let mut ssdts = Vec::new();
            let mut drivers = Vec::new();
            let mut plist_text = None;

            if let Ok(efi_dir) = root.open_dir("EFI") {
                top_dirs = list_fat_dir_names(&efi_dir);
                has_oc = top_dirs.iter().any(|n| n.eq_ignore_ascii_case("OC"));
                has_apple = top_dirs.iter().any(|n| n.eq_ignore_ascii_case("APPLE"));
                if let Ok(oc_dir) = efi_dir.open_dir("OC") {
                    if let Ok(kdir) = oc_dir.open_dir("Kexts") {
                        kexts = list_fat_dir_names(&kdir);
                    }
                    if let Ok(adir) = oc_dir.open_dir("ACPI") {
                        ssdts = list_fat_dir_names(&adir);
                    }
                    if let Ok(ddir) = oc_dir.open_dir("Drivers") {
                        drivers = list_fat_dir_names(&ddir);
                    }
                    if let Ok(mut cfg) = oc_dir.open_file("config.plist") {
                        let mut buf = Vec::new();
                        let _ = cfg.read_to_end(&mut buf);
                        plist_text = Some(String::from_utf8_lossy(&buf).to_string());
                    }
                }
            }

            let (smbios, boot_args, csr, sbm) = plist_text
                .as_deref()
                .map(parse_opencore_plist_summary)
                .unwrap_or((None, None, None, None));

            Ok(EspBootConfigSummary {
                has_opencore: has_oc,
                has_apple_efi: has_apple,
                smbios_model: smbios,
                boot_args,
                csr_active_config_b64: csr,
                secure_boot_model: sbm,
                kexts,
                ssdts,
                drivers,
                top_level_efi_dirs: top_dirs,
                raw_config_plist_preview: plist_text.map(|s| s.chars().take(12000).collect()),
                access_note: format!(
                    "Read raw FAT32 ESP directly from {} Partition {} (read-only).",
                    drive.device_path, esp.partition_number
                ),
            })
        }
        Err(e) => Ok(EspBootConfigSummary {
            has_opencore: false,
            has_apple_efi: false,
            smbios_model: None,
            boot_args: None,
            csr_active_config_b64: None,
            secure_boot_model: None,
            kexts: Vec::new(),
            ssdts: Vec::new(),
            drivers: Vec::new(),
            top_level_efi_dirs: Vec::new(),
            raw_config_plist_preview: None,
            access_note: format!(
                "EFI System Partition detected (Partition {}, {:.0} MB). Click 'Relaunch as Administrator' to read raw FAT32 EFI & APFS filesystems ({}).",
                esp.partition_number,
                esp.size_bytes as f64 / 1e6,
                e
            ),
        }),
    }
}

fn inspect_mounted_esp_dir(root: &Path, note: String) -> Result<EspBootConfigSummary> {
    let efi = root.join("EFI");
    let mut top_dirs = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&efi) {
        for e in rd.flatten() {
            top_dirs.push(e.file_name().to_string_lossy().to_string());
        }
    }
    top_dirs.sort();
    let has_oc = top_dirs.iter().any(|n| n.eq_ignore_ascii_case("OC"));
    let has_apple = top_dirs.iter().any(|n| n.eq_ignore_ascii_case("APPLE"));
    let list_sub = |p: PathBuf| -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(p)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        v.sort();
        v
    };
    let oc = efi.join("OC");
    let kexts = list_sub(oc.join("Kexts"));
    let ssdts = list_sub(oc.join("ACPI"));
    let drivers = list_sub(oc.join("Drivers"));
    let plist_text = std::fs::read_to_string(oc.join("config.plist")).ok();
    let (smbios, boot_args, csr, sbm) = plist_text
        .as_deref()
        .map(parse_opencore_plist_summary)
        .unwrap_or((None, None, None, None));

    Ok(EspBootConfigSummary {
        has_opencore: has_oc,
        has_apple_efi: has_apple,
        smbios_model: smbios,
        boot_args,
        csr_active_config_b64: csr,
        secure_boot_model: sbm,
        kexts,
        ssdts,
        drivers,
        top_level_efi_dirs: top_dirs,
        raw_config_plist_preview: plist_text.map(|s| s.chars().take(12000).collect()),
        access_note: note,
    })
}

fn pick_best_apfs_volume<'a>(
    listing: &'a ApfsContainerListing,
    requested_idx: Option<usize>,
) -> Option<&'a crate::apfs::ApfsVolumeSummary> {
    if let Some(idx) = requested_idx {
        if let Some(v) = listing.volumes.get(idx) {
            return Some(v);
        }
    }
    // Prefer Data volume first (where /Users/<home>, /Applications, and user files live on macOS 10.15+),
    // then Standard, then System, then first available.
    listing
        .volumes
        .iter()
        .find(|v| v.role == "Data" && !v.encrypted)
        .or_else(|| listing.volumes.iter().find(|v| v.role == "Standard" && !v.encrypted))
        .or_else(|| listing.volumes.iter().find(|v| v.role == "System" && !v.encrypted))
        .or_else(|| listing.volumes.iter().find(|v| v.role == "Data"))
        .or_else(|| listing.volumes.iter().find(|v| v.role == "System"))
        .or_else(|| listing.volumes.first())
}

fn is_macos_data_firmlink_path(path: &str) -> bool {
    let p = path.trim_start_matches('/').to_ascii_lowercase();
    ["users", "applications", "library", "opt", "volumes", "cores", "private"]
        .iter()
        .any(|prefix| p == *prefix || p.starts_with(&format!("{}/", prefix)))
}

fn browse_apfs_container<R: Read + Seek>(
    apfs: &mut ApfsReader<R>,
    device_path: String,
    partition_number: u32,
    volume_index: Option<usize>,
    norm_path: &str,
    live_label: &str,
) -> Result<DriveBrowseResult> {
    let listing = apfs.list_volumes()?;
    let mut vol = pick_best_apfs_volume(&listing, volume_index)
        .cloned()
        .context("No APFS volumes found in container")?;
    let mut entries = apfs.list_dir_by_path(&vol, norm_path).unwrap_or_default();
    let mut firmlink_redirect: Option<String> = None;

    // On macOS 10.15+, /Users, /Applications, /Library, etc. on the System volume are firmlink
    // mountpoints (either empty or containing only stub entries like "Shared"/".localized") whose
    // real user contents live on the sibling Data volume.
    let is_stub_users = norm_path.eq_ignore_ascii_case("/Users")
        && entries.len() <= 2
        && entries.iter().all(|e| e.name == "Shared" || e.name.starts_with('.'));
    if (entries.is_empty() || is_stub_users)
        && vol.role == "System"
        && is_macos_data_firmlink_path(norm_path)
    {
        if let Some(data_vol) = listing
            .volumes
            .iter()
            .find(|v| v.role == "Data" && !v.encrypted)
            .or_else(|| listing.volumes.iter().find(|v| v.role == "Data"))
            .cloned()
        {
            if let Ok(data_entries) = apfs.list_dir_by_path(&data_vol, norm_path) {
                if !data_entries.is_empty() {
                    firmlink_redirect = Some(format!(
                        "Followed macOS firmlink '{}' from System volume '{}' -> Data volume '{}'",
                        norm_path, vol.name, data_vol.name
                    ));
                    vol = data_vol;
                    entries = data_entries;
                }
            }
        }
    }

    let note = if let Some(fl) = firmlink_redirect {
        format!("{} ({} item(s)).", fl, entries.len())
    } else if entries.is_empty() && vol.encrypted {
        format!(
            "Volume '{}' appears FileVault-encrypted (fs_flags=0x{:x}, root_oid={}). Try selecting an unencrypted volume pill.",
            vol.name, vol.fs_flags, vol.root_tree_oid
        )
    } else if entries.is_empty() {
        format!(
            "0 entries at '{}' on '{}' (role={}, fs_flags=0x{:x}, root_oid={}, omap={}).",
            norm_path, vol.name, vol.role, vol.fs_flags, vol.root_tree_oid, vol.omap_oid
        )
    } else {
        format!("{} of '{}' ({} item(s)).", live_label, vol.name, entries.len())
    };

    Ok(DriveBrowseResult {
        device_path,
        partition_number,
        filesystem_kind: format!("APFS ({} — {})", vol.name, vol.role),
        path: norm_path.to_string(),
        entries,
        selected_volume_index: Some(vol.index),
        apfs_container: Some(listing),
        note,
    })
}

/// Browse directories on either a physical drive's APFS / EFI partition OR a raw disk `.img` file!
pub fn browse_drive_filesystem(
    device_path: &str,
    partition_number: u32,
    volume_index: usize,
    path: &str,
) -> Result<DriveBrowseResult> {
    browse_drive_filesystem_opt(device_path, partition_number, Some(volume_index), path)
}

pub fn browse_drive_filesystem_opt(
    device_path: &str,
    partition_number: u32,
    volume_index: Option<usize>,
    path: &str,
) -> Result<DriveBrowseResult> {
    let norm_path = if path.trim().is_empty() { "/" } else { path.trim() };

    // Support inspecting raw .img files directly (e.g. Golden Gate disk.img) via GPT parsing
    let path_obj = Path::new(device_path);
    if path_obj.is_file() {
        let f = File::open(path_obj)?;
        let file_len = f.metadata().ok().map(|m| m.len());
        let (part_off, part_len, fs_kind) = find_gpt_partition_in_file(path_obj, partition_number)?;
        let aligned = SectorAlignedReader::new(f, file_len);
        if fs_kind.contains("APFS") {
            let mut apfs = ApfsReader::open(aligned, part_off)?;
            return browse_apfs_container(
                &mut apfs,
                device_path.to_string(),
                partition_number,
                volume_index,
                norm_path,
                "Read-only APFS browse",
            );
        } else {
            let entries = browse_fat32_slice(aligned, part_off, part_len, norm_path)?;
            return Ok(DriveBrowseResult {
                device_path: device_path.to_string(),
                partition_number,
                filesystem_kind: fs_kind,
                path: norm_path.to_string(),
                entries,
                apfs_container: None,
                selected_volume_index: None,
                note: "Read-only FAT32 browse on image.".to_string(),
            });
        }
    }

    let drives = list_target_drives()?;
    let drive = drives
        .into_iter()
        .find(|d| d.device_path.eq_ignore_ascii_case(device_path))
        .with_context(|| format!("Drive '{}' not found", device_path))?;
    let part = drive
        .partitions
        .iter()
        .find(|p| p.partition_number == partition_number)
        .with_context(|| format!("Partition {} not found on '{}'", partition_number, device_path))?;

    let f = OpenOptions::new()
        .read(true)
        .open(&drive.device_path)
        .with_context(|| {
            format!(
                "Cannot open '{}' raw for filesystem reading — click 'Relaunch as Administrator (UAC)' to browse physical APFS/EFI partitions.",
                drive.device_path
            )
        })?;
    let aligned = SectorAlignedReader::new(f, Some(drive.size_bytes));

    if part.is_macos {
        let mut apfs = ApfsReader::open(aligned, part.offset_bytes)?;
        browse_apfs_container(
            &mut apfs,
            drive.device_path,
            partition_number,
            volume_index,
            norm_path,
            "Live sector-aligned APFS browse",
        )
    } else if part.is_efi {
        let entries = browse_fat32_slice(aligned, part.offset_bytes, part.size_bytes, norm_path)?;
        Ok(DriveBrowseResult {
            device_path: drive.device_path,
            partition_number,
            filesystem_kind: part.filesystem_kind.clone(),
            path: norm_path.to_string(),
            entries,
            apfs_container: None,
            selected_volume_index: None,
            note: "Live sector-aligned FAT32 EFI browse.".to_string(),
        })
    } else {
        bail!(
            "Partition {} ({}) is neither APFS nor FAT32 EFI.",
            partition_number,
            part.filesystem_kind
        );
    }
}

/// Read a text/hex file preview from an APFS volume or FAT32 ESP on a physical drive or `.img`.
pub fn read_drive_file_preview(
    device_path: &str,
    partition_number: u32,
    volume_index: usize,
    file_path: &str,
) -> Result<ApfsFilePreview> {
    let (aligned, part_off, part_len, is_apfs) = open_partition_reader(device_path, partition_number)?;

    if is_apfs {
        let mut apfs = ApfsReader::open(aligned, part_off)?;
        let listing = apfs.list_volumes()?;
        let vol = listing
            .volumes
            .get(volume_index)
            .or_else(|| listing.volumes.first())
            .cloned()
            .context("No APFS volumes found")?;
        apfs.read_file_by_path(&vol, file_path, 131072)
    } else {
        let buf = read_fat32_file_bytes(aligned, part_off, part_len, file_path, 131072)?;
        let total = buf.len() as u64;
        let truncated = buf.len() >= 131072;
        let non_text = buf
            .iter()
            .take(512)
            .filter(|&&b| b < 0x09 || (b > 0x0D && b < 0x20))
            .count();
        let is_binary = !buf.is_empty() && non_text * 10 > buf.len().min(512);
        let text_preview = String::from_utf8_lossy(&buf).to_string();
        let hex_preview = format_hex_dump(&buf, 4096);
        Ok(ApfsFilePreview {
            path: file_path.to_string(),
            inode: 0,
            size_bytes: total,
            text_preview,
            hex_preview,
            is_binary,
            truncated,
        })
    }
}

/// Export a file (up to 64 MiB) from a macOS APFS volume or FAT32 EFI partition to a local path.
pub fn export_drive_file(
    device_path: &str,
    partition_number: u32,
    volume_index: usize,
    file_path: &str,
    dest_path: &Path,
) -> Result<u64> {
    let (aligned, part_off, part_len, is_apfs) = open_partition_reader(device_path, partition_number)?;
    let max_export = 64 * 1024 * 1024;
    let bytes = if is_apfs {
        let mut apfs = ApfsReader::open(aligned, part_off)?;
        let listing = apfs.list_volumes()?;
        let vol = listing
            .volumes
            .get(volume_index)
            .or_else(|| listing.volumes.first())
            .cloned()
            .context("No APFS volumes found")?;
        let (_, _, raw) = apfs.read_file_bytes_by_path(&vol, file_path, max_export)?;
        raw
    } else {
        read_fat32_file_bytes(aligned, part_off, part_len, file_path, max_export)?
    };
    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(dest_path, &bytes)?;
    Ok(bytes.len() as u64)
}

fn sanitize_export_name(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '\0'..='\x1f' => '_',
            _ => c,
        })
        .collect()
}

fn export_apfs_folder_rec<R: Read + Seek>(
    apfs: &mut ApfsReader<R>,
    vol: &crate::apfs::ApfsVolumeSummary,
    apfs_path: &str,
    dest_dir: &Path,
    files: &mut usize,
    bytes: &mut u64,
    depth: u8,
) -> Result<()> {
    const MAX_FILE: usize = 64 * 1024 * 1024;
    const MAX_TOTAL: u64 = 2 * 1024 * 1024 * 1024;
    if depth > 12 || *bytes >= MAX_TOTAL {
        return Ok(());
    }
    std::fs::create_dir_all(dest_dir)?;
    let entries = match apfs.list_dir_by_path(vol, apfs_path) {
        Ok(e) => e,
        Err(_) => return Ok(()),
    };
    for ent in entries {
        if *bytes >= MAX_TOTAL {
            break;
        }
        let safe = sanitize_export_name(&ent.name);
        if safe.is_empty() || safe == "." || safe == ".." {
            continue;
        }
        let child_apfs = if apfs_path == "/" {
            format!("/{}", ent.name)
        } else {
            format!("{}/{}", apfs_path.trim_end_matches('/'), ent.name)
        };
        let child_dest = dest_dir.join(&safe);
        if ent.kind == "dir" {
            export_apfs_folder_rec(apfs, vol, &child_apfs, &child_dest, files, bytes, depth + 1)?;
        } else if ent.kind == "file" {
            if let Ok((_, actual_sz, raw)) = apfs.read_file_bytes_by_path(vol, &child_apfs, MAX_FILE) {
                if actual_sz <= MAX_FILE as u64 && std::fs::write(&child_dest, &raw).is_ok() {
                    *files += 1;
                    *bytes += raw.len() as u64;
                }
            }
        }
    }
    Ok(())
}

fn export_fat_folder_rec<T: fatfs::ReadWriteSeek>(
    dir: &fatfs::Dir<'_, T>,
    dest_dir: &Path,
    files: &mut usize,
    bytes: &mut u64,
    depth: u8,
) -> Result<()> {
    if depth > 12 {
        return Ok(());
    }
    std::fs::create_dir_all(dest_dir)?;
    for entry in dir.iter().flatten() {
        let name = entry.file_name();
        if name.is_empty() || name == "." || name == ".." {
            continue;
        }
        let target = dest_dir.join(sanitize_export_name(&name));
        if entry.is_dir() {
            let sub = entry.to_dir();
            export_fat_folder_rec(&sub, &target, files, bytes, depth + 1)?;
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

/// Recursively exports a folder from an APFS macOS volume or FAT32 EFI partition into `dest_dir`.
/// Returns `(files_copied, total_bytes)`.
pub fn export_drive_folder(
    device_path: &str,
    partition_number: u32,
    volume_index: usize,
    folder_path: &str,
    dest_dir: &Path,
) -> Result<(usize, u64)> {
    let (aligned, part_off, part_len, is_apfs) = open_partition_reader(device_path, partition_number)?;
    let mut files = 0usize;
    let mut bytes = 0u64;
    if is_apfs {
        let mut apfs = ApfsReader::open(aligned, part_off)?;
        let listing = apfs.list_volumes()?;
        let vol = listing
            .volumes
            .get(volume_index)
            .or_else(|| listing.volumes.first())
            .cloned()
            .context("No APFS volumes found")?;
        export_apfs_folder_rec(&mut apfs, &vol, folder_path, dest_dir, &mut files, &mut bytes, 0)?;
    } else {
        let slice = StreamSlice::new(aligned, part_off, part_off + part_len)
            .context("Failed to slice FAT32 partition bounds")?;
        let fs = FileSystem::new(slice, FsOptions::new())
            .context("Failed to mount FAT32 partition")?;
        let norm = folder_path.trim().trim_matches('/');
        if norm.is_empty() {
            export_fat_folder_rec(&fs.root_dir(), dest_dir, &mut files, &mut bytes, 0)?;
        } else {
            let dir = fs
                .root_dir()
                .open_dir(norm)
                .with_context(|| format!("Folder '{}' not found on FAT32 partition", folder_path))?;
            export_fat_folder_rec(&dir, dest_dir, &mut files, &mut bytes, 0)?;
        }
    }
    Ok((files, bytes))
}

/// Comprehensive read-only diagnostic of all APFS volumes, `/`, `/Users`, and home directories
/// on a physical macOS drive or raw disk `.img`.
pub fn diagnose_apfs_drive(device_path: &str, partition_number: u32) -> Result<serde_json::Value> {
    let (aligned, part_off, _part_len, is_apfs) = open_partition_reader(device_path, partition_number)?;
    if !is_apfs {
        bail!("Partition {} on {} is not an APFS container", partition_number, device_path);
    }
    let mut apfs = ApfsReader::open(aligned, part_off)?;
    let listing = apfs.list_volumes()?;
    let mut vol_reports = Vec::new();

    for vol in &listing.volumes {
        let diag = apfs.diagnose_volume_root(vol);
        let root_entries: Vec<String> = apfs
            .list_dir_by_path(vol, "/")
            .unwrap_or_default()
            .into_iter()
            .map(|e| format!("{}{}", e.name, if e.kind == "dir" { "/" } else { "" }))
            .collect();
        let users_entries: Vec<String> = apfs
            .list_dir_by_path(vol, "/Users")
            .unwrap_or_default()
            .into_iter()
            .map(|e| e.name)
            .collect();
        let mut homes = serde_json::Map::new();
        for u in &users_entries {
            if u == "Shared" || u.starts_with('.') {
                continue;
            }
            let hp = format!("/Users/{}", u);
            let items: Vec<String> = apfs
                .list_dir_by_path(vol, &hp)
                .unwrap_or_default()
                .into_iter()
                .map(|e| format!("{}{}", e.name, if e.kind == "dir" { "/" } else { "" }))
                .collect();
            homes.insert(hp, serde_json::json!(items));
        }
        vol_reports.push(serde_json::json!({
            "index": vol.index,
            "name": vol.name,
            "role": vol.role,
            "alloc_bytes": vol.alloc_bytes,
            "encrypted": vol.encrypted,
            "fs_flags": format!("0x{:x}", vol.fs_flags),
            "detected_macos": vol.detected_macos_version,
            "root_btree_diag": diag,
            "root_entries": root_entries,
            "users_entries": users_entries,
            "home_directories": homes,
        }));
    }

    Ok(serde_json::json!({
        "device_path": device_path,
        "partition_number": partition_number,
        "container_uuid": listing.container_uuid,
        "latest_xid": listing.latest_xid,
        "total_bytes": listing.total_bytes,
        "volumes": vol_reports,
    }))
}

fn open_partition_reader(
    device_path: &str,
    partition_number: u32,
) -> Result<(SectorAlignedReader<File>, u64, u64, bool)> {
    let path_obj = Path::new(device_path);
    if path_obj.is_file() {
        let (off, len, kind) = find_gpt_partition_in_file(path_obj, partition_number)?;
        let f = File::open(path_obj)?;
        let flen = f.metadata().ok().map(|m| m.len());
        Ok((SectorAlignedReader::new(f, flen), off, len, kind.contains("APFS")))
    } else {
        let drives = list_target_drives()?;
        let drive = drives
            .into_iter()
            .find(|d| d.device_path.eq_ignore_ascii_case(device_path))
            .with_context(|| format!("Drive '{}' not found", device_path))?;
        let part = drive
            .partitions
            .iter()
            .find(|p| p.partition_number == partition_number)
            .with_context(|| format!("Partition {} not found", partition_number))?;
        let f = OpenOptions::new().read(true).open(&drive.device_path).with_context(|| {
            format!("Cannot open '{}' raw (relaunch OpenDarwinBoot as Administrator)", drive.device_path)
        })?;
        Ok((
            SectorAlignedReader::new(f, Some(drive.size_bytes)),
            part.offset_bytes,
            part.size_bytes,
            part.is_macos,
        ))
    }
}

fn read_fat32_file_bytes<R: Read + Seek + Write>(
    reader: R,
    offset: u64,
    size: u64,
    file_path: &str,
    max_bytes: usize,
) -> Result<Vec<u8>> {
    let slice = StreamSlice::new(reader, offset, offset + size)?;
    let fs = FileSystem::new(slice, FsOptions::new())?;
    let mut cur = fs.root_dir();
    let segs: Vec<&str> = file_path.split('/').filter(|s| !s.is_empty()).collect();
    if segs.is_empty() {
        bail!("Empty file path");
    }
    for seg in &segs[..segs.len() - 1] {
        cur = cur.open_dir(seg)?;
    }
    let mut file = cur.open_file(segs[segs.len() - 1])?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    while buf.len() < max_bytes {
        let want = chunk.len().min(max_bytes - buf.len());
        let n = file.read(&mut chunk[..want])?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    Ok(buf)
}

fn browse_fat32_slice<R: Read + Seek + Write>(
    reader: R,
    offset: u64,
    size: u64,
    path: &str,
) -> Result<Vec<ApfsDirEntry>> {
    let slice = StreamSlice::new(reader, offset, offset + size)?;
    let fs = FileSystem::new(slice, FsOptions::new())?;
    let mut cur = fs.root_dir();
    for seg in path.split('/').filter(|s| !s.is_empty()) {
        cur = cur
            .open_dir(seg)
            .with_context(|| format!("Directory '{}' not found in FAT32 ESP", seg))?;
    }
    let mut entries = Vec::new();
    for ent in cur.iter().flatten() {
        let name = ent.file_name();
        if name == "." || name == ".." {
            continue;
        }
        entries.push(ApfsDirEntry {
            name,
            inode: 0,
            kind: if ent.is_dir() { "dir" } else { "file" }.to_string(),
            size_bytes: if ent.is_file() { Some(ent.len()) } else { None },
        });
    }
    entries.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| a.name.cmp(&b.name)));
    Ok(entries)
}

fn find_gpt_partition_in_file(path: &Path, part_num: u32) -> Result<(u64, u64, String)> {
    use std::io::{Seek, SeekFrom};
    let mut f = File::open(path)?;
    let mut hdr = [0u8; 512];
    f.seek(SeekFrom::Start(512))?;
    f.read_exact(&mut hdr)?;
    if &hdr[0..8] != b"EFI PART" {
        bail!("Image '{}' does not have a valid GPT header", path.display());
    }
    let entries_lba = u64::from_le_bytes(hdr[72..80].try_into()?);
    let num_entries = u32::from_le_bytes(hdr[80..84].try_into()?);
    let entry_size = u32::from_le_bytes(hdr[84..88].try_into()?) as usize;
    if part_num == 0 || part_num > num_entries {
        bail!("Partition {} out of GPT range (1..={})", part_num, num_entries);
    }
    let off = entries_lba * 512 + (part_num as u64 - 1) * (entry_size as u64);
    let mut ent = vec![0u8; entry_size];
    f.seek(SeekFrom::Start(off))?;
    f.read_exact(&mut ent)?;
    let first_lba = u64::from_le_bytes(ent[32..40].try_into()?);
    let last_lba = u64::from_le_bytes(ent[40..48].try_into()?);
    if first_lba == 0 || last_lba < first_lba {
        bail!("GPT partition {} is unused", part_num);
    }
    // Check APFS GUID (7C3457EF-0000-11AA-AA11-00306543ECAC) in mixed-endian bytes
    let is_apfs = ent[0..8] == [0xEF, 0x57, 0x34, 0x7C, 0x00, 0x00, 0xAA, 0x11]
        || ent[0..8] == [0x61, 0x69, 0x64, 0x69, 0x00, 0x67, 0xAA, 0x11]
        || ent[0..8] == [0x72, 0x76, 0x63, 0x52, 0x00, 0x79, 0xAA, 0x11];
    let kind = if is_apfs {
        "Apple APFS Container".to_string()
    } else {
        "EFI System Partition (FAT32)".to_string()
    };
    Ok((first_lba * 512, (last_lba - first_lba + 1) * 512, kind))
}

/// Safely edit OpenCore `config.plist` fields (`boot-args`, `SystemProductName`, `SecureBootModel`,
/// `csr-active-config`) on a non-system drive's EFI System Partition, backing up the prior plist first.
pub fn update_esp_boot_config(
    device_path: &str,
    patch: &BootConfigPatch,
) -> Result<BootConfigEditResult> {
    let drives = list_target_drives()?;
    let target = drives
        .into_iter()
        .find(|d| d.device_path.eq_ignore_ascii_case(device_path))
        .with_context(|| format!("Target drive '{}' not found", device_path))?;
    #[cfg(target_os = "windows")]
    if target.is_system_disk {
        bail!("SAFETY REFUSAL: Cannot edit boot config on active host System/Boot disk.");
    }
    let esp = target
        .partitions
        .iter()
        .find(|p| p.is_efi)
        .with_context(|| format!("No EFI System Partition found on '{}'", device_path))?;

    #[cfg(target_os = "windows")]
    {
        let disk_num: u64 = target
            .device_path
            .trim_start_matches(r"\\.\PhysicalDrive")
            .parse()
            .context("Could not parse Windows disk number")?;

        let mut temp_letter: Option<String> = None;
        let mount_letter = if let Some(ref existing) = esp.drive_letter {
            existing.clone()
        } else {
            let mount_ps = format!(
                r#"
$ErrorActionPreference = 'Stop'
$used = (Get-Volume | Where-Object DriveLetter).DriveLetter
$cand = @('Z','Y','X','W','V','U','T','S','R','Q') | Where-Object {{ $used -notcontains $_ }} | Select-Object -First 1
if (-not $cand) {{ throw "No free drive letters available" }}
Add-PartitionAccessPath -DiskNumber {} -PartitionNumber {} -AccessPath ("$cand`:")
Write-Output $cand
"#,
                disk_num, esp.partition_number
            );
            let out = run_hidden_powershell(&mount_ps)?;
            if !out.status.success() {
                bail!(
                    "Failed to mount ESP (run OpenDarwinBoot as Administrator): {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                );
            }
            let letter = String::from_utf8_lossy(&out.stdout).trim().to_string();
            temp_letter = Some(letter.clone());
            letter
        };

        let cfg_path = PathBuf::from(format!("{}:\\EFI\\OC\\config.plist", mount_letter));
        let edit_res: Result<(String, Vec<String>)> = (|| {
            if !cfg_path.exists() {
                bail!("No OpenCore config.plist found at {} (use 'Repair / Install OpenCore EFI' first).", cfg_path.display());
            }
            let mut xml = std::fs::read_to_string(&cfg_path)?;
            let ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let bkp_name = format!("config.plist.odb-backup-{}", ts);
            let bkp_path = cfg_path.parent().unwrap().join(&bkp_name);
            std::fs::copy(&cfg_path, &bkp_path)?;

            let mut updated = Vec::new();
            if let Some(ref v) = patch.boot_args {
                if let Some(next) = replace_xml_tag_after_key(&xml, "boot-args", "string", v) {
                    xml = next;
                    updated.push(format!("boot-args = {}", v));
                }
            }
            if let Some(ref v) = patch.smbios_model {
                if let Some(next) = replace_xml_tag_after_key(&xml, "SystemProductName", "string", v) {
                    xml = next;
                    updated.push(format!("SystemProductName = {}", v));
                }
            }
            if let Some(ref v) = patch.secure_boot_model {
                if let Some(next) = replace_xml_tag_after_key(&xml, "SecureBootModel", "string", v) {
                    xml = next;
                    updated.push(format!("SecureBootModel = {}", v));
                }
            }
            if let Some(ref v) = patch.csr_active_config_b64 {
                if let Some(next) = replace_xml_tag_after_key(&xml, "csr-active-config", "data", v) {
                    xml = next;
                    updated.push(format!("csr-active-config = {}", v));
                }
            }
            std::fs::write(&cfg_path, &xml)?;
            Ok((bkp_name, updated))
        })();

        if let Some(ref letter) = temp_letter {
            let unmount_ps = format!(
                r#"Remove-PartitionAccessPath -DiskNumber {} -PartitionNumber {} -AccessPath "{}:\\" -ErrorAction SilentlyContinue"#,
                disk_num, esp.partition_number, letter
            );
            let _ = run_hidden_powershell(&unmount_ps);
        }

        let (backup_path, updated_fields) = edit_res?;
        Ok(BootConfigEditResult {
            device_path: target.device_path,
            backup_path,
            updated_fields,
            notes: vec![
                "Backed up previous config.plist before applying changes.".to_string(),
                "APFS / HFS+ macOS partitions were NOT modified.".to_string(),
            ],
        })
    }

    #[cfg(target_os = "macos")]
    {
        let esp_slice = format!("{}s{}", target.device_path, esp.partition_number);
        let mount_out = std::process::Command::new("diskutil")
            .args(["mount", &esp_slice])
            .output()
            .context("Failed to execute diskutil mount")?;
        if !mount_out.status.success() {
            bail!(
                "Failed to mount macOS ESP {}: {}",
                esp_slice,
                String::from_utf8_lossy(&mount_out.stderr).trim()
            );
        }
        let info_out = std::process::Command::new("diskutil").args(["info", &esp_slice]).output()?;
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

        let cfg_path = mount_point.join("EFI/OC/config.plist");
        let edit_res: Result<(String, Vec<String>)> = (|| {
            if !cfg_path.exists() {
                bail!("No OpenCore config.plist found at {}", cfg_path.display());
            }
            let mut xml = std::fs::read_to_string(&cfg_path)?;
            let ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let bkp_name = format!("config.plist.odb-backup-{}", ts);
            std::fs::copy(&cfg_path, cfg_path.parent().unwrap().join(&bkp_name))?;
            let mut updated = Vec::new();
            if let Some(ref v) = patch.boot_args {
                if let Some(next) = replace_xml_tag_after_key(&xml, "boot-args", "string", v) {
                    xml = next;
                    updated.push(format!("boot-args = {}", v));
                }
            }
            if let Some(ref v) = patch.smbios_model {
                if let Some(next) = replace_xml_tag_after_key(&xml, "SystemProductName", "string", v) {
                    xml = next;
                    updated.push(format!("SystemProductName = {}", v));
                }
            }
            if let Some(ref v) = patch.secure_boot_model {
                if let Some(next) = replace_xml_tag_after_key(&xml, "SecureBootModel", "string", v) {
                    xml = next;
                    updated.push(format!("SecureBootModel = {}", v));
                }
            }
            if let Some(ref v) = patch.csr_active_config_b64 {
                if let Some(next) = replace_xml_tag_after_key(&xml, "csr-active-config", "data", v) {
                    xml = next;
                    updated.push(format!("csr-active-config = {}", v));
                }
            }
            std::fs::write(&cfg_path, &xml)?;
            Ok((bkp_name, updated))
        })();
        let _ = std::process::Command::new("diskutil").args(["unmount", &esp_slice]).output();
        let (backup_path, updated_fields) = edit_res?;
        Ok(BootConfigEditResult {
            device_path: target.device_path,
            backup_path,
            updated_fields,
            notes: vec![
                "Backed up previous config.plist and updated natively inside macOS via diskutil.".to_string(),
                "APFS / HFS+ macOS partitions were NOT modified.".to_string(),
            ],
        })
    }

    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let _ = (esp, patch);
        bail!("update_esp_boot_config supports Windows and macOS automatically; mount ESP manually on Linux.");
    }
}
