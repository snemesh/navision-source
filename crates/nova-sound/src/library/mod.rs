// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The sound library: sound files the user put in a folder of their own
//! ([`dir`]), listed by [`scan`] and played as events' sounds, each cut to
//! a length of its own ([`Clip`]) by [`fn@decode`]. Kept in the user's folder,
//! not in NovaOS: they are the user's files, under their own licences.

mod decode;

pub use decode::{decode, shape, DecodeError};
#[cfg(test)]
pub(crate) use decode::wav_for_tests;
#[cfg(test)]
use decode::wav_at_for_tests;

use std::path::{Path, PathBuf};

/// The file types the library plays.
pub const EXTENSIONS: &[&str] = &["mp3", "ogg", "oga", "flac", "wav"];
/// How long an event plays a file unless the user chose otherwise: a
/// whoosh, not a song.
pub const DEFAULT_LEN: f32 = 0.9;
/// The longest an event's sound may be: anything longer is music.
pub const MAX_LEN: f32 = 3.0;
/// The shortest the length slider goes.
pub const MIN_LEN: f32 = 0.1;

/// Where the library is: `$XDG_DATA_HOME/nova/sounds`, else
/// `~/.local/share/nova/sounds`.
pub fn dir() -> PathBuf {
    nova_paths::xdg::data_home().join("nova/sounds")
}

/// A file of the library.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// Its file name, which settings keep: `whoosh-07.mp3`.
    pub file: String,
    /// What the user reads: the name without its extension.
    pub name: String,
    /// What kind of sound its name says ([`kind_of`]).
    pub kind: &'static str,
    /// How long it is, where the file says.
    pub secs: Option<f32>,
}

/// The library in `dir`, by kind and name: the sound files right in it
/// (a second download of a file, `name (1).mp3` beside `name.mp3`, left
/// out). Reads the disk: not on the compositor's thread.
pub fn scan(dir: &Path) -> Vec<Entry> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<(String, PathBuf)> = read
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && playable(p))
        .filter_map(|p| Some((p.file_name()?.to_str()?.to_string(), p)))
        .collect();
    files.sort();
    let names: Vec<String> = files.iter().map(|(f, _)| f.clone()).collect();
    let mut entries: Vec<Entry> = files
        .into_iter()
        .filter(|(f, _)| !is_copy(f, &names))
        .map(|(file, path)| {
            let name = Path::new(&file).file_stem().and_then(|s| s.to_str()).unwrap_or(&file).to_string();
            Entry { kind: kind_of(&name), secs: decode::probe_secs(&path), name, file }
        })
        .collect();
    entries.sort_by(|a, b| (KINDS.iter().position(|k| k.0 == a.kind), &a.name).cmp(&(KINDS.iter().position(|k| k.0 == b.kind), &b.name)));
    entries
}

/// Whether `path` is a file type the library plays.
fn playable(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// Whether `file` is `name (N).ext` with `name.ext` among `files`.
fn is_copy(file: &str, files: &[String]) -> bool {
    let path = Path::new(file);
    let (Some(stem), Some(ext)) = (path.file_stem().and_then(|s| s.to_str()), path.extension().and_then(|e| e.to_str())) else {
        return false;
    };
    let Some(base) = stem.strip_suffix(')').and_then(|s| s.rsplit_once(" (")).filter(|(_, n)| n.parse::<u32>().is_ok()).map(|(b, _)| b) else {
        return false;
    };
    files.iter().any(|f| *f == format!("{base}.{ext}"))
}

/// The kinds of sound, by the words their names have, in the order the
/// library lists them; what matches none is «Другое».
const KINDS: &[(&str, &[&str])] = &[
    ("Щелчки", &["click", "tick", "tap", "select", "button", "toggle", "switch", "key", "pop"]),
    ("Вжух", &["swoosh", "whoosh", "woosh", "sweep", "swish", "whip", "riser"]),
    ("Удар", &["boom", "impact", "explosion", "hit", "drop", "thud"]),
    ("Переход", &["transition"]),
    ("Глитч", &["glitch", "stutter"]),
    ("Уведомление", &["notification", "bell", "chime", "ding", "note", "alert"]),
    ("Снимок", &["screenshot", "shutter", "camera"]),
    ("Логотип", &["logo", "intro", "reveal"]),
    ("Трейлер", &["braam", "horn", "siren", "metal"]),
    ("Атмосфера", &["atmosphere", "ambient", "ambience", "dungeon", "drone"]),
    ("Другое", &[]),
];

/// The kind of the sound called `name`: the first of [`KINDS`] one of
/// whose words is in it.
pub fn kind_of(name: &str) -> &'static str {
    let name = name.to_lowercase();
    KINDS.iter().find(|(_, words)| words.iter().any(|w| name.contains(w))).map_or("Другое", |k| k.0)
}

