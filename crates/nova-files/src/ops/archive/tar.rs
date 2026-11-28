// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Tarballs, through the `tar` program: it knows every compression
//! (gzip, xz, bzip2, zstd) and refuses names leading out of the folder.
//! It runs as a child process, so a damaged archive that hangs or crashes
//! it never takes the job down. The job feeds it the archive through its
//! input, so the bytes read of the archive (compressed, as they are on the
//! disk) are the progress, out of the archive's size; a full pipe holds
//! the job until `tar` has taken them in. A cancel kills `tar`.

use super::super::*;
use std::io::Read;
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
/// Most of its error output kept for the message.
const MAX_ERR: u64 = 16 << 10;
/// The archive goes to `tar` in pieces of this size.
const CHUNK: usize = 256 << 10;

/// The option telling `tar` how the archive starting with `head` is
/// compressed. Read from a pipe, `tar` cannot find that out itself; the
/// content says it more surely than the name.
fn decompressor(head: &[u8]) -> Option<&'static str> {
    match head {
        [0x1f, 0x8b, ..] => Some("--gzip"),
        [0xfd, b'7', b'z', b'X', b'Z', 0, ..] => Some("--xz"),
        [b'B', b'Z', b'h', ..] => Some("--bzip2"),
        [0x28, 0xb5, 0x2f, 0xfd, ..] => Some("--zstd"),
        [b'L', b'Z', b'I', b'P', ..] => Some("--lzip"),
        [0x1f, 0x9d, ..] => Some("--uncompress"),
        _ => None,
    }
}

/// Extract the tarball `archive` into the folder `root`.
pub(super) fn untar(archive: &Path, root: &Path, p: &Progress) -> io::Result<()> {
    let mut file = fs::File::open(archive)?;
    p.set_total(Total { bytes: file.metadata()?.len(), items: 0 });
    let mut first = vec![0u8; CHUNK];
    let n = read_some(&mut file, &mut first)?;
    first.truncate(n);
    let mut cmd = Command::new("tar");
    cmd.arg("-x");
    if let Some(how) = decompressor(&first) {
        cmd.arg(how);
    }
    let mut child = cmd
        .args(["-f", "-", "-C"])
        .arg(root)
        .args(["--no-same-owner", "--no-same-permissions"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| if e.kind() == io::ErrorKind::NotFound { io::Error::new(e.kind(), "не найдена программа tar") } else { e })?;
    // Its error output is read on the side: a full pipe would stop it.
    let errors = child.stderr.take().and_then(|mut err| {
        std::thread::Builder::new()
            .name("tar-stderr".into())
            .spawn(move || {
                let mut text = Vec::new();
                let _ = (&mut err).take(MAX_ERR).read_to_end(&mut text);
                let _ = io::copy(&mut err, &mut io::sink());
                text
            })
            .ok()
    });
    let input = child.stdin.take();
    let (fed, status) = wait_fed(&mut child, p, || match input {
        Some(input) => feed(input, &first, &mut file, p),
        None => Ok(()),
    });
    let status = status?;
    p.check()?;
    fed?;
    let text = errors.and_then(|t| t.join().ok()).unwrap_or_default();
    if status.success() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&text);
    let last = text.lines().map(str::trim).rfind(|l| !l.is_empty());
    Err(io::Error::other(match last {
        Some(line) => format!("архив не распакован: {line}"),
        None => "архив не распакован".to_owned(),
    }))
}

