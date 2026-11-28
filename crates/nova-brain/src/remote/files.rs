// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A host's folder read as the panes read one here, over the window's
//! connection to the host ([`super::link`]): what a folder holds, a
//! file's first bytes, the tree `@` offers, how many lines new files
//! have. Each is one `ssh` with a POSIX shell's line, on the caller's
//! thread (a pane's reads have threads of their own).
//!
//! No timeout of its own: the connection's wait and its keep-alive
//! ([`super::link`]) end a read of a host that went away; a large tree or
//! file is bounded by what is asked (`head`), not by time.

use super::link;
use nova_agent::remote::{of, quote, Remote};
use std::collections::HashMap;
use std::path::Path;
use std::process::Output;

/// `path`, a host's (`ssh://host/…`), as its folder and its name in it.
fn split(path: &Path) -> Result<(Remote<'_>, String), String> {
    let r = path.to_str().and_then(of).ok_or_else(|| format!("{}: not a host's", path.display()))?;
    let (dir, name) = r.path.rsplit_once('/').ok_or_else(|| format!("{}: no folder", r.path))?;
    let dir = if dir.is_empty() { "/" } else { dir };
    Ok((Remote { host: r.host, path: dir }, name.to_string()))
}

/// The host's folder at `path` (`ssh://host/…`).
fn folder(path: &Path) -> Result<Remote<'_>, String> {
    path.to_str().and_then(of).ok_or_else(|| format!("{}: not a host's", path.display()))
}

/// Run `line` in `r` and take what it printed; what went wrong, as ssh or
/// the command said it, when it failed and printed nothing.
fn run(r: Remote<'_>, line: &str) -> Result<Vec<u8>, String> {
    let Output { status, stdout, stderr } = link::command(r, line).output().map_err(|e| format!("ssh: {e}"))?;
    if status.success() || !stdout.is_empty() {
        return Ok(stdout);
    }
    let said = String::from_utf8_lossy(&stderr).trim().to_string();
    Err(if said.is_empty() { format!("ssh {}: {status}", r.host) } else { said })
}

/// What the host's folder at `path` holds: each name, and whether it is a
/// folder (a link to one is one). Unsorted.
pub fn list(path: &Path) -> Result<Vec<(String, bool)>, String> {
    Ok(listed(&run(folder(path)?, "LC_ALL=C exec ls -1ApL")?))
}

/// `ls -1Ap`'s lines: a folder's name ends with `/`.
fn listed(out: &[u8]) -> Vec<(String, bool)> {
    String::from_utf8_lossy(out)
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| match l.strip_suffix('/') {
            Some(dir) => (dir.to_string(), true),
            None => (l.to_string(), false),
        })
        .collect()
}

/// The first `most` bytes of the host's file at `path`, and its size.
pub fn read(path: &Path, most: u64) -> Result<(Vec<u8>, u64), String> {
    let (dir, name) = split(path)?;
    let name = quote(&name);
    let out = run(dir, &format!("wc -c < {name} && exec head -c {most} {name}"))?;
    sized(out)
}

/// `wc -c`'s line (spaces around the number on some systems), then the bytes.
fn sized(mut out: Vec<u8>) -> Result<(Vec<u8>, u64), String> {
    let end = out.iter().position(|b| *b == b'\n').ok_or("no size")?;
    let size = String::from_utf8_lossy(&out[..end]).trim().parse().map_err(|_| "no size".to_string())?;
    Ok((out.split_off(end + 1), size))
}

/// The files and folders under the host's folder at `root`, `depth` deep
/// at most, hidden ones and the `skip` folders left out, `most` of them,
/// the shallow first, folders with a trailing `/`: as `@`'s walk here.
pub fn walk(root: &Path, depth: usize, most: usize, skip: &[&str]) -> Vec<String> {
    let Ok(r) = folder(root) else { return Vec::new() };
    match run(r, &walk_line(depth, most, skip)) {
        Ok(out) => walked(&out, most),
        Err(err) => {
            tracing::warn!(%err, "cannot list the host's folder");
            Vec::new()
        }
    }
}