/// What an event plays of a file: from its start, `len` seconds, fading
/// out at the end if `fade`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Clip {
    pub path: PathBuf,
    /// The length in milliseconds, so a clip can be a key.
    len_ms: u32,
    pub fade: bool,
}

impl Clip {
    pub fn new(path: PathBuf, len: f32, fade: bool) -> Self {
        let len = len.clamp(MIN_LEN, MAX_LEN);
        Clip { path, len_ms: (len * 1000.0).round() as u32, fade }
    }

    /// Its length in seconds.
    pub fn len(&self) -> f32 {
        self.len_ms as f32 / 1000.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_tells_its_kind() {
        assert_eq!(kind_of("universfield-swoosh-07"), "Вжух");
        assert_eq!(kind_of("dragon-studio-quick-whoosh"), "Вжух");
        assert_eq!(kind_of("trading_nation-transition-explosion"), "Удар", "a boom first, then a transition");
        assert_eq!(kind_of("lucadialessandro-sweet-transition"), "Переход");
        assert_eq!(kind_of("dragon-studio-notification-bell"), "Уведомление");
        assert_eq!(kind_of("peggy_marco-screenshot-iphone"), "Снимок");
        assert_eq!(kind_of("11325622-atmosphere"), "Атмосфера");
        assert_eq!(kind_of("Mouse Click 3"), "Щелчки");
        assert_eq!(kind_of("something"), "Другое");
    }

    #[test]
    fn a_second_download_is_left_out() {
        let files = ["a.mp3", "a (1).mp3", "b (2).mp3", "c (x).mp3"].map(String::from).to_vec();
        assert!(is_copy("a (1).mp3", &files));
        assert!(!is_copy("a.mp3", &files));
        assert!(!is_copy("b (2).mp3", &files), "no b.mp3 beside it: it is the only one");
        assert!(!is_copy("c (x).mp3", &files));
    }

    #[test]
    fn the_library_lists_sound_files_by_kind() {
        let d = std::env::temp_dir().join(format!("nova-sound-lib-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for f in ["zz-boom.mp3", "a-swoosh.WAV", "a-swoosh (1).WAV", "notes.txt", "bell.ogg"] {
            std::fs::write(d.join(f), b"not really a sound").unwrap();
        }
        let names: Vec<(String, &str)> = scan(&d).into_iter().map(|e| (e.file, e.kind)).collect();
        assert_eq!(names, [("a-swoosh.WAV".into(), "Вжух"), ("zz-boom.mp3".into(), "Удар"), ("bell.ogg".into(), "Уведомление")]);
        assert!(scan(&d.join("none")).is_empty(), "no folder, no sounds");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_broken_file_does_not_hide_the_rest_of_the_library() {
        let d = std::env::temp_dir().join(format!("nova-sound-broken-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        wav_for_tests(&d.join("good-click.wav"), 0.2);
        wav_at_for_tests(&d.join("broken-whoosh.wav"), 0.2, 0);
        let files = std::panic::catch_unwind(|| scan(&d).into_iter().map(|e| (e.file, e.secs.is_some())).collect::<Vec<_>>());
        std::fs::remove_dir_all(&d).unwrap();
        let files = files.expect("the scan of a folder with a broken file ends");
        assert!(files.contains(&("good-click.wav".into(), true)), "{files:?}");
        assert!(files.contains(&("broken-whoosh.wav".into(), false)), "listed, with no length: {files:?}");
    }

    #[test]
    fn a_clip_keeps_to_its_bounds() {
        let p = PathBuf::from("/x.mp3");
        assert_eq!(Clip::new(p.clone(), 0.9, true).len(), 0.9);
        assert_eq!(Clip::new(p.clone(), 30.0, true).len(), MAX_LEN);
        assert_eq!(Clip::new(p, 0.0, false).len(), MIN_LEN);
    }

    #[test]
    fn the_library_is_in_the_users_data() {
        assert!(dir().ends_with("nova/sounds"));
    }
}
