// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use crate::listing::Merger;
use std::fs;

pub(super) fn tree(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("nova-pane-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(d.join("projects/NovaOS")).unwrap();
    fs::write(d.join("a.sh"), "echo").unwrap();
    fs::write(d.join("b.md"), "# b").unwrap();
    fs::write(d.join(".bashrc"), "x").unwrap();
    d
}

pub(super) fn opened(d: &Path) -> Pane {
    let mut p = Pane::open(d);
    p.load_now();
    p
}

pub(super) fn entry(dir: &Path, name: &str) -> Entry {
    Entry { name: name.into(), path: dir.join(name), kind: crate::Kind::File, size: 0, created: None, modified: None,
        hidden: false, symlink: false, executable: false,
        tags: Vec::new() }
}

#[test]
fn a_click_finds_its_item_after_the_listing_changed() {
    let dir = Path::new("/d");
    let mut p = Pane::at(dir);
    p.apply_entries(vec![entry(dir, "b"), entry(dir, "c")]);
    assert_eq!(p.locate(1, &dir.join("c")), Some(1));
    // "a" appeared above before the click on row 1 ("c") arrived.
    p.apply_entries(vec![entry(dir, "a"), entry(dir, "b"), entry(dir, "c")]);
    assert_eq!(p.locate(1, &dir.join("c")), Some(2), "still c, not b");
    p.apply_entries(vec![entry(dir, "a")]);
    assert_eq!(p.locate(1, &dir.join("c")), None, "gone: nothing is clicked");
}

fn names(p: &Pane) -> Vec<&str> {
    p.items().map(|e| e.name.as_str()).collect()
}

/// A batch of `names` from the reader `m`.
fn batch(m: &mut Merger, dir: &Path, names: &[&str]) -> Part {
    m.part(names.iter().map(|n| entry(dir, n)).collect())
}

/// A pane that has just entered `/big` and waits for its listing.
fn entering() -> (PathBuf, Pane) {
    let dir = PathBuf::from("/big");
    let mut p = Pane::at(&dir);
    p.enter(None);
    (dir, p)
}

#[test]
fn batches_show_the_folder_as_it_is_read_and_the_last_completes_it() {
    let (dir, mut p) = entering();
    assert!(p.wants_batches());
    let mut m = Merger::default();
    p.apply_part(batch(&mut m, &dir, &["b", "d"]));
    assert_eq!(names(&p), ["b", "d"]);
    assert!(p.is_partial() && p.loading.is_some(), "still being read");
    p.select_only(1);
    p.apply_part(batch(&mut m, &dir, &["c", "a"]));
    assert_eq!(names(&p), ["a", "b", "c", "d"]);
    assert_eq!(p.selected_paths(), [dir.join("d")], "the selection stays on d as rows move");
    assert_eq!(p.cursor_entry().unwrap().name, "d");
    p.finish_parts(batch(&mut m, &dir, &["e"]));
    assert!(!p.is_partial() && p.loading.is_none(), "complete");
    assert_eq!(names(&p), ["a", "b", "c", "d", "e"]);
    assert_eq!(p.selected_paths(), [dir.join("d")]);
    assert!(!p.wants_batches(), "read again, it stays whole on screen until the new listing is");
    p.reload();
    p.apply_part(batch(&mut Merger::default(), &dir, &["a"]));
    assert_eq!(p.len(), 5, "a batch never replaces a complete listing");
    p.apply_entries(["a", "c", "d", "e", "f"].iter().map(|n| entry(&dir, n)).collect());
    assert_eq!(p.selected_paths(), [dir.join("d")], "read again whole, the selection stays on d");
}

#[test]
fn select_all_while_reading_covers_what_comes_later() {
    let (dir, mut p) = entering();
    let mut m = Merger::default();
    p.apply_part(batch(&mut m, &dir, &["b"]));
    p.select_all();
    p.apply_part(batch(&mut m, &dir, &["a"]));
    p.finish_parts(batch(&mut m, &dir, &["c"]));
    assert_eq!(p.selected_count(), 3, "⌘A meant the whole folder");
    p.apply_entries(vec![entry(&dir, "a"), entry(&dir, "b"), entry(&dir, "c"), entry(&dir, "new")]);
    assert_eq!(p.selected_count(), 3, "a complete folder read again keeps the selection as it was");
}

#[test]
fn the_first_item_on_screen_and_the_folder_we_came_from_are_found_in_batches() {
    let dir = PathBuf::from("/big");
    let mut p = Pane::at(&dir.join("sub"));
    p.go(&dir);
    let mut m = Merger::default();
    p.apply_part(batch(&mut m, &dir, &["m", "x"]));
    p.set_top(Some((1, -4.0)));
    p.apply_part(batch(&mut m, &dir, &["a", "b", "sub"]));
    assert_eq!(p.take_top_moved(), Some((4, -4.0)), "x moved from row 1 to 4: the view follows it");
    assert_eq!(p.take_top_moved(), None);
    assert_eq!(p.cursor_entry().unwrap().name, "sub", "the folder we came from is focused once it shows up");
    assert!(p.reveal);
    let rev = p.revision();
    p.apply_entries(["a", "b", "m", "sub", "x", "y"].iter().map(|n| entry(&dir, n)).collect());
    assert_ne!(p.revision(), rev, "the renderer lays the items out again");
    assert_eq!(p.cursor_entry().unwrap().name, "sub");
}

#[test]
fn a_revealed_hidden_file_follows_its_batch_and_a_fresh_listing() {
    let (dir, mut p) = entering();
    let file = Entry { hidden: true, ..entry(&dir, ".notes.txt") };
    let other = Entry { hidden: true, ..entry(&dir, ".other") };
    let visible = entry(&dir, "notes.txt");
    p.focus_on_load = Some(FocusOnLoad::RevealFile(file.path.clone()));
    let mut m = Merger::default();
    p.apply_part(m.part(vec![visible.clone(), other.clone()]));
    assert!(p.selected_paths().is_empty());
    p.apply_part(m.part(vec![file.clone()]));
    assert_eq!(p.cursor_entry(), Some(&file));
    assert!(p.reveal, "the row is scrolled into view as soon as it arrives");
    p.finish_parts(m.part(Vec::new()));

    // The same file has a different listing index after a full read.
    p.apply_entries(vec![other, file.clone(), visible]);
    assert_eq!(p.selected_paths(), std::slice::from_ref(&file.path));
    assert_eq!(p.hidden_count(), 1);
    assert!(p.position(".other").is_none());
    p.toggle_hidden();
    p.toggle_hidden();
    assert!(p.position_of(&file.path).is_none());
}

#[test]
fn another_order_keeps_the_selection_on_the_same_items() {
    let d = tree("sort");
    let mut p = opened(&d);
    let b = p.position("b.md").unwrap();
    p.select_only(b);
    p.sort_by(SortBy::Name);
    let names: Vec<&str> = p.items().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["projects", "b.md", "a.sh"], "names down, the folder first");
    assert_eq!(p.selected().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["b.md"]);
    assert_eq!(p.cursor_entry().unwrap().name, "b.md");
    assert!(p.reveal, "and is scrolled into view");
    p.go(&d.join("projects"));
    p.load_now();
    assert_eq!(p.sort(), Sort::default(), "a new folder starts in its own order");
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn a_shorter_listing_with_an_anchor_never_reads_past_the_end() {
    let dir = PathBuf::from("/shrink");
    let mut p = Pane::at(&dir);
    p.apply_entries(["a", "b", "c"].iter().map(|n| entry(&dir, n)).collect());
    p.select_only(2);
    p.apply_entries(vec![entry(&dir, "a")]);
    assert_eq!(p.len(), 1);
    assert!(p.selected_count() == 0 && p.cursor().is_none(), "what went is no longer selected");
}

#[test]
fn a_sorted_view_of_a_folder_read_again_merges_what_changed() {
    let dir = PathBuf::from("/d");
    let sized = |n: &str, size: u64| Entry { size, ..entry(&dir, n) };
    let mut p = Pane::at(&dir);
    p.apply_entries(vec![sized("a", 5), sized("b", 1), sized("c", 9)]);
    p.sort_by(SortBy::Size);
    p.select_only(1);
    assert_eq!(names(&p), ["c", "a", "b"]);
    p.apply_entries(vec![sized("a", 5), sized("b", 20), sized("c", 9), sized("d", 6)]);
    assert_eq!(names(&p), ["b", "c", "d", "a"], "b grew, d is new");
    assert_eq!(p.selected_paths(), [dir.join("a")]);
    let mut q = Pane::at(&dir);
    q.sort_by(SortBy::Size);
    q.apply_entries(vec![sized("a", 5), sized("b", 20), sized("c", 9), sized("d", 6)]);
    assert_eq!(names(&q), names(&p), "as sorted from scratch");
}


#[test]
fn a_remap_made_from_another_listing_is_not_used() {
    let dir = PathBuf::from("/d");
    let mut p = Pane::at(&dir);
    p.apply_entries(vec![entry(&dir, "a"), entry(&dir, "b")]);
    p.select_only(1);
    // Made against a listing of the same length, not the one on screen.
    let other = Arc::new(Listing::sorted(vec![entry(&dir, "x"), entry(&dir, "y")]));
    let new = Listing::sorted(vec![entry(&dir, "0"), entry(&dir, "a"), entry(&dir, "b")]);
    let wrong = crate::listing::remap(&other, &new);
    p.apply_listing(Ok(new), Some((other, wrong)));
    assert_eq!(p.selected_paths(), [dir.join("b")], "matched again here, the selection stays on b");
}