/// The walk's line: one `find` for the folders (marked with `/`), one for
/// the rest, each cut at `most`.
fn walk_line(depth: usize, most: usize, skip: &[&str]) -> String {
    let names: Vec<String> = skip.iter().map(|s| format!("-name {}", quote(s))).collect();
    let prune = format!("\\( -name '.*' -o -type d \\( {} \\) \\) -prune", names.join(" -o "));
    let find = |kind: &str| format!("find . -mindepth 1 -maxdepth {depth} {prune} -o {kind} -print | head -n {most}");
    format!("{} | sed 's|$|/|'; {}", find("-type d"), find("! -type d"))
}

/// `find`'s lines (`./a/b`, folders `./a/`) as `@` lists them: the
/// shallow first, by path within a depth.
fn walked(out: &[u8], most: usize) -> Vec<String> {
    let text = String::from_utf8_lossy(out);
    let mut list: Vec<String> = text.lines().filter_map(|l| l.strip_prefix("./")).filter(|l| !l.is_empty() && *l != "/").map(String::from).collect();
    list.sort_by_cached_key(|p| (p.trim_end_matches('/').matches('/').count(), p.clone()));
    list.truncate(most);
    list
}

/// How many lines each file git does not track yet has in the
/// repository at `r` (its top folder), as git counts them.
pub fn new_lines(r: Remote<'_>) -> HashMap<String, u32> {
    // `grep -c ''` counts a last line without a newline too, as git does.
    let line = "git ls-files -z --others --exclude-standard | xargs -0 grep -Hc '' -- 2>/dev/null; true";
    run(r, line).map(|out| counts(&out)).unwrap_or_default()
}

/// `grep -Hc`'s lines, `path:count`.
fn counts(out: &[u8]) -> HashMap<String, u32> {
    String::from_utf8_lossy(out).lines().filter_map(|l| l.rsplit_once(':')).filter_map(|(p, n)| Some((p.to_string(), n.parse().ok()?))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hosts_path_is_its_folder_and_name() {
        let p = Path::new("ssh://bs/~/projects/x/src/main.rs");
        let (dir, name) = split(p).unwrap();
        assert_eq!((dir.host, dir.path, name.as_str()), ("bs", "~/projects/x/src", "main.rs"));
        assert_eq!(split(Path::new("ssh://bs/etc")).map(|(d, n)| (d.path, n)), Ok(("/", "etc".to_string())));
        assert!(split(Path::new("/home/me/a")).is_err(), "not a host's");
    }

    #[test]
    fn the_answers_are_read_as_here() {
        assert_eq!(listed(b"src/\nCargo.toml\n.git/\nlink/\n"), [("src".into(), true), ("Cargo.toml".into(), false), (".git".into(), true), ("link".into(), true)]);
        assert_eq!(sized(b"  12\nhello\nworld\n".to_vec()), Ok((b"hello\nworld\n".to_vec(), 12)));
        assert!(sized(b"oops".to_vec()).is_err());
        let found = b"./src/\n./docs/\n./src/ui/\n./Cargo.toml\n./src/main.rs\n./src/ui/a.rs\n";
        assert_eq!(walked(found, 10), ["Cargo.toml", "docs/", "src/", "src/main.rs", "src/ui/", "src/ui/a.rs"]);
        assert_eq!(walked(found, 2).len(), 2);
        let c = counts(b"new.txt:2\nwith:colon.md:5\n(standard input):0\n");
        assert_eq!((c.get("new.txt"), c.get("with:colon.md")), (Some(&2), Some(&5)));
    }

    /// The lines run by a real `sh`, as the host's shell would: `find`'s
    /// and `wc`'s answers as the readers take them.
    #[test]
    fn the_lines_work_in_a_real_shell() {
        let dir = std::env::temp_dir().join(format!("nova-host-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src/target")).unwrap();
        std::fs::create_dir_all(dir.join(".hidden")).unwrap();
        std::fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(dir.join("it's.txt"), "one\ntwo").unwrap();
        let sh = |line: &str| std::process::Command::new("sh").arg("-c").arg(line).current_dir(&dir).output().unwrap().stdout;
        let out = sh(&walk_line(6, 100, &["target", "node_modules"]));
        assert_eq!(walked(&out, 100), ["it's.txt", "src/", "src/main.rs"], "no hidden, no target");
        assert_eq!(walked(&sh(&walk_line(1, 100, &["target"])), 100), ["it's.txt", "src/"], "one deep");
        let name = quote("it's.txt");
        assert_eq!(sized(sh(&format!("wc -c < {name} && exec head -c 3 {name}"))), Ok((b"one".to_vec(), 7)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
