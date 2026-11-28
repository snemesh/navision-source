// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Previews of an answer's ```html, ```mermaid or ```svg blocks: written
//! to `$XDG_CACHE_HOME/nova/brain/previews/` and opened in the browser, on
//! a short thread of its own. Where a click on a link goes is
//! `nova_launch::link`'s, as in the terminal, except that a file is shown
//! selected in its folder in Files rather than opened.

pub use nova_launch::link::{kind_of, resolve};
use crate::words::transcript as w;
use nova_brain::markdown::Link;
use std::ffi::OsString;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

/// How a click on `link` opens: a folder in Files, a file selected in its
/// folder in Files, `path:line` in the editor, a web address in the
/// browser. `kind`: what is at a path; `files`: the Files program.
pub fn argv(link: &Link, cwd: &str, kind: impl Fn(&Path) -> nova_launch::link::Kind, files: &Path, terminal: &str) -> Vec<OsString> {
    nova_launch::link::argv_for(link, cwd, kind, files, terminal, nova_launch::link::Files::Show)
}

/// Previews kept; older ones are removed when a new one is written.
const KEEP: usize = 40;
/// The page that draws a ```mermaid block: mermaid from a CDN (the page
/// needs the network once; the chat itself never goes online for it).
const MERMAID: &str = "https://cdn.jsdelivr.net/npm/mermaid@11.4.1/dist/mermaid.min.js";

/// What a preview shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Preview {
    Html,
    Mermaid,
    Svg,
}

impl Preview {
    pub fn of(lang: &str) -> Option<Self> {
        match lang {
            "html" | "htm" => Some(Self::Html),
            "mermaid" | "mmd" => Some(Self::Mermaid),
            "svg" => Some(Self::Svg),
            _ => None,
        }
    }
}

/// The page a preview opens: an HTML fragment made a whole page, a mermaid
/// diagram in a page that draws it, an SVG as it is.
pub fn page(kind: Preview, code: &str, dark: bool) -> String {
    match kind {
        Preview::Svg => code.to_string(),
        Preview::Html if code.trim_start().to_ascii_lowercase().starts_with("<!doctype") || code.contains("<html") => code.to_string(),
        Preview::Html => format!("<!doctype html>\n<html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>{}</title></head>\n<body>\n{code}\n</body></html>\n", w::preview()),
        Preview::Mermaid => {
            let theme = if dark { "dark" } else { "default" };
            let bg = if dark { "#1b1d2e" } else { "#ffffff" };
            let escaped = code.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
            format!(
                "<!doctype html>\n<html><head><meta charset=\"utf-8\"><title>{}</title>\n<style>body{{margin:0;padding:32px;background:{bg};font-family:Inter,sans-serif}}</style></head>\n<body>\n<pre class=\"mermaid\">\n{escaped}\n</pre>\n<script src=\"{MERMAID}\"></script>\n<script>mermaid.initialize({{startOnLoad:true,theme:'{theme}'}});</script>\n</body></html>\n", w::diagram()
            )
        }
    }
}

/// NovaOS's Settings at `section` (`nova-settings assistant`): the
/// program that ships beside this one, else the one on PATH. A Settings
/// window already open comes forward at that section.
pub fn settings(section: &str) {
    settings_with(&[section]);
}

/// The Помощник's own window of settings (`nova-settings --assistant`):
/// its subscriptions first. One already open comes forward.
pub fn assistant_settings() {
    settings_with(&["--assistant"]);
}

fn settings_with(args: &[&str]) {
    let program = nova_launch::beside("nova-settings").unwrap_or_else(|| PathBuf::from("nova-settings"));
    if let Err(err) = nova_launch::spawn_reaped(std::process::Command::new(&program).args(args)) {
        tracing::warn!(%err, program = %program.display(), "cannot open Settings");
    }
}

/// Where previews go.
pub fn previews_dir() -> PathBuf {
    nova_paths::xdg::cache_home().join("nova/brain/previews")
}

/// The file of a preview of `code`: the same block, the same file.
pub fn preview_path(dir: &Path, kind: Preview, code: &str) -> PathBuf {
    let mut h = DefaultHasher::new();
    (kind, code).hash(&mut h);
    let ext = if kind == Preview::Svg { "svg" } else { "html" };
    dir.join(format!("{:016x}.{ext}", h.finish()))
}

/// Write the preview and open it in the browser, on a thread of its own.
pub fn preview(kind: Preview, code: String, dark: bool) {
    let spawned = std::thread::Builder::new().name("nova-brain-preview".into()).spawn(move || {
        let dir = previews_dir();
        match write(&dir, kind, &code, dark) {
            Ok(path) => {
                if let Err(err) = nova_launch::spawn_reaped(std::process::Command::new("xdg-open").arg(&path)) {
                    tracing::warn!(%err, "cannot open the preview");
                }
            }
            Err(err) => tracing::warn!(%err, dir = %dir.display(), "cannot write the preview"),
        }
    });
    if let Err(err) = spawned {
        tracing::warn!(%err, "cannot start the preview's thread");
    }
}

/// Write the page into `dir` (made if missing, oldest previews past
/// [`KEEP`] removed); returns its path.
fn write(dir: &Path, kind: Preview, code: &str, dark: bool) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let path = preview_path(dir, kind, code);
    std::fs::write(&path, page(kind, code, dark))?;
    let mut old: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    if old.len() > KEEP {
        old.sort();
        for (_, p) in old.iter().take(old.len() - KEEP).filter(|(_, p)| *p != path) {
            let _ = std::fs::remove_file(p);
        }
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previews_are_whole_pages_in_their_own_files() {
        assert!(page(Preview::Html, "<b>hi</b>", false).starts_with("<!doctype html>"));
        assert_eq!(page(Preview::Html, "<!DOCTYPE html><p>x", false), "<!DOCTYPE html><p>x");
        let m = page(Preview::Mermaid, "graph TD; A-->B", true);
        assert!(m.contains("A--&gt;B") && m.contains(MERMAID) && m.contains("theme:'dark'"));
        let dir = std::env::temp_dir().join(format!("nova-brain-previews-{}", std::process::id()));
        let a = write(&dir, Preview::Html, "<p>a</p>", false).unwrap();
        assert_eq!(a, write(&dir, Preview::Html, "<p>a</p>", false).unwrap(), "the same block, the same file");
        assert!(a.extension().is_some_and(|e| e == "html") && std::fs::read_to_string(&a).unwrap().contains("<p>a</p>"));
        for i in 0..KEEP + 5 {
            write(&dir, Preview::Svg, &format!("<svg>{i}</svg>"), false).unwrap();
        }
        assert!(std::fs::read_dir(&dir).unwrap().count() <= KEEP + 1, "old previews go");
        let _ = std::fs::remove_dir_all(dir);
    }
}

