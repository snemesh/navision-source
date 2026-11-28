// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Prints of Файлы' `Prim`s (`nova_app::prints`) in the states it is
//! seen in, compared with `prints.txt` beside `Cargo.toml`: a move of
//! shared code (the scroller, T18; the views' plate, T19) must leave every
//! list as it was, bit for bit. `NOVA_PRINTS_WRITE=1 cargo test -p
//! nova-files-app prints` rewrites the etalon after a change meant to show.
//!
//! The window is the one the app makes, over a home folder of the test's
//! own whose files all bear one fixed date, and is driven as a person
//! would, through [`App`] and the controls screen readers see, on the
//! frames of [`Frames`]. What its threads read comes back through the
//! waker; a frame is taken once that is quiet. The window is short enough
//! that the sidebar has no room for the disk at its foot. A view chosen
//! with less motion ([`Frames::motion`]) is caught while its plate
//! dissolves.
//!
//! A print must be the same on every machine and under any load, and two
//! things the window shows are not: the free space of the home's disk at
//! the end of the status line (what the machine and its builds leave in
//! `/tmp`), and the home's path, of which a row's ids are made (so
//! `TMPDIR` changed the scenes with a file selected). The home is at a
//! fixed path, and [`steady`] takes the free space out of each scene
//! before it is printed, having checked that it is there.

use crate::window::FilesWindow;
use nova_app::access::Role;
use nova_app::prints::{alone, Frames};
use nova_app::{Mode, Prim, Strip};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

#[test]
fn prints_match_the_etalon() {
    nova_app::prints::check_alone("prints::prints_match_the_etalon", env!("CARGO_MANIFEST_DIR"), scenes);
}

/// Each scene prints the same run to run and shows what the others do
/// not; none shows the sidebar's disk, and each one's status line, its
/// free space taken out ([`steady`]), tells what the scene is about.
#[test]
fn prints_are_steady_and_distinct() {
    alone("prints::prints_are_steady_and_distinct", steady_and_distinct);
}

fn steady_and_distinct() {
    let a = scenes();
    nova_app::prints::assert_steady(&a, &scenes());
    let selected = "Выбрано 1 из 49 · 17 Б";
    let status = [
        ("покой", "49 объектов · 82,0 КБ"),
        ("покой, тёмная", "49 объектов · 82,0 КБ"),
        ("выбран файл", selected),
        ("сегмент в пути", selected),
        ("выбранный сегмент", selected),
        ("после прокрутки", selected),
        ("нажата кнопка", selected),
        ("в папке", "1 объект · 21 Б"),
        ("меньше движения: сегмент в пути", "1 объект · 21 Б"),
    ];
    let names: Vec<&str> = a.iter().map(|(n, _)| *n).collect();
    assert_eq!(names, status.map(|(n, _)| n), "a status line for each scene");
    for ((n, x), (_, lead)) in a.iter().zip(status) {
        assert!(!x.iter().any(|p| matches!(p, Prim::Text { text, .. } if text.ends_with(" свободно"))), "«{n}» shows the disk's free space");
        assert!(x.iter().any(|p| matches!(p, Prim::Text { text, .. } if text == lead)), "«{n}»: no status line «{lead}»");
    }
}

/// What ends the status line: « · 31,8 ГБ доступно».
const FREE: &str = " доступно";

/// `prims` without the free space at the end of the status line: the one
/// text that ends with [`FREE`] (else the scene panics) keeps its words
/// before « · N <unit> доступно», its style and its height, and loses its
/// x, which is the row's right edge less the width of the whole line (so
/// it moves with the number's length).
fn steady(name: &str, prims: Vec<Prim>) -> Vec<Prim> {
    let free = |p: &Prim| matches!(p, Prim::Text { text, .. } if text.ends_with(FREE));
    let n = prims.iter().filter(|p| free(p)).count();
    assert_eq!(n, 1, "«{name}»: {n} texts end with «{FREE}», one status line expected");
    prims
        .into_iter()
        .map(|p| match p {
            Prim::Text { pos, text, style } if text.ends_with(FREE) => {
                let parts = text.strip_suffix(FREE).and_then(|t| t.rsplit_once(" · "));
                let (lead, space) = parts.unwrap_or_else(|| panic!("«{name}»: «{text}»"));
                let (number, unit) = space.split_once(' ').unwrap_or_else(|| panic!("«{name}»: free space «{space}»"));
                let digits = !number.is_empty() && number.chars().all(|c| c.is_ascii_digit() || c == ',');
                assert!(digits && unit.chars().count() <= 2 && unit.ends_with('Б'), "«{name}»: free space «{space}»");
                Prim::Text { pos: (0.0, pos.1), text: lead.to_owned(), style }
            }
            p => p,
        })
        .collect()
}

/// The home folder's name is drawn: one folder, one window at a time,
/// in one process ([`alone`] runs its children one at a time too).
static ONE: Mutex<()> = Mutex::new(());

/// 12 March 2024, 09:00 UTC: every file's date.
fn date() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_710_234_000)
}

