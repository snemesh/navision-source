// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The status line. For the folder: how many items, how big, how many
//! hidden — made again only when what it shows changed (the items, the
//! selection, a folder size that came in), not every frame, so a million
//! items are summed once. For a running job: what it does, how far it got,
//! how long it has left — «Копирую 1,2 из 4,8 ГБ · 25 % · ещё ~2 мин».
//!
//! A job's time left comes from the average speed since the work began,
//! not the speed of the moment, and shows only after a few seconds, when
//! that average means something (Nautilus' `report_copy_progress` does the
//! same). Pure: [`Snap`] is a copy of a job's progress.

use super::{
    info::{SIZES_KEPT, SIZE_REFRESH},
    FilesApp,
};
use crate::{
    entry::Entry,
    ops::{Progress, Stage, Total},
    Kind, OBJECTS,
};
use std::time::{Duration, Instant};

/// Past this many folders the status adds up files only, and says so
/// with a «+» after the size. Why: each folder's size is a walk of its
/// tree on the size pool; more folders than the size cache keeps would
/// push each other's sizes out and be walked again and again for as long
/// as the folder is shown — the disk busy for one number. What it cuts:
/// in a folder with more subfolders than that, their sizes are left out
/// of the total (the size column and a selection of fewer folders still
/// count them). A huge folder (a million items) costs one walk of its
/// items here and no folder walks at all. Finder shows no total at all.
const FOLDERS_COUNTED: usize = SIZES_KEPT;

/// What the line was made from: the pane, its items and selection, the
/// folder sizes known.
type Made = (usize, u64, u64, bool, u64);

/// The last status line, and what it was made from.
#[derive(Default)]
pub(super) struct Status {
    last: Option<(Made, Instant, (String, String, usize))>,
    /// Bumped when a folder size comes in.
    sizes: u64,
}

impl Status {
    /// A folder size came in: totals may change.
    pub fn sizes_changed(&mut self) {
        self.sizes += 1;
    }
}

impl FilesApp {
    /// Status bar: "5 объектов · 121 КБ" or "Выбрано 2 из 5 · 3 КБ", the
    /// size part bold; plus the hidden count (shown with a Ctrl H chip).
    /// Folders whose size is still being counted add nothing yet.
    pub fn status(&mut self) -> (String, String, usize) {
        let i = self.pane_index();
        let pane = &self.panes[i];
        let made = (i, pane.revision(), pane.selection_revision(), pane.is_partial(), self.status.sizes);
        if let Some((m, at, line)) = &self.status.last {
            // Sizes counted long ago are counted again now and then.
            if *m == made && at.elapsed() < SIZE_REFRESH {
                return line.clone();
            }
        }
        let n = pane.selected_count();
        // Everything selected is the same sum as nothing selected.
        let items = if n > 0 && n < pane.len() { pane.selected() } else { Box::new(pane.items()) };
        // One walk: files summed, folders kept while few enough to count.
        let mut total = 0u64;
        let mut folders: Vec<&Entry> = Vec::new();
        let mut many = false;
        for e in items {
            if e.kind != Kind::Dir {
                total += e.size;
            } else if !many {
                folders.push(e);
                many = folders.len() > FOLDERS_COUNTED;
            }
        }
        let mut missing: Vec<Entry> = Vec::new();
        if !many {
            for e in folders {
                let pending = self.size_pending.contains(&e.path);
                match self.cached_size(e) {
                    Some((s, at)) => {
                        total += s.unwrap_or(0);
                        if at.elapsed() >= SIZE_REFRESH && !pending {
                            missing.push(e.clone());
                        }
                    }
                    None if pending => {}
                    None => missing.push(e.clone()),
                }
            }
        }
        let mut lead = if n > 0 { format!("Выбрано {n} из {}", pane.len()) } else { nova_words::count(pane.len(), OBJECTS) };
        if pane.is_partial() {
            // More are still being read.
            lead.push('…');
        }
        let mut size = nova_words::size(total);
        if many {
            // Files only: the folders' sizes are not in it.
            size.push('+');
        }
        let line = (lead, size, pane.hidden_count());
        for e in &missing {
            self.request_size(e);
        }
        self.status.last = Some((made, Instant::now(), line.clone()));
        line
    }
}


/// What a job's progress is counted in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Measure {
    /// Bytes of contents: copies, moves, archives.
    Bytes,
    /// Entries inside the items: deleting.
    Entries,
    /// The items it was given: trash, restoring, the rest.
    Items,
}

/// The time left shows from this much work on: before, the average speed
/// is mostly the start (opening files, the disk spinning up).
const RELIABLE_AFTER: Duration = Duration::from_secs(3);

/// A job's progress at one moment, and what it does.
#[derive(Clone, Copy, Debug)]
pub(super) struct Snap {
    /// «Копирую», «Удаляю»…
    pub verb: &'static str,
    pub measure: Measure,
    pub stage: Stage,
    pub total: Total,
    pub counted: bool,
    pub bytes: u64,
    pub entries: u64,
    /// Top-level items done, out of `top`.
    pub items: u64,
    pub top: usize,
    pub elapsed: Option<Duration>,
}

