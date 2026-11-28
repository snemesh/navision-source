// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How the model holds up on huge folders: 100 thousand and a million
//! items, timed on the window's side (what a frame waits for).
//!
//! Ignored: run by hand, in release, to see the numbers —
//! `cargo test -p nova-files --release scale -- --ignored --nocapture`.
//! The same items each run, made in memory: the disk is timed by
//! `scripts/files-scale`.

use crate::{
    entry::Entry,
    listing::{remap, Listing, Merger},
    sort::SortBy,
    Kind, Pane,
};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

/// Names as a big folder has them: camera shots, numbered documents in
/// Russian, logs, mixed case, a few hidden files and folders.
pub(crate) fn names(n: usize) -> Vec<(String, bool)> {
    let mut out = Vec::with_capacity(n);
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    for i in 0..n {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let name = match x % 6 {
            0 => format!("IMG_{:05}-{i}.JPG", x % 100_000),
            1 => format!("Документ {} ({i}).docx", x % 50_000),
            2 => format!("report-{}-final-{i}.pdf", x % 30_000),
            3 => format!("log.{}.{i}.txt", x % 90_000),
            4 => format!("Фото {} лето {i}.png", x % 20_000),
            _ => format!("track{:03} - Artist {i}.flac", x % 1000),
        };
        let name = if i % 97 == 0 { format!(".{name}") } else { name };
        out.push((name, i % 50 == 0));
    }
    out
}

pub(crate) fn entries(dir: &Path, n: usize) -> Vec<Entry> {
    names(n)
        .into_iter()
        .enumerate()
        .map(|(i, (name, dir_))| Entry {
            hidden: name.starts_with('.'),
            path: dir.join(&name),
            name,
            kind: if dir_ { Kind::Dir } else { Kind::File },
            size: (i as u64 * 7919) % 10_000_000,
            // Test data: spread-out dates for the sort, not a wait.
            created: None,
            modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + (i as u64 * 104_729) % 10_000_000)),
            symlink: false,
            executable: false,
            tags: Vec::new(),
        })
        .collect()
}

/// CPU time of every thread of the process (the window's and the ones
/// `par` starts): what the work costs, whatever else the machine is busy
/// with. Wall time is printed beside it.
fn cpu() -> f64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // Safety: `t` is a valid out-parameter.
    unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut t) };
    t.tv_sec as f64 * 1e3 + t.tv_nsec as f64 / 1e6
}

fn time<T>(what: &str, f: impl FnOnce() -> T) -> (T, Duration) {
    let (t, c) = (Instant::now(), cpu());
    let out = f();
    let d = t.elapsed();
    println!("  {what:<44} {:>9.2} ms wall {:>9.2} ms cpu", d.as_secs_f64() * 1e3, cpu() - c);
    (out, d)
}

