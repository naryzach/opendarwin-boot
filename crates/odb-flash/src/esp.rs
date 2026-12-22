//! Mounting an EFI System Partition and replacing the `EFI` folder on it without ever leaving the
//! drive with no bootloader.

use crate::TargetDriveInfo;
use anyhow::{bail, Context, Result};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

const BACKUP_PREFIX: &str = "EFI.odb-backup-";
const STAGING_DIR: &str = "EFI.odb-new";
/// Room left free on the partition for directory entries and FAT cluster rounding.
const SPACE_MARGIN: u64 = 4 * 1024 * 1024;

/// An EFI System Partition that is reachable through a normal path.
pub struct MountedEsp {
    root: PathBuf,
    /// Set when this program mounted the partition and so has to unmount it.
    #[cfg_attr(not(any(target_os = "windows", target_os = "macos")), allow(dead_code))]
    unmount: Option<String>,
}

impl MountedEsp {
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Mount the EFI System Partition of `drive`, or use the drive letter it already has.
    pub fn mount(drive: &TargetDriveInfo) -> Result<Self> {
        let esp = drive
            .partitions
            .iter()
            .find(|p| p.is_efi)
            .with_context(|| format!("No EFI System Partition found on '{}'", drive.device_path))?;

        #[cfg(target_os = "windows")]
        {
            if let Some(letter) = &esp.drive_letter {
                return Ok(Self { root: PathBuf::from(format!("{}:\\", letter)), unmount: None });
            }
            let disk_num: u64 = drive
                .device_path
                .trim_start_matches(r"\\.\PhysicalDrive")
                .parse()
                .context("Could not parse Windows disk number")?;
            let script = format!(
                r#"
$ErrorActionPreference = 'Stop'
$used = (Get-Volume | Where-Object DriveLetter).DriveLetter
$cand = @('Z','Y','X','W','V','U','T','S','R','Q') | Where-Object {{ $used -notcontains $_ }} | Select-Object -First 1
if (-not $cand) {{ throw "No free drive letters available to mount the EFI partition" }}
Add-PartitionAccessPath -DiskNumber {} -PartitionNumber {} -AccessPath ("$cand`:")
Write-Output $cand
"#,
                disk_num, esp.partition_number
            );
            let out = crate::run_hidden_powershell(&script)?;
            if !out.status.success() {
                bail!(
                    "Couldn't mount the EFI partition of {} (run OpenDarwinBoot as Administrator): {}",
                    drive.model,
                    String::from_utf8_lossy(&out.stderr).trim()
                );
            }
            let letter = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if letter.len() != 1 || !letter.chars().all(|c| c.is_ascii_alphabetic()) {
                bail!("Unexpected drive letter returned for the EFI partition: '{}'", letter);
            }
            Ok(Self {
                root: PathBuf::from(format!("{}:\\", letter)),
                unmount: Some(unmount_script(disk_num, esp.partition_number, &letter)),
            })
        }

        #[cfg(target_os = "macos")]
        {
            let slice = format!("{}s{}", drive.device_path, esp.partition_number);
            let out = std::process::Command::new("diskutil")
                .args(["mount", &slice])
                .output()
                .context("Failed to run diskutil mount")?;
            if !out.status.success() {
                bail!(
                    "Couldn't mount {} (run OpenDarwinBoot with administrator privileges): {}",
                    slice,
                    String::from_utf8_lossy(&out.stderr).trim()
                );
            }
            let info = std::process::Command::new("diskutil").args(["info", &slice]).output()?;
            let root = crate::diskutil_field(&String::from_utf8_lossy(&info.stdout), "Mount Point")
                .map(PathBuf::from)
                .with_context(|| format!("diskutil mounted {} but gave no mount point", slice))?;
            Ok(Self { root, unmount: Some(slice) })
        }

        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            let _ = esp;
            bail!("Updating an EFI partition automatically works on Windows and macOS. On Linux, mount the partition and copy the EFI folder yourself.");
        }
    }

    /// Unmount the partition if this program mounted it. Returns a line describing what happened.
    pub fn close(self) -> String {
        match self.unmount {
            None => "The EFI partition was already mounted, so it was left that way.".to_string(),
            #[cfg(target_os = "windows")]
            Some(script) => match crate::run_hidden_powershell(&script) {
                Ok(o) if o.status.success() => "The EFI partition was unmounted again.".to_string(),
                _ => format!(
                    "The EFI partition is still mounted at {}. Windows will release the letter when the drive is removed.",
                    self.root.display()
                ),
            },
            #[cfg(target_os = "macos")]
            Some(slice) => match std::process::Command::new("diskutil").args(["unmount", &slice]).output() {
                Ok(o) if o.status.success() => "The EFI partition was unmounted again.".to_string(),
                _ => format!("The EFI partition is still mounted at {}.", self.root.display()),
            },
            #[cfg(not(any(target_os = "windows", target_os = "macos")))]
            Some(_) => String::new(),
        }
    }
}

