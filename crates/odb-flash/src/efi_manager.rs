use crate::apfs::{format_hex_dump, ApfsContainerListing, ApfsDirEntry, ApfsFilePreview, ApfsReader};
use crate::list_target_drives;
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

/// Where a key's value sits in a plist (tags included) and its decoded text.
///
/// The value has to come straight after its key. Searching further ahead would read, or worse
/// overwrite, the next setting whenever this one is written as an empty `<string/>`.
fn find_plist_value(xml: &str, key: &str, tag: &str) -> Option<(std::ops::Range<usize>, String)> {
    let needle = format!("<key>{}</key>", key);
    let (open, close) = (format!("<{}>", tag), format!("</{}>", tag));
    let empties = [format!("<{}/>", tag), format!("<{} />", tag)];
    let mut from = 0;
    while let Some(found) = xml[from..].find(&needle) {
        let after = from + found + needle.len();
        let start = xml.len() - xml[after..].trim_start().len();
        let rest = &xml[start..];
        if let Some(empty) = empties.iter().find(|e| rest.starts_with(e.as_str())) {
            return Some((start..start + empty.len(), String::new()));
        }
        if rest.starts_with(&open) {
            let end = rest.find(&close)?;
            return Some((start..start + end + close.len(), xml_unescape(rest[open.len()..end].trim())));
        }
        from = after;
    }
    None
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn xml_unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

const SECURE_BOOT_MODELS: &[&str] = &[
    "Default", "Disabled", "j137", "j680", "j132", "j174", "j140k", "j780", "j213", "j140a", "j152f",
    "j160", "j230k", "j214k", "j223", "j215", "j185", "j185f", "x86legacy",
];

fn check_boot_args(value: &str) -> Result<()> {
    if !value.chars().all(|c| c == ' ' || c.is_ascii_graphic()) {
        bail!("Boot arguments can only contain plain printable characters");
    }
    // The macOS kernel keeps boot arguments in a 1024-byte buffer
    if value.len() > 1023 {
        bail!("Boot arguments are limited to 1023 characters (this is {})", value.len());
    }
    Ok(())
}

fn check_smbios_model(value: &str) -> Result<()> {
    let valid = value.split_once(',').is_some_and(|(name, minor)| {
        let family = name.trim_end_matches(|c: char| c.is_ascii_digit());
        !family.is_empty()
            && family.len() < name.len()
            && family.chars().all(|c| c.is_ascii_alphabetic())
            && !minor.is_empty()
            && minor.chars().all(|c| c.is_ascii_digit())
    });
    if !valid {
        bail!("'{}' isn't a Mac model identifier. Use the form iMac20,1.", value);
    }
    Ok(())
}

fn check_secure_boot_model(value: &str) -> Result<()> {
    if !SECURE_BOOT_MODELS.contains(&value) {
        bail!("'{}' isn't a SecureBootModel value OpenCore accepts. Try Disabled or Default.", value);
    }
    Ok(())
}

fn check_csr_base64(value: &str) -> Result<()> {
    let valid = value.len() == 8
        && value.ends_with("==")
        && value[..6].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/');
    if !valid {
        bail!("'{}' isn't a valid csr-active-config. It must be 4 bytes in base64, such as AAAAAA==.", value);
    }
    Ok(())
}

/// Apply a set of edits to the text of a `config.plist`. Returns the new text and a description of
/// each setting that changed. `None` fields are left alone; an empty `boot_args` clears it.
/// Fails without a partial result if any value is invalid or any setting is missing from the file.
pub fn apply_boot_config_patch(xml: &str, patch: &BootConfigPatch) -> Result<(String, Vec<String>)> {
    type Check = fn(&str) -> Result<()>;
    let edits: [(&str, &str, &Option<String>, Check); 4] = [
        ("boot-args", "string", &patch.boot_args, check_boot_args),
        ("SystemProductName", "string", &patch.smbios_model, check_smbios_model),
        ("SecureBootModel", "string", &patch.secure_boot_model, check_secure_boot_model),
        ("csr-active-config", "data", &patch.csr_active_config_b64, check_csr_base64),
    ];
    let mut out = xml.to_string();
    let mut updated = Vec::new();
    for (key, tag, value, check) in edits {
        let Some(value) = value.as_deref().map(str::trim) else {
            continue;
        };
        check(value)?;
        let (range, current) = find_plist_value(&out, key, tag)
            .with_context(|| format!("config.plist has no '{}' setting, so it can't be edited here", key))?;
        if current == value {
            continue;
        }
        out.replace_range(range, &format!("<{}>{}</{}>", tag, xml_escape(value), tag));
        updated.push(if value.is_empty() {
            format!("{} cleared", key)
        } else {
            format!("{} = {}", key, value)
        });
    }
    Ok((out, updated))
}

pub fn parse_opencore_plist_summary(xml: &str) -> (Option<String>, Option<String>, Option<String>, Option<String>) {
    let value = |key: &str, tag: &str| find_plist_value(xml, key, tag).map(|(_, text)| text);
    let smbios = value("SystemProductName", "string");
    let boot_args = value("boot-args", "string");
    let csr = value("csr-active-config", "data");
    let sbm = value("SecureBootModel", "string");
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
        let vol = pick_volume(&mut apfs, volume_index)?;
        apfs.read_file_by_path(&vol, file_path, 131072)
    } else {
        let (total, buf) = read_fat32_file_bytes(aligned, part_off, part_len, file_path, 131072)?;
        let truncated = total > buf.len() as u64;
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

/// What a file or folder export copied, and what it had to leave out.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExportReport {
    pub files: usize,
    pub bytes: u64,
    /// The first items that couldn't be copied, with the reason for each.
    pub skipped: Vec<String>,
    /// How many items couldn't be copied in total.
    pub skipped_count: usize,
}

impl ExportReport {
    fn skip(&mut self, path: &str, reason: &str) {
        self.skipped_count += 1;
        if self.skipped.len() < 100 {
            self.skipped.push(format!("{} ({})", path, reason));
        }
    }
}

/// A file being exported. Remembers whether a failure came from writing it, which is a problem with
/// the destination, rather than from reading the source.
struct ExportFile {
    file: File,
    write_failed: bool,
}

impl Write for ExportFile {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.file.write(buf).inspect_err(|e| {
            self.write_failed = e.kind() != std::io::ErrorKind::Interrupted;
        })
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

/// Copy one APFS file to `dest` at its exact length.
///
/// The inner result is `Err(reason)` when this file can't be read, so a folder copy can note it and
/// carry on. Problems writing to the destination, such as a full disk, fail the whole call. Either
/// way no partial file is left behind.
pub(crate) fn export_apfs_file<R: Read + Seek>(
    apfs: &mut ApfsReader<R>,
    vol: &crate::apfs::ApfsVolumeSummary,
    apfs_path: &str,
    dest: &Path,
) -> Result<std::result::Result<u64, String>> {
    let file = File::create(dest).with_context(|| format!("Can't create {}", dest.display()))?;
    let mut out = ExportFile { file, write_failed: false };
    match apfs.copy_file_to(vol, apfs_path, &mut out) {
        Ok(bytes) => Ok(Ok(bytes)),
        Err(e) => {
            let write_failed = out.write_failed;
            drop(out);
            let _ = std::fs::remove_file(dest);
            if write_failed {
                Err(e.context(format!("Can't write {}", dest.display())))
            } else {
                Ok(Err(format!("{:#}", e)))
            }
        }
    }
}

fn pick_volume<R: Read + Seek>(
    apfs: &mut ApfsReader<R>,
    volume_index: usize,
) -> Result<crate::apfs::ApfsVolumeSummary> {
    let listing = apfs.list_volumes()?;
    listing
        .volumes
        .get(volume_index)
        .or_else(|| listing.volumes.first())
        .cloned()
        .context("No APFS volumes found")
}

/// Export one file from a macOS APFS volume or FAT32 EFI partition, whatever its size.
/// Returns the number of bytes written, which is always the file's full length.
pub fn export_drive_file(
    device_path: &str,
    partition_number: u32,
    volume_index: usize,
    file_path: &str,
    dest_path: &Path,
) -> Result<u64> {
    let (aligned, part_off, part_len, is_apfs) = open_partition_reader(device_path, partition_number)?;
    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if is_apfs {
        let mut apfs = ApfsReader::open(aligned, part_off)?;
        let vol = pick_volume(&mut apfs, volume_index)?;
        export_apfs_file(&mut apfs, &vol, file_path, dest_path)?.map_err(|reason| anyhow::anyhow!(reason))
    } else {
        // FAT32 files can't exceed 4 GiB, and EFI partitions are only a few hundred MB
        let (_, bytes) = read_fat32_file_bytes(aligned, part_off, part_len, file_path, usize::MAX)?;
        std::fs::write(dest_path, &bytes)?;
        Ok(bytes.len() as u64)
    }
}

/// Make a macOS file name safe to use on this computer.
pub fn sanitize_export_name(name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '\0'..='\x1f' => '_',
            _ => c,
        })
        .collect();
    // Windows silently drops trailing dots and spaces, and reserves a few device names
    let trimmed = safe.trim_end_matches(['.', ' ']);
    let stem = trimmed.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    if reserved {
        format!("_{}", trimmed)
    } else {
        trimmed.to_string()
    }
}

