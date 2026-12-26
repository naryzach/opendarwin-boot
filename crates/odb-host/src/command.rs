//! Running other programs without letting them hang this one.

use std::io::{self, Read};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// How long to wait for the last output of a program that has already exited.
const LAST_OUTPUT: Duration = Duration::from_secs(5);

/// Run a command without a console window and collect its output, giving up after `limit`.
///
/// A program that overruns is stopped, and the error's kind is `TimedOut`. A failing drive can keep
/// a program stuck where not even that works, so this never waits for it to end.
pub fn run(cmd: &mut Command, limit: Duration) -> io::Result<Output> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let name = cmd.get_program().to_string_lossy().into_owned();
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default().to_string();
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| io::Error::new(e.kind(), format!("Couldn't run {name}: {e}")))?;

    // Read while it runs: a full pipe would block it
    let stdout = read_in_background(child.stdout.take());
    let stderr = read_in_background(child.stderr.take());

    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() >= limit {
            let _ = child.kill();
            std::thread::spawn(move || child.wait());
            return Err(too_slow(&name, limit));
        }
        std::thread::sleep(Duration::from_millis(15));
    };
    // Something it started may still hold the pipes open, so don't wait for them forever either
    let collect = |rx: mpsc::Receiver<Vec<u8>>| rx.recv_timeout(LAST_OUTPUT).map_err(|_| too_slow(&name, limit));
    Ok(Output { status, stdout: collect(stdout)?, stderr: collect(stderr)? })
}

fn read_in_background(pipe: Option<impl Read + Send + 'static>) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        let _ = tx.send(bytes);
    });
    rx
}

fn too_slow(name: &str, limit: Duration) -> io::Error {
    io::Error::new(
        io::ErrorKind::TimedOut,
        format!("{name} didn't answer within {} seconds. A failing or disconnected drive can cause this.", limit.as_secs()),
    )
}

/// `run` for a program and its arguments.
pub fn run_tool(program: &str, args: &[&str], limit: Duration) -> io::Result<Output> {
    run(Command::new(program).args(args), limit)
}

/// Windows PowerShell by its full path, so a program with the same name elsewhere can't be picked up.
pub fn powershell_exe() -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(|root| PathBuf::from(root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from("powershell"))
}

/// Windows PowerShell otherwise answers in the system's old code page, where an accented device name
/// isn't valid UTF-8 and makes the whole answer unreadable. Locked-down PCs may not allow the change.
const ANSWER_IN_UTF8: &str =
    "try { [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false } catch {}\n";

/// Run a PowerShell script and collect its output as UTF-8, giving up after `limit`.
pub fn powershell(script: &str, limit: Duration) -> io::Result<Output> {
    let script = format!("{ANSWER_IN_UTF8}{script}");
    run(
        Command::new(powershell_exe()).args(["-NoProfile", "-NonInteractive", "-Command", &script]),
        limit,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(windows: &str, unix: &str) -> Command {
        let mut cmd = Command::new(if cfg!(windows) { "cmd" } else { "sh" });
        cmd.args(if cfg!(windows) { ["/C", windows] } else { ["-c", unix] });
        cmd
    }

    #[test]
    fn output_and_exit_code_are_returned() {
        let out = run(&mut shell("echo hello& exit 3", "echo hello; exit 3"), Duration::from_secs(30)).unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "hello");
        assert_eq!(out.status.code(), Some(3));
    }

    #[test]
    fn a_program_that_hangs_is_given_up_on() {
        let started = Instant::now();
        let err = run(&mut shell("ping -n 30 127.0.0.1", "sleep 30"), Duration::from_millis(300)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn more_output_than_a_pipe_holds_is_read() {
        let mut cmd = shell("for /L %i in (1,1,9000) do @echo 0123456789012345678901234567890", "yes 0123456789 | head -c 300000");
        let out = run(&mut cmd, Duration::from_secs(60)).unwrap();
        assert!(out.stdout.len() >= 250_000, "{}", out.stdout.len());
    }

    #[test]
    fn a_missing_program_is_named() {
        let err = run_tool("odb-no-such-program", &[], Duration::from_secs(5)).unwrap_err();
        assert!(err.to_string().contains("odb-no-such-program"), "{err}");
    }
}