/// Read into `buf` until it is full or the file ends.
fn read_some(file: &mut fs::File, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match file.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

/// Give `tar` the archive: `first` (read already), then the rest of
/// `file`, counting each piece once `tar` took it. Its input closes at the
/// end, so it knows the archive is over. `tar` stopping on its own (a
/// damaged archive) is no error here: its status and words tell why.
fn feed(mut input: ChildStdin, first: &[u8], file: &mut fs::File, p: &Progress) -> io::Result<()> {
    let mut buf = vec![0u8; CHUNK];
    let mut piece = first;
    loop {
        p.check()?;
        if piece.is_empty() {
            return Ok(());
        }
        match input.write_all(piece) {
            Ok(()) => p.add_bytes(piece.len() as u64),
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => return Ok(()),
            Err(e) => return Err(e),
        }
        let n = read_some(file, &mut buf)?;
        piece = &buf[..n];
    }
}

/// Wait for `child` to end, killing it if the job is cancelled meanwhile.
#[cfg(test)]
fn wait(child: &mut Child, p: &Progress) -> io::Result<ExitStatus> {
    wait_fed(child, p, || Ok(())).1
}

/// Run `feed` (which gives `child` its input), then wait for `child` to
/// end; a cancel meanwhile kills it, and so does `feed` failing (the
/// archive could not be read), so the wait never outlasts the child.
fn wait_fed(child: &mut Child, p: &Progress, feed: impl FnOnce() -> io::Result<()>) -> (io::Result<()>, io::Result<ExitStatus>) {
    let pid = child.id() as libc::pid_t;
    // Safety: the pid is not reaped before the wait below ends (WNOWAIT),
    // so it cannot belong to another process yet.
    let kill = move || unsafe {
        libc::kill(pid, libc::SIGKILL);
    };
    // Waited for without reaping: until the reap below the pid cannot go to
    // another process, so the kill never hits a stranger.
    let (fed, ended) = p.cancel_with(kill, || {
        let fed = feed();
        if fed.is_err() {
            kill();
        }
        let ended = loop {
            let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
            if unsafe { libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, libc::WEXITED | libc::WNOWAIT) } == 0 {
                break Ok(());
            }
            let e = io::Error::last_os_error();
            if e.kind() != io::ErrorKind::Interrupted {
                break Err(e);
            }
        };
        (fed, ended)
    });
    if let Err(e) = ended {
        let _ = child.kill();
        let _ = child.wait();
        return (fed, Err(e));
    }
    (fed, child.wait())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn have_tar() -> bool {
        Command::new("tar").arg("--version").stdout(Stdio::null()).status().is_ok()
    }

    #[test]
    fn compression_is_told_by_the_content() {
        assert_eq!(decompressor(&[0x1f, 0x8b, 8, 0]), Some("--gzip"));
        assert_eq!(decompressor(b"\xfd7zXZ\0rest"), Some("--xz"));
        assert_eq!(decompressor(b"BZh91AY"), Some("--bzip2"));
        assert_eq!(decompressor(&[0x28, 0xb5, 0x2f, 0xfd, 0]), Some("--zstd"));
        assert_eq!(decompressor(b"LZIP\x01"), Some("--lzip"));
        assert_eq!(decompressor(b"file.txt\0\0\0"), None, "a plain tar");
        assert_eq!(decompressor(&[]), None);
    }

    #[test]
    fn a_tarball_extracts_with_progress_up_to_its_size() {
        if !have_tar() {
            return; // no tar here
        }
        let d = std::env::temp_dir().join(format!("nova-files-untar-ok-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("src/inner")).unwrap();
        fs::create_dir_all(d.join("out")).unwrap();
        // Bytes that do not compress, so the archive is a few pieces long.
        let noise: Vec<u8> = (0u32..800_000).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        fs::write(d.join("src/inner/noise.bin"), &noise).unwrap();
        let made = Command::new("tar").arg("-czf").arg(d.join("a.tar.gz")).arg("-C").arg(&d).arg("src").status().unwrap();
        assert!(made.success());
        let p = Progress::default();
        untar(&d.join("a.tar.gz"), &d.join("out"), &p).unwrap();
        assert_eq!(fs::read(d.join("out/src/inner/noise.bin")).unwrap(), noise);
        let len = fs::metadata(d.join("a.tar.gz")).unwrap().len();
        assert!(p.counted() && p.total().bytes == len);
        assert_eq!(p.bytes(), len, "all of the archive went through");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_damaged_tarball_fails_with_tars_words() {
        if !have_tar() {
            return; // no tar here
        }
        let d = std::env::temp_dir().join(format!("nova-files-untar-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("out")).unwrap();
        fs::write(d.join("bad.tar.gz"), b"\x1f\x8b not really gzip").unwrap();
        let err = untar(&d.join("bad.tar.gz"), &d.join("out"), &Progress::default()).unwrap_err();
        assert!(err.to_string().starts_with("архив не распакован"), "{err}");
        let p = Progress::default();
        p.cancel();
        fs::write(d.join("empty.tar"), [0u8; 1024]).unwrap();
        let r = untar(&d.join("empty.tar"), &d.join("out"), &p);
        assert!(r.is_ok() || r.unwrap_err().kind() == io::ErrorKind::Interrupted);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_cancel_kills_the_child_at_once() {
        let mut child = Command::new("sleep").arg("30").spawn().unwrap();
        let p = std::sync::Arc::new(Progress::default());
        let canceller = {
            let p = p.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                p.cancel();
            })
        };
        let start = Instant::now();
        let status = wait(&mut child, &p).unwrap();
        canceller.join().unwrap();
        assert!(!status.success());
        assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
    }

    #[test]
    fn a_cancel_made_before_the_wait_kills_too() {
        let mut child = Command::new("sleep").arg("30").spawn().unwrap();
        let p = Progress::default();
        p.cancel();
        let start = Instant::now();
        assert!(!wait(&mut child, &p).unwrap().success());
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_feed_that_fails_kills_the_child() {
        let mut child = Command::new("sleep").arg("30").spawn().unwrap();
        let start = Instant::now();
        let (fed, status) = wait_fed(&mut child, &Progress::default(), || Err(io::Error::other("unreadable")));
        assert!(fed.is_err() && !status.unwrap().success());
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_child_that_ends_is_waited_for_without_a_kill() {
        let mut child = Command::new("true").spawn().unwrap();
        assert!(wait(&mut child, &Progress::default()).unwrap().success());
        let mut child = Command::new("false").spawn().unwrap();
        assert_eq!(wait(&mut child, &Progress::default()).unwrap().code(), Some(1));
    }
}
