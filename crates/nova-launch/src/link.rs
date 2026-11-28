// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where a click on a link goes, the same in every NovaOS program that
//! shows links (Помощник's answers, the terminal): a web address in the
//! browser, a folder in Files, `path:line` in an editor at that line, a
//! file as NovaOS opens files (`nova-open`: text in NovaOS's editor) —
//! or, where the program asks for it ([`Files::Show`], Помощник), shown
//! selected in its folder in Files. A path that is not there opens the
//! nearest folder above it that is.
//!
//! A link is someone else's text (an agent's answer, a program's output),
//! so a click never runs anything: a program, a script or a `.desktop`
//! file shows in its folder instead of opening, a path never reads as an
//! option of the program it goes to, and a `mailto:` link keeps only its
//! subject and body (no `attach=`). The decision ([`argv`]) is pure; what
//! is at a path ([`kind_of`]) is one stat, asked by the caller off any
//! thread that draws.

use nova_paths::link::Link;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Files that run rather than open: shown in their folder, never opened.
const RUNS: [&str; 22] = [
    "desktop", "sh", "bash", "zsh", "fish", "csh", "ksh", "py", "pl", "rb", "php", "js", "jar", "run", "bin", "appimage", "exe", "msi", "bat", "cmd", "ps1", "command",
];

/// `path` with `~` and a relative path made whole (from `cwd`). It never
/// begins with `-`: what is not absolute is `./…`.
pub fn resolve(path: &str, cwd: &str) -> PathBuf {
    let whole = Path::new(cwd).join(nova_paths::xdg::expand_tilde(path));
    if whole.is_absolute() {
        whole
    } else {
        Path::new(".").join(whole)
    }
}

/// What is at a path, as a click needs to know.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Folder,
    /// A file that opens in its program.
    File,
    /// A file that would run: a program, a script, a `.desktop` file.
    Runs,
    /// Nothing is there.
    Missing,
}

/// What a click on a file does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Files {
    /// Opens it in its program (the terminal).
    Open,
    /// Shows it selected in its folder in Files (Помощник).
    Show,
}

/// What is at `path` (a stat, on a click).
pub fn kind_of(path: &Path) -> Kind {
    use std::os::unix::fs::PermissionsExt;
    match std::fs::metadata(path) {
        Ok(m) if m.is_dir() => Kind::Folder,
        Ok(m) if m.is_file() && m.permissions().mode() & 0o111 != 0 => Kind::Runs,
        _ if runs_by_name(path) => Kind::Runs,
        Ok(_) => Kind::File,
        Err(_) => Kind::Missing,
    }
}

/// A script, program or launcher by its name alone.
fn runs_by_name(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| RUNS.contains(&e.to_ascii_lowercase().as_str()))
}

/// How `link` opens, a file in its program ([`Files::Open`]). `kind`:
/// what is at a path (asked by the caller, [`kind_of`]); `files`: the
/// Files program; `terminal`: the desktop's terminal command line, for
/// the editor.
pub fn argv(link: &Link, cwd: &str, kind: impl Fn(&Path) -> Kind, files: &Path, terminal: &str) -> Vec<OsString> {
    argv_for(link, cwd, kind, files, terminal, Files::Open)
}

/// The path `link` names when nothing is there, nor at a shorter path
/// before one of its spaces (`/etc/hosts содержит …`): the click opens
/// what is not there, and the window says so rather than show the folder
/// above it in silence (#728). `None` for a web address or a path that is.
pub fn missing(link: &Link, cwd: &str, kind: impl Fn(&Path) -> Kind) -> Option<PathBuf> {
    let Link::Path { path, .. } = link else { return None };
    let path = resolve(path, cwd);
    (kind(&path) == Kind::Missing && elsewhere(&path, &kind).is_none()).then_some(path)
}

