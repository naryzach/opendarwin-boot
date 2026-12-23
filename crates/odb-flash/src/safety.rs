//! Checks that run before anything is written to a drive.
//!
//! Operating systems hand out names like `\\.\PhysicalDrive1` or `/dev/sdb` afresh whenever disks
//! are added or removed, so a name saved earlier can point at a different disk later. Callers that
//! show a drive to the user should pass that drive's `fingerprint` back with the write request, and
//! the write is refused if the name now belongs to something else.

use crate::{list_target_drives, TargetDriveInfo};
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").replace('|', "/")
}

/// A stable description of one physical drive: model, exact size, serial number and unique ID.
pub fn drive_fingerprint(
    model: &str,
    size_bytes: u64,
    serial: Option<&str>,
    unique_id: Option<&str>,
) -> String {
    format!(
        "{}|{}|{}|{}",
        clean(model),
        size_bytes,
        clean(serial.unwrap_or("")),
        clean(unique_id.unwrap_or(""))
    )
}

fn describe(drive: &TargetDriveInfo) -> String {
    format!("{} ({:.1} GB)", drive.model.trim(), drive.size_bytes as f64 / 1e9)
}

/// Refuse to continue unless `drive` is the one the user confirmed.
pub fn check_fingerprint(drive: &TargetDriveInfo, expected: Option<&str>) -> Result<()> {
    let Some(expected) = expected.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    if drive.fingerprint == expected {
        return Ok(());
    }
    let confirmed = expected.split('|').next().unwrap_or("another drive");
    bail!(
        "SAFETY STOP: {} is now {}, not the '{}' you confirmed. Drive numbers can change when disks are connected or removed. Refresh the drive list and choose again. Nothing was written.",
        drive.device_path,
        describe(drive),
        confirmed
    );
}

/// Find a connected drive by its device path.
pub fn find_drive(device_path: &str) -> Result<TargetDriveInfo> {
    find_in(&list_target_drives()?, device_path).cloned()
}

fn find_in<'a>(drives: &'a [TargetDriveInfo], device_path: &str) -> Result<&'a TargetDriveInfo> {
    drives
        .iter()
        .find(|d| d.device_path.eq_ignore_ascii_case(device_path))
        .with_context(|| format!("Drive '{}' not found. Refresh the drive list.", device_path))
}

/// Find a drive that is about to be written to, making sure it is still the one the user confirmed.
pub fn find_confirmed_drive(device_path: &str, expected: Option<&str>) -> Result<TargetDriveInfo> {
    confirm_drive(list_target_drives()?, device_path, expected)
}

fn confirm_drive(
    drives: Vec<TargetDriveInfo>,
    device_path: &str,
    expected: Option<&str>,
) -> Result<TargetDriveInfo> {
    let drive = find_in(&drives, device_path)?;
    check_fingerprint(drive, expected)?;
    // Without a fingerprint the caller named the device itself, so there's nothing to mix up
    let confirmed = expected.is_some_and(|e| !e.trim().is_empty());
    if confirmed && drives.iter().filter(|d| d.fingerprint == drive.fingerprint).count() > 1 {
        bail!(
            "SAFETY STOP: more than one connected drive reports the same model, size and serial number as {}, so the one you chose can't be told apart. Unplug the others, refresh the drive list and choose again. Nothing was written.",
            describe(drive)
        );
    }
    Ok(drive.clone())
}

