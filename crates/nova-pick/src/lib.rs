// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The file picker protocol between NovaOS's portal backend (`nova-portal`)
//! and the window that picks (`nova-files --pick`): one JSON line of
//! [`Pick`] on the picker's stdin, one JSON line of [`Answer`] on its
//! stdout, then the picker exits.
//!
//! The picker is a process of its own, so a crash in it only cancels the
//! one request; the backend takes a picker that exits without an answer as
//! [`Answer::Cancelled`]. New fields are `#[serde(default)]` and unknown
//! ones are ignored, so either side can be newer than the other. Running
//! the picker and waiting for it is [`Files`] and [`Choosing`].

mod files;
mod wire_path;

pub use files::{Chooser, Choosing, Chosen, Files};

use serde::{Deserialize, Serialize};
use std::{
    io::{self, BufRead, Write},
    path::PathBuf,
};

/// What is being picked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Existing files or, with [`Pick::folders`], folders.
    #[default]
    Open,
    /// A name for one new file in a folder.
    Save,
    /// A folder to save [`Pick::files`] into.
    SaveFiles,
}

/// One filter of the picker: its name and the name patterns it lets
/// through (`*.png`; `*` and `?`, case does not matter).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Filter {
    pub name: String,
    #[serde(default)]
    pub globs: Vec<String>,
}

/// A request to pick.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pick {
    #[serde(default)]
    pub mode: Mode,
    /// The window title the asking app chose ("Открыть файл").
    #[serde(default)]
    pub title: String,
    /// The main button's label; None: the picker's own for the mode.
    #[serde(default)]
    pub accept: Option<String>,
    /// More than one may be picked (open only).
    #[serde(default)]
    pub multiple: bool,
    /// Folders are picked instead of files (open only).
    #[serde(default)]
    pub folders: bool,
    #[serde(default)]
    pub filters: Vec<Filter>,
    /// Index in `filters` to start with.
    #[serde(default)]
    pub filter: Option<usize>,
    /// The folder to start in.
    #[serde(default, with = "wire_path::opt")]
    pub folder: Option<PathBuf>,
    /// The name to suggest (save).
    #[serde(default)]
    pub name: Option<String>,
    /// The file being saved again (save): its folder and name are suggested.
    #[serde(default, with = "wire_path::opt")]
    pub file: Option<PathBuf>,
    /// The names of the files to be saved (save files).
    #[serde(default)]
    pub files: Vec<String>,
    /// The asking app's window as xdg-foreign v2 exported it: the picker is
    /// its dialog. None: a window of its own.
    #[serde(default)]
    pub parent: Option<String>,
}

/// What the picker answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "answer")]
pub enum Answer {
    /// The paths chosen (for save files: the folder's paths of each name,
    /// in the order of [`Pick::files`]) and the filter in use at the time.
    Picked {
        #[serde(with = "wire_path::vec")]
        paths: Vec<PathBuf>,
        #[serde(default)]
        filter: Option<usize>,
    },
    /// The user cancelled, or the window was closed.
    Cancelled,
}

impl Pick {
    /// The request as one line for the picker's stdin.
    pub fn line(&self) -> String {
        serde_json::to_string(self).expect("a pick is always JSON")
    }

    /// Read the request from the first line of `input`.
    pub fn read(input: impl BufRead) -> io::Result<Pick> {
        let line = first_line(input)?;
        serde_json::from_str(&line).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }
}

impl Answer {
    /// Write the answer as one line and flush it.
    pub fn write(&self, mut out: impl Write) -> io::Result<()> {
        let line = serde_json::to_string(self).expect("an answer is always JSON");
        writeln!(out, "{line}")?;
        out.flush()
    }

    /// The picker's answer from its output; anything but an answer
    /// (nothing at all: it died) is a cancel.
    pub fn from_output(output: &[u8]) -> Answer {
        String::from_utf8_lossy(output)
            .lines()
            .rev()
            .find_map(|l| serde_json::from_str(l).ok())
            .unwrap_or(Answer::Cancelled)
    }
}

fn first_line(mut input: impl BufRead) -> io::Result<String> {
    let mut line = String::new();
    input.read_line(&mut line)?;
    Ok(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pick_goes_through_one_line() {
        let pick = Pick {
            mode: Mode::Save,
            title: "Сохранить".into(),
            filters: vec![Filter { name: "Изображения".into(), globs: vec!["*.png".into()] }],
            filter: Some(0),
            name: Some("отчёт.png".into()),
            parent: Some("abc".into()),
            ..Pick::default()
        };
        let line = pick.line();
        assert!(!line.contains('\n'));
        assert_eq!(Pick::read(format!("{line}\n").as_bytes()).unwrap(), pick);
    }

    #[test]
    fn old_and_new_sides_understand_each_other() {
        let pick = Pick::read(r#"{"mode":"open","from_the_future":1}"#.as_bytes()).unwrap();
        assert_eq!(pick, Pick::default(), "unknown fields are ignored, missing ones default");
        assert_eq!(Answer::from_output(br#"{"answer":"picked","paths":["/a"]}"#), Answer::Picked { paths: vec!["/a".into()], filter: None });
    }

    #[test]
    fn a_picker_that_dies_cancels() {
        assert_eq!(Answer::from_output(b""), Answer::Cancelled);
        assert_eq!(Answer::from_output(b"thread 'main' panicked\n"), Answer::Cancelled);
        let mut out = Vec::new();
        Answer::Picked { paths: vec!["/home/u/a b.txt".into()], filter: Some(1) }.write(&mut out).unwrap();
        assert_eq!(Answer::from_output(&out), Answer::Picked { paths: vec!["/home/u/a b.txt".into()], filter: Some(1) });
    }

    #[test]
    fn a_folder_or_a_file_whose_name_is_not_utf8_gets_through() {
        // Such names are on disk and the portal takes them as bytes: the
        // request panicked, and a file picked of them cancelled the pick.
        use std::os::unix::ffi::OsStrExt;
        let raw = |b: &[u8]| PathBuf::from(std::ffi::OsStr::from_bytes(b));
        let pick = Pick { folder: Some(raw(b"/tmp/caf\xe9")), file: Some(raw(b"/tmp/caf\xe9/\xff.txt")), ..Pick::default() };
        assert_eq!(Pick::read(format!("{}\n", pick.line()).as_bytes()).unwrap(), pick);
        let answer = Answer::Picked { paths: vec![raw(b"/tmp/caf\xe9/\xff.txt")], filter: None };
        let mut out = Vec::new();
        answer.write(&mut out).unwrap();
        assert_eq!(Answer::from_output(&out), answer);
    }
}
