//! Talking to the computer OpenDarwinBoot runs on: commands with time limits, other processes,
//! sleep, and files that must survive a crash.

mod awake;
mod command;
mod files;
mod lock;
mod process;

pub use awake::KeepAwake;
pub use command::{powershell, powershell_exe, run, run_tool};
pub use files::replace_file;
pub use lock::InstanceLock;
pub use process::{find as find_process, stop as stop_process, ProcessInfo};

/// Whether this program has administrator (or root) rights.
#[cfg(target_os = "windows")]
pub fn is_elevated() -> bool {
    #[link(name = "shell32")]
    extern "system" {
        fn IsUserAnAdmin() -> i32;
    }
    // SAFETY: takes no arguments and only reads this process's token
    unsafe { IsUserAnAdmin() != 0 }
}

#[cfg(unix)]
pub fn is_elevated() -> bool {
    extern "C" {
        fn geteuid() -> u32;
    }
    // SAFETY: takes no arguments and can't fail
    unsafe { geteuid() == 0 }
}