/// Drive letter of a Windows path such as `D:\x` or `\\?\D:\x`.
fn windows_drive_letter(path: &str) -> Option<char> {
    let p = path.strip_prefix(r"\\?\").unwrap_or(path);
    let mut chars = p.chars();
    let letter = chars.next().filter(|c| c.is_ascii_alphabetic())?;
    (chars.next() == Some(':')).then(|| letter.to_ascii_uppercase())
}

/// Nearest ancestor of `path` that exists, with links resolved.
fn existing_ancestor(path: &Path) -> Option<PathBuf> {
    path.ancestors().find_map(|p| std::fs::canonicalize(p).ok())
}

fn drive_holds_path(drive: &TargetDriveInfo, path: &str) -> bool {
    let Some(letter) = windows_drive_letter(path) else {
        return false;
    };
    drive.partitions.iter().any(|p| {
        p.drive_letter
            .as_deref()
            .and_then(|l| l.chars().next())
            .is_some_and(|l| l.eq_ignore_ascii_case(&letter))
    })
}

/// Refuse to use `path` (an image to read or a backup to write) if it is on `drive` itself.
/// Only detects Windows drive letters; elsewhere it lets the operation through.
pub fn ensure_path_not_on_drive(drive: &TargetDriveInfo, path: &Path, what: &str) -> Result<()> {
    let resolved = existing_ancestor(path).unwrap_or_else(|| path.to_path_buf());
    if drive_holds_path(drive, &resolved.to_string_lossy()) {
        bail!(
            "SAFETY STOP: {} is stored on {} itself ({}). Move it to another drive first.",
            what,
            describe(drive),
            path.display()
        );
    }
    Ok(())
}

/// Free bytes available to this user on the volume holding `path`, or `None` if unknown.
#[cfg(target_os = "windows")]
pub fn available_space(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(
            lpDirectoryName: *const u16,
            lpFreeBytesAvailableToCaller: *mut u64,
            lpTotalNumberOfBytes: *mut u64,
            lpTotalNumberOfFreeBytes: *mut u64,
        ) -> i32;
    }
    let dir = existing_ancestor(path)?;
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut free = 0u64;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(free)
}

#[cfg(not(target_os = "windows"))]
pub fn available_space(path: &Path) -> Option<u64> {
    let dir = existing_ancestor(path)?;
    let out = odb_host::run(std::process::Command::new("df").arg("-Pk").arg(&dir), crate::QUERY_LIMIT).ok()?;
    parse_df_available(&String::from_utf8_lossy(&out.stdout))
}

#[cfg_attr(target_os = "windows", allow(dead_code))]
fn parse_df_available(text: &str) -> Option<u64> {
    let line = text.lines().nth(1)?;
    line.split_whitespace().nth(3)?.parse::<u64>().ok()?.checked_mul(1024)
}

/// Fail early when a volume can't hold `needed` bytes.
pub fn ensure_space(dir: &Path, needed: u64, what: &str) -> Result<()> {
    if let Some(free) = available_space(dir) {
        if free < needed {
            bail!(
                "Not enough free space for {}: {:.2} GB needed, {:.2} GB available at {}.",
                what,
                needed as f64 / 1e9,
                free as f64 / 1e9,
                dir.display()
            );
        }
    }
    Ok(())
}

/// First unused path in the series `name.ext`, `name (2).ext`, `name (3).ext`...
pub fn unique_path(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = path
        .extension()
        .map(|s| format!(".{}", s.to_string_lossy()))
        .unwrap_or_default();
    (2u32..)
        .map(|n| path.with_file_name(format!("{} ({}){}", stem, n, ext)))
        .find(|p| !p.exists())
        .unwrap_or_else(|| path.to_path_buf())
}

/// A file being written next to its final name. Removed on drop unless `keep` succeeds, so a failed
/// backup never leaves something behind that looks complete.
pub(crate) struct PartialFile {
    temp: PathBuf,
    done: bool,
}

impl PartialFile {
    pub(crate) fn create(final_path: &Path) -> Result<(Self, std::fs::File)> {
        let mut name = final_path.file_name().context("Backup path has no file name")?.to_os_string();
        name.push(".partial");
        let temp = final_path.with_file_name(name);
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .read(true)
            .write(true)
            .open(&temp).with_context(|| format!("Can't create {}", temp.display()))?;
        Ok((Self { temp, done: false }, file))
    }

    #[cfg(test)]
    pub(crate) fn temp_path(&self) -> &Path {
        &self.temp
    }

    /// Give the finished file its real name, replacing any file already there.
    pub(crate) fn keep(mut self, final_path: &Path) -> Result<()> {
        std::fs::rename(&self.temp, final_path)
            .with_context(|| format!("Can't finish {}", final_path.display()))?;
        self.done = true;
        Ok(())
    }
}

