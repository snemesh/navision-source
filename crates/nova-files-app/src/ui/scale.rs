// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How a frame holds up on huge folders: the first frame of each view, a
//! frame with nothing changed, scrolling, selecting everything, at a
//! hundred thousand and a million items.
//!
//! Ignored: run by hand, in release, to see the numbers —
//! `cargo test -p nova-files-app --release scale -- --ignored --nocapture`.

use super::tests::body;
use nova_files::{Entry, FilesApp, Kind, View};
use std::{path::PathBuf, time::Instant};

fn big(n: usize) -> Vec<Entry> {
    (0..n)
        .map(|i| {
            let name = match i % 4 {
                0 => format!("IMG_{i:07}.JPG"),
                1 => format!("Документ с длинным названием номер {i}.docx"),
                2 => format!("report-{i}.pdf"),
                _ => format!("track {i} - Artist.flac"),
            };
            Entry { path: PathBuf::from("/big").join(&name), name, kind: if i % 50 == 0 { Kind::Dir } else { Kind::File }, size: i as u64, created: None, modified: None, hidden: false, symlink: false, executable: false,
            tags: Vec::new() }
        })
        .collect()
}

/// CPU time of this thread: what a frame costs, whatever else the
/// machine is busy with.
fn cpu() -> f64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // Safety: `t` is a valid out-parameter.
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) };
    t.tv_sec as f64 * 1e3 + t.tv_nsec as f64 / 1e6
}

fn frame(what: &str, app: &mut FilesApp) {
    let (t, c) = (Instant::now(), cpu());
    body(app);
    println!("  {what:<40} {:>9.2} ms cpu {:>9.2} ms wall", cpu() - c, t.elapsed().as_secs_f64() * 1e3);
}

#[test]
#[ignore = "timing on huge folders: run by hand in release"]
fn scale() {
    let d = std::env::temp_dir().join(format!("nova-files-ui-scale-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    for n in [100_000, 1_000_000] {
        println!("{n} items:");
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        for v in [View::Icons, View::List, View::Columns] {
            app.set_view(v);
            app.panes[0].show_virtual(big(n));
            frame(&format!("{v:?}: first frame"), &mut app);
            frame(&format!("{v:?}: nothing changed"), &mut app);
            app.scroll[0] += 4_000.0;
            frame(&format!("{v:?}: scrolled"), &mut app);
            app.panes[0].select_all();
            frame(&format!("{v:?}: all selected"), &mut app);
            app.panes[0].clear_selection();
        }
    }
    std::fs::remove_dir_all(d).unwrap();
}