#[cfg(target_os = "windows")]
fn unmount_script(disk: u64, partition: u32, letter: &str) -> String {
    format!(
        "$ErrorActionPreference = 'Stop'; Remove-PartitionAccessPath -DiskNumber {disk} -PartitionNumber {partition} -AccessPath '{letter}:'; if (Test-Path -LiteralPath '{letter}:\\') {{ exit 3 }}"
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EfiSwap {
    /// Folder on the partition that now holds the previous `EFI`.
    pub backup_folder: Option<String>,
    pub files_copied: usize,
    /// Other systems' boot folders that were carried over, such as `Microsoft`.
    pub preserved: Vec<String>,
}

pub(crate) fn dir_stats(dir: &Path) -> Result<(usize, u64)> {
    let mut files = 0;
    let mut bytes = 0;
    for entry in std::fs::read_dir(dir).with_context(|| format!("Can't read {}", dir.display()))? {
        let entry = entry?;
        let meta = entry.metadata()?;
        if meta.is_dir() {
            let (f, b) = dir_stats(&entry.path())?;
            files += f;
            bytes += b;
        } else {
            files += 1;
            bytes += meta.len();
        }
    }
    Ok((files, bytes))
}

fn same_contents(a: &Path, b: &Path) -> Result<bool> {
    let (mut fa, mut fb) = (File::open(a)?, File::open(b)?);
    if fa.metadata()?.len() != fb.metadata()?.len() {
        return Ok(false);
    }
    let (mut ba, mut bb) = (vec![0u8; 256 * 1024], vec![0u8; 256 * 1024]);
    loop {
        let n = fa.read(&mut ba)?;
        if n == 0 {
            return Ok(true);
        }
        fb.read_exact(&mut bb[..n])?;
        if ba[..n] != bb[..n] {
            return Ok(false);
        }
    }
}

/// Copy a folder and read every file back to make sure it arrived intact.
fn copy_dir_checked(src: &Path, dst: &Path) -> Result<usize> {
    std::fs::create_dir_all(dst)?;
    let mut copied = 0;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let (from, to) = (entry.path(), dst.join(entry.file_name()));
        if from.is_dir() {
            copied += copy_dir_checked(&from, &to)?;
        } else {
            std::fs::copy(&from, &to).with_context(|| format!("Failed to copy {}", from.display()))?;
            if !same_contents(&from, &to)? {
                bail!("{} did not copy correctly", from.display());
            }
            copied += 1;
        }
    }
    Ok(copied)
}

fn child_dirs(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    names
}

fn on_esp_backups(esp_root: &Path) -> Vec<String> {
    child_dirs(esp_root).into_iter().filter(|n| n.starts_with(BACKUP_PREFIX)).collect()
}

/// Replace `<esp_root>/EFI` with `source`.
///
/// The new files are copied next to the old ones and checked before anything is swapped, so a full
/// or failing partition leaves the existing bootloader exactly as it was. The previous folder is
/// kept on the partition, and older on-partition backups are only removed once the swap has worked
/// or when their space is needed.
///
/// With `keep_other_loaders`, folders the new EFI doesn't provide (`Microsoft`, `ubuntu`...) are
/// carried over so other systems on the drive still boot.
pub fn swap_efi_folder(
    esp_root: &Path,
    source: &Path,
    keep_other_loaders: bool,
    timestamp: u64,
    free_space: impl Fn() -> Option<u64>,
) -> Result<EfiSwap> {
    let (source_files, source_bytes) = dir_stats(source)?;
    if source_files == 0 {
        bail!("{} has no files to install. Nothing was changed.", source.display());
    }
    let live = esp_root.join("EFI");
    let staging = esp_root.join(STAGING_DIR);

    // Left behind only if an earlier attempt was interrupted while copying
    if staging.exists() {
        std::fs::remove_dir_all(&staging).context("Couldn't clear an unfinished earlier update")?;
    }

    let provided = child_dirs(source);
    let preserved: Vec<String> = if keep_other_loaders && live.is_dir() {
        child_dirs(&live)
            .into_iter()
            .filter(|n| !provided.iter().any(|p| p.eq_ignore_ascii_case(n)))
            .collect()
    } else {
        Vec::new()
    };
    let mut needed = source_bytes + SPACE_MARGIN;
    for name in &preserved {
        needed += dir_stats(&live.join(name))?.1;
    }

    let mut old_backups = on_esp_backups(esp_root);
    while free_space().is_some_and(|free| free < needed) && !old_backups.is_empty() {
        let oldest = old_backups.remove(0);
        std::fs::remove_dir_all(esp_root.join(&oldest))
            .with_context(|| format!("Couldn't remove old backup {}", oldest))?;
    }
    if let Some(free) = free_space() {
        if free < needed {
            bail!(
                "The EFI partition is too full: {:.0} MB needed, {:.0} MB free. The existing bootloader was not changed.",
                needed as f64 / 1e6,
                free as f64 / 1e6
            );
        }
    }

    let staged = (|| -> Result<usize> {
        let copied = copy_dir_checked(source, &staging)?;
        for name in &preserved {
            copy_dir_checked(&live.join(name), &staging.join(name))?;
        }
        Ok(copied)
    })();
    let files_copied = match staged {
        Ok(n) => n,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(e.context("Copying the new EFI failed. The existing bootloader was not changed."));
        }
    };

    let mut backup_folder = None;
    if live.exists() {
        let name = format!("{}{}", BACKUP_PREFIX, timestamp);
        if let Err(e) = std::fs::rename(&live, esp_root.join(&name)) {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(anyhow::Error::new(e)
                .context("Couldn't set the existing EFI folder aside. The existing bootloader was not changed."));
        }
        backup_folder = Some(name);
    }
    if let Err(e) = std::fs::rename(&staging, &live) {
        if let Some(name) = &backup_folder {
            std::fs::rename(esp_root.join(name), &live).with_context(|| {
                format!("The update failed and the old EFI couldn't be put back. Rename '{}' to 'EFI' on the partition by hand.", name)
            })?;
        }
        let _ = std::fs::remove_dir_all(&staging);
        return Err(anyhow::Error::new(e).context("Couldn't activate the new EFI. The previous bootloader was put back."));
    }

    // One previous version is enough on a 200 MB partition; full history lives in the PC's backups
    for old in old_backups {
        let _ = std::fs::remove_dir_all(esp_root.join(old));
    }
    Ok(EfiSwap { backup_folder, files_copied, preserved })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn put(root: &Path, rel: &str, data: &[u8]) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, data).unwrap();
    }

    /// A partition that dual-boots Clover and Windows, plus a new OpenCore EFI to install.
    fn fixture(name: &str) -> Fixture {
        let root = std::env::temp_dir().join(format!("odb_esp_{}_{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        put(&root, "esp/EFI/BOOT/BOOTx64.efi", b"old");
        put(&root, "esp/EFI/CLOVER/config.plist", b"clover");
        put(&root, "esp/EFI/Microsoft/Boot/bootmgfw.efi", b"windows");
        put(&root, "new/BOOT/BOOTx64.efi", b"opencore");
        put(&root, "new/OC/config.plist", b"<plist/>");
        Fixture(root)
    }

    #[test]
    fn installing_keeps_windows_bootable_and_saves_the_old_folder() {
        let f = fixture("install");
        let esp = f.0.join("esp");
        put(&esp, "EFI.odb-backup-1/BOOT/BOOTx64.efi", b"ancient");

        let r = swap_efi_folder(&esp, &f.0.join("new"), true, 42, || None).unwrap();
        assert_eq!(r.files_copied, 2);
        assert_eq!(r.preserved, ["CLOVER", "Microsoft"]);
        assert_eq!(r.backup_folder.as_deref(), Some("EFI.odb-backup-42"));

        assert_eq!(std::fs::read(esp.join("EFI/BOOT/BOOTx64.efi")).unwrap(), b"opencore");
        assert_eq!(std::fs::read(esp.join("EFI/Microsoft/Boot/bootmgfw.efi")).unwrap(), b"windows");
        assert_eq!(std::fs::read(esp.join("EFI.odb-backup-42/BOOT/BOOTx64.efi")).unwrap(), b"old");
        assert!(!esp.join("EFI.odb-backup-1").exists(), "only the latest backup is kept");
        assert!(!esp.join(STAGING_DIR).exists());
    }

    #[test]
    fn restoring_reproduces_the_backup_exactly() {
        let f = fixture("restore");
        let esp = f.0.join("esp");
        let r = swap_efi_folder(&esp, &f.0.join("new"), false, 7, || None).unwrap();
        assert!(r.preserved.is_empty());
        assert_eq!(child_dirs(&esp.join("EFI")), ["BOOT", "OC"]);
    }

    #[test]
    fn a_full_partition_changes_nothing() {
        let f = fixture("full");
        let esp = f.0.join("esp");
        let err = swap_efi_folder(&esp, &f.0.join("new"), true, 42, || Some(10)).unwrap_err().to_string();
        assert!(err.contains("not changed"), "{err}");
        assert_eq!(std::fs::read(esp.join("EFI/BOOT/BOOTx64.efi")).unwrap(), b"old");
        assert_eq!(child_dirs(&esp), ["EFI"]);
    }

    #[test]
    fn an_empty_source_is_rejected() {
        let f = fixture("empty");
        let esp = f.0.join("esp");
        std::fs::create_dir_all(f.0.join("blank/OC")).unwrap();
        assert!(swap_efi_folder(&esp, &f.0.join("blank"), true, 42, || None).is_err());
        assert_eq!(std::fs::read(esp.join("EFI/BOOT/BOOTx64.efi")).unwrap(), b"old");
    }

    #[test]
    fn leftovers_from_an_interrupted_update_are_cleared() {
        let f = fixture("leftover");
        let esp = f.0.join("esp");
        put(&esp, "EFI.odb-new/junk.bin", b"junk");
        swap_efi_folder(&esp, &f.0.join("new"), true, 42, || None).unwrap();
        assert!(!esp.join("EFI/junk.bin").exists());
    }
}
