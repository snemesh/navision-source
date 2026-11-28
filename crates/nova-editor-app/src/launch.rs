// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the editor is started with: files to open, each maybe at a line.
//! `nova-editor [--line N] [--] FILE…` (as `nova-open` starts it),
//! `FILE:LINE` and `+N FILE` (as editors are started by hand), and
//! `file://` addresses (`Exec=nova-editor %U` of its `.desktop` file).
//!
//! A second launch hands its arguments to the running window, which has
//! another working folder: [`absolute`] makes every path whole before
//! they leave the process that was started.

use std::path::{Path, PathBuf};

pub const USAGE: &str = "nova-editor [--line N] [--] [FILE[:LINE]]…  — NovaOS's text editor";

/// A file to open, at a line (from 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Open {
    pub path: PathBuf,
    pub line: Option<u32>,
}

/// The files `args` name. `--line N` and `+N` go to the next file; a file
/// named `a.rs:12` that does not exist is `a.rs` at line 12.
pub fn parse(args: &[String], exists: impl Fn(&Path) -> bool) -> Vec<Open> {
    let mut out = Vec::new();
    let mut line = None;
    let mut plain = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if !plain {
            match a.as_str() {
                "--" => {
                    plain = true;
                    continue;
                }
                "--line" => {
                    line = it.next().and_then(|n| n.parse().ok());
                    continue;
                }
                s if s.starts_with('+') && s[1..].parse::<u32>().is_ok() => {
                    line = s[1..].parse().ok();
                    continue;
                }
                s if s.starts_with('-') && s.len() > 1 => continue,
                _ => {}
            }
        }
        let Some(path) = nova_paths::uri::path_or_uri(a) else { continue };
        let (path, at) = split_line(path, &exists);
        out.push(Open { path, line: line.take().or(at) });
    }
    out
}

/// `args` with every file made whole from `cwd`, for the running window.
pub fn absolute(args: &[String], cwd: &Path) -> Vec<String> {
    let mut plain = false;
    let mut value = false;
    args.iter()
        .map(|a| {
            let flag = !plain && (a.starts_with('-') || (a.starts_with('+') && a[1..].parse::<u32>().is_ok()));
            if std::mem::take(&mut value) || (flag && a != "--") {
                value = !plain && a == "--line";
                return a.clone();
            }
            if a == "--" && !plain {
                plain = true;
                return a.clone();
            }
            if a.starts_with("file://") || Path::new(a).is_absolute() {
                return a.clone();
            }
            cwd.join(a).to_string_lossy().into_owned()
        })
        .collect()
}

/// `a.rs:12` → (`a.rs`, 12) when `a.rs:12` itself is not a file.
fn split_line(path: PathBuf, exists: &impl Fn(&Path) -> bool) -> (PathBuf, Option<u32>) {
    if exists(&path) {
        return (path, None);
    }
    let s = path.to_string_lossy();
    match s.rsplit_once(':') {
        Some((file, n)) if !file.is_empty() => match n.parse::<u32>() {
            Ok(n) if n > 0 => (PathBuf::from(file), Some(n)),
            _ => (path, None),
        },
        _ => (path, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn open(path: &str, line: Option<u32>) -> Open {
        Open { path: path.into(), line }
    }

    #[test]
    fn files_come_with_their_lines() {
        let none = |_: &Path| false;
        assert_eq!(parse(&args(&["--line", "42", "--", "/p/main.rs"]), none), [open("/p/main.rs", Some(42))]);
        assert_eq!(parse(&args(&["+7", "/a", "/b"]), none), [open("/a", Some(7)), open("/b", None)], "a line goes to the next file only");
        assert_eq!(parse(&args(&["/p/lib.rs:12", "/p/x:y"]), none), [open("/p/lib.rs", Some(12)), open("/p/x:y", None)]);
        assert_eq!(parse(&args(&["/p/odd:3"]), |p: &Path| p == Path::new("/p/odd:3")), [open("/p/odd:3", None)], "a file of that very name");
        assert_eq!(parse(&args(&["file:///home/u/%D0%97%D0%B0%D0%BC%D0%B5%D1%82%D0%BA%D0%B8.md"]), none), [open("/home/u/Заметки.md", None)]);
        assert_eq!(parse(&args(&["--", "-rf"]), none), [open("-rf", None)], "after --, a file");
        assert_eq!(parse(&args(&["--unknown", "file://server/x"]), none), [], "flags and other hosts' files are not ours");
    }

    #[test]
    fn a_name_that_is_not_utf8_opens_byte_for_byte() {
        use std::os::unix::ffi::OsStringExt;
        let name = std::ffi::OsString::from_vec(b"notes/caf\xe9.txt".to_vec());
        let cwd = Path::new("/home/u");
        let args = absolute(&nova_paths::uri::text_args(["+4".into(), name.clone()], cwd), cwd);
        assert_eq!(parse(&args, |_| false), [Open { path: cwd.join(name), line: Some(4) }]);
    }

    #[test]
    fn the_running_window_gets_whole_paths() {
        let cwd = Path::new("/home/u/p");
        assert_eq!(absolute(&args(&["--line", "3", "src/a.rs", "/etc/hosts", "file:///x"]), cwd), args(&["--line", "3", "/home/u/p/src/a.rs", "/etc/hosts", "file:///x"]));
        assert_eq!(absolute(&args(&["+2", "--", "-rf"]), cwd), args(&["+2", "--", "/home/u/p/-rf"]));
    }
}
