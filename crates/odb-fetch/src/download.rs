//! Downloads that survive a bad connection.

use anyhow::{anyhow, Context, Result};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::Duration;

/// Give up after this many attempts in a row that got nothing new.
const FRUITLESS_ATTEMPTS: u32 = 4;
/// A connection that sends nothing for this long is dropped and tried again.
const SILENCE: Duration = Duration::from_secs(45);

/// Where a file comes from.
#[derive(Debug, Clone, Copy)]
pub struct Source<'a> {
    pub url: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
}

/// A connection that never waits forever.
pub fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(SILENCE)
        .build()
}

/// Why an attempt ended early.
enum Failure {
    /// Trying again may help: a lost connection, or a busy server.
    Temporary(anyhow::Error),
    /// It won't: the file doesn't exist, access was refused, or the disk is full.
    Final(anyhow::Error),
}

/// Whether asking again could give a different answer.
fn worth_retrying(error: &ureq::Error) -> bool {
    match error {
        ureq::Error::Status(code, _) => *code >= 500 || matches!(code, 408 | 429),
        ureq::Error::Transport(_) => true,
    }
}

fn pause_before_retry(failed: u32) {
    // Tests would only be slowed down by this
    if !cfg!(test) {
        std::thread::sleep(Duration::from_secs(1 << failed.min(4)));
    }
}

/// Send a request, trying again if the connection or the server fails.
pub fn with_retries(mut send: impl FnMut() -> Result<ureq::Response, ureq::Error>) -> Result<ureq::Response> {
    let mut failed = 0;
    loop {
        match send() {
            Ok(response) => return Ok(response),
            Err(e) => {
                failed += 1;
                if failed == FRUITLESS_ATTEMPTS || !worth_retrying(&e) {
                    return Err(e.into());
                }
                pause_before_retry(failed);
            }
        }
    }
}

/// Download to `dest` by way of `partial`, which only takes its place once `check` accepts it.
///
/// If this is interrupted, `partial` stays behind and the next call continues from there. Both paths
/// must be on the same drive. `on_progress` gets `(bytes so far, total bytes)`, with a total of 0 if
/// the server didn't say.
pub fn download_checked<T>(
    source: Source,
    partial: &Path,
    dest: &Path,
    check: impl Fn(&Path) -> Result<T>,
    on_progress: &mut dyn FnMut(u64, u64),
) -> Result<T> {
    loop {
        let continued = std::fs::metadata(partial).is_ok_and(|m| m.len() > 0);
        download(source, partial, on_progress)?;
        match check(partial) {
            Ok(value) => {
                std::fs::rename(partial, dest).with_context(|| format!("Can't save {}", dest.display()))?;
                return Ok(value);
            }
            Err(e) => {
                std::fs::remove_file(partial)?;
                // The part left over from last time may have been the bad one, so start over once
                if !continued {
                    return Err(e);
                }
            }
        }
    }
}

/// Download to `dest`, continuing after whatever it already holds.
fn download(source: Source, dest: &Path, on_progress: &mut dyn FnMut(u64, u64)) -> Result<()> {
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dest)
        .with_context(|| format!("Can't create {}", dest.display()))?;
    let mut have = file.metadata()?.len();
    let mut furthest = have;
    let mut failed = 0;
    loop {
        match attempt(source, &mut file, &mut have, on_progress) {
            Ok(()) => return file.sync_all().context("The download couldn't be saved"),
            Err(Failure::Final(e)) => return Err(e.context(format!("Couldn't download {}", source.url))),
            Err(Failure::Temporary(e)) => {
                failed = if have > furthest { 0 } else { failed + 1 };
                furthest = furthest.max(have);
                if failed == FRUITLESS_ATTEMPTS {
                    return Err(e.context(format!(
                        "The connection to {} keeps failing. Try again later to continue from {} MB",
                        host(source.url),
                        have / 1_000_000
                    )));
                }
                pause_before_retry(failed);
            }
        }
    }
}

fn host(url: &str) -> &str {
    url.split("//").nth(1).and_then(|rest| rest.split('/').next()).unwrap_or(url)
}

/// First byte and total size from `bytes 100-199/200`.
fn parse_content_range(value: &str) -> Option<(u64, u64)> {
    let (range, total) = value.trim().strip_prefix("bytes ")?.split_once('/')?;
    Some((range.split('-').next()?.parse().ok()?, total.parse().ok()?))
}