/// Deepest folder nesting followed; only there to stop a corrupt volume looping forever.
const MAX_EXPORT_DEPTH: u8 = 64;

fn export_apfs_folder_rec<R: Read + Seek>(
    apfs: &mut ApfsReader<R>,
    vol: &crate::apfs::ApfsVolumeSummary,
    apfs_path: &str,
    dest_dir: &Path,
    report: &mut ExportReport,
    depth: u8,
) -> Result<()> {
    if depth > MAX_EXPORT_DEPTH {
        report.skip(apfs_path, "folders nested too deeply");
        return Ok(());
    }
    let entries = match apfs.list_dir_by_path(vol, apfs_path) {
        Ok(e) => e,
        // If the folder the user picked can't be read, that's a failure rather than an empty export
        Err(e) if depth == 0 => return Err(e),
        Err(e) => {
            report.skip(apfs_path, &format!("folder couldn't be read: {}", e));
            return Ok(());
        }
    };
    std::fs::create_dir_all(dest_dir)?;
    for ent in entries {
        let child_apfs = format!("{}/{}", apfs_path.trim_end_matches('/'), ent.name);
        let safe = sanitize_export_name(&ent.name);
        if safe.is_empty() {
            report.skip(&child_apfs, "name can't be used on this computer");
            continue;
        }
        let child_dest = crate::unique_path(&dest_dir.join(&safe));
        match ent.kind.as_str() {
            "dir" => export_apfs_folder_rec(apfs, vol, &child_apfs, &child_dest, report, depth + 1)?,
            "file" => match export_apfs_file(apfs, vol, &child_apfs, &child_dest)? {
                Ok(bytes) => {
                    report.files += 1;
                    report.bytes += bytes;
                }
                Err(reason) => report.skip(&child_apfs, &reason),
            },
            other => report.skip(&child_apfs, other),
        }
    }
    Ok(())
}

