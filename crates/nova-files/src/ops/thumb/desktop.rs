// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The system's thumbnailers: the `.thumbnailer` files GNOME's programs
//! install in `thumbnailers/` of the data folders (HEIC and AVIF photos
//! with `glycin`, TIFF, BMP and more), each a command for some MIME types
//! that writes a PNG of a size. Read once, on the first file they may take.

use super::{run, Picture, Source};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicU64, Ordering},
        OnceLock,
    },
};

/// Kinds no source of ours reads, that a thumbnailer may: asked about by
/// name, so their files are looked at only when there is one.
const OTHERS: &[&str] = &[
    "heic", "heif", "avif", "jxl", "tif", "tiff", "bmp", "ico", "tga", "qoi", "exr", "dds", "pbm", "pgm", "ppm", "pnm", "svgz",
    "epub", "odt", "ods", "odp", "docx", "xlsx", "pptx", "djvu", "cbz", "cbr",
];

/// One `.thumbnailer`: the command, its words with `%` fields, and its types.
struct Thumbnailer {
    exec: Vec<String>,
    mimes: Vec<String>,
}

/// The installed thumbnailers, the user's folder first.
fn installed() -> &'static [Thumbnailer] {
    static ALL: OnceLock<Vec<Thumbnailer>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all = Vec::new();
        for dir in nova_paths::xdg::data_paths("thumbnailers") {
            let Ok(read) = std::fs::read_dir(&dir) else { continue };
            let mut files: Vec<PathBuf> = read.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "thumbnailer")).collect();
            files.sort();
            all.extend(files.iter().filter_map(|f| parse(&std::fs::read_to_string(f).ok()?)));
        }
        all
    })
}

/// A `.thumbnailer`'s entry, when its program is there.
fn parse(text: &str) -> Option<Thumbnailer> {
    let (mut exec, mut mimes, mut try_exec) = (None, Vec::new(), None);
    let mut in_entry = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_entry = line == "[Thumbnailer Entry]";
        } else if let (true, Some((k, v))) = (in_entry, line.split_once('=')) {
            match k.trim() {
                "Exec" => exec = Some(v.split_whitespace().map(String::from).collect::<Vec<_>>()),
                "MimeType" => mimes = v.split(';').map(str::trim).filter(|m| !m.is_empty()).map(String::from).collect(),
                "TryExec" => try_exec = Some(v.trim().to_string()),
                _ => {}
            }
        }
    }
    let exec = exec.filter(|e| !e.is_empty())?;
    let program = try_exec.unwrap_or_else(|| exec[0].clone());
    let there = if program.starts_with('/') { Path::new(&program).is_file() } else { nova_launch::in_path(&program) };
    there.then_some(Thumbnailer { exec, mimes })
}

/// The command's words with its fields filled in.
fn argv(exec: &[String], input: &Path, output: &Path, side: u32) -> Vec<std::ffi::OsString> {
    let uri = nova_paths::uri::file_uri(input);
    exec.iter()
        .map(|w| match w.as_str() {
            "%i" => input.as_os_str().to_owned(),
            "%o" => output.as_os_str().to_owned(),
            "%u" => uri.clone().into(),
            _ => w.replace("%s", &side.to_string()).replace("%%", "%").into(),
        })
        .collect()
}

pub(super) struct Thumbnailers;

impl Source for Thumbnailers {
    fn takes(&self, ext: &str) -> bool {
        OTHERS.contains(&ext)
    }

    fn make(&self, path: &Path, side: u32) -> Option<Picture> {
        let all = installed();
        if all.is_empty() {
            return None;
        }
        let mime = nova_launch::assoc::mime_of(path);
        let t = all.iter().find(|t| t.mimes.contains(&mime))?;
        // Written beside the cache's folders, read and taken away.
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let out = super::cache::root().join(format!(".nova-files-{}-{}.png", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        if let Err(err) = std::fs::create_dir_all(super::cache::root()) {
            tracing::debug!(%err, "files: no thumbnail cache folder");
            return None;
        }
        let words = argv(&t.exec, path, &out, side);
        let mut c = Command::new(&words[0]);
        c.args(&words[1..]);
        let ran = run(c);
        let png = std::fs::read(&out).ok();
        let _ = std::fs::remove_file(&out);
        ran?;
        super::decoded(&png?, side)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_is_read_and_its_fields_filled() {
        let t = parse("[Thumbnailer Entry]\nTryExec=/bin/sh\nExec=/bin/sh -s %s %u %o\nMimeType=image/heif;image/avif;\n").unwrap();
        assert_eq!(t.mimes, ["image/heif", "image/avif"]);
        let words = argv(&t.exec, Path::new("/p/a b.heic"), Path::new("/c/o.png"), 256);
        assert_eq!(words, ["/bin/sh", "-s", "256", "file:///p/a%20b.heic", "/c/o.png"]);
        assert!(parse("[Thumbnailer Entry]\nTryExec=/no/such/program\nExec=/no/such/program %i %o\n").is_none(), "not installed");
        assert!(parse("[Other]\nExec=/bin/sh\n").is_none());
    }
}
