// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-ctl term open`: what a link in the terminal does when it is
//! chosen (foot's link mode, ⌘⇧O, hands it here; `scripts/nova-term` sets
//! it as foot's launcher). A web address opens in the browser, `git@host:…`
//! on its web page, `ssh://` in a new terminal; a folder becomes the
//! shell's own (`cd` at its prompt, through `nova-keeper`), or opens in
//! Files when the shell is busy or with `--reveal`; a file opens as NovaOS
//! opens files (one that is not there: its nearest folder in Files),
//! `path:line` in the editor at that line
//! (`nova_launch::link`, as in Помощник). A relative path is taken from
//! the folder of the program that printed it.
//!
//! Text in the terminal is any program's output, so nothing here runs what
//! it names: a script shows in its folder.

use nova_paths::link::Link;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub const USAGE: &str = "usage: nova-ctl term open [--session ID] [--reveal] LINK";

/// What a link's text names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A page for the browser.
    Web(String),
    /// A machine to log in to, in a new terminal.
    Ssh(String),
    /// A file or folder, maybe at a line.
    Path(Link),
}

/// The target `text` names; `host`: this machine's name (`ls --hyperlink`
/// writes `file://HOST/path`).
pub fn target(text: &str, host: &str) -> Option<Target> {
    let mut text = text.trim().trim_end_matches([':', ',', ';', '.']);
    // A closing bracket is the link's only when it closes one of its own
    // (`…/Foo_(bar)`), not the sentence's (`(see https://x.org)`).
    while text.ends_with(')') && text.matches('(').count() < text.matches(')').count() {
        text = text[..text.len() - 1].trim_end_matches([':', ',', ';', '.']);
    }
    if text.is_empty() {
        return None;
    }
    let lower = text.to_ascii_lowercase();
    if lower.starts_with("file:") {
        let local = match text.get(7..).filter(|_| lower.starts_with("file://")) {
            Some(rest) if !host.is_empty() && rest.split('/').next().is_some_and(|h| h.eq_ignore_ascii_case(host)) => format!("file://{}", &rest[host.len()..]),
            _ => text.to_string(),
        };
        let path = nova_paths::uri::file_path(&local)?;
        return Some(Target::Path(Link::Path { path: path.to_string_lossy().into_owned(), line: None }));
    }
    if lower.starts_with("ssh://") {
        return Some(Target::Ssh(text.to_string()));
    }
    if let Some(page) = git_page(text) {
        return Some(Target::Web(page));
    }
    if lower.starts_with("www.") {
        return Some(Target::Web(format!("https://{text}")));
    }
    if let Some((scheme, _)) = text.split_once(':') {
        let scheme_like = scheme.len() > 1 && scheme.bytes().all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b)) && scheme.as_bytes()[0].is_ascii_alphabetic();
        if scheme_like && text[scheme.len()..].starts_with("://") || matches!(scheme.to_ascii_lowercase().as_str(), "mailto" | "tel" | "magnet" | "news") {
            return Some(Target::Web(text.to_string()));
        }
    }
    // A chat of Помощник is not the terminal's to open.
    Link::of(text).filter(|l| !matches!(l, Link::Chat(_))).map(Target::Path)
}

/// `git@github.com:owner/repo.git` → `https://github.com/owner/repo`.
fn git_page(text: &str) -> Option<String> {
    let rest = text.strip_prefix("git@")?;
    let (host, path) = rest.split_once(':')?;
    let path = path.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let ok = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || "-._/~".contains(c));
    (ok(host) && ok(path) && !path.starts_with('/')).then(|| format!("https://{host}/{path}"))
}

/// What a click does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    /// Take the shell to this folder.
    Cd(PathBuf),
    /// Start this command line.
    Launch(Vec<OsString>),
}

/// The shell a link was printed in, as `nova-keeper` reports it.
#[derive(Debug, Clone, Default)]
pub struct Shell {
    /// The folder of the program in front.
    pub cwd: String,
    /// NovaOS's bash waits at its prompt and can take a `cd`.
    pub at_prompt: bool,
}

/// What choosing `target` does. `kind`: what is at a path; `files`: the
/// Files program; `terminal`: the desktop's terminal command line.
pub fn act(target: &Target, shell: &Shell, reveal: bool, kind: impl Fn(&Path) -> nova_launch::link::Kind, files: &Path, terminal: &str) -> Act {
    use nova_launch::link::{argv, resolve, Kind};
    match target {
        Target::Web(url) => Act::Launch(argv(&Link::Url(url.clone()), "/", kind, files, terminal)),
        Target::Ssh(url) => {
            let mut args: Vec<OsString> = nova_launch::words(terminal).into_iter().map(OsString::from).collect();
            args.extend(["ssh".into(), "--".into(), url.into()]);
            Act::Launch(args)
        }
        Target::Path(link @ Link::Path { path, line: None }) if !reveal && shell.at_prompt => {
            let whole = resolve(path, &shell.cwd);
            if kind(&whole) == Kind::Folder {
                Act::Cd(whole)
            } else {
                Act::Launch(argv(link, &shell.cwd, kind, files, terminal))
            }
        }
        Target::Path(link) => Act::Launch(argv(link, &shell.cwd, kind, files, terminal)),
    }
}