fn dated(path: &Path) {
    std::fs::File::open(path).unwrap().set_modified(date()).unwrap();
}

/// The user's settings and state (`~/.config/user-dirs.dirs`, the trash,
/// caches) are read from the XDG folders, not from the home the window is
/// given: folders of the test's own stand for them, the standard ones
/// named in Russian under `home`, and an empty mount table for the disks.
/// Set in the process [`alone`] starts.
fn own_settings(root: &Path, home: &Path) {
    // This isolated process is the user under test: keep view preferences in
    // its XDG state directory, outside the folder being drawn and watched.
    std::env::set_var("HOME", home);
    for (var, dir) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_STATE_HOME", "state"), ("XDG_CACHE_HOME", "cache")] {
        let dir = root.join(dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var(var, &dir);
    }
    // The machine's disks are in the sidebar's «Места»: none here.
    let table = root.join("mountinfo");
    std::fs::write(&table, "").unwrap();
    std::env::set_var("NOVA_FILES_MOUNTINFO", &table);
    let h = home.display();
    let named = [("DESKTOP", "Рабочий стол"), ("DOCUMENTS", "Документы"), ("DOWNLOAD", "Загрузки")];
    let more = [("MUSIC", "Музыка"), ("PICTURES", "Изображения"), ("VIDEOS", "Видео")];
    let dirs: String = named
        .iter()
        .chain(&more)
        .map(|(key, name)| format!("XDG_{key}_DIR=\"{h}/{name}\"\n"))
        .collect();
    std::fs::write(root.join("config/user-dirs.dirs"), dirs).unwrap();
}

/// A home «nova»: projects, the standard folders, notes, a picture and
/// forty more files than the window shows.
///
/// At `/tmp/nova-files-prints` whatever `TMPDIR` is: the ids of a row are
/// made of its path, so the path is part of the print. `/tmp` is on every
/// Linux; two runs of this test at once on one machine would share it.
fn home() -> PathBuf {
    let root = PathBuf::from("/tmp/nova-files-prints");
    let home = root.join("nova");
    let _ = std::fs::remove_dir_all(&root);
    for d in ["projects/сайт", "Документы", "Загрузки", "Изображения", "Музыка", "Видео", "Рабочий стол"] {
        std::fs::create_dir_all(home.join(d)).unwrap();
    }
    own_settings(&root, &home);
    std::fs::write(home.join("projects/сайт/index.html"), "<h1>Привет</h1>").unwrap();
    std::fs::write(home.join("заметки.md"), "# Заметки\n").unwrap();
    std::fs::write(home.join("photo.png"), "png").unwrap();
    for i in 0..40 {
        std::fs::write(home.join(format!("отчёт-{i:02}.txt")), "x".repeat(100 * (i + 1))).unwrap();
    }
    for f in ["projects/сайт/index.html", "заметки.md", "photo.png"] {
        dated(&home.join(f));
    }
    for i in 0..40 {
        dated(&home.join(format!("отчёт-{i:02}.txt")));
    }
    for d in ["projects/сайт", "projects", "Документы", "Загрузки", "Изображения", "Музыка", "Видео", "Рабочий стол", ""] {
        dated(&home.join(d));
    }
    home
}

fn scenes() -> Vec<(&'static str, Vec<Prim>)> {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let home = home();
    let mut f = Frames::new((1018.0, 460.0), Some(Strip { height: crate::ui::STRIP as f32, controls: 84.0 }));
    let mut w = FilesWindow::new(&home, f.waker());
    let mut out = Vec::new();

    out.push(("покой", f.quiet(&mut w)));
    f.mode = Mode::Dark;
    out.push(("покой, тёмная", f.quiet(&mut w)));
    f.mode = Mode::Light;
    f.quiet(&mut w);

    let notes = f.node(&mut w, |n| n.role == Role::ListItem && n.label == "заметки.md").centre();
    f.click(&mut w, notes);
    out.push(("выбран файл", f.quiet(&mut w)));

    // «Список» of the views: the plate slides there, then rests.
    let list = f.node(&mut w, |n| n.role == Role::Tab && n.label == "Список").centre();
    f.click(&mut w, list);
    f.frame(&mut w, 16);
    out.push(("сегмент в пути", f.frame(&mut w, 90)));
    out.push(("выбранный сегмент", f.quiet(&mut w)));

    f.wheel(&mut w, (600.0, 300.0), 0.0, 60.0);
    f.wheel(&mut w, (600.0, 300.0), 0.0, 60.0);
    out.push(("после прокрутки", f.quiet(&mut w)));

    // «Спросить Nova о папке» held down: the glass grows where the finger is.
    let ask = f.node(&mut w, |n| n.role == Role::Button && n.label == "Спросить Nova о папке").centre();
    f.hold(&mut w, ask);
    out.push(("нажата кнопка", f.frame(&mut w, 16)));
    f.let_go(&mut w, (ask.0, ask.1 + 300.0));
    f.quiet(&mut w);

    // «projects» of the sidebar: a folder of its own, «Назад» alive.
    let projects = f.node(&mut w, |n| n.role == Role::ListItem && n.label == "projects").centre();
    f.click(&mut w, projects);
    out.push(("в папке", f.quiet(&mut w)));

    // «Колонки» with less motion: the plate dissolves from «Список» into
    // its new place (in 120 ms), and does not slide.
    f.motion = false;
    let columns = f.node(&mut w, |n| n.role == Role::Tab && n.label == "Колонки").centre();
    f.click(&mut w, columns);
    f.frame(&mut w, 16);
    out.push(("меньше движения: сегмент в пути", f.frame(&mut w, 60)));
    out.into_iter().map(|(name, prims)| (name, steady(name, prims))).collect()
}