impl Drop for PartialFile {
    fn drop(&mut self) {
        if !self.done {
            let _ = std::fs::remove_file(&self.temp);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::PartitionInfo;

    pub(crate) fn sample_drive(path: &str, model: &str, size: u64, serial: &str) -> TargetDriveInfo {
        TargetDriveInfo {
            device_path: path.to_string(),
            model: model.to_string(),
            bus_type: "USB".to_string(),
            partition_style: "GPT".to_string(),
            size_bytes: size,
            is_removable_usb: true,
            is_system_disk: false,
            safe_to_flash: true,
            has_macos_partitions: false,
            has_efi_partition: false,
            macos_summary: None,
            partitions: vec![PartitionInfo {
                partition_number: 1,
                offset_bytes: 1 << 20,
                size_bytes: size - (2 << 20),
                gpt_type_guid: String::new(),
                filesystem_kind: "Windows Basic Data".to_string(),
                drive_letter: Some("E".to_string()),
                volume_guid_path: None,
                is_macos: false,
                is_efi: false,
            }],
            serial_number: Some(serial.to_string()),
            unique_id: None,
            fingerprint: drive_fingerprint(model, size, Some(serial), None),
        }
    }

    #[test]
    fn a_renumbered_drive_is_refused() {
        let backed_up = sample_drive(r"\\.\PhysicalDrive1", "WD_BLACK SN770", 2_000_398_934_016, "A1");
        let now_there = sample_drive(r"\\.\PhysicalDrive1", "Samsung 990", 2_000_398_934_016, "B2");
        assert!(check_fingerprint(&backed_up, Some(&backed_up.fingerprint)).is_ok());

        let err = check_fingerprint(&now_there, Some(&backed_up.fingerprint)).unwrap_err().to_string();
        assert!(err.contains("Samsung 990") && err.contains("WD_BLACK SN770"), "{err}");
        assert!(err.contains("Nothing was written"), "{err}");
    }

    #[test]
    fn identical_models_are_told_apart_by_serial() {
        let a = sample_drive("/dev/sdb", "SanDisk Ultra", 64_000_000_000, "111");
        let b = sample_drive("/dev/sdb", "SanDisk Ultra", 64_000_000_000, "222");
        assert!(check_fingerprint(&b, Some(&a.fingerprint)).is_err());
    }

    #[test]
    fn drives_that_cannot_be_told_apart_are_refused() {
        let drive = |path: &str, serial: &str| sample_drive(path, "SanDisk Ultra", 64_000_000_000, serial);
        let connected = vec![drive("/dev/sdb", "0"), drive("/dev/sdc", "0"), drive("/dev/sdd", "7")];
        let twin = connected[0].fingerprint.clone();
        let single = connected[2].fingerprint.clone();

        for path in ["/dev/sdb", "/dev/sdc"] {
            let err = confirm_drive(connected.clone(), path, Some(&twin)).unwrap_err().to_string();
            assert!(err.contains("can't be told apart") && err.contains("Nothing was written"), "{err}");
        }
        assert_eq!(confirm_drive(connected.clone(), "/dev/sdd", Some(&single)).unwrap().device_path, "/dev/sdd");
        // Named directly on the command line, without a fingerprint
        assert_eq!(confirm_drive(connected.clone(), "/dev/sdc", None).unwrap().device_path, "/dev/sdc");
        assert!(confirm_drive(connected, "/dev/sde", Some(&single)).is_err());
    }

    #[test]
    fn images_stored_on_the_target_are_detected() {
        let d = sample_drive(r"\\.\PhysicalDrive2", "Stick", 64_000_000_000, "1");
        assert!(drive_holds_path(&d, r"e:\images\boot.img"));
        assert!(drive_holds_path(&d, r"\\?\E:\images\boot.img"));
        assert!(!drive_holds_path(&d, r"C:\images\boot.img"));
        assert!(!drive_holds_path(&d, "/home/me/boot.img"));
    }

    #[test]
    fn df_output_is_read_in_bytes() {
        let text = "Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/sda1 1000 400 600 40% /\n";
        assert_eq!(parse_df_available(text), Some(600 * 1024));
        assert_eq!(parse_df_available(""), None);
    }

    #[test]
    fn exports_never_overwrite() {
        let dir = std::env::temp_dir().join(format!("odb_unique_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("notes.txt");
        assert_eq!(unique_path(&p), p);
        std::fs::write(&p, b"1").unwrap();
        assert_eq!(unique_path(&p), dir.join("notes (2).txt"));
        std::fs::write(dir.join("notes (2).txt"), b"2").unwrap();
        assert_eq!(unique_path(&p), dir.join("notes (3).txt"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