impl Snap {
    pub fn of(verb: &'static str, measure: Measure, top: usize, p: &Progress) -> Self {
        Self { verb, measure, stage: p.stage(), total: p.total(), counted: p.counted(), bytes: p.bytes(), entries: p.entries(), items: p.items(), top, elapsed: p.elapsed() }
    }

    /// How much is done, 0 to 1; None when that is not known.
    pub fn fraction(&self) -> Option<f64> {
        if self.stage != Stage::Running {
            return None;
        }
        let share = |done: u64, all: u64| (done as f64 / all as f64).min(1.0);
        match self.measured() {
            Some((done, all)) => Some(share(done, all)),
            None if self.top > 1 => Some(share(self.items, self.top as u64)),
            None => None,
        }
    }

    /// Done and all in the job's own measure, once counted.
    fn measured(&self) -> Option<(u64, u64)> {
        match self.measure {
            Measure::Bytes if self.counted && self.total.bytes > 0 => Some((self.bytes, self.total.bytes)),
            // Until the entries are reported, the items say more.
            Measure::Entries if self.counted && self.total.items > 0 && self.entries > 0 => Some((self.entries, self.total.items)),
            _ => None,
        }
    }

    /// The status bar's line, without the cancel hint.
    pub fn text(&self) -> String {
        let verb = self.verb;
        match self.stage {
            Stage::Queued if self.top > 0 => format!("В очереди: {} {}", lower(verb), nova_words::count(self.top, OBJECTS)),
            Stage::Queued => format!("В очереди: {}", lower(verb)),
            Stage::Counting if self.total.items == 0 => format!("{verb} · считаю…"),
            Stage::Counting => format!("{verb} · считаю… {}, {}", nova_words::count(self.total.items as usize, OBJECTS), nova_words::size(self.total.bytes)),
            Stage::Running => self.running(),
        }
    }

    fn running(&self) -> String {
        let mut s = self.verb.to_owned();
        match self.measured() {
            Some((done, all)) => {
                s += &match self.measure {
                    Measure::Bytes => format!(" {}", of_size(done, all)),
                    _ => format!(" {done} из {all}"),
                };
                let f = (done as f64 / all as f64).min(1.0);
                s += &format!(" · {}", percent(f));
                if let Some(left) = self.elapsed.and_then(|e| eta(f, e)) {
                    s += &format!(" · {}", eta_text(left));
                }
            }
            None => {
                if self.top > 1 {
                    s += &format!(" {} из {}", (self.items as usize + 1).min(self.top), self.top);
                }
                if self.bytes > 0 {
                    s += &format!(" · {}", nova_words::size(self.bytes));
                }
            }
        }
        s
    }
}

/// «Копирую» → «копирую».
fn lower(verb: &str) -> String {
    let mut chars = verb.chars();
    chars.next().map(|c| c.to_lowercase().chain(chars).collect()).unwrap_or_default()
}

/// «1,2 из 4,8 ГБ»; the unit twice when the two differ: «900 МБ из 4,8 ГБ».
pub(super) fn of_size(done: u64, all: u64) -> String {
    let (a, b) = (nova_words::size(done), nova_words::size(all));
    match (a.rsplit_once(' '), b.rsplit_once(' ')) {
        (Some((n, u)), Some((_, v))) if u == v => format!("{n} из {b}"),
        _ => format!("{a} из {b}"),
    }
}

/// «25 %», rounded down so it says 100 % only when all is done.
pub(super) fn percent(f: f64) -> String {
    format!("{} %", (f.clamp(0.0, 1.0) * 100.0).floor() as u32)
}

/// Time left for a job `f` done after `elapsed`, at its average speed so
/// far; None in its first seconds ([`RELIABLE_AFTER`]), before anything is
/// done, and once all is.
pub(super) fn eta(f: f64, elapsed: Duration) -> Option<Duration> {
    if elapsed < RELIABLE_AFTER || f <= 0.0 || f >= 1.0 || !f.is_finite() {
        return None;
    }
    Some(elapsed.mul_f64((1.0 - f) / f))
}