// T57, the rule of rest: drawn for a viewer that took every kind of hint
// (`nova_app::prints::Frames::remote`), Файлы hold no button pressed, no
// view's plate on its way or dissolving and no list or panel pulled past
// its edge (the Mac moves them); each glass the Mac may press is pressed
// here too, at the same place. Each in a process of its own, as the
// prints ([`alone`]).

/// The window over the test's home, drawn remotely, at rest; `body` with it.
fn remotely_shown(body: impl FnOnce(&mut FilesWindow, &mut Frames, Vec<Prim>)) {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let home = home();
    let mut f = Frames::new((1018.0, 460.0), Some(Strip { height: crate::ui::STRIP as f32, controls: 84.0 }));
    f.remote = true;
    let mut w = FilesWindow::new(&home, f.waker());
    let rest = f.quiet(&mut w);
    body(&mut w, &mut f, rest);
}

/// The tab of the view `label` clicked: its first frame, the one `ms`
/// later and the frame at rest after.
fn view_chosen(w: &mut FilesWindow, f: &mut Frames, label: &str, ms: u64) -> (Vec<Prim>, Vec<Prim>, Vec<Prim>) {
    let tab = f.node(w, |n| n.role == Role::Tab && n.label == label).centre();
    f.click(w, tab);
    let start = f.frame(w, 16);
    let mid = f.frame(w, ms);
    (start, mid, f.quiet(w))
}

#[test]
fn remote_rest_press() {
    alone("prints::remote_rest_press", || {
        remotely_shown(|w, f, _| {
            let ask = f.node(w, |n| n.role == Role::Button && n.label == "Спросить Nova о папке").centre();
            f.assert_press_rests(w, ask, "Файлы: «Спросить Nova о папке»");
        })
    });
}

#[test]
fn remote_rest_presses() {
    alone("prints::remote_rest_presses", || {
        remotely_shown(|w, f, rest| {
            let tried = f.assert_presses_local(w, &rest, "Файлы, покой");
            assert!(tried > 0, "Файлы let the Mac press their glass buttons (Hint::Press): none seen");
            let (_, _, columns) = view_chosen(w, f, "Колонки", 16);
            f.assert_presses_local(w, &columns, "Файлы, колонки");
        })
    });
}

/// «Список» chosen: the views' plate at rest over it from the first frame on.
#[test]
fn remote_rest_segment() {
    alone("prints::remote_rest_segment", || {
        remotely_shown(|w, f, _| {
            let (start, mid, rest) = view_chosen(w, f, "Список", 90);
            nova_app::prints::assert_rest("Файлы: «Список», 16 мс", &start, &rest);
            nova_app::prints::assert_rest("Файлы: «Список», 106 мс", &mid, &rest);
        })
    });
}

/// «Колонки» with less motion: no dissolve either. Its columns are read
/// on a thread meanwhile: the views' plate (the one `Hint::Segment` names)
/// is what rests.
#[test]
fn remote_rest_segment_less_motion() {
    alone("prints::remote_rest_segment_less_motion", || {
        remotely_shown(|w, f, _| {
            f.motion = false;
            let (start, mid, rest) = view_chosen(w, f, "Колонки", 60);
            let ids = nova_app::prints::segments(f.hints());
            assert!(!ids.is_empty(), "Файлы put no Hint::Segment for the views: the Mac cannot slide their plate");
            for id in &ids {
                let of = |prims: &[Prim]| nova_app::prints::glass_of(prims, id);
                nova_app::prints::assert_rest(&format!("Файлы: меньше движения, «Колонки», 16 мс, плашка {id}"), &of(&start), &of(&rest));
                nova_app::prints::assert_rest(&format!("Файлы: меньше движения, «Колонки», 76 мс, плашка {id}"), &of(&mid), &of(&rest));
            }
        })
    });
}

#[test]
fn remote_rest_stretch() {
    alone("prints::remote_rest_stretch", || {
        remotely_shown(|w, f, _| {
            f.assert_no_stretch(w, (600.0, 300.0), -90.0, "Файлы: значки у верха");
            f.assert_no_stretch(w, (100.0, 300.0), -90.0, "Файлы: боковая панель у верха");
            view_chosen(w, f, "Список", 16);
            f.assert_no_stretch(w, (600.0, 300.0), -90.0, "Файлы: список у верха");
            view_chosen(w, f, "Колонки", 16);
            f.assert_no_stretch(w, (600.0, 300.0), -90.0, "Файлы: колонки у верха");
        })
    });
}