fn export_fat_folder_rec<T: fatfs::ReadWriteSeek>(
    dir: &fatfs::Dir<'_, T>,
    dest_dir: &Path,
    report: &mut ExportReport,
    depth: u8,
) -> Result<()> {
    if depth > MAX_EXPORT_DEPTH {
        report.skip(&dest_dir.display().to_string(), "folders nested too deeply");
        return Ok(());
    }
    std::fs::create_dir_all(dest_dir)?;
    for entry in dir.iter() {
        let entry = entry.context("The EFI partition's folder list is damaged")?;
        let name = entry.file_name();
        if name.is_empty() || name == "." || name == ".." {
            continue;
        }
        let target = dest_dir.join(sanitize_export_name(&name));
        if entry.is_dir() {
            export_fat_folder_rec(&entry.to_dir(), &target, report, depth + 1)?;
        } else if entry.is_file() {
            let mut out = File::create(&target)?;
            report.bytes += std::io::copy(&mut entry.to_file(), &mut out)?;
            report.files += 1;
        }
    }
    Ok(())
}

/// Export a folder and everything in it from an APFS macOS volume or FAT32 EFI partition into
/// `dest_dir`. Anything that couldn't be copied is listed in the report.
pub fn export_drive_folder(
    device_path: &str,
    partition_number: u32,
    volume_index: usize,
    folder_path: &str,
    dest_dir: &Path,
) -> Result<ExportReport> {
    let (aligned, part_off, part_len, is_apfs) = open_partition_reader(device_path, partition_number)?;
    let mut report = ExportReport::default();
    if is_apfs {
        let mut apfs = ApfsReader::open(aligned, part_off)?;
        let vol = pick_volume(&mut apfs, volume_index)?;
        export_apfs_folder_rec(&mut apfs, &vol, folder_path, dest_dir, &mut report, 0)?;
    } else {
        let slice = StreamSlice::new(aligned, part_off, part_off + part_len)
            .context("Failed to slice FAT32 partition bounds")?;
        let fs = FileSystem::new(slice, FsOptions::new())
            .context("Failed to mount FAT32 partition")?;
        let norm = folder_path.trim().trim_matches('/');
        let dir = if norm.is_empty() {
            fs.root_dir()
        } else {
            fs.root_dir()
                .open_dir(norm)
                .with_context(|| format!("Folder '{}' not found on FAT32 partition", folder_path))?
        };
        export_fat_folder_rec(&dir, dest_dir, &mut report, 0)?;
    }
    Ok(report)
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
) -> Result<(u64, Vec<u8>)> {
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
    let total = file.seek(SeekFrom::End(0))?;
    file.seek(SeekFrom::Start(0))?;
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
    Ok((total, buf))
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

/// Edit OpenCore `config.plist` settings (`boot-args`, `SystemProductName`, `SecureBootModel`,
/// `csr-active-config`) on a non-system drive's EFI partition, keeping a copy of the old file.
/// `expected` is the fingerprint of the drive the user confirmed.
pub fn update_esp_boot_config(
    device_path: &str,
    patch: &BootConfigPatch,
    expected: Option<&str>,
) -> Result<BootConfigEditResult> {
    let target = crate::safety::find_confirmed_drive(device_path, expected)?;
    #[cfg(target_os = "windows")]
    if target.is_system_disk {
        bail!("SAFETY REFUSAL: Cannot edit boot config on active host System/Boot disk.");
    }
    let mounted = crate::esp::MountedEsp::mount(&target)?;
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let edited = edit_config_file(&mounted.root().join("EFI/OC/config.plist"), patch, timestamp);
    let unmount_note = mounted.close();
    let (backup, updated_fields) = edited?;

    Ok(BootConfigEditResult {
        device_path: target.device_path,
        notes: vec![
            format!("The previous settings are saved next to the file as {}.", backup),
            "macOS partitions were not modified.".to_string(),
            unmount_note,
        ],
        backup_path: backup,
        updated_fields,
    })
}

/// Returns the name of the saved copy and a description of each change.
fn edit_config_file(cfg: &Path, patch: &BootConfigPatch, timestamp: u64) -> Result<(String, Vec<String>)> {
    if !cfg.exists() {
        bail!("No OpenCore config.plist found at {} (use 'Repair / Install OpenCore EFI' first).", cfg.display());
    }
    let xml = std::fs::read_to_string(cfg).context("Couldn't read config.plist")?;
    let (next, updated) = apply_boot_config_patch(&xml, patch)?;
    if updated.is_empty() {
        bail!("Nothing to change: the drive already has these settings.");
    }

    let backup = format!("config.plist.odb-backup-{}", timestamp);
    std::fs::copy(cfg, cfg.with_file_name(&backup)).context("Couldn't save a copy of config.plist")?;

    // Write the new file in full before it takes the old one's place, so a crash or a full
    // partition can't leave a cut-off config that won't boot
    let temp = cfg.with_file_name("config.plist.odb-new");
    let written = (|| -> Result<()> {
        let mut f = File::create(&temp)?;
        f.write_all(next.as_bytes())?;
        f.sync_all()?;
        drop(f);
        if std::fs::read_to_string(&temp)? != next {
            bail!("The new file didn't save correctly");
        }
        std::fs::rename(&temp, cfg)?;
        Ok(())
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&temp);
        return Err(e.context("Couldn't save config.plist. The existing settings were not changed."));
    }
    Ok((backup, updated))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = "<plist><dict>\n\
        <key>SecureBootModel</key><string>Disabled</string>\n\
        <key>boot-args</key>\n\t<string/>\n\
        <key>csr-active-config</key><data>\n\tAAAAAA==\n\t</data>\n\
        <key>prev-lang:kbd</key><string>en-US:0</string>\n\
        <key>SystemProductName</key><string>iMac19,1</string>\n\
        </dict></plist>";

    fn patch() -> BootConfigPatch {
        BootConfigPatch {
            boot_args: None,
            smbios_model: None,
            secure_boot_model: None,
            csr_active_config_b64: None,
        }
    }

    #[test]
    fn an_empty_setting_is_filled_in_without_touching_its_neighbour() {
        let (_, boot_args, csr, _) = parse_opencore_plist_summary(CONFIG);
        assert_eq!(boot_args.as_deref(), Some(""));
        assert_eq!(csr.as_deref(), Some("AAAAAA=="));

        let (out, updated) =
            apply_boot_config_patch(CONFIG, &BootConfigPatch { boot_args: Some("-v keepsyms=1".into()), ..patch() })
                .unwrap();
        assert_eq!(updated, ["boot-args = -v keepsyms=1"]);
        assert!(out.contains("<string>-v keepsyms=1</string>"));
        assert!(out.contains("<key>prev-lang:kbd</key><string>en-US:0</string>"), "{out}");
    }

    #[test]
    fn values_can_be_cleared_and_special_characters_survive() {
        let set = BootConfigPatch { boot_args: Some("a=<1>&b".into()), ..patch() };
        let (out, _) = apply_boot_config_patch(CONFIG, &set).unwrap();
        assert!(out.contains("a=&lt;1&gt;&amp;b"));
        assert_eq!(parse_opencore_plist_summary(&out).1.as_deref(), Some("a=<1>&b"));

        let clear = BootConfigPatch { boot_args: Some(String::new()), ..patch() };
        let (out, updated) = apply_boot_config_patch(&out, &clear).unwrap();
        assert_eq!(updated, ["boot-args cleared"]);
        assert_eq!(parse_opencore_plist_summary(&out).1.as_deref(), Some(""));
    }

    #[test]
    fn bad_values_and_missing_settings_are_errors() {
        for bad in [
            BootConfigPatch { smbios_model: Some("iMac".into()), ..patch() },
            BootConfigPatch { smbios_model: Some(String::new()), ..patch() },
            BootConfigPatch { secure_boot_model: Some("off".into()), ..patch() },
            BootConfigPatch { csr_active_config_b64: Some("7w8A".into()), ..patch() },
            BootConfigPatch { csr_active_config_b64: Some("\u{e9}\u{e9}\u{e9}==".into()), ..patch() },
            BootConfigPatch { boot_args: Some("-v\n".repeat(3) + "x"), ..patch() },
        ] {
            assert!(apply_boot_config_patch(CONFIG, &bad).is_err(), "{bad:?}");
        }
        let v = BootConfigPatch { boot_args: Some("-v".into()), ..patch() };
        assert!(apply_boot_config_patch("<plist><dict></dict></plist>", &v).is_err());
    }

    #[test]
    fn saving_keeps_a_copy_and_leaves_no_temporary_file() {
        let dir = std::env::temp_dir().join(format!("odb_cfg_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = dir.join("config.plist");
        std::fs::write(&cfg, CONFIG).unwrap();

        assert!(edit_config_file(&cfg, &patch(), 1).is_err(), "an empty edit isn't reported as a success");
        let set = BootConfigPatch { smbios_model: Some("MacPro7,1".into()), ..patch() };
        let (backup, _) = edit_config_file(&cfg, &set, 2).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join(backup)).unwrap(), CONFIG);
        assert!(std::fs::read_to_string(&cfg).unwrap().contains("MacPro7,1"));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_names_are_safe_on_windows() {
        assert_eq!(sanitize_export_name("a:b/c?.txt"), "a_b_c_.txt");
        assert_eq!(sanitize_export_name("notes. "), "notes");
        assert_eq!(sanitize_export_name("aux.log"), "_aux.log");
        assert_eq!(sanitize_export_name("com1"), "_com1");
        assert_eq!(sanitize_export_name("compass"), "compass");
        assert_eq!(sanitize_export_name(".."), "");
    }
}
