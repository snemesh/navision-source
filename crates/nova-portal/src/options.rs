// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The portal's words and ours: a FileChooser call's title, parent window
//! and options (`a{sv}`) become a [`Pick`], and the picker's [`Answer`]
//! becomes the call's response code and results. No D-Bus here, only its
//! values, so it is tested without a bus.

use nova_pick::{Answer, Filter, Mode, Pick};
use std::{collections::HashMap, path::PathBuf};
use zbus::zvariant::{OwnedValue, Value};

/// A call's options and results.
pub type Vars = HashMap<String, OwnedValue>;

/// A filter as the portal has it: a name and (0 glob | 1 mime type, pattern).
pub type WireFilter = (String, Vec<(u32, String)>);
/// A choice: id, label, (id, label) of its options, the one chosen.
pub type WireChoice = (String, String, Vec<(String, String)>, String);

/// The portal's response codes.
pub const SUCCESS: u32 = 0;
pub const CANCELLED: u32 = 1;
pub const ENDED: u32 = 2;

/// What a call asked for, kept to answer it in its own terms.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Asked {
    pub pick: Pick,
    /// The filters as the app sent them: the one in use goes back as it was.
    pub filters: Vec<WireFilter>,
    pub choices: Vec<WireChoice>,
}

fn get<T: TryFrom<OwnedValue>>(vars: &Vars, key: &str) -> Option<T> {
    T::try_from(vars.get(key)?.try_clone().ok()?).ok()
}

/// A path the portal sends as bytes ending in NUL.
fn path(bytes: Vec<u8>) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    (end > 0).then(|| PathBuf::from(std::ffi::OsString::from_vec(bytes[..end].to_vec())))
}

/// The xdg-foreign handle of a `wayland:HANDLE` parent; X11 windows and
/// none at all: no parent.
pub fn wayland_parent(parent_window: &str) -> Option<String> {
    parent_window.strip_prefix("wayland:").filter(|h| !h.is_empty()).map(str::to_owned)
}

/// The request of a call of `mode`. `globs` gives the name patterns of a
/// mime type (`image/png` → `*.png`), asked only for filters that name one.
pub fn asked(mode: Mode, title: &str, parent_window: &str, vars: &Vars, globs: &dyn Fn(&str) -> Vec<String>) -> Asked {
    let filters: Vec<WireFilter> = get(vars, "filters").unwrap_or_default();
    let current: Option<WireFilter> = get(vars, "current_filter");
    let mut ours: Vec<Filter> = filters.iter().map(|f| filter(f, globs)).collect();
    let mut wire = filters.clone();
    // The current filter is one of the list, or the only one when there is no list.
    let filter = match current {
        Some(c) => match filters.iter().position(|f| *f == c) {
            Some(i) => Some(i),
            None => {
                ours.insert(0, filter(&c, globs));
                wire.insert(0, c);
                Some(0)
            }
        },
        None => None,
    };
    let names: Vec<Vec<u8>> = get(vars, "files").unwrap_or_default();
    let pick = Pick {
        mode,
        title: title.to_owned(),
        accept: get(vars, "accept_label"),
        multiple: mode == Mode::Open && get(vars, "multiple").unwrap_or(false),
        folders: mode == Mode::Open && get(vars, "directory").unwrap_or(false),
        filters: ours,
        filter,
        folder: get(vars, "current_folder").and_then(path),
        name: get(vars, "current_name"),
        file: get(vars, "current_file").and_then(path),
        files: names.into_iter().filter_map(path).map(|p| p.to_string_lossy().into_owned()).collect(),
        parent: wayland_parent(parent_window),
    };
    Asked { pick, filters: wire, choices: get(vars, "choices").unwrap_or_default() }
}

fn filter((name, patterns): &WireFilter, globs: &dyn Fn(&str) -> Vec<String>) -> Filter {
    let mut out = Vec::new();
    for (kind, pattern) in patterns {
        match kind {
            0 => out.push(pattern.clone()),
            1 => out.extend(globs(pattern)),
            _ => {}
        }
    }
    out.dedup();
    // A filter none of whose types has a known name lets nothing through
    // rather than everything.
    if out.is_empty() && !patterns.is_empty() {
        out.push(String::from("\u{0}"));
    }
    Filter { name: name.clone(), globs: out }
}

fn value<'a>(v: impl Into<Value<'a>>) -> OwnedValue {
    OwnedValue::try_from(v.into()).expect("plain values have no file descriptors")
}

