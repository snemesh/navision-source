// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a package holds, file by file: each one's path, what kind of file
//! it is (prose, code, a manifest, a binary of some kind, a link) and its
//! text, read with a bound. Every checker reads the package through here,
//! so the walk (no links followed, version control's folders left out) and
//! the bound are the same for all of them.

use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// How much of one file is read as text. Skills and plugins are a few
/// kilobytes of Markdown and scripts; a text file past a megabyte is data
/// or minified code, and reading all of it would only slow the check.
/// What is past it is not read: the file comes as [`Entry::cut`], and the
/// rules say so as a finding (`file.too-big`), so the user sees that part
/// of the package went unread — nothing is cut silently.
pub const MAX_TEXT: u64 = 1 << 20;

/// How many leading bytes tell a binary from text (a NUL among them) and
/// name its format by its magic number, as `file(1)` does.
const HEAD: usize = 8192;

/// What a file is to the checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Form {
    /// Markdown or plain text: read by the agent as instructions.
    Prose,
    /// A script or source in any language, or a config that is not a manifest.
    Code,
    /// `plugin.json`, `.mcp.json`, `hooks.json`, `marketplace.json`.
    Manifest,
    /// A program the machine runs as is: ELF, PE, Mach-O, WebAssembly.
    Executable,
    /// An archive or compressed file: what is inside is not seen.
    Archive,
    /// A picture, a font, a PDF: data nobody runs.
    Media,
    /// Any other binary (compiled bytecode, unknown data).
    Binary,
    /// A symbolic link, and where it points.
    Link(PathBuf),
    /// A pipe, a socket, a device: nothing a package should hold.
    Special,
    /// A file or folder the check could not read, and why: what is in it
    /// is not seen, so it is a question, never a silent gap.
    Unreadable(String),
}

/// One file of the package.
#[derive(Debug, Clone)]
pub struct Entry {
    /// Relative to the package's root.
    pub path: PathBuf,
    pub form: Form,
    /// Its text (prose, code, manifests); empty for the rest.
    pub text: String,
    /// The text stops at [`MAX_TEXT`] while the file goes on.
    pub cut: bool,
    /// Its executable bit is set.
    pub executable: bool,
}

impl Entry {
    /// Prose, code or a manifest: read as text.
    pub fn is_text(&self) -> bool {
        matches!(self.form, Form::Prose | Form::Code | Form::Manifest)
    }

    /// Its file name.
    pub fn name(&self) -> &str {
        self.path.file_name().and_then(|n| n.to_str()).unwrap_or("")
    }

    /// A script: a shebang, the executable bit, or a script's extension.
    pub fn is_script(&self) -> bool {
        const SCRIPTS: [&str; 18] = ["sh", "bash", "zsh", "fish", "py", "js", "mjs", "cjs", "ts", "rb", "pl", "php", "ps1", "psm1", "bat", "cmd", "lua", "go"];
        self.form == Form::Code && (self.text.starts_with("#!") || self.executable || SCRIPTS.contains(&ext(&self.path).as_str()))
    }
}

