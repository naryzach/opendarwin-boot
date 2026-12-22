//! Opening a whole physical disk for writing, and writing an image to it with a full read-back check.

use crate::TargetDriveInfo;
use anyhow::{bail, Context, Result};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};

const SECTOR: usize = 512;
const IO_CHUNK: usize = 4 * 1024 * 1024;

/// A physical disk opened for writing. On Windows every volume on it stays locked and dismounted
/// until this is dropped, so nothing else can write to the disk at the same time.
pub struct RawDisk {
    file: File,
    #[cfg(target_os = "windows")]
    _locks: Vec<win::VolumeLock>,
}

impl RawDisk {
    /// Lock and open `drive`. Fails before anything is written if part of the disk is in use.
    pub fn open(drive: &TargetDriveInfo) -> Result<Self> {
        if drive.is_system_disk {
            bail!(
                "SAFETY REFUSAL: '{}' ({}) is the host system disk and can never be overwritten.",
                drive.device_path,
                drive.model
            );
        }
        #[cfg(target_os = "windows")]
        {
            let locks = win::lock_volumes(drive)?;
            let file = win::open_disk(&drive.device_path)?;
            win::delete_drive_layout(&file);
            Ok(Self { file, _locks: locks })
        }
        #[cfg(not(target_os = "windows"))]
        {
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&drive.device_path)
                .with_context(|| format!("Failed to open '{}' for writing (run as root)", drive.device_path))?;
            Ok(Self { file })
        }
    }

    pub fn file(&mut self) -> &mut File {
        &mut self.file
    }

    /// Push everything to the device, and drop cached pages so a read-back check reads the disk.
    pub fn sync(&mut self) -> Result<()> {
        self.file.flush()?;
        #[cfg(not(target_os = "windows"))]
        self.file.sync_all().context("The disk reported an error while saving")?;
        #[cfg(target_os = "linux")]
        {
            use std::os::fd::AsRawFd;
            let _ = std::process::Command::new("blockdev")
                .arg("--flushbufs")
                .arg(format!("/proc/{}/fd/{}", std::process::id(), self.file.as_raw_fd()))
                .output();
        }
        Ok(())
    }

    /// Ask the OS to re-read the partition table, then release the disk.
    pub fn finish(self) {
        #[cfg(target_os = "windows")]
        win::refresh_disk(&self.file);
    }
}

