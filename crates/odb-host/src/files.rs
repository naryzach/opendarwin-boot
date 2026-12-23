//! Files that must never be left half written.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::time::Duration;

/// Write a file so that a crash or power cut leaves either the old version or the new one.
/// The previous version, if any, is kept next to it as `<name>.bak`.
pub fn replace_file(path: &Path, contents: &[u8]) -> io::Result<()> {
    let beside = |ending: &str| {
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(ending);
        path.with_file_name(name)
    };
    let temp = beside(".new");
    let mut file = File::create(&temp)?;
    file.write_all(contents)?;
    file.sync_all()?;
    drop(file);
    if path.exists() {
        // By way of a rename too, so the backup is never half written either
        let backup_temp = beside(".bak.new");
        fs::copy(path, &backup_temp)?;
        rename(&backup_temp, &beside(".bak"))?;
    }
    rename(&temp, path)
}

/// Rename over an existing file. Virus scanners briefly hold on to new files, so try a few times.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    for _ in 0..10 {
        match fs::rename(from, to) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => std::thread::sleep(Duration::from_millis(50)),
            result => return result,
        }
    }
    fs::rename(from, to)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_previous_version_is_kept() {
        let dir = std::env::temp_dir().join(format!("odb_replace_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("list.json");
        replace_file(&path, b"one").unwrap();
        assert!(!dir.join("list.json.bak").exists());
        replace_file(&path, b"two").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
        assert_eq!(fs::read(dir.join("list.json.bak")).unwrap(), b"one");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2, "no temporary files left");
        let _ = fs::remove_dir_all(&dir);
    }
}
