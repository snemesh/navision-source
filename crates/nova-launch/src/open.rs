// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How a file opens on NovaOS: a text file in NovaOS's own editor
//! (`nova-editor`), a picture in its viewer «Просмотр» (`nova-view`), the
//! rest with its default program as `xdg-open` would — except where
//! `xdg-open` fails here.
//!
//! Which program is the default is the system's guess unless the user
//! chose one: a choice is a line in the user's own `mimeapps.list`
//! (`[Default Applications]`), which «Open With…» dialogs and `xdg-mime
//! default` write. A text type the user chose a program for keeps it; any
//! other text file opens in NovaOS's editor — the system's guess for
//! `text/plain` is often vim, which is not a choice. Without the editor
//! installed, things go as before it existed. Pictures go the same way:
//! a program the user chose for the type keeps it, else NovaOS's viewer
//! (the system's guess is often a browser).
//!
//! Outside GNOME and KDE `xdg-open` ignores `Terminal=true`, so a text
//! file whose default is vim, nano or mcedit starts that editor with no
//! terminal, and nothing shows. NovaOS starts such a program in its own
//! terminal, and a text file with no default program and no NovaOS editor
//! in the terminal's editor (`$EDITOR`, else nano).
//!
//! A file asked for at a line (Помощник's `path:line` links) always opens
//! in an editor that only shows it, a script too: never through `xdg-open`.
//!
//! The decision ([`plan`]) is pure; `nova-open` (this crate's helper
//! program, started by [`crate::open_argv`] and [`crate::open_at_argv`])
//! asks `xdg-mime` and reads the `.desktop` and `mimeapps.list` files, off
//! every NovaOS thread.

use crate::{edit_argv, edit_at_argv, in_path, sibling, undashed, words};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// NovaOS's editor: its program and its `.desktop` file (`scripts/nova-portals`).
pub const EDITOR: &str = "nova-editor";
pub const EDITOR_DESKTOP: &str = "nova-editor.desktop";
/// NovaOS's picture viewer: its program and its `.desktop` file.
pub const VIEWER: &str = "nova-view";
pub const VIEWER_DESKTOP: &str = "nova-view.desktop";
/// What the viewer shows: pictures (`nova-image`) and PDF (`nova-pdf`).
pub const PICTURES: [&str; 7] = ["image/png", "image/jpeg", "image/webp", "image/gif", "image/svg+xml", "image/pjpeg", "application/pdf"];

/// What a default program's `.desktop` file says about starting it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub exec: String,
    pub terminal: bool,
    /// `Name[ru_RU]`, else `Name[ru]`, else `Name`: what `%c` gives.
    pub name: Option<String>,
}

/// A type's default program, and whether the user chose it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub entry: Entry,
    pub chosen: bool,
}

/// Everything [`plan`] decides by.
#[derive(Debug, Clone, Copy)]
pub struct Ask<'a> {
    pub path: &'a Path,
    pub mime: &'a str,
    pub program: Option<&'a Program>,
    /// NovaOS's editor, when it is installed ([`editor`]).
    pub editor: Option<&'a Path>,
    /// NovaOS's picture viewer, when it is installed ([`viewer`]).
    pub viewer: Option<&'a Path>,
    /// The desktop's terminal command line.
    pub terminal: &'a str,
    /// Show the file at this line (from 1).
    pub line: Option<u32>,
}

/// The `Exec=`, `Terminal=` and `Name=` of a `.desktop` file's `[Desktop
/// Entry]`. Space around `=` goes; `Exec=` is unescaped as a string value
/// (`\s`, `\\`…), the first of the spec's two passes ([`words`] is the second).
/// None for one whose `TryExec=` program is not installed: the spec ignores
/// it, and the file opens as without a program. Blocks: it looks.
pub fn parse_entry(text: &str) -> Option<Entry> {
    let mut section = "";
    let (mut exec, mut terminal, mut names, mut try_exec) = (None, false, [None, None, None], None);
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            section = line;
            continue;
        }
        if section != "[Desktop Entry]" {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = value.trim();
        match key.trim() {
            "Exec" => exec = Some(unescape(value)),
            "Terminal" => terminal = value.eq_ignore_ascii_case("true"),
            "Name[ru_RU]" => names[0] = Some(unescape(value)),
            "Name[ru]" => names[1] = Some(unescape(value)),
            "Name" => names[2] = Some(unescape(value)),
            "TryExec" => try_exec = Some(unescape(value)),
            _ => {}
        }
    }
    if try_exec.is_some_and(|t| !crate::try_exec_found(&t)) {
        return None;
    }
    let name = names.into_iter().flatten().next();
    exec.map(|exec| Entry { exec, terminal, name })
}