fn read_full<R: Read>(src: &mut R, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut got = 0;
    while got < buf.len() {
        match src.read(&mut buf[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(got)
}

/// Copy `size` bytes from the start of `src` to the start of `dst`, padding the last sector.
pub fn write_image<S, D, F>(src: &mut S, dst: &mut D, size: u64, on_progress: &mut F) -> Result<()>
where
    S: Read + Seek,
    D: Write + Seek,
    F: FnMut(u64, u64),
{
    src.seek(SeekFrom::Start(0))?;
    dst.seek(SeekFrom::Start(0))?;
    let mut buf = vec![0u8; IO_CHUNK];
    let mut done = 0u64;
    while done < size {
        let want = (size - done).min(IO_CHUNK as u64) as usize;
        let n = read_full(src, &mut buf[..want])?;
        if n < want {
            bail!("The image ended early at {} of {} bytes", done + n as u64, size);
        }
        // Raw disks only accept whole sectors
        let padded = n.div_ceil(SECTOR) * SECTOR;
        buf[n..padded].fill(0);
        dst.write_all(&buf[..padded])
            .with_context(|| format!("Write failed at {:.1} MB", done as f64 / 1e6))?;
        done += n as u64;
        on_progress(done, size);
    }
    dst.flush()?;
    Ok(())
}

/// Read back every byte that was written and compare it with the image.
pub fn verify_image<S, D, F>(src: &mut S, dst: &mut D, size: u64, on_progress: &mut F) -> Result<()>
where
    S: Read + Seek,
    D: Read + Seek,
    F: FnMut(u64, u64),
{
    src.seek(SeekFrom::Start(0))?;
    dst.seek(SeekFrom::Start(0))?;
    let mut expected = vec![0u8; IO_CHUNK];
    let mut actual = vec![0u8; IO_CHUNK];
    let mut done = 0u64;
    while done < size {
        let n = (size - done).min(IO_CHUNK as u64) as usize;
        let padded = n.div_ceil(SECTOR) * SECTOR;
        if read_full(src, &mut expected[..n])? < n {
            bail!("The image changed while it was being checked");
        }
        if read_full(dst, &mut actual[..padded])? < padded {
            bail!("The drive stopped returning data at {:.1} MB. It may be faulty or smaller than it claims.", done as f64 / 1e6);
        }
        if expected[..n] != actual[..n] {
            let at = expected[..n].iter().zip(&actual[..n]).position(|(a, b)| a != b).unwrap_or(0);
            bail!(
                "Read-back check failed at byte {}. The drive did not store what was written, so don't boot from it.",
                done + at as u64
            );
        }
        done += n as u64;
        on_progress(done, size);
    }
    Ok(())
}

#[cfg(target_os = "windows")]
mod win {
    use crate::TargetDriveInfo;
    use anyhow::{bail, Result};
    use std::fs::File;
    use std::os::windows::io::{AsRawHandle, FromRawHandle};

    type Handle = *mut core::ffi::c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileW(
            lpFileName: *const u16,
            dwDesiredAccess: u32,
            dwShareMode: u32,
            lpSecurityAttributes: *mut core::ffi::c_void,
            dwCreationDisposition: u32,
            dwFlagsAndAttributes: u32,
            hTemplateFile: Handle,
        ) -> Handle;
        fn DeviceIoControl(
            hDevice: Handle,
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
    const IOCTL_DISK_DELETE_DRIVE_LAYOUT: u32 = 0x0007_C100;
    const IOCTL_DISK_UPDATE_PROPERTIES: u32 = 0x0007_0140;

    /// An open handle to a locked volume. Closing the handle releases the lock.
    pub struct VolumeLock(#[allow(dead_code)] File);

    fn open(path: &str, flags: u32) -> std::io::Result<File> {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = std::ffi::OsStr::new(path)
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
                flags,
                core::ptr::null_mut(),
            )
        };
        if handle as isize == INVALID_HANDLE {
            return Err(std::io::Error::last_os_error());
        }
        Ok(unsafe { File::from_raw_handle(handle) })
    }

    fn ioctl(file: &File, code: u32) -> std::io::Result<()> {
        let mut returned = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                file.as_raw_handle() as Handle,
                code,
                core::ptr::null_mut(),
                0,
                core::ptr::null_mut(),
                0,
                &mut returned,
                core::ptr::null_mut(),
            )
        };
        if ok == 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    /// Lock and dismount every volume on the disk. Windows rejects raw writes inside a mounted
    /// volume, so skipping this could make a write fail halfway through.
    pub fn lock_volumes(drive: &TargetDriveInfo) -> Result<Vec<VolumeLock>> {
        let mut locks = Vec::new();
        for part in &drive.partitions {
            let (path, label) = match (&part.volume_guid_path, &part.drive_letter) {
                (Some(guid), letter) => (
                    guid.trim_end_matches('\\').to_string(),
                    letter.as_ref().map(|l| format!("{}:", l)),
                ),
                (None, Some(letter)) => (format!(r"\\.\{}:", letter), Some(format!("{}:", letter))),
                (None, None) => continue,
            };
            let label = label.unwrap_or_else(|| format!("partition {}", part.partition_number));
            let volume = match open(&path, 0) {
                Ok(v) => v,
                Err(e) => bail!(
                    "Couldn't open {} on {} to lock it (run as Administrator): {}. Nothing was written.",
                    label,
                    drive.model,
                    e
                ),
            };
            let mut result = ioctl(&volume, FSCTL_LOCK_VOLUME);
            for _ in 0..20 {
                if result.is_ok() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(150));
                result = ioctl(&volume, FSCTL_LOCK_VOLUME);
            }
            if let Err(e) = result {
                bail!(
                    "{} on {} is in use by another program ({}). Close any open files and windows on it, then try again. Nothing was written.",
                    label,
                    drive.model,
                    e
                );
            }
            if let Err(e) = ioctl(&volume, FSCTL_DISMOUNT_VOLUME) {
                bail!("Couldn't dismount {} on {}: {}. Nothing was written.", label, drive.model, e);
            }
            locks.push(VolumeLock(volume));
        }
        Ok(locks)
    }

    pub fn open_disk(device_path: &str) -> Result<File> {
        match open(device_path, FILE_FLAG_WRITE_THROUGH) {
            Ok(f) => Ok(f),
            Err(e) => bail!("Failed to open '{}' for writing (run as Administrator): {}", device_path, e),
        }
    }

    /// Forget the old partitions. A blank disk has none, so failure here is expected and harmless.
    pub fn delete_drive_layout(file: &File) {
        let _ = ioctl(file, IOCTL_DISK_DELETE_DRIVE_LAYOUT);
    }

    pub fn refresh_disk(file: &File) {
        let _ = ioctl(file, IOCTL_DISK_UPDATE_PROPERTIES);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn image(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i * 31 % 251) as u8).collect()
    }

    #[test]
    fn writes_whole_image_and_pads_the_last_sector() {
        let img = image(IO_CHUNK + 700);
        let mut disk = Cursor::new(vec![0xFFu8; IO_CHUNK + 8192]);
        let mut last = (0, 0);
        write_image(&mut Cursor::new(&img), &mut disk, img.len() as u64, &mut |d, t| last = (d, t)).unwrap();
        assert_eq!(last, (img.len() as u64, img.len() as u64));

        let out = disk.get_ref();
        assert_eq!(&out[..img.len()], &img[..]);
        assert!(out[img.len()..IO_CHUNK + 1024].iter().all(|&b| b == 0), "sector tail is zeroed");
        assert_eq!(out[IO_CHUNK + 1024], 0xFF, "nothing past the image is touched");
        verify_image(&mut Cursor::new(&img), &mut disk, img.len() as u64, &mut |_, _| {}).unwrap();
    }

    #[test]
    fn verification_catches_damage_past_the_first_megabyte() {
        let img = image(3 * 1024 * 1024);
        let mut stored = img.clone();
        stored[2_500_000] ^= 0x01;
        let err = verify_image(
            &mut Cursor::new(&img),
            &mut Cursor::new(stored),
            img.len() as u64,
            &mut |_, _| {},
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("2500000"), "{err}");
    }

    #[test]
    fn a_short_image_or_drive_is_an_error() {
        let img = image(1024);
        assert!(write_image(&mut Cursor::new(&img), &mut Cursor::new(vec![0u8; 4096]), 2048, &mut |_, _| {}).is_err());
        assert!(verify_image(&mut Cursor::new(&img), &mut Cursor::new(vec![0u8; 512]), 1024, &mut |_, _| {}).is_err());
    }
}
