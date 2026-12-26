//! Recognizing and stopping other programs.
//!
//! The system reuses process IDs, sometimes within minutes and always after a restart. A saved ID on
//! its own can therefore point at any program, so it's only trusted together with `started`.

use std::io;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessInfo {
    /// When it started, in the system's own form. No later process with the same ID has the same value.
    pub started: String,
    /// File name of the program, such as `qemu-system-x86_64.exe`. Empty if the system won't say.
    pub program: String,
}

/// The process that has this ID now, or `None` if there isn't a running one.
pub fn find(pid: u32) -> Option<ProcessInfo> {
    imp::find(pid)
}

/// Force a process to end, but only if it's still the one that started at `started`.
/// Returns `false` if that process is already gone, and an error if it's still running after `wait`.
pub fn stop(pid: u32, started: &str, wait: Duration) -> io::Result<bool> {
    imp::stop(pid, started, wait)
}

#[cfg(target_os = "windows")]
mod imp {
    use super::ProcessInfo;
    use std::ffi::c_void;
    use std::io;
    use std::time::Duration;

    type RawHandle = *mut c_void;

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct FileTime {
        low: u32,
        high: u32,
    }

    const PROCESS_TERMINATE: u32 = 0x0001;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const SYNCHRONIZE: u32 = 0x0010_0000;
    const WAIT_OBJECT_0: u32 = 0;
    const STILL_ACTIVE: u32 = 259;

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> RawHandle;
        fn CloseHandle(handle: RawHandle) -> i32;
        fn GetProcessTimes(
            process: RawHandle,
            created: *mut FileTime,
            exited: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
        fn QueryFullProcessImageNameW(process: RawHandle, flags: u32, name: *mut u16, size: *mut u32) -> i32;
        fn GetExitCodeProcess(process: RawHandle, exit_code: *mut u32) -> i32;
        fn WaitForSingleObject(handle: RawHandle, milliseconds: u32) -> u32;
        fn TerminateProcess(process: RawHandle, exit_code: u32) -> i32;
    }

    /// An open process. While it's open, Windows can't give its ID to another one.
    struct Process(RawHandle);

    impl Drop for Process {
        fn drop(&mut self) {
            // SAFETY: the handle came from OpenProcess and is closed only here
            unsafe { CloseHandle(self.0) };
        }
    }

    impl Process {
        fn open(pid: u32, access: u32) -> io::Result<Self> {
            // SAFETY: plain values in, and the result is checked
            let handle = unsafe { OpenProcess(access, 0, pid) };
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(handle))
        }

        fn is_running(&self) -> bool {
            let mut code = 0;
            // SAFETY: `code` is a valid place to write to
            unsafe { GetExitCodeProcess(self.0, &mut code) != 0 && code == STILL_ACTIVE }
        }

        fn has_exited(&self, wait: Duration) -> bool {
            let ms = u32::try_from(wait.as_millis()).unwrap_or(u32::MAX - 1);
            // SAFETY: the handle is open and has SYNCHRONIZE access
            unsafe { WaitForSingleObject(self.0, ms) == WAIT_OBJECT_0 }
        }

        fn started(&self) -> Option<String> {
            let mut times = [FileTime::default(); 4];
            let [created, exited, kernel, user] = &mut times;
            // SAFETY: four valid places to write to
            let ok = unsafe { GetProcessTimes(self.0, created, exited, kernel, user) };
            (ok != 0).then(|| ((u64::from(times[0].high) << 32) | u64::from(times[0].low)).to_string())
        }

        fn program(&self) -> Option<String> {
            let mut buf = vec![0u16; 1024];
            let mut len = buf.len() as u32;
            // SAFETY: `len` is the size of `buf` in characters
            let ok = unsafe { QueryFullProcessImageNameW(self.0, 0, buf.as_mut_ptr(), &mut len) };
            let path = String::from_utf16_lossy(buf.get(..len as usize)?);
            (ok != 0).then(|| path.rsplit('\\').next().unwrap_or_default().to_string())
        }
    }

    pub fn find(pid: u32) -> Option<ProcessInfo> {
        // The only access that programs running as administrator allow to others
        let process = Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
        if !process.is_running() {
            return None;
        }
        Some(ProcessInfo { started: process.started()?, program: process.program().unwrap_or_default() })
    }

    pub fn stop(pid: u32, started: &str, wait: Duration) -> io::Result<bool> {
        if !find(pid).is_some_and(|p| p.started == started) {
            return Ok(false);
        }
        let process = Process::open(pid, PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE)?;
        // Checked again on the handle that gets used, which can't change to another process
        if process.started().as_deref() != Some(started) {
            return Ok(false);
        }
        // SAFETY: the handle is open and has PROCESS_TERMINATE access
        let failed = unsafe { TerminateProcess(process.0, 1) } == 0;
        let error = io::Error::last_os_error();
        if process.has_exited(wait) {
            return Ok(true);
        }
        Err(if failed { error } else { io::Error::from(io::ErrorKind::TimedOut) })
    }
}

#[cfg(unix)]
mod imp {
    use super::ProcessInfo;
    use std::io;
    use std::time::{Duration, Instant};

    extern "C" {
        fn kill(pid: i32, signal: i32) -> i32;
    }
    const SIGKILL: i32 = 9;
    const SIGTERM: i32 = 15;