/// «ещё ~40 с», «ещё ~2 мин», «ещё ~1 ч 5 мин»: rounded to what reads
/// well, never down to nothing.
pub(super) fn eta_text(left: Duration) -> String {
    let s = left.as_secs_f64().ceil() as u64;
    // Steps of five seconds: a counter that ticks every second reads as noise.
    // The unit is chosen after rounding: 58 s is «~1 мин», not «~60 с».
    let five = s.div_ceil(5).max(1) * 5;
    let m = (s + 30) / 60;
    if five < 60 {
        format!("ещё ~{five} с")
    } else if m < 60 {
        format!("ещё ~{m} мин")
    } else {
        match m % 60 {
            0 => format!("ещё ~{} ч", m / 60),
            r => format!("ещё ~{} ч {r} мин", m / 60),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{home, opened};
    use std::fs;

    const GB: u64 = 1 << 30;

    fn copy(bytes: u64, total: u64, secs: u64) -> Snap {
        Snap {
            verb: "Копирую",
            measure: Measure::Bytes,
            stage: Stage::Running,
            total: Total { bytes: total, items: 10 },
            counted: true,
            bytes,
            entries: 0,
            items: 0,
            top: 3,
            elapsed: Some(Duration::from_secs(secs)),
        }
    }

    #[test]
    fn a_counted_copy_says_how_much_and_how_long() {
        let part = GB * 12 / 10;
        let s = copy(part, part * 4, 30);
        assert_eq!(s.text(), "Копирую 1,29 из 5,15 ГБ · 25 % · ещё ~2 мин");
        assert_eq!(s.fraction(), Some(0.25));
        assert_eq!(copy(part, part * 4, 1).text(), "Копирую 1,29 из 5,15 ГБ · 25 %", "no time in the first seconds");
        assert_eq!(copy(900 << 20, part * 4, 1).text(), "Копирую 944 МБ из 5,15 ГБ · 18 %");
    }

    #[test]
    fn queued_and_counting_say_so() {
        let mut s = copy(0, 0, 0);
        s.stage = Stage::Queued;
        assert_eq!(s.text(), "В очереди: копирую 3 объекта");
        assert_eq!(s.fraction(), None);
        s.top = 0;
        s.verb = "Очищаю корзину";
        assert_eq!(s.text(), "В очереди: очищаю корзину");
        let mut s = copy(0, 0, 0);
        s.stage = Stage::Counting;
        s.total = Total::default();
        assert_eq!(s.text(), "Копирую · считаю…");
        s.total = Total { bytes: 3 * GB, items: 1200 };
        assert_eq!(s.text(), "Копирую · считаю… 1200 объектов, 3,22 ГБ");
    }

    #[test]
    fn without_a_count_the_items_tell() {
        // A move on one disk: renames, no bytes to count.
        let mut s = copy(0, 0, 10);
        s.verb = "Перемещаю";
        s.items = 1;
        assert_eq!(s.text(), "Перемещаю 2 из 3");
        assert!((s.fraction().unwrap() - 1.0 / 3.0).abs() < 1e-9);
        s.top = 1;
        assert_eq!((s.text(), s.fraction()), ("Перемещаю".to_owned(), None));
        // Deleting before its entries are reported: by its items.
        let del = Snap { verb: "Удаляю", measure: Measure::Entries, stage: Stage::Running, total: Total { bytes: 0, items: 400 }, counted: true, bytes: 0, entries: 0, items: 1, top: 2, elapsed: None };
        assert_eq!(del.text(), "Удаляю 2 из 2");
        let del = Snap { entries: 100, ..del };
        assert_eq!(del.text(), "Удаляю 100 из 400 · 25 %");
    }

    /// Time left that rounds up to the next unit reads in that unit: never «~60 с» or «~60 мин».
    #[test]
    fn time_left_rounded_up_to_a_whole_unit_reads_in_it() {
        assert_eq!(eta_text(Duration::from_secs(56)), "ещё ~1 мин");
        assert_eq!(eta_text(Duration::from_secs(58)), "ещё ~1 мин");
        assert_eq!(eta_text(Duration::from_secs(55)), "ещё ~55 с");
        assert_eq!(eta_text(Duration::from_secs(3590)), "ещё ~1 ч");
        assert_eq!(eta_text(Duration::from_secs(3560)), "ещё ~59 мин");
    }

    #[test]
    fn time_left_comes_from_the_average_speed() {
        assert_eq!(eta(0.25, Duration::from_secs(30)), Some(Duration::from_secs(90)));
        assert_eq!(eta(0.5, Duration::from_secs(2)), None, "too early to tell");
        assert_eq!(eta(0.0, Duration::from_secs(30)), None, "nothing done yet");
        assert_eq!(eta(1.0, Duration::from_secs(30)), None, "all done");
        assert_eq!(eta_text(Duration::from_millis(300)), "ещё ~5 с");
        assert_eq!(eta_text(Duration::from_secs(37)), "ещё ~40 с");
        assert_eq!(eta_text(Duration::from_secs(90)), "ещё ~2 мин");
        assert_eq!(eta_text(Duration::from_secs(3600)), "ещё ~1 ч");
        assert_eq!(eta_text(Duration::from_secs(3900)), "ещё ~1 ч 5 мин");
        assert_eq!(percent(0.999), "99 %");
        assert_eq!(percent(1.0), "100 %");
        assert_eq!(of_size(500, 900), "500 из 900 Б");
    }

    #[test]
    fn the_line_is_made_again_only_when_what_it_shows_changes() {
        let h = home("status-cache");
        let mut app = opened(&h);
        let line = app.status();
        assert!(line.0.starts_with('2'), "{line:?}");
        let made = app.status.last.as_ref().map(|l| l.1);
        assert_eq!(app.status(), line);
        assert_eq!(app.status.last.as_ref().map(|l| l.1), made, "a frame with nothing changed reuses it");
        app.panes[0].select_only(0);
        assert!(app.status().0.starts_with("Выбрано 1 из 2"), "a new selection makes it again");
        fs::remove_dir_all(h).unwrap();
    }
}
