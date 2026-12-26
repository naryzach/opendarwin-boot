//! Keeping the computer from going to sleep during long tasks.

/// While this exists, the computer won't go to sleep by itself. The screen may still turn off, and
/// choosing Sleep or closing a laptop's lid still works.
///
/// This is best effort: if the system refuses, the task simply runs without it.
pub struct KeepAwake(#[allow(dead_code)] Option<imp::Request>);

impl KeepAwake {
    pub fn start(reason: &str) -> Self {
        Self(imp::Request::start(reason))
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use std::sync::mpsc;

    const ES_CONTINUOUS: u32 = 0x8000_0000;
    const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;

    #[link(name = "kernel32")]
    extern "system" {
        fn SetThreadExecutionState(flags: u32) -> u32;
    }

    /// Dropping this ends the thread below.
    pub struct Request(#[allow(dead_code)] mpsc::Sender<()>);

    impl Request {
        pub fn start(_reason: &str) -> Option<Self> {
            let (tx, rx) = mpsc::channel::<()>();
            // Windows ties the request to one thread, and a task can start and end on different ones
            std::thread::Builder::new()
                .name("keep-awake".to_string())
                .spawn(move || {
                    // SAFETY: only takes flags
                    unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
                    let _ = rx.recv();
                    // SAFETY: as above
                    unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
                })
                .ok()?;
            Some(Self(tx))
        }
    }
}

#[cfg(unix)]
mod imp {
    use std::process::{Child, Command, Stdio};

    /// A helper program that holds the request. It ends by itself when its input closes, which also
    /// happens if this program crashes.
    pub struct Request(Child);

    impl Request {
        pub fn start(reason: &str) -> Option<Self> {
            let mut cmd = if cfg!(target_os = "macos") {
                let mut cmd = Command::new("/usr/bin/caffeinate");
                cmd.args(["-i", "/bin/cat"]);
                cmd
            } else {
                let mut cmd = Command::new("systemd-inhibit");
                cmd.args(["--what=sleep:idle", "--who=OpenDarwinBoot", &format!("--why={reason}"), "cat"]);
                cmd
            };
            let child = cmd.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok()?;
            Some(Self(child))
        }
    }

    impl Drop for Request {
        fn drop(&mut self) {
            drop(self.0.stdin.take());
            let _ = self.0.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_ends_when_dropped() {
        let started = std::time::Instant::now();
        drop(KeepAwake::start("a test"));
        assert!(started.elapsed() < std::time::Duration::from_secs(20));
    }
}