pub fn run(args: &[&str]) -> Result<(), String> {
    let mut session = nova_keep::this_session();
    let mut reveal = false;
    let mut text = None;
    let mut it = args.iter();
    while let Some(&a) = it.next() {
        match a {
            "--session" => session = Some(it.next().and_then(|s| s.parse().ok()).ok_or(USAGE)?),
            "--reveal" => reveal = true,
            "--" => text = it.next().copied(),
            _ if text.is_none() => text = Some(a),
            _ => return Err(USAGE.into()),
        }
    }
    let text = text.ok_or(USAGE)?;
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    let target = target(text, host.trim()).ok_or_else(|| format!("not a link: {text}"))?;
    let shell = match session.map(nova_keep::shell) {
        Some(Ok((cwd, at_prompt))) => Shell { cwd, at_prompt },
        // An older session does not know the question: no `cd`, its paths
        // from where the terminal started us.
        _ => Shell { cwd: std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default(), at_prompt: false },
    };
    let files = nova_launch::sibling("nova-files");
    let mut act = act(&target, &shell, reveal, nova_launch::link::kind_of, &files, &nova_launch::terminal());
    if let (Act::Cd(dir), Some(id)) = (&act, session) {
        match nova_keep::cd(id, &dir.to_string_lossy()) {
            Ok(()) => return Ok(()),
            // Busy since it was asked: the folder opens in Files instead.
            Err(_) => act = Act::Launch(vec![files.into_os_string(), "--folder".into(), dir.into()]),
        }
    }
    match act {
        Act::Cd(dir) => Err(format!("no terminal session to take to {}", dir.display())),
        Act::Launch(argv) => {
            let token = std::env::var("XDG_ACTIVATION_TOKEN").ok();
            let env = nova_launch::Env { activation: token.as_deref(), ..Default::default() };
            nova_launch::launch(&argv, &env).map(drop).map_err(|e| format!("{}: {e}", argv[0].to_string_lossy()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_launch::link::Kind;

    fn path(p: &str, line: Option<u32>) -> Target {
        Target::Path(Link::Path { path: p.into(), line })
    }

    #[test]
    fn link_texts_name_pages_machines_and_paths() {
        assert_eq!(target("https://x.org/a?b=1", ""), Some(Target::Web("https://x.org/a?b=1".into())));
        assert_eq!(target("www.rust-lang.org", ""), Some(Target::Web("https://www.rust-lang.org".into())));
        assert_eq!(target("git@github.com:snemesh/navision-source.git", ""), Some(Target::Web("https://github.com/snemesh/navision-source".into())));
        assert_eq!(target("ssh://me@box:2222", ""), Some(Target::Ssh("ssh://me@box:2222".into())));
        assert_eq!(target("mailto:a@b.org", ""), Some(Target::Web("mailto:a@b.org".into())));
        assert_eq!(target("file://nova-box/home/u/My%20Docs", "nova-box"), Some(path("/home/u/My Docs", None)), "ls --hyperlink names this machine");
        assert_eq!(target("file:///etc/hosts", "nova-box"), Some(path("/etc/hosts", None)));
        assert_eq!(target("file://other/etc/hosts", "nova-box"), None, "another machine's file is not here");
        assert_eq!(target("src/main.rs:12:5:", ""), Some(path("src/main.rs", Some(12))), "cargo and grep -n");
        assert_eq!(target("main.c:7", ""), Some(path("main.c", Some(7))));
        assert_eq!(target("~/projects", ""), Some(path("~/projects", None)));
        assert_eq!(target("  ", ""), None);
        assert_eq!(target("https://x.org/Foo_(bar)", ""), Some(Target::Web("https://x.org/Foo_(bar)".into())));
        assert_eq!(target("https://x.org/a).", ""), Some(Target::Web("https://x.org/a".into())), "the sentence's bracket");
    }

    #[test]
    fn a_folder_becomes_the_shells_when_it_waits_else_files_shows_it() {
        let files = Path::new("/usr/bin/nova-files");
        let kind = |p: &Path| if p.extension().is_none() { Kind::Folder } else { Kind::File };
        let idle = Shell { cwd: "/home/u/p".into(), at_prompt: true };
        let busy = Shell { cwd: "/home/u/p".into(), at_prompt: false };
        assert_eq!(act(&path("crates", None), &idle, false, kind, files, "foot"), Act::Cd("/home/u/p/crates".into()));
        let in_files = Act::Launch(vec!["/usr/bin/nova-files".into(), "--folder".into(), "/home/u/p/crates".into()]);
        assert_eq!(act(&path("crates", None), &busy, false, kind, files, "foot"), in_files, "a program runs: the shell is left be");
        assert_eq!(act(&path("crates", None), &idle, true, kind, files, "foot"), in_files, "--reveal: Files");
    }

    #[test]
    fn files_pages_and_machines_open_in_their_programs() {
        let files = Path::new("/usr/bin/nova-files");
        let idle = Shell { cwd: "/p".into(), at_prompt: true };
        let s = |a: Act| match a {
            Act::Launch(v) => v.iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>(),
            Act::Cd(d) => vec![format!("cd {}", d.display())],
        };
        let at = s(act(&path("src/main.rs", Some(42)), &idle, false, |_| Kind::File, files, "foot"));
        assert!(at.contains(&"/p/src/main.rs".to_string()) && at.contains(&"42".to_string()), "the editor at the line: {at:?}");
        assert_eq!(s(act(&Target::Web("https://x.org".into()), &idle, false, |_| Kind::File, files, "foot")), ["xdg-open", "https://x.org"]);
        assert_eq!(s(act(&Target::Ssh("ssh://box".into()), &idle, false, |_| Kind::File, files, "nova-term")), ["nova-term", "ssh", "--", "ssh://box"]);
        assert_eq!(s(act(&path("run.sh", None), &idle, false, |_| Kind::Runs, files, "foot")), ["/usr/bin/nova-files", "--folder", "/p/run.sh"], "a script is shown selected, never run");
    }
}