/// A string value of a `.desktop` file as it means: `\s` a space, `\n`,
/// `\t`, `\r` and `\\` what they say; another `\` stays as it is.
pub(crate) fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(c) => out.extend(['\\', c]),
            None => out.push('\\'),
        }
    }
    out
}

/// The program a `mimeapps.list` makes the default for `mime`: the first
/// `.desktop` name of its line in `[Default Applications]`.
pub fn chosen_default(mimeapps: &str, mime: &str) -> Option<String> {
    let mut section = "";
    for line in mimeapps.lines().map(str::trim) {
        if line.starts_with('[') {
            section = line;
            continue;
        }
        if section != "[Default Applications]" {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        if key.trim() == mime {
            return value.split(';').map(str::trim).find(|d| !d.is_empty()).map(str::to_string);
        }
    }
    None
}

/// The command line of `exec` for `path`: `%f %F %u %U` become the path,
/// in a word of their own or inside one (`--file=%f`), `%%` is `%`, the
/// other field codes go; with none of them, the path comes last. A path
/// never reads as an option: one that starts with `-` goes as `./-…`.
pub fn exec_argv(exec: &str, path: &Path) -> Vec<OsString> {
    exec_argv_at(exec, None, path, None)
}

/// [`exec_argv`] with `%c` as `name` (the program's `Name`); without one,
/// `%c` is an empty word, so the words after it keep their places.
pub fn exec_argv_named(exec: &str, name: Option<&str>, path: &Path) -> Vec<OsString> {
    exec_argv_at(exec, name, path, None)
}

/// [`exec_argv_named`] at `line`: `+N` just before the path, as vim, nano,
/// emacs, micro and mcedit take it.
fn exec_argv_at(exec: &str, name: Option<&str>, path: &Path, line: Option<u32>) -> Vec<OsString> {
    let whole = undashed(path);
    let mut out = Vec::new();
    let mut placed = false;
    let put = |out: &mut Vec<OsString>| {
        if let Some(n) = line {
            out.push(format!("+{n}").into());
        }
        out.push(whole.clone());
    };
    for w in words(exec) {
        match w.as_str() {
            "%f" | "%F" | "%u" | "%U" => {
                put(&mut out);
                placed = true;
            }
            "%c" => out.push(name.unwrap_or("").into()),
            w if w.len() == 2 && w.starts_with('%') && w != "%%" => {}
            w => {
                let mut arg = OsString::new();
                let mut chars = w.chars();
                while let Some(c) = chars.next() {
                    if c != '%' {
                        arg.push(c.encode_utf8(&mut [0; 4]));
                        continue;
                    }
                    match chars.next() {
                        Some('f' | 'F' | 'u' | 'U') => {
                            arg.push(if arg.is_empty() { whole.as_os_str() } else { path.as_os_str() });
                            placed = true;
                        }
                        Some('c') => arg.push(name.unwrap_or("")),
                        Some('%') | None => arg.push("%"),
                        Some(_) => {}
                    }
                }
                out.push(arg);
            }
        }
    }
    if !placed {
        put(&mut out);
    }
    out
}

/// The command line that opens `path` with the program `entry` names,
/// chosen for this file or asked for by name: in the terminal when the
/// program runs in one (none without a terminal).
pub fn program_argv(entry: &Entry, path: &Path, terminal: &str) -> Option<Vec<OsString>> {
    if !entry.terminal {
        return Some(exec_argv_named(&entry.exec, entry.name.as_deref(), path));
    }
    let term: Vec<OsString> = words(terminal).into_iter().map(OsString::from).collect();
    (!term.is_empty()).then(|| term.into_iter().chain(exec_argv_named(&entry.exec, entry.name.as_deref(), path)).collect())
}

/// Whether a file of `mime` is text an editor opens.
pub fn is_text(mime: &str) -> bool {
    mime.starts_with("text/")
        || matches!(mime, "application/json" | "application/xml" | "application/x-shellscript" | "application/toml" | "application/x-yaml" | "application/yaml" | "application/x-desktop" | "inode/x-empty")
}

/// Whether NovaOS's viewer shows a file of `mime`.
pub fn is_picture(mime: &str) -> bool {
    PICTURES.contains(&mime)
}

/// Pages a browser shows: text, but not opened in an editor unless asked
/// for at a line.
fn page(mime: &str) -> bool {
    matches!(mime, "text/html" | "application/xhtml+xml")
}

/// How the file opens (see the module's notes).
pub fn plan(ask: &Ask) -> Vec<OsString> {
    let path = ask.path;
    let xdg = || vec![OsString::from("xdg-open"), undashed(path)];
    let in_terminal = |e: &Entry| {
        let term: Vec<OsString> = words(ask.terminal).into_iter().map(OsString::from).collect();
        (!term.is_empty()).then(|| term.into_iter().chain(exec_argv_at(&e.exec, e.name.as_deref(), path, ask.line)).collect::<Vec<_>>())
    };
    let nova = |editor: &Path| {
        let mut argv = vec![editor.as_os_str().to_owned()];
        if let Some(n) = ask.line {
            argv.extend(["--line".into(), n.to_string().into()]);
        }
        argv.extend(["--".into(), path.into()]);
        argv
    };
    // The terminal's editor: the last resort for text.
    let terminal_editor = || match ask.line {
        Some(n) => edit_at_argv(ask.terminal, path, n),
        None => edit_argv(ask.terminal, path),
    };
    let text = ask.line.is_some() || (is_text(ask.mime) && !page(ask.mime));
    // The user's own choice comes first: a terminal program in the terminal,
    // a window program through xdg-open (at a line, an editor instead).
    if let Some(p) = ask.program.filter(|p| p.chosen) {
        if p.entry.terminal {
            if let Some(argv) = in_terminal(&p.entry) {
                return argv;
            }
        } else if ask.line.is_none() {
            return xdg();
        }
    }
    if let (true, Some(editor)) = (text, ask.editor) {
        return nova(editor);
    }
    if let (true, Some(viewer)) = (ask.line.is_none() && is_picture(ask.mime), ask.viewer) {
        return vec![viewer.as_os_str().to_owned(), "--".into(), path.into()];
    }
    match ask.program {
        Some(p) if p.entry.terminal => in_terminal(&p.entry).or_else(|| text.then(terminal_editor).flatten()).unwrap_or_else(xdg),
        Some(_) if ask.line.is_none() => xdg(),
        _ if text => terminal_editor().unwrap_or_else(xdg),
        _ => xdg(),
    }
}

/// NovaOS's editor, if installed: beside this program, else on `PATH`.
pub fn editor() -> Option<PathBuf> {
    let p = sibling(EDITOR);
    (p.is_absolute() || in_path(EDITOR)).then_some(p)
}

/// NovaOS's viewer, if installed: beside this program, else on `PATH`.
pub fn viewer() -> Option<PathBuf> {
    let p = sibling(VIEWER);
    (p.is_absolute() || in_path(VIEWER)).then_some(p)
}

/// The user's `mimeapps.list` files, the one that wins first.
pub fn mimeapps_paths() -> Vec<PathBuf> {
    vec![nova_paths::xdg::config_home().join("mimeapps.list"), nova_paths::xdg::data_home().join("applications/mimeapps.list")]
}

/// Where `.desktop` files are looked for, the user's first.
pub fn application_dirs() -> Vec<PathBuf> {
    nova_paths::xdg::data_paths("applications")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[OsString]) -> Vec<&str> {
        v.iter().map(|a| a.to_str().unwrap()).collect()
    }

    fn ask<'a>(path: &'a str, mime: &'a str, program: Option<&'a Program>, editor: Option<&'a str>, terminal: &'a str) -> Ask<'a> {
        Ask { path: Path::new(path), mime, program, editor: editor.map(Path::new), viewer: None, terminal, line: None }
    }

    const ED: Option<&str> = Some("/n/nova-editor");

    fn vim(chosen: bool) -> Program {
        Program { entry: Entry { exec: "vim %F".into(), terminal: true, name: None }, chosen }
    }

    #[test]
    fn text_opens_in_novas_editor_unless_the_user_chose_a_program() {
        let guess = vim(false);
        let doc = "/home/u/Documents/guide.txt";
        assert_eq!(s(&plan(&ask(doc, "text/plain", Some(&guess), ED, "foot"))), ["/n/nova-editor", "--", doc], "the system's guess is no choice");
        assert_eq!(s(&plan(&ask(doc, "text/plain", None, ED, "foot"))), ["/n/nova-editor", "--", doc]);
        assert_eq!(s(&plan(&ask("/e", "inode/x-empty", None, ED, "foot"))), ["/n/nova-editor", "--", "/e"], "an empty file is text");
        let chosen = vim(true);
        assert_eq!(s(&plan(&ask(doc, "text/plain", Some(&chosen), ED, "/n/nova-term --keep"))), ["/n/nova-term", "--keep", "vim", doc]);
        let gedit = Program { entry: Entry { exec: "gedit %U".into(), terminal: false, name: None }, chosen: true };
        assert_eq!(s(&plan(&ask(doc, "text/plain", Some(&gedit), ED, "foot"))), ["xdg-open", doc]);
        let viewer = Program { entry: Entry { exec: "eog %U".into(), terminal: false, name: None }, chosen: false };
        assert_eq!(s(&plan(&ask("/p.png", "image/png", Some(&viewer), ED, "foot"))), ["xdg-open", "/p.png"], "not text: the editor stays out");
        let chrome = Program { entry: Entry { exec: "google-chrome %U".into(), terminal: false, name: None }, chosen: false };
        assert_eq!(s(&plan(&ask("/i.html", "text/html", Some(&chrome), ED, "foot"))), ["xdg-open", "/i.html"], "a page goes to the browser");
        assert_eq!(s(&plan(&Ask { line: Some(3), ..ask("/i.html", "text/html", Some(&chrome), ED, "foot") }))[0], "/n/nova-editor", "unless asked at a line");
    }

    #[test]
    fn pictures_open_in_novas_viewer_unless_the_user_chose_a_program() {
        let view = |program, mime| Ask { viewer: Some(Path::new("/n/nova-view")), ..ask("/p/cat.jpg", mime, program, ED, "foot") };
        let chrome = Program { entry: Entry { exec: "google-chrome %U".into(), terminal: false, name: None }, chosen: false };
        assert_eq!(s(&plan(&view(Some(&chrome), "image/jpeg"))), ["/n/nova-view", "--", "/p/cat.jpg"], "the system's guess is no choice");
        assert_eq!(s(&plan(&view(None, "image/svg+xml")))[0], "/n/nova-view");
        let gimp = Program { entry: Entry { exec: "gimp %U".into(), terminal: false, name: None }, chosen: true };
        assert_eq!(s(&plan(&view(Some(&gimp), "image/png"))), ["xdg-open", "/p/cat.jpg"], "the user's choice stays");
        assert_eq!(s(&plan(&view(None, "image/x-tga"))), ["xdg-open", "/p/cat.jpg"], "a picture it cannot read");
        assert_eq!(s(&plan(&Ask { line: Some(2), ..view(None, "image/svg+xml") }))[0], "/n/nova-editor", "at a line: an editor");
        assert_eq!(s(&plan(&ask("/p/cat.jpg", "image/jpeg", Some(&chrome), ED, "foot"))), ["xdg-open", "/p/cat.jpg"], "without the viewer, as before");
    }

    #[test]
    fn xdg_open_gets_a_dashed_filename_as_a_path() {
        let ask = ask("-notes.html", "text/html", None, ED, "foot");
        assert_eq!(s(&plan(&ask)), ["xdg-open", "./-notes.html"]);
    }

    #[test]
    fn a_program_asked_for_by_name_runs_itself() {
        let gimp = Entry { exec: "gimp-2.10 %U".into(), terminal: false, name: None };
        assert_eq!(s(&program_argv(&gimp, Path::new("/p/a.png"), "foot").unwrap()), ["gimp-2.10", "/p/a.png"]);
        let vim = Entry { exec: "vim %F".into(), terminal: true, name: None };
        assert_eq!(s(&program_argv(&vim, Path::new("/p/a.txt"), "foot --keep").unwrap()), ["foot", "--keep", "vim", "/p/a.txt"]);
        assert_eq!(program_argv(&vim, Path::new("/p/a.txt"), ""), None);
    }

    #[test]
    fn at_a_line_a_file_only_shows_in_an_editor() {
        let at = |program, editor, terminal| Ask { line: Some(42), ..ask("/p/run.sh", "application/x-shellscript", program, editor, terminal) };
        assert_eq!(s(&plan(&at(None, ED, "foot"))), ["/n/nova-editor", "--line", "42", "--", "/p/run.sh"]);
        let chosen = vim(true);
        assert_eq!(s(&plan(&at(Some(&chosen), ED, "foot"))), ["foot", "vim", "+42", "/p/run.sh"], "the user's terminal editor, at the line");
        let runner = Program { entry: Entry { exec: "bash %f".into(), terminal: false, name: None }, chosen: true };
        assert_eq!(s(&plan(&at(Some(&runner), ED, "foot")))[0], "/n/nova-editor", "a chosen program never runs it at a line");
        assert_eq!(s(&plan(&at(Some(&runner), None, "foot"))), ["foot", "sh", "-c", "exec ${EDITOR:-nano} +\"$1\" \"$0\"", "/p/run.sh", "42"]);
        let png = Ask { line: Some(1), ..ask("/p.png", "image/png", None, ED, "foot") };
        assert_eq!(s(&plan(&png))[0], "/n/nova-editor", "a line asked for means an editor");
    }

    #[test]
    fn without_novas_editor_things_go_as_before() {
        let vim = parse_entry("[Desktop Entry]\nName=Vim\nExec=vim %F\nTerminal=true\n[Desktop Action new]\nExec=other\n").unwrap();
        assert_eq!(vim, Entry { exec: "vim %F".into(), terminal: true, name: Some("Vim".into()) }, "the entry's Exec, not an action's");
        let guess = Program { entry: vim, chosen: false };
        let file = "/home/u/Documents/guide.txt";
        assert_eq!(s(&plan(&ask(file, "text/plain", Some(&guess), None, "/n/nova-term --keep"))), ["/n/nova-term", "--keep", "vim", file]);
        let mcedit = Program { entry: Entry { exec: "mcedit".into(), terminal: true, name: None }, chosen: false };
        assert_eq!(s(&plan(&ask(file, "text/plain", Some(&mcedit), None, "foot"))), ["foot", "mcedit", file], "no field code: the path last");
        let gedit = Program { entry: Entry { exec: "gedit %U".into(), terminal: false, name: None }, chosen: false };
        assert_eq!(s(&plan(&ask("/p/a.txt", "text/plain", Some(&gedit), None, "foot"))), ["xdg-open", "/p/a.txt"]);
        assert_eq!(s(&plan(&ask("/p/a.bin", "application/octet-stream", None, None, "foot"))), ["xdg-open", "/p/a.bin"]);
        assert_eq!(s(&plan(&ask("/p/a.txt", "text/plain", None, None, "foot"))), ["foot", "sh", "-c", "exec ${EDITOR:-nano} \"$0\"", "/p/a.txt"]);
        assert_eq!(s(&exec_argv("app --open %u %i", Path::new("-x"))), ["app", "--open", "./-x"], "never an option");
        assert_eq!(s(&plan(&ask("-x.txt", "text/plain", None, ED, "foot"))), ["/n/nova-editor", "--", "-x.txt"], "after --, never an option");
    }

    /// `%%` is a literal `%`, in a word of its own or inside one.
    #[test]
    fn a_double_percent_is_a_percent() {
        assert_eq!(s(&exec_argv("printf 100%% %f", Path::new("/p/a"))), ["printf", "100%", "/p/a"]);
        assert_eq!(s(&exec_argv("app %% %f", Path::new("/p/a"))), ["app", "%", "/p/a"]);
    }

    /// A field code inside a word is expanded there, as GLib does.
    #[test]
    fn a_field_code_inside_a_word_is_expanded() {
        assert_eq!(s(&exec_argv("app --file=%f", Path::new("/p/a"))), ["app", "--file=/p/a"]);
        assert_eq!(s(&exec_argv("app --file=%f", Path::new("-x"))), ["app", "--file=-x"], "not at the start: no option to read");
        assert_eq!(s(&exec_argv("app %f.bak", Path::new("-x"))), ["app", "./-x.bak"]);
    }

    /// `%c` is the program's Name and keeps its place: the file is not
    /// what `-caption` takes.
    #[test]
    fn the_caption_code_is_the_name() {
        let kwrite = parse_entry("[Desktop Entry]\nName=KWrite\nName[ru]=Редактор\nExec=kwrite -caption %c %U\n").unwrap();
        assert_eq!(s(&program_argv(&kwrite, Path::new("/p/a"), "foot").unwrap()), ["kwrite", "-caption", "Редактор", "/p/a"]);
        assert_eq!(s(&exec_argv("kwrite -caption %c %U", Path::new("/p/a"))), ["kwrite", "-caption", "", "/p/a"], "no name: an empty word");
    }

    /// The Exec value is unescaped twice: as a string (`\\` is `\`), then
    /// as quoted words (`\$` in double quotes is `$`).
    #[test]
    fn exec_escapes_are_undone_in_two_passes() {
        let e = parse_entry("[Desktop Entry]\nExec=sh -c \"echo \\\\$HOME\" %f\n").unwrap();
        assert_eq!(s(&exec_argv(&e.exec, Path::new("/p/a"))), ["sh", "-c", "echo $HOME", "/p/a"]);
        assert_eq!(parse_entry("[Desktop Entry]\nExec=a\\sb\n").unwrap().exec, "a b");
    }

    /// A default program whose `TryExec=` is not installed is ignored, as
    /// the Desktop Entry spec says: the file opens as if there were none,
    /// rather than failing to start a program that is not there.
    #[test]
    fn an_entry_whose_try_exec_is_missing_is_ignored() {
        assert_eq!(parse_entry("[Desktop Entry]\nTryExec=/nonexistent/nova-launch-gone\nExec=gone %f\n"), None);
        assert_eq!(parse_entry("[Desktop Entry]\nTryExec = sh\nExec=sh %f\n").map(|e| e.exec).as_deref(), Some("sh %f"));
        assert!(parse_entry("[Desktop Entry]\nExec=x\n[Desktop Action a]\nTryExec=/nonexistent/nova-launch-gone\n").is_some(), "an action's is not the entry's");
    }

    /// Space before and after `=` is no part of the key or the value.
    #[test]
    fn an_entry_takes_spaces_around_equals() {
        let e = parse_entry("[Desktop Entry]\nExec = vim %F\nTerminal = true\n").unwrap();
        assert_eq!((e.exec.as_str(), e.terminal), ("vim %F", true));
    }

    #[test]
    fn a_choice_is_a_line_of_the_users_mimeapps_list() {
        let list = "[Added Associations]\ntext/plain=gedit.desktop;\n\n[Default Applications]\ninode/directory=nova-files.desktop\ntext/x-python = code.desktop;vim.desktop;\n";
        assert_eq!(chosen_default(list, "text/x-python").as_deref(), Some("code.desktop"));
        assert_eq!(chosen_default(list, "text/plain"), None, "an added association is no default");
        assert_eq!(chosen_default(list, "inode/directory").as_deref(), Some("nova-files.desktop"));
        assert_eq!(chosen_default("", "text/plain"), None);
    }
}