fn attempt(
    source: Source,
    file: &mut File,
    have: &mut u64,
    on_progress: &mut dyn FnMut(u64, u64),
) -> std::result::Result<(), Failure> {
    let on_disk = |e: std::io::Error| Failure::Final(anyhow::Error::new(e).context("The download couldn't be saved"));

    // Compressed on the way, a file has no fixed positions to continue from
    let mut request = agent().get(source.url).set("Accept-Encoding", "identity");
    for (name, value) in source.headers {
        request = request.set(name, value);
    }
    if *have > 0 {
        request = request.set("Range", &format!("bytes={}-", have));
    }
    let response = match request.call() {
        Ok(response) => response,
        // Nothing comes after what's there: it's either complete, or not the same file
        Err(ureq::Error::Status(416, response)) => {
            if response.header("Content-Range") == Some(format!("bytes */{have}").as_str()) {
                return Ok(());
            }
            file.set_len(0).map_err(on_disk)?;
            *have = 0;
            return Err(Failure::Temporary(anyhow!("The file on the server has changed")));
        }
        Err(e) if worth_retrying(&e) => return Err(Failure::Temporary(e.into())),
        Err(e) => return Err(Failure::Final(e.into())),
    };

    let resumed = (response.status() == 206)
        .then(|| response.header("Content-Range").and_then(parse_content_range))
        .flatten()
        .filter(|(start, _)| *start == *have);
    let total = match resumed {
        Some((_, total)) => total,
        None => {
            // The server is sending the whole file again
            file.set_len(0).map_err(on_disk)?;
            *have = 0;
            if response.status() == 206 {
                return Err(Failure::Temporary(anyhow!("The server sent a different part than it was asked for")));
            }
            response.header("Content-Length").and_then(|v| v.parse().ok()).unwrap_or(0)
        }
    };

    file.seek(SeekFrom::Start(*have)).map_err(on_disk)?;
    let mut reader = response.into_reader();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = reader.read(&mut buf).map_err(|e| Failure::Temporary(e.into()))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(on_disk)?;
        *have += n as u64;
        on_progress(*have, total);
    }
    if *have < total {
        return Err(Failure::Temporary(anyhow!("The connection closed after {} of {} bytes", have, total)));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::path::PathBuf;

    /// How the test server answers one request.
    #[derive(Clone, Copy)]
    enum Answer {
        /// The rest of the file from the requested position, cut off after this many bytes.
        CutOffAfter(usize),
        Complete,
        /// The whole file, whatever was asked for.
        IgnoreRange,
        Status(u16),
    }

    /// Serve `body` once per answer. Returns the address, and a way to get the `Range` of each request.
    fn serve(body: Vec<u8>, answers: Vec<Answer>) -> (String, std::thread::JoinHandle<Vec<Option<u64>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/file", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for answer in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut from = None;
                for line in BufReader::new(stream.try_clone().unwrap()).lines() {
                    let line = line.unwrap().to_ascii_lowercase();
                    if let Some(range) = line.strip_prefix("range: bytes=") {
                        from = range.trim_end_matches('-').parse::<u64>().ok();
                    }
                    if line.is_empty() {
                        break;
                    }
                }
                asked.push(from);
                let start = from.unwrap_or(0) as usize;
                let (head, part) = match answer {
                    Answer::Status(code) => (format!("HTTP/1.1 {code} No\r\nContent-Length: 0\r\n"), &body[..0]),
                    Answer::IgnoreRange => (format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n", body.len()), &body[..]),
                    _ if start >= body.len() && start > 0 => (
                        format!("HTTP/1.1 416 No\r\nContent-Range: bytes */{}\r\nContent-Length: 0\r\n", body.len()),
                        &body[..0],
                    ),
                    Answer::CutOffAfter(_) | Answer::Complete => {
                        let rest = &body[start..];
                        let sent = if let Answer::CutOffAfter(n) = answer { &rest[..n] } else { rest };
                        let head = match from {
                            Some(_) => format!(
                                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{}/{}\r\nContent-Length: {}\r\n",
                                body.len() - 1,
                                body.len(),
                                rest.len()
                            ),
                            None => format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n", rest.len()),
                        };
                        (head, sent)
                    }
                };
                stream.write_all(format!("{head}Connection: close\r\n\r\n").as_bytes()).unwrap();
                stream.write_all(part).unwrap();
            }
            asked
        });
        (url, server)
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("odb_download_{}_{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample() -> Vec<u8> {
        (0..1_000_000u32).map(|i| (i * 7 / 3) as u8).collect()
    }

    fn get(url: &str, dir: &Path, expected: &[u8]) -> Result<Vec<(u64, u64)>> {
        let mut progress = Vec::new();
        let check = |path: &Path| {
            anyhow::ensure!(std::fs::read(path)? == expected, "wrong contents");
            Ok(())
        };
        let source = Source { url, headers: &[] };
        download_checked(source, &dir.join("part"), &dir.join("file"), check, &mut |done, total| progress.push((done, total)))?;
        Ok(progress)
    }

    #[test]
    fn a_dropped_connection_is_continued() {
        let (body, dir) = (sample(), folder("dropped"));
        let (url, server) =
            serve(body.clone(), vec![Answer::CutOffAfter(300_000), Answer::CutOffAfter(1), Answer::Status(503), Answer::Complete]);
        let progress = get(&url, &dir, &body).unwrap();
        assert_eq!(server.join().unwrap(), [None, Some(300_000), Some(300_001), Some(300_001)]);
        assert_eq!(std::fs::read(dir.join("file")).unwrap(), body);
        assert!(!dir.join("part").exists());
        assert!(progress.windows(2).all(|w| w[0].0 < w[1].0), "never goes backward");
        assert!(progress.iter().all(|p| p.1 == 1_000_000));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_interrupted_download_continues_next_time() {
        let (body, dir) = (sample(), folder("next_time"));
        std::fs::write(dir.join("part"), &body[..400_000]).unwrap();
        let (url, server) = serve(body.clone(), vec![Answer::Complete]);
        get(&url, &dir, &body).unwrap();
        assert_eq!(server.join().unwrap(), [Some(400_000)]);

        // All of it had arrived, but it hadn't been checked yet
        std::fs::write(dir.join("part"), &body).unwrap();
        let (url, server) = serve(body.clone(), vec![Answer::Complete]);
        get(&url, &dir, &body).unwrap();
        assert_eq!(server.join().unwrap(), [Some(1_000_000)]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bad_leftover_part_is_replaced() {
        let (body, dir) = (sample(), folder("leftover"));
        std::fs::write(dir.join("part"), vec![0xAA; 400_000]).unwrap();
        let (url, server) = serve(body.clone(), vec![Answer::Complete, Answer::Complete]);
        get(&url, &dir, &body).unwrap();
        assert_eq!(server.join().unwrap(), [Some(400_000), None]);

        // Longer than the real file
        std::fs::write(dir.join("part"), vec![0xAA; 1_200_000]).unwrap();
        let (url, server) = serve(body.clone(), vec![Answer::Complete, Answer::Complete]);
        get(&url, &dir, &body).unwrap();
        assert_eq!(server.join().unwrap(), [Some(1_200_000), None]);

        // From a server that can't continue
        std::fs::write(dir.join("part"), vec![0xAA; 400_000]).unwrap();
        let (url, server) = serve(body.clone(), vec![Answer::IgnoreRange]);
        get(&url, &dir, &body).unwrap();
        assert_eq!(server.join().unwrap(), [Some(400_000)]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_that_fails_the_check_is_not_kept() {
        let (body, dir) = (sample(), folder("check"));
        let (url, server) = serve(body, vec![Answer::Complete]);
        assert!(get(&url, &dir, b"something else").unwrap_err().to_string().contains("wrong contents"));
        server.join().unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn it_gives_up_when_nothing_arrives() {
        let dir = folder("give_up");
        let (url, server) = serve(sample(), vec![Answer::Status(503); FRUITLESS_ATTEMPTS as usize]);
        assert!(get(&url, &dir, b"").is_err());
        server.join().unwrap();

        // A missing file isn't asked for again
        let (url, server) = serve(sample(), vec![Answer::Status(404)]);
        assert!(get(&url, &dir, b"").is_err());
        assert_eq!(server.join().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn content_ranges_are_read() {
        assert_eq!(parse_content_range("bytes 100-199/200"), Some((100, 200)));
        assert_eq!(parse_content_range("bytes */200"), None);
        assert_eq!(parse_content_range("bytes 0-1/*"), None);
    }
}