/// How `link` opens, a file as `file` says ([`argv`] opens it).
pub fn argv_for(link: &Link, cwd: &str, kind: impl Fn(&Path) -> Kind, files: &Path, terminal: &str, file: Files) -> Vec<OsString> {
    // `--folder` with a file: Files shows it selected in its folder.
    let show = |path: &Path| vec![files.as_os_str().to_owned(), "--folder".into(), path.as_os_str().to_owned()];
    match link {
        Link::Url(url) => vec!["xdg-open".into(), safe_url(url).into()],
        // A chat is Помощник's to show (its window does): nothing to launch.
        Link::Chat(_) => Vec::new(),
        Link::Path { path, line } => {
            let path = resolve(path, cwd);
            let (path, found) = match kind(&path) {
                Kind::Missing => elsewhere(&path, &kind).unwrap_or((path, Kind::Missing)),
                found => (path, found),
            };
            match (found, *line) {
                (Kind::Folder, _) => show(&path),
                // At a line: an editor, which only shows the file, a script too.
                (_, Some(l)) => crate::open_at_argv(&path, l, terminal),
                // A program is shown, never run.
                (Kind::Runs, _) => show(&path),
                (Kind::Missing, _) => show(&nearest(&path, &kind)),
                (Kind::File, _) if file == Files::Show => show(&path),
                (Kind::File, _) => crate::open_argv(&path),
            }
        }
    }
}

/// What `path`, not there as written, names that is: the path with its
/// `%XX` escapes read (a Markdown link writes a space as `%20`: `My%20Docs/a.md`,
/// #2224), else a path read from text with words after it
/// (`/etc/hosts содержит …`) cut back at its spaces.
fn elsewhere(path: &Path, kind: &impl Fn(&Path) -> Kind) -> Option<(PathBuf, Kind)> {
    let unescaped = nova_paths::uri::unescaped(path).map(|p| (kind(&p), p)).filter(|(k, _)| *k != Kind::Missing);
    unescaped.map(|(k, p)| (p, k)).or_else(|| shorter(path, kind))
}

/// The longest part of `path` before one of its spaces that is there.
fn shorter(path: &Path, kind: &impl Fn(&Path) -> Kind) -> Option<(PathBuf, Kind)> {
    let text = path.to_str()?;
    text.rmatch_indices(' ').map(|(i, _)| PathBuf::from(&text[..i])).find_map(|p| match kind(&p) {
        Kind::Missing => None,
        found => Some((p, found)),
    })
}

/// The nearest folder above `path` that is there (`/` at worst).
fn nearest(path: &Path, kind: &impl Fn(&Path) -> Kind) -> PathBuf {
    path.ancestors().skip(1).find(|p| !p.as_os_str().is_empty() && kind(p) == Kind::Folder).unwrap_or(Path::new("/")).to_path_buf()
}