fn run(n: usize) {
    let dir = PathBuf::from("/big");
    println!("{n} items:");
    let (all, _) = time("worker: listing sorted", || Listing::sorted(entries(&dir, n)));
    let heap: usize = all.items().iter().map(|k| k.heap()).sum();
    println!("  memory per item: {} B struct + {} B text", std::mem::size_of_val(&all.items()[0]), heap / n);
    let mut p = Pane::at(&dir);
    let copy = all.clone();
    time("listing in (window)", || p.apply_listing(Ok(copy), None));
    time("a frame's copy of the pane", || drop(p.clone()));
    let mut typed = String::new();
    for c in "img_12".chars() {
        typed.push(c);
        time(&format!("filter «{typed}»"), || p.set_filter(&typed));
    }
    let shown = p.len();
    time("filter cleared", || p.set_filter(""));
    println!("  ({shown} match «img_12»)");
    for by in [SortBy::Size, SortBy::Kind, SortBy::Modified, SortBy::Name] {
        time(&format!("sort by {by:?}"), || p.sort_by(by));
    }
    time("sort by Name again (natural)", || p.sort_by(SortBy::Name));
    time("select all", || p.select_all());
    time("a frame's copy, all selected", || drop(p.clone()));
    time("hidden files shown, all selected", || p.toggle_hidden());
    p.sort_by(SortBy::Size);
    let mut changed = entries(&dir, n);
    changed.push(Entry { name: "new.txt".into(), path: dir.join("new.txt"), ..changed[n - 1].clone() });
    let new = Listing::sorted(changed);
    let (map, _) = time("worker: matching the folder read again", || remap(&p.listing(), &new));
    time("folder changed: listing again, by size", || p.apply_listing(Ok(new), Some((p.listing(), map))));
    time("cursor to the end (position_of)", || p.position_of(&dir.join("new.txt")));
    // Batches as the reader sends them: FIRST, then twice as many…
    let raw = entries(&dir, n);
    let mut m = Merger::default();
    let (mut at, mut size) = (0, 2_000);
    let mut q = Pane::at(&dir);
    q.enter(None);
    let (mut worker, mut window, mut worst) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
    let mut batches = 0;
    while at < n {
        let end = (at + size).min(n);
        let t = Instant::now();
        let part = m.part(raw[at..end].to_vec());
        worker += t.elapsed();
        let t = Instant::now();
        q.apply_part(part);
        window += t.elapsed();
        worst = worst.max(t.elapsed());
        batches += 1;
        at = end;
        size = (size * 2).min(64_000);
    }
    assert_eq!(q.len(), n - q.listing().hidden(), "the batches make the whole folder");
    println!(
        "  {batches} batches: worker {:.1} ms, window {:.1} ms in all, {:.2} ms the longest",
        worker.as_secs_f64() * 1e3,
        window.as_secs_f64() * 1e3,
        worst.as_secs_f64() * 1e3
    );
}

#[test]
#[ignore = "timing on huge folders: run by hand in release"]
fn scale() {
    for n in [100_000, 1_000_000] {
        run(n);
    }
}

/// A real folder on disk (`scripts/files-scale` makes one): how soon its
/// first items show, how long the whole reading takes, and what the window
/// spends on each batch and on the folder read again.
#[test]
#[ignore = "needs a big folder: scripts/files-scale"]
fn scale_disk() {
    let Some(dir) = std::env::var_os("NOVA_FILES_SCALE_DIR").map(PathBuf::from) else {
        println!("NOVA_FILES_SCALE_DIR is not set: nothing to read");
        return;
    };
    let mut p = Pane::at(&dir);
    p.enter(None);
    let start = Instant::now();
    let (mut first, mut batches, mut window, mut worst) = (None, 0, Duration::ZERO, Duration::ZERO);
    let (mut window_cpu, mut worst_cpu) = (0.0f64, 0.0f64);
    let rest = crate::ops::list_in_batches(&dir, &|| true, &mut |part| {
        first.get_or_insert_with(|| start.elapsed());
        let (t, c) = (Instant::now(), cpu());
        p.apply_part(part);
        window += t.elapsed();
        worst = worst.max(t.elapsed());
        window_cpu += cpu() - c;
        worst_cpu = worst_cpu.max(cpu() - c);
        batches += 1;
    })
    .unwrap()
    .unwrap();
    let t = Instant::now();
    p.finish_parts(rest);
    window += t.elapsed();
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    println!("{}: {} items", dir.display(), p.listing().len());
    println!("  first items on screen after {:.1} ms", ms(first.unwrap_or_default()));
    println!("  read whole in {:.1} ms, {batches} batches", ms(start.elapsed()));
    println!("  window: {:.1} ms in all, {:.2} ms the longest batch (cpu: {window_cpu:.1} ms, {worst_cpu:.2} ms)", ms(window), ms(worst));
    let (again, _) = time("worker: the folder read again", || crate::ops::listing(&dir).unwrap());
    let (map, _) = time("worker: matched with the one on screen", || remap(&p.listing(), &again));
    time("window: the folder read again", || p.apply_listing(Ok(again), Some((p.listing(), map))));
}
