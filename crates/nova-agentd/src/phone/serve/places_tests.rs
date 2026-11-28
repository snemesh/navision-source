// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use nova_agent::wire::{Entry, Item};
use std::path::PathBuf;

/// A home with a project in it, the journals beside it, and the session 7 whose agent said `words` (seq, text).
struct Stand { root: PathBuf, home: PathBuf, project: PathBuf, journals: PathBuf, store: MediaStore }
impl Stand {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("nova-phone-places-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (home, journals) = (root.join("home"), root.join("journals"));
        let project = home.join("projects/out-live");
        for d in [project.join("s678/frames"), project.join("s678/.git"), home.join(".ssh"), journals.clone()] { std::fs::create_dir_all(d).unwrap(); }
        let store = MediaStore::open(root.join("media"), true).unwrap();
        Self { root, home, project, journals, store }
    }
    fn file(&self, at: &Path, bytes: &[u8]) -> PathBuf { std::fs::write(at, bytes).unwrap(); at.to_path_buf() }
    fn said(&self, words: &[(u64, &str)]) {
        let line = |(seq, text): &(u64, &str)| {
            let event = serde_json::json!({"type": "text", "data": {"id": "m", "delta": text}});
            let item: Item = serde_json::from_value(serde_json::json!({"type": "agent", "event": event})).unwrap();
            serde_json::to_string(&Entry { seq: *seq, at: 0, item }).unwrap()
        };
        let journal: Vec<String> = words.iter().map(line).collect();
        std::fs::write(self.journals.join("7.jsonl"), journal.join("\n")).unwrap();
    }
    fn reach(&self) -> Reach { Reach::new(&self.project.to_string_lossy(), &[], &self.home).unwrap() }
    fn places(&self) -> Vec<(u64, String, PlaceKind)> {
        places(&self.journals, 7, Some(&self.reach())).unwrap().into_iter().map(|p| (p.entry, p.text, p.kind)).collect()
    }
    fn listing(&self, entry: u64, text: &str, below: &[&str]) -> Result<Vec<(String, bool, u64)>, MediaError> {
        let below: Vec<String> = below.iter().map(|s| s.to_string()).collect();
        listing(&self.journals, 7, Some(&self.reach()), (entry, text), &below).map(|i| i.into_iter().map(|i| (i.name, i.folder, i.size)).collect())
    }
    fn open(&self, entry: u64, text: &str, below: &[&str]) -> Result<FileRef, MediaError> {
        let below: Vec<String> = below.iter().map(|s| s.to_string()).collect();
        open_below(Copy { store: &self.store, scope: [7; 32], blob: [9; 32] }, &self.journals, 7, Some(&self.reach()), (entry, text), &below)
    }
}
impl Drop for Stand { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.root); } }

#[test]
fn files_folders_and_sites_of_the_computer_are_the_places_of_the_agents_words() {
    let s = Stand::new("kinds");
    s.file(&s.project.join("report.md"), b"# r");
    let folder = s.project.join("s678");
    s.said(&[(3, "Отчёт: `report.md`, внешний сайт https://nova.dev"),
        (4, &format!("Кадры в {}, фронт: http://demo-fleet.localhost:58100, второй `http://localhost:5173/login`", folder.display()))]);
    assert_eq!(s.places(), [(4, folder.display().to_string(), PlaceKind::Folder), (4, "http://demo-fleet.localhost:58100".into(), PlaceKind::Site),
        (4, "http://localhost:5173/login".into(), PlaceKind::Site), (3, "report.md".into(), PlaceKind::File)],
        "newest entry first; a site elsewhere is no place of the computer");
}

#[test]
fn a_folder_shows_what_the_policy_shows_folders_first_and_opens_files_only_inside_it() {
    let s = Stand::new("folder");
    let folder = s.project.join("s678");
    s.file(&folder.join("b.png"), b"png");
    s.file(&folder.join("A.md"), b"md");
    s.file(&folder.join("empty.txt"), b"");
    s.file(&folder.join("api_token.txt"), b"secret");
    s.file(&folder.join(".env"), b"X=1");
    s.file(&folder.join("frames/1.png"), b"one");
    let outside = s.file(&s.home.join("outside.md"), b"out");
    std::os::unix::fs::symlink(&outside, folder.join("link.md")).unwrap();
    std::os::unix::fs::symlink(s.home.join(".ssh"), folder.join("keys")).unwrap();
    let span = folder.display().to_string();
    s.said(&[(8, &format!("Готово: {span}"))]);
    assert_eq!(s.listing(8, &span, &[]).unwrap(), [("frames".to_string(), true, 0), ("A.md".into(), false, 2), ("b.png".into(), false, 3)],
        "hidden, secret, empty and leading-out entries are left out");
    assert_eq!(s.listing(8, &span, &["frames"]).unwrap(), [("1.png".to_string(), false, 3)]);
    for refused in [&["..", "outside.md"][..], &[".git"], &["keys"], &["nope"]] {
        assert_eq!(s.listing(8, &span, refused), Err(MediaError::NotFound), "{refused:?}");
    }
    assert_eq!(s.open(8, &span, &["frames", "1.png"]).unwrap().manifest.size, 3);
    for refused in [&["link.md"][..], &["api_token.txt"], &["..", "outside.md"], &[".env"], &[], &["frames"]] {
        assert_eq!(s.open(8, &span, refused), Err(MediaError::NotFound), "{refused:?}");
    }
    assert_eq!(s.listing(9, &span, &[]), Err(MediaError::NotFound), "another entry does not name it");
}
