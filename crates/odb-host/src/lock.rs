//! One running copy of the app at a time.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

/// Held while this copy of the app is the only one. The system lets go of it when the app ends, even
/// in a crash, and it works between a normal copy and one running as administrator.
pub struct InstanceLock(#[allow(dead_code)] File);

impl InstanceLock {
    /// Take the lock on `path`, or return `None` if another copy still has it after `wait`.
    pub fn acquire(path: &Path, wait: Duration) -> io::Result<Option<Self>> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let started = Instant::now();
        loop {
            if let Some(file) = try_lock(path)? {
                return Ok(Some(Self(file)));
            }
            if started.elapsed() >= wait {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

#[cfg(target_os = "windows")]
fn try_lock(path: &Path) -> io::Result<Option<File>> {
    use std::os::windows::fs::OpenOptionsExt;
    const ERROR_SHARING_VIOLATION: i32 = 32;
    // Share mode 0: nobody else can open the file until this handle closes
    match OpenOptions::new().create(true).truncate(false).write(true).share_mode(0).open(path) {
        Ok(file) => Ok(Some(file)),
        Err(e) if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION) => Ok(None),
        Err(e) => Err(e),
    }
}

#[cfg(unix)]
fn try_lock(path: &Path) -> io::Result<Option<File>> {
    use std::os::fd::AsRawFd;
    extern "C" {
        fn flock(fd: i32, operation: i32) -> i32;
    }
    const LOCK_EX: i32 = 2;
    const LOCK_NB: i32 = 4;
    let file = OpenOptions::new().create(true).truncate(false).write(true).open(path)?;
    // SAFETY: the descriptor belongs to `file`, which is still open
    if unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) } == 0 {
        return Ok(Some(file));
    }
    match io::Error::last_os_error() {
        e if e.kind() == io::ErrorKind::WouldBlock => Ok(None),
        e => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_holder_at_a_time() {
        let path = std::env::temp_dir().join(format!("odb_lock_{}", std::process::id()));
        let first = InstanceLock::acquire(&path, Duration::ZERO).unwrap();
        assert!(first.is_some());
        assert!(InstanceLock::acquire(&path, Duration::from_millis(150)).unwrap().is_none());
        drop(first);
        assert!(InstanceLock::acquire(&path, Duration::ZERO).unwrap().is_some());
        let _ = std::fs::remove_file(&path);
    }
}