    #[cfg(not(target_os = "macos"))]
    pub fn find(pid: u32) -> Option<ProcessInfo> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let (program, ticks) = super::parse_proc_stat(&stat)?;
        // The start time counts from boot, so it needs the boot it belongs to
        let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default();
        let program = std::fs::read_link(format!("/proc/{pid}/exe"))
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or(program);
        Some(ProcessInfo { started: format!("{}/{ticks}", boot.trim()), program })
    }

    #[cfg(target_os = "macos")]
    pub fn find(pid: u32) -> Option<ProcessInfo> {
        let mut cmd = std::process::Command::new("/bin/ps");
        cmd.args(["-o", "stat=,lstart=,comm=", "-p", &pid.to_string()]).env("LC_ALL", "C");
        let out = crate::run(&mut cmd, Duration::from_secs(10)).ok()?;
        super::parse_ps(&String::from_utf8_lossy(&out.stdout))
    }

    pub fn stop(pid: u32, started: &str, wait: Duration) -> io::Result<bool> {
        let is_running = || find(pid).is_some_and(|p| p.started == started);
        let id = i32::try_from(pid).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        if !is_running() {
            return Ok(false);
        }
        // Ask first, so the program can close its files. Insist halfway through.
        for signal in [SIGTERM, SIGKILL] {
            // SAFETY: only takes numbers
            if unsafe { kill(id, signal) } != 0 && is_running() {
                return Err(io::Error::last_os_error());
            }
            let asked = Instant::now();
            while asked.elapsed() < wait / 2 {
                if !is_running() {
                    return Ok(true);
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        Err(io::Error::from(io::ErrorKind::TimedOut))
    }
}

/// Program name and start time from `/proc/<pid>/stat`, or `None` for a process that has ended but
/// hasn't been collected yet.
#[cfg_attr(not(any(test, all(unix, not(target_os = "macos")))), allow(dead_code))]
fn parse_proc_stat(stat: &str) -> Option<(String, u64)> {
    // The name is in parentheses and can contain anything, including more parentheses
    let (open, close) = (stat.find('(')?, stat.rfind(')')?);
    let name = stat.get(open + 1..close)?.to_string();
    let fields: Vec<&str> = stat.get(close + 1..)?.split_whitespace().collect();
    if matches!(*fields.first()?, "Z" | "X" | "x") {
        return None;
    }
    // Field 22 of the line; the state after the name is field 3
    Some((name, fields.get(19)?.parse().ok()?))
}

/// The same from `ps -o stat=,lstart=,comm=`, where the start time is five words.
#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
fn parse_ps(line: &str) -> Option<ProcessInfo> {
    let mut words = line.split_whitespace();
    if words.next()?.starts_with('Z') {
        return None;
    }
    let started: Vec<&str> = words.by_ref().take(5).collect();
    let command = words.collect::<Vec<_>>().join(" ");
    (started.len() == 5).then(|| ProcessInfo {
        started: started.join(" "),
        program: command.rsplit('/').next().unwrap_or_default().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    #[test]
    fn this_program_is_found_and_stays_the_same() {
        let me = find(std::process::id()).unwrap();
        assert!(me.program.contains("odb_host"), "{me:?}");
        assert_eq!(find(std::process::id()), Some(me));
        assert_eq!(find(u32::MAX - 1), None);
    }

    #[test]
    fn only_the_right_process_is_stopped() {
        let mut child = if cfg!(windows) {
            Command::new("ping").args(["-n", "60", "127.0.0.1"]).stdout(Stdio::null()).spawn().unwrap()
        } else {
            Command::new("sleep").arg("60").spawn().unwrap()
        };
        let pid = child.id();
        let now = find(pid).unwrap();

        // The same ID, saved for a program that ended earlier
        assert!(!stop(pid, "an earlier time", Duration::from_secs(5)).unwrap());
        assert_eq!(find(pid), Some(now.clone()), "left alone");

        assert!(stop(pid, &now.started, Duration::from_secs(10)).unwrap());
        assert_eq!(find(pid), None);
        assert!(!stop(pid, &now.started, Duration::from_secs(5)).unwrap(), "already gone");
        let _ = child.wait();
    }

    #[test]
    fn linux_process_lines_are_read() {
        let line = "4242 (qemu (x) 86) S 1 4242 4242 0 -1 4194560 1 2 3 4 5 6 7 8 20 0 9 0 987654 11 12";
        assert_eq!(parse_proc_stat(line), Some(("qemu (x) 86".to_string(), 987_654)));
        assert_eq!(parse_proc_stat(&line.replace(") S ", ") Z ")), None);
        assert_eq!(parse_proc_stat("nonsense"), None);
    }

    #[test]
    fn mac_process_lines_are_read() {
        let info = parse_ps("Ss   Wed Dec 23 09:15:02 2026     /opt/homebrew/bin/qemu-system-x86_64\n").unwrap();
        assert_eq!(info.started, "Wed Dec 23 09:15:02 2026");
        assert_eq!(info.program, "qemu-system-x86_64");
        assert_eq!(parse_ps("Z    Wed Dec 23 09:15:02 2026     (qemu)"), None);
        assert_eq!(parse_ps(""), None);
    }
}
