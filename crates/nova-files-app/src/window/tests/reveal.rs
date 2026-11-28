// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Explicit file paths through the address bar, the external opener and the picker.

use super::*;

fn write_notes(dir: &Path) {
    for name in ["notes.txt", ".notes.txt", ".other"] {
        fs::write(dir.join(name), name).unwrap();
    }
}

fn enter_address(w: &mut FilesWindow, path: &Path, cmd: Mods) {
    key(w, nova_app::Key::Char('l'), cmd);
    w.event(&mut Cx::default(), Event::Text(path.to_str().unwrap().to_owned()));
    key(w, nova_app::Key::Enter, Mods::default());
}

fn check_revealed_file(w: &mut FilesWindow, theme: &Theme, path: &Path, cmd: Mods) {
    draw(w, theme);
    assert_eq!(Some(w.app.pane().cwd.as_path()), path.parent());
    let drawn = w.hits.iter().any(|h| matches!(&h.action, FileAction::Item { path: p, .. } if p == path));
    assert!(drawn, "missing row for {}", path.display());
    assert_eq!(w.app.pane().selected_paths(), [path.to_owned()]);
    assert_eq!(w.app.pane().cursor_entry().map(|e| e.path.as_path()), Some(path));
    let cx = key(w, nova_app::Key::Char('o'), cmd);
    assert_eq!(cx.requests(), [Request::Launch(nova_launch::open_argv(path))]);
}

#[test]
fn the_address_bar_reveals_a_hidden_file_in_the_current_folder() {
    let (mut w, home, theme) = window("address-hidden");
    let dir = home.join("projects");
    write_notes(&dir);
    w.show(&dir);
    w.set_view(View::List);
    w.app.wait_idle();
    let visible = dir.join("notes.txt");
    let hidden = dir.join(".notes.txt");
    for cmd in [CTRL, Mods { logo: true, ..Mods::default() }] {
        enter_address(&mut w, &visible, cmd);
        check_revealed_file(&mut w, &theme, &visible, cmd);
        assert!(w.app.pane().position_of(&hidden).is_none());
        enter_address(&mut w, &hidden, cmd);
        check_revealed_file(&mut w, &theme, &hidden, cmd);
        assert!(w.app.pane().position(".other").is_none());
    }
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn show_in_folder_reveals_a_hidden_file_from_another_folder() {
    let (mut w, home, theme) = window("remote-hidden");
    let dir = home.join("projects");
    write_notes(&dir);
    let hidden = dir.join(".notes.txt");
    w.remote(&mut Cx::default(), vec![hidden.to_str().unwrap().to_owned()]);
    w.app.wait_idle();
    check_revealed_file(&mut w, &theme, &hidden, CTRL);
    assert!(w.app.pane().position(".other").is_none());
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn entering_a_hidden_directory_keeps_its_hidden_children_out_of_view() {
    let (mut w, home, _) = window("address-hidden-dir");
    let parent = home.join("projects");
    let dir = parent.join(".drafts");
    fs::create_dir(&dir).unwrap();
    write_notes(&dir);
    w.show(&parent);
    w.app.wait_idle();
    enter_address(&mut w, &dir, CTRL);
    w.app.wait_idle();
    assert_eq!(w.app.pane().cwd, dir);
    assert!(w.app.pane().position("notes.txt").is_some());
    assert!(w.app.pane().position(".notes.txt").is_none());
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_path_rejected_by_the_picker_does_not_show_other_hidden_items() {
    let (mut w, home, _) = window("address-hidden-picker");
    let dir = home.join("projects");
    write_notes(&dir);
    let blocked = dir.join(".image.png");
    fs::write(&blocked, b"png").unwrap();
    w.show(&dir);
    w.app.wait_idle();
    let types = vec![("Text".to_string(), vec!["*.txt".to_string()])];
    w.app.start_picking(nova_files::Picker { filters: types, ..Default::default() }, None);
    enter_address(&mut w, &blocked, CTRL);
    w.app.wait_idle();
    assert_eq!(w.app.pane().cwd, dir);
    assert!(w.app.pane().position("notes.txt").is_some());
    assert!(w.app.pane().position(".image.png").is_none());
    assert!(w.app.pane().position(".notes.txt").is_none());
    fs::remove_dir_all(home).unwrap();
}
