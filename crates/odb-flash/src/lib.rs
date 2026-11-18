use anyhow::{bail, Context, Result};
use crc32fast::Hasher;
use fatfs::{format_volume, FatType, FileSystem, FormatVolumeOptions, FsOptions};
use fscommon::StreamSlice;
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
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
pub struct TargetDriveInfo {
    pub device_path: String,
    pub model: String,
    pub bus_type: String,
    pub size_bytes: u64,
    pub is_removable_usb: bool,
    pub is_system_disk: bool,
    pub safe_to_flash: bool,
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
@(Get-Disk | Select-Object Number,FriendlyName,BusType,Size,IsSystem,IsBoot) | ConvertTo-Json -Compress
"#;
        let out = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", ps])
            .output()?;
        let val: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
        let arr = match val {
            serde_json::Value::Array(a) => a,
            serde_json::Value::Object(_) => vec![val],
            _ => Vec::new(),
        };
        let mut drives = Vec::new();
        for d in arr {
            let num = d.get("Number").and_then(|v| v.as_u64()).unwrap_or(0);
            let bus = d.get("BusType").and_then(|v| v.as_str()).unwrap_or("Unknown").to_string();
            let is_sys = d.get("IsSystem").and_then(|v| v.as_bool()).unwrap_or(true)
                || d.get("IsBoot").and_then(|v| v.as_bool()).unwrap_or(true);
            let is_usb = bus.eq_ignore_ascii_case("USB");
            drives.push(TargetDriveInfo {
                device_path: format!(r"\\.\PhysicalDrive{}", num),
                model: d.get("FriendlyName").and_then(|v| v.as_str()).unwrap_or("Disk").to_string(),
                bus_type: bus,
                size_bytes: d.get("Size").and_then(|v| v.as_u64()).unwrap_or(0),
                is_removable_usb: is_usb,
                is_system_disk: is_sys,
                safe_to_flash: is_usb && !is_sys,
            });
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
                    size_bytes: sectors * SECTOR_SIZE,
                    is_removable_usb: rem,
                    is_system_disk: !rem,
                    safe_to_flash: rem,
                });
            }
        }
        Ok(drives)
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

    if !target.safe_to_flash || !target.is_removable_usb || target.is_system_disk {
        bail!(
            "SAFETY REFUSAL: '{}' ({}, bus={}) is not a safe removable USB target",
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
}