/// The call's response code and results for the picker's answer.
pub fn results(asked: &Asked, answer: &Answer) -> (u32, Vars) {
    let Answer::Picked { paths, filter } = answer else { return (CANCELLED, Vars::new()) };
    let mut out = Vars::new();
    let uris: Vec<String> = paths.iter().map(|p| nova_paths::uri::file_uri(p)).collect();
    out.insert("uris".into(), value(uris));
    if let Some(f) = filter.and_then(|i| asked.filters.get(i)) {
        out.insert("current_filter".into(), value(f.clone()));
    }
    // No choices are shown yet: each keeps the one the app chose.
    let choices: Vec<(String, String)> = asked.choices.iter().map(|(id, _, _, chosen)| (id.clone(), chosen.clone())).collect();
    if !choices.is_empty() {
        out.insert("choices".into(), value(choices));
    }
    if asked.pick.mode == Mode::Open {
        out.insert("writable".into(), value(true));
    }
    (SUCCESS, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(pairs: Vec<(&str, Value<'static>)>) -> Vars {
        pairs.into_iter().map(|(k, v)| (k.to_owned(), OwnedValue::try_from(v).unwrap())).collect()
    }

    fn mime(m: &str) -> Vec<String> {
        match m {
            "image/png" => vec!["*.png".into()],
            "image/jpeg" => vec!["*.jpg".into(), "*.jpeg".into()],
            _ => vec![],
        }
    }

    fn images() -> WireFilter {
        ("Images".into(), vec![(1, "image/png".into()), (1, "image/jpeg".into()), (0, "*.webp".into())])
    }

    #[test]
    fn an_open_call_becomes_a_pick() {
        let filters = vec![images(), ("Text".into(), vec![(0u32, "*.txt".to_owned())])];
        let v = vars(vec![
            ("filters", Value::from(filters.clone())),
            ("current_filter", Value::from(filters[1].clone())),
            ("multiple", Value::from(true)),
            ("accept_label", Value::from("_Upload")),
            ("current_folder", Value::from(b"/home/u/Pictures\0".to_vec())),
        ]);
        let a = asked(Mode::Open, "Open File", "wayland:abc123", &v, &mime);
        let p = &a.pick;
        assert_eq!(p.title, "Open File");
        assert_eq!(p.parent.as_deref(), Some("abc123"));
        assert!(p.multiple && !p.folders);
        assert_eq!(p.accept.as_deref(), Some("_Upload"));
        assert_eq!(p.filters[0], Filter { name: "Images".into(), globs: vec!["*.png".into(), "*.jpg".into(), "*.jpeg".into(), "*.webp".into()] });
        assert_eq!(p.filter, Some(1));
        assert_eq!(p.folder, Some(PathBuf::from("/home/u/Pictures")));
        assert_eq!(a.filters, filters);
    }

    #[test]
    fn a_current_filter_of_its_own_comes_first() {
        let v = vars(vec![("current_filter", Value::from(images()))]);
        let a = asked(Mode::Save, "Save", "x11:0x4400003", &v, &mime);
        assert_eq!((a.pick.filters.len(), a.pick.filter), (1, Some(0)));
        assert_eq!(a.pick.parent, None, "an X11 window is no wayland parent");
        let unknown = ("Odd".to_owned(), vec![(1u32, "application/x-unknown".to_owned())]);
        let a = asked(Mode::Open, "", "", &vars(vec![("filters", Value::from(vec![unknown]))]), &mime);
        assert!(!a.pick.filters[0].globs.is_empty(), "an unknown type lets nothing through");
    }

    #[test]
    fn save_calls_bring_names_and_folders() {
        let v = vars(vec![("current_name", Value::from("report.pdf")), ("current_file", Value::from(b"/tmp/old.pdf\0".to_vec())), ("directory", Value::from(true))]);
        let p = asked(Mode::Save, "", "", &v, &mime).pick;
        assert_eq!((p.name.as_deref(), p.file), (Some("report.pdf"), Some(PathBuf::from("/tmp/old.pdf"))));
        assert!(!p.folders, "only an open picks folders");
        let names = vec![b"a.txt\0".to_vec(), b"b c.txt\0".to_vec()];
        let p = asked(Mode::SaveFiles, "", "", &vars(vec![("files", Value::from(names))]), &mime).pick;
        assert_eq!(p.files, ["a.txt", "b c.txt"]);
    }

    #[test]
    fn answers_become_results() {
        let filters = vec![images()];
        let choices = vec![("enc".to_owned(), "Encoding".to_owned(), vec![("utf8".to_owned(), "UTF-8".to_owned())], "utf8".to_owned())];
        let v = vars(vec![("filters", Value::from(filters.clone())), ("choices", Value::from(choices))]);
        let a = asked(Mode::Open, "", "", &v, &mime);
        let (code, r) = results(&a, &Answer::Picked { paths: vec!["/home/u/a b.png".into()], filter: Some(0) });
        assert_eq!(code, SUCCESS);
        assert_eq!(get::<Vec<String>>(&r, "uris").unwrap(), ["file:///home/u/a%20b.png"]);
        assert_eq!(get::<WireFilter>(&r, "current_filter").unwrap(), filters[0]);
        assert_eq!(get::<Vec<(String, String)>>(&r, "choices").unwrap(), [("enc".to_owned(), "utf8".to_owned())]);
        assert_eq!(get::<bool>(&r, "writable"), Some(true));
        assert_eq!(results(&a, &Answer::Cancelled), (CANCELLED, Vars::new()));
    }
}
