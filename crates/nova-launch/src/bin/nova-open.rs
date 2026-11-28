// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-open [--line N | --with ID] [--] FILE`: open a file as NovaOS
//! does (`nova_launch::open`): with the program chosen for this one file
//! in its «Свойства» (`nova_launch::assoc`) or named by `--with` (a
//! `.desktop` id: Files' «Открыть в программе»), else text in NovaOS's
//! editor and pictures in its
//! viewer unless the user chose a program for the type, a terminal program in the terminal, the rest
//! through `xdg-open`; at a line, always in an editor. Started by
//! `nova_launch::open_argv` and `open_at_argv`, so the asking and the
//! reading happen here, never in the window that opens it.

use nova_launch::open::{application_dirs, chosen_default, editor, mimeapps_paths, parse_entry, plan, program_argv, viewer, Ask, Program, EDITOR_DESKTOP, VIEWER_DESKTOP};
use std::ffi::OsString;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

const USAGE: &str = "usage: nova-open [--line N | --with ID.desktop] [--] FILE";

/// What `xdg-mime ARGS…` prints, trimmed; empty when it fails.
fn xdg_mime(args: &[&std::ffi::OsStr]) -> String {
    Command::new("xdg-mime").args(args).output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default()
}

/// What the arguments ask: the file, the line, the program by name.
#[derive(Debug, PartialEq)]
struct Asked {
    path: PathBuf,
    line: Option<u32>,
    with: Option<String>,
}

fn parse(args: Vec<OsString>) -> Option<Asked> {
    let mut it = args.into_iter();
    let (mut line, mut with) = (None, None);
    while let Some(a) = it.next() {
        match a.to_str() {
            Some("--line") => line = Some(it.next()?.to_str()?.parse().ok()?),
            Some("--with") => with = Some(it.next()?.to_str()?.to_string()),
            Some("--") => return it.next().map(|p| Asked { path: PathBuf::from(p), line, with }),
            _ => return Some(Asked { path: PathBuf::from(a), line, with }),
        }
    }
    None
}

/// The program `id` (a `.desktop` file's name) as its file says it.
fn entry_of(id: &str) -> Option<nova_launch::open::Entry> {
    (!id.is_empty() && !id.contains('/')).then(|| application_dirs().into_iter().find_map(|dir| std::fs::read_to_string(dir.join(id)).ok())).flatten().and_then(|text| parse_entry(&text))
}

fn main() -> ExitCode {
    nova_panic::install_default();
    let Some(Asked { path, line, with }) = parse(std::env::args_os().skip(1).collect()) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let terminal = nova_launch::terminal();
    // Asked by name, or chosen for this one file: that program, unless a
    // line is asked for (an editor shows it).
    let own = with.or_else(|| line.is_none().then(|| nova_launch::assoc::file_choice(&path)).flatten());
    if let Some(argv) = own.as_deref().and_then(entry_of).and_then(|e| program_argv(&e, &path, &terminal)) {
        let err = Command::new(&argv[0]).args(&argv[1..]).exec();
        eprintln!("nova-open: {}: {err}", argv[0].to_string_lossy());
        return ExitCode::FAILURE;
    }
    let mime_path = nova_launch::undashed(&path);
    let mime = xdg_mime(&["query".as_ref(), "filetype".as_ref(), mime_path.as_os_str()]);
    let desktop = if mime.is_empty() { String::new() } else { xdg_mime(&["query".as_ref(), "default".as_ref(), mime.as_ref()]) };
    // A name like `vim.desktop`, never a path of its own.
    let entry = entry_of(&desktop);
    // Chosen: the user's own list names it (NovaOS's editor and viewer are
    // no choice to step aside for).
    let chosen = mimeapps_paths().iter().find_map(|p| std::fs::read_to_string(p).ok().and_then(|t| chosen_default(&t, &mime)));
    let chosen = chosen.is_some_and(|d| d == desktop && d != EDITOR_DESKTOP && d != VIEWER_DESKTOP);
    let program = entry.map(|entry| Program { entry, chosen });
    let (editor, viewer) = (editor(), viewer());
    let argv = plan(&Ask { path: &path, mime: &mime, program: program.as_ref(), editor: editor.as_deref(), viewer: viewer.as_deref(), terminal: &terminal, line });
    let err = Command::new(&argv[0]).args(&argv[1..]).exec();
    eprintln!("nova-open: {}: {err}", argv[0].to_string_lossy());
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn a_file_and_maybe_a_line() {
        assert_eq!(parse(args(&["/a.txt"])), Some(Asked { path: "/a.txt".into(), line: None, with: None }));
        assert_eq!(parse(args(&["--line", "7", "--", "-rf"])), Some(Asked { path: "-rf".into(), line: Some(7), with: None }));
        assert_eq!(parse(args(&["--with", "gimp.desktop", "--", "/a.png"])), Some(Asked { path: "/a.png".into(), line: None, with: Some("gimp.desktop".into()) }));
        assert_eq!(parse(args(&["--line", "x", "/a"])), None);
        assert_eq!(parse(args(&[])), None);
    }
}