/// A web address as it may open: a `mailto:` keeps only its subject and
/// body — `attach=`, `cc=` and the like are dropped.
fn safe_url(url: &str) -> String {
    if !url.get(..7).is_some_and(|s| s.eq_ignore_ascii_case("mailto:")) {
        return url.to_string();
    }
    let Some((to, query)) = url.split_once('?') else { return url.to_string() };
    let kept: Vec<&str> = query
        .split('&')
        .filter(|kv| {
            let key = kv.split('=').next().unwrap_or("");
            key.eq_ignore_ascii_case("subject") || key.eq_ignore_ascii_case("body")
        })
        .collect();
    if kept.is_empty() {
        to.to_string()
    } else {
        format!("{to}?{}", kept.join("&"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[OsString]) -> Vec<String> {
        v.iter().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn links_open_in_the_browser_files_the_default_program_or_the_editor() {
        let files = Path::new("/usr/bin/nova-files");
        let no_dirs = |_: &Path| Kind::File;
        let url = Link::Url("https://nova.dev".into());
        assert_eq!(s(&argv(&url, "/", no_dirs, files, "foot")), ["xdg-open", "https://nova.dev"]);
        let folder = Link::Path { path: "src".into(), line: None };
        let src = |p: &Path| if p == Path::new("/home/u/p/src") { Kind::Folder } else { Kind::File };
        assert_eq!(s(&argv(&folder, "/home/u/p", src, files, "foot")), ["/usr/bin/nova-files", "--folder", "/home/u/p/src"], "relative to the chat's folder");
        let file = Link::Path { path: "/etc/hosts".into(), line: None };
        assert_eq!(s(&argv(&file, "/", no_dirs, files, "foot")), ["xdg-open", "/etc/hosts"]);
        let at = Link::Path { path: "/p/main.rs".into(), line: Some(42) };
        assert_eq!(s(&argv(&at, "/", no_dirs, files, "foot -e")), ["foot", "-e", "sh", "-c", "exec ${EDITOR:-nano} +\"$1\" \"$0\"", "/p/main.rs", "42"]);
        assert_eq!(s(&argv(&at, "/", no_dirs, files, " ")), ["xdg-open", "/p/main.rs"], "no terminal: the default program");
    }

    #[test]
    fn nothing_from_an_answer_runs_or_reads_as_an_option() {
        let files = Path::new("/usr/bin/nova-files");
        // A program or a launcher shows selected in its folder.
        for (path, kind) in [("/home/u/Загрузки/setup.sh", Kind::File), ("/home/u/app.desktop", Kind::File), ("/home/u/bin/tool", Kind::Runs)] {
            let link = Link::Path { path: path.into(), line: None };
            let kind = move |p: &Path| if runs_by_name(p) { Kind::Runs } else { kind };
            assert_eq!(s(&argv(&link, "/", kind, files, "foot")), ["/usr/bin/nova-files", "--folder", path], "{path}");
            assert_eq!(s(&argv_for(&link, "/", kind, files, "foot", Files::Show)), ["/usr/bin/nova-files", "--folder", path], "{path}");
        }
        // At a line, a script is only shown in the editor.
        let at = Link::Path { path: "/p/run.sh".into(), line: Some(3) };
        assert_eq!(s(&argv(&at, "/", |_| Kind::Runs, files, "foot")).last().map(String::as_str), Some("3"));
        // A path that looks like an option is a path.
        let dash = Link::Path { path: "-rf".into(), line: Some(1) };
        let argv = s(&argv(&dash, "", |_| Kind::File, files, "foot"));
        assert_eq!(argv[argv.len() - 2], "./-rf");
        let dash = Link::Path { path: "--help".into(), line: None };
        assert_eq!(s(&super::argv(&dash, "", |_| Kind::File, files, "foot")), ["xdg-open", "./--help"]);
        assert_eq!(s(&super::argv(&dash, "/home/u", |_| Kind::File, files, "foot")), ["xdg-open", "/home/u/--help"]);
        // mailto: subject and body only.
        let mail = Link::Url("mailto:a@b.org?subject=Hi&attach=/home/u/.ssh/id_ed25519&body=x&cc=c@d".into());
        assert_eq!(s(&super::argv(&mail, "/", |_| Kind::File, files, "foot")), ["xdg-open", "mailto:a@b.org?subject=Hi&body=x"]);
        assert_eq!(safe_url("MAILTO:a@b.org?Attach=/etc/shadow"), "MAILTO:a@b.org");
        assert_eq!(safe_url("mailto:a@b.org"), "mailto:a@b.org");
        assert_eq!(safe_url("https://x.org/?attach=1"), "https://x.org/?attach=1", "web addresses are the browser's");
    }

    #[test]
    fn a_path_that_is_not_there_is_told() {
        let disk = |p: &Path| match p.to_str().unwrap_or("") {
            "/" | "/home" | "/home/u" | "/home/u/p" => Kind::Folder,
            "/etc/hosts" => Kind::File,
            _ => Kind::Missing,
        };
        let path = |p: &str| Link::Path { path: p.into(), line: None };
        assert_eq!(missing(&path("нет-такого.md"), "/home/u/p", disk), Some(PathBuf::from("/home/u/p/нет-такого.md")));
        assert_eq!(missing(&Link::Path { path: "/home/u/p/gone.rs".into(), line: Some(3) }, "/", disk), Some(PathBuf::from("/home/u/p/gone.rs")));
        assert_eq!(missing(&path("/etc/hosts содержит адреса"), "/", disk), None, "the words after a path are cut off");
        assert_eq!(missing(&path("/home/u/p"), "/", disk), None);
        assert_eq!(missing(&Link::Url("https://x.org".into()), "/", disk), None);
    }

    #[test]
    fn pomoshnik_shows_files_in_files_and_a_missing_path_its_nearest_folder() {
        let files = Path::new("/usr/bin/nova-files");
        let disk = |p: &Path| match p.to_str().unwrap_or("") {
            "/" | "/home" | "/home/u" | "/home/u/Videos" | "/home/u/Videos/Записи экрана" => Kind::Folder,
            "/home/u/Videos/Записи экрана/Запись экрана 2026-10-31 в 13.24.30.mp4" => Kind::File,
            _ => Kind::Missing,
        };
        let show = |path: &str, line| s(&argv_for(&Link::Path { path: path.into(), line }, "/", disk, files, "foot", Files::Show));
        let video = "/home/u/Videos/Записи экрана/Запись экрана 2026-10-31 в 13.24.30.mp4";
        assert_eq!(show(video, None), ["/usr/bin/nova-files", "--folder", video], "a file: selected in its folder");
        assert_eq!(show("/home/u/Videos/Записи экрана", None), ["/usr/bin/nova-files", "--folder", "/home/u/Videos/Записи экрана"]);
        assert_eq!(show("/home/u/Videos/Записи", None), ["/usr/bin/nova-files", "--folder", "/home/u/Videos"], "not there: the nearest folder that is");
        assert_eq!(show("/nowhere/at/all", None), ["/usr/bin/nova-files", "--folder", "/"]);
        let words = "/home/u/Videos/Записи экрана/Запись экрана 2026-10-31 в 13.24.30.mp4 и ещё";
        assert_eq!(show(words, None), ["/usr/bin/nova-files", "--folder", video], "words after a path are cut back");
        assert_eq!(show("/home/u/Videos/Записи экрана содержит", None), ["/usr/bin/nova-files", "--folder", "/home/u/Videos/Записи экрана"]);
        assert_eq!(show(video, Some(3)).last().map(String::as_str), Some("3"), "at a line: the editor still");
        let open = s(&argv(&Link::Path { path: video.into(), line: None }, "/", disk, files, "foot"));
        assert_eq!(open, ["xdg-open", video], "the terminal opens it in its program");
        let gone = s(&argv(&Link::Path { path: "/home/u/Videos/x.mp4".into(), line: None }, "/", disk, files, "foot"));
        assert_eq!(gone, ["/usr/bin/nova-files", "--folder", "/home/u/Videos"], "not there: never a silent xdg-open");
    }

    #[test]
    fn what_runs_is_told_by_its_name_and_mode() {
        assert!(runs_by_name(Path::new("/a/b.SH")) && runs_by_name(Path::new("x.desktop")) && runs_by_name(Path::new("y.AppImage")));
        assert!(!runs_by_name(Path::new("/a/b.png")) && !runs_by_name(Path::new("Makefile")));
        let dir = std::env::temp_dir().join(format!("nova-launch-kind-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (plain, program) = (dir.join("notes.txt"), dir.join("tool"));
        std::fs::write(&plain, "x").unwrap();
        std::fs::write(&program, "#!/bin/sh\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!((kind_of(&dir), kind_of(&plain), kind_of(&program)), (Kind::Folder, Kind::File, Kind::Runs));
        assert_eq!(kind_of(&dir.join("missing.sh")), Kind::Runs, "by its name when missing");
        assert_eq!(kind_of(&dir.join("missing.txt")), Kind::Missing);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn home_and_relative_paths_are_made_whole() {
        assert_eq!(resolve("/a/b", "/x"), PathBuf::from("/a/b"));
        assert_eq!(resolve("b/c", "/x"), PathBuf::from("/x/b/c"));
        assert_eq!(resolve("-n", ""), PathBuf::from("./-n"), "never an option");
        assert!(resolve("~/d", "/x").ends_with("d") && resolve("~/d", "/x").is_absolute());
    }

    /// #2224: `[отчёт](/home/u/My%20Docs/a.md)` opened the folder above.
    #[test]
    fn a_link_with_escapes_opens_the_file_they_name() {
        let files = Path::new("/usr/bin/nova-files");
        let disk = |p: &Path| match p.to_str().unwrap_or("") {
            "/" | "/home" | "/home/u" | "/home/u/My Docs" => Kind::Folder,
            "/home/u/My Docs/a.md" | "/home/u/100%20.txt" => Kind::File,
            _ => Kind::Missing,
        };
        let link = |p: &str, line| nova_paths::link::Link::of(p).filter(|l| matches!(l, Link::Path { line: l, .. } if *l == line)).expect("a path");
        let open = |p: &str, line| s(&argv(&link(p, line), "/home/u", disk, files, "foot"));
        assert_eq!(open("/home/u/My%20Docs/a.md", None), ["xdg-open", "/home/u/My Docs/a.md"]);
        assert_eq!(open("My%20Docs/a.md", None), ["xdg-open", "/home/u/My Docs/a.md"], "from the chat's folder too");
        assert!(open("/home/u/My%20Docs/a.md:3", Some(3)).iter().any(|a| a == "/home/u/My Docs/a.md"), "at a line: the editor");
        assert_eq!(missing(&link("/home/u/My%20Docs/a.md", None), "/", disk), None, "it is there");
        assert_eq!(open("/home/u/100%20.txt", None), ["xdg-open", "/home/u/100%20.txt"], "a name with %20 in it is itself");
        assert_eq!(missing(&link("/home/u/No%20Docs/a.md", None), "/", disk), Some(PathBuf::from("/home/u/No%20Docs/a.md")));
    }
}