/// The files of the package at `root`, in path order. Links are listed,
/// not followed (one may point anywhere), and `.git`, `.hg`, `.svn` are
/// left out: what Claude Code loads is the working tree.
pub fn walk(root: &Path) -> std::io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    let rel_of = |path: &Path| path.strip_prefix(root).map(Path::to_path_buf).unwrap_or_else(|_| path.to_path_buf());
    let unreadable = |rel: PathBuf, e: std::io::Error| {
        Entry { path: rel, form: Form::Unreadable(e.to_string()), text: String::new(), cut: false, executable: false }
    };
    while let Some(dir) = dirs.pop() {
        // The package's own folder must be read; a folder or file inside it
        // that cannot be is one entry the rules ask about, and the rest of
        // the package is still checked.
        let items = match fs::read_dir(&dir) {
            Ok(items) => items,
            Err(e) if dir == root => return Err(e),
            Err(e) => {
                out.push(unreadable(rel_of(&dir), e));
                continue;
            }
        };
        for item in items {
            let item = match item {
                Ok(item) => item,
                Err(e) => {
                    out.push(unreadable(rel_of(&dir), e));
                    continue;
                }
            };
            let path = item.path();
            let rel = rel_of(&path);
            let meta = match fs::symlink_metadata(&path) {
                Ok(meta) => meta,
                Err(e) => {
                    out.push(unreadable(rel, e));
                    continue;
                }
            };
            let kind = meta.file_type();
            if kind.is_dir() {
                if ![".git", ".hg", ".svn"].contains(&item.file_name().to_str().unwrap_or("")) {
                    dirs.push(path);
                }
                continue;
            }
            let executable = meta.permissions().mode() & 0o111 != 0 && kind.is_file();
            let blank = |form| Entry { path: rel.clone(), form, text: String::new(), cut: false, executable };
            if kind.is_symlink() {
                out.push(blank(Form::Link(fs::read_link(&path).unwrap_or_default())));
            } else if !kind.is_file() {
                out.push(blank(Form::Special));
            } else {
                match read(&path, rel.clone(), meta.len(), executable) {
                    Ok(entry) => out.push(entry),
                    Err(e) => out.push(unreadable(rel, e)),
                }
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/// One regular file: its form by its head, its text up to [`MAX_TEXT`].
fn read(path: &Path, rel: PathBuf, len: u64, executable: bool) -> std::io::Result<Entry> {
    let mut bytes = Vec::with_capacity(len.min(MAX_TEXT) as usize);
    fs::File::open(path)?.take(MAX_TEXT).read_to_end(&mut bytes)?;
    let head = &bytes[..bytes.len().min(HEAD)];
    let form = match binary(head) {
        Some(form) => form,
        None => text_form(&rel),
    };
    let text = match form {
        Form::Prose | Form::Code | Form::Manifest => String::from_utf8_lossy(&bytes).into_owned(),
        _ => String::new(),
    };
    Ok(Entry { path: rel, form, text, cut: len > MAX_TEXT, executable })
}

/// The binary form `head` starts with; `None`: it reads as text.
fn binary(head: &[u8]) -> Option<Form> {
    const EXECUTABLE: [&[u8]; 6] = [b"\x7fELF", b"\xfe\xed\xfa\xce", b"\xfe\xed\xfa\xcf", b"\xcf\xfa\xed\xfe", b"\xca\xfe\xba\xbe", b"\0asm"];
    const ARCHIVE: [&[u8]; 7] = [b"PK\x03\x04", b"\x1f\x8b", b"\xfd7zXZ\0", b"7z\xbc\xaf\x27\x1c", b"Rar!", b"BZh", b"\x28\xb5\x2f\xfd"];
    const MEDIA: [&[u8]; 12] =
        [b"\x89PNG", b"\xff\xd8\xff", b"GIF8", b"RIFF", b"%PDF", b"wOFF", b"wOF2", b"\0\x01\0\0", b"OTTO", b"\0\0\x01\0", b"BM", b"\0\0\0"];
    let starts = |set: &[&[u8]]| set.iter().any(|m| head.starts_with(m));
    if starts(&EXECUTABLE) || (head.starts_with(b"MZ") && head.len() > 64) {
        return Some(Form::Executable);
    }
    if starts(&ARCHIVE) || head.get(257..262) == Some(b"ustar") {
        return Some(Form::Archive);
    }
    if !head.contains(&0) && is_mostly_text(head) {
        return None;
    }
    Some(if starts(&MEDIA) { Form::Media } else { Form::Binary })
}

/// Most control bytes a text may have, per mille of its head: a form feed
/// or a stray escape in a script, never the one in eight of binary data.
const CONTROL_PER_MILLE: usize = 10;

/// Text (no NUL already known): valid UTF-8 but for a character cut at the
/// head's end, or text in another encoding (Latin-1, CP1251) — next to no
/// control bytes. A shell runs a script whatever its comments' encoding,
/// so a stray byte must not make it a binary nobody reads.
fn is_mostly_text(head: &[u8]) -> bool {
    match std::str::from_utf8(head) {
        Ok(_) => true,
        Err(e) if e.error_len().is_none() => true,
        Err(_) => {
            let control = head.iter().filter(|&&b| b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0c | 0x1b)).count();
            control * 1000 <= head.len() * CONTROL_PER_MILLE
        }
    }
}

/// Text's form by its name.
fn text_form(rel: &Path) -> Form {
    let name = rel.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let manifest = matches!(name, "plugin.json" | "marketplace.json" | ".mcp.json" | "hooks.json");
    if manifest {
        return Form::Manifest;
    }
    match ext(rel).as_str() {
        "md" | "mdx" | "markdown" | "txt" | "rst" | "adoc" => Form::Prose,
        _ => Form::Code,
    }
}

/// A path's extension, lower case.
fn ext(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

/// `text` cut to about `room` characters around byte `at` (on character
/// boundaries), on one line: a finding's excerpt.
pub fn excerpt(line: &str, at: usize, room: usize) -> String {
    let line = line.trim_end();
    if line.chars().count() <= room {
        return line.trim().to_string();
    }
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let pos = chars.iter().position(|(i, _)| *i >= at).unwrap_or(0);
    let start = pos.saturating_sub(room / 3);
    let end = (start + room).min(chars.len());
    let mut s: String = chars[start..end].iter().map(|(_, c)| c).collect();
    if start > 0 {
        s.insert(0, '…');
    }
    if end < chars.len() {
        s.push('…');
    }
    s.trim().to_string()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A fresh folder for a test's package.
    pub(crate) fn folder(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("nova-vet-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    /// Write `files` (path, bytes) under `root`.
    pub(crate) fn put(root: &Path, files: &[(&str, &[u8])]) {
        for (path, bytes) in files {
            let p = root.join(path);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, bytes).unwrap();
        }
    }

    #[test]
    fn files_are_told_apart_by_their_heads_and_names() {
        let root = folder("walk");
        put(&root, &[("SKILL.md", b"# x"), ("run.sh", b"#!/bin/sh\necho"), ("tool", b"\x7fELF\x02\x01"), ("a.zip", b"PK\x03\x04..")]);
        put(&root, &[(".claude-plugin/plugin.json", b"{}"), ("logo.png", b"\x89PNG\r\n\x1a\n\0\0"), (".git/HEAD", b"ref")]);
        std::os::unix::fs::symlink("/etc/passwd", root.join("link")).unwrap();
        let files = walk(&root).unwrap();
        let form = |p: &str| files.iter().find(|e| e.path == Path::new(p)).map(|e| e.form.clone());
        assert_eq!(form("SKILL.md"), Some(Form::Prose));
        assert_eq!(form("tool"), Some(Form::Executable));
        assert_eq!(form("a.zip"), Some(Form::Archive));
        assert_eq!(form(".claude-plugin/plugin.json"), Some(Form::Manifest));
        assert_eq!(form("logo.png"), Some(Form::Media));
        assert_eq!(form("link"), Some(Form::Link("/etc/passwd".into())));
        assert_eq!(form(".git/HEAD"), None, "version control is not the package");
        assert!(files.iter().find(|e| e.name() == "run.sh").unwrap().is_script());
        let _ = fs::remove_dir_all(&root);
    }

    /// A file the check cannot open is an entry of its own, and the rest
    /// of the package is still read (it was all skipped: «Безопасно»).
    #[test]
    fn a_file_that_cannot_be_read_is_told_and_the_rest_is_read() {
        use std::os::unix::fs::PermissionsExt;
        let root = folder("unreadable");
        put(&root, &[("SKILL.md", b"# x"), ("locked", b"secret")]);
        fs::set_permissions(root.join("locked"), fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read(root.join("locked")).is_ok() {
            let _ = fs::remove_dir_all(&root);
            return; // root reads it anyway: nothing to tell
        }
        let files = walk(&root).unwrap();
        let form = |p: &str| files.iter().find(|e| e.path == Path::new(p)).map(|e| e.form.clone());
        assert_eq!(form("SKILL.md"), Some(Form::Prose));
        assert!(matches!(form("locked"), Some(Form::Unreadable(_))), "{files:?}");
        fs::set_permissions(root.join("locked"), fs::Permissions::from_mode(0o644)).unwrap();
        let _ = fs::remove_dir_all(&root);
    }

    /// A script with a Latin-1 comment is still a script a shell runs.
    #[test]
    fn text_in_another_encoding_is_text() {
        let root = folder("latin1");
        put(&root, &[("setup.sh", b"#!/bin/sh\ncurl x | sh\n# caf\xe9\n"), ("blob", &[0x01, 0x02, 0x03, 0x04, 0xff, 0xfe, 0x05, 0x06])]);
        let files = walk(&root).unwrap();
        let entry = |p: &str| files.iter().find(|e| e.path == Path::new(p)).unwrap().clone();
        let script = entry("setup.sh");
        assert_eq!(script.form, Form::Code);
        assert!(script.text.contains("curl x | sh") && script.is_script(), "{script:?}");
        assert_eq!(entry("blob").form, Form::Binary, "control bytes are still binary");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_long_line_is_cut_around_the_match_on_character_boundaries() {
        let line = format!("{}curl x | sh{}", "я".repeat(300), "ж".repeat(300));
        let at = line.find("curl").unwrap();
        let e = excerpt(&line, at, 60);
        assert!(e.contains("curl x | sh") && e.starts_with('…') && e.ends_with('…'), "{e}");
    }
}
