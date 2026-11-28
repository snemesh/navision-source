// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The sound library in the compositor (Settings → Звуки → Библиотека):
//! what of the user's sound files was heard and starred and how long each
//! plays ([`LibraryPrefs`], kept in `settings.json`), the files found in
//! the folder, and what the tab shows of them ([`Library`]). The files are
//! read and decoded by `nova-sound`, off this thread.

use nova_settings::{CutModel, LibraryMenu, LibraryModel, LibraryRow};
use nova_sound::library::{self, Clip, Entry, DEFAULT_LEN};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The lengths a file can play for, in seconds.
pub(crate) const LENS: [f32; 5] = [0.3, 0.5, DEFAULT_LEN, 1.5, library::MAX_LEN];
/// The library tab's filters, in the order of [`LibraryModel::filter`].
const FILTERS: usize = 3;

/// The library, as `settings.json` keeps it: by file name.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryPrefs {
    /// The files the user has listened to.
    pub heard: BTreeSet<String>,
    /// The ones they starred.
    pub stars: BTreeSet<String>,
    /// A file's own length and fade, where the user changed them.
    pub cuts: BTreeMap<String, Cut>,
}

/// How much of a file an event plays.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cut {
    /// Seconds from its start.
    pub len: f32,
    /// Fading out over its end, rather than stopping where it is cut.
    pub fade: bool,
}

impl Default for Cut {
    fn default() -> Self {
        Cut { len: DEFAULT_LEN, fade: true }
    }
}

impl LibraryPrefs {
    pub fn cut(&self, file: &str) -> Cut {
        self.cuts.get(file).copied().unwrap_or_default()
    }

    /// What an event plays of `file`.
    pub fn clip(&self, file: &str) -> Clip {
        let cut = self.cut(file);
        Clip::new(library::dir().join(file), cut.len, cut.fade)
    }

    /// `file` plays `cut` from now on; the usual one is no entry.
    pub fn set_cut(&mut self, file: &str, cut: Cut) {
        if cut == Cut::default() {
            self.cuts.remove(file);
        } else {
            self.cuts.insert(file.into(), cut);
        }
    }

    /// Star `file`, or take its star away.
    pub fn toggle_star(&mut self, file: &str) {
        if !self.stars.remove(file) {
            self.stars.insert(file.into());
        }
    }
}

/// The library as the tab shows it: the files found, the filters, the row
/// chosen and the event «Назначить» gives to.
#[derive(Debug, Default)]
pub struct Library {
    /// The files found in the folder the last time it was looked through.
    found: Vec<Entry>,
    /// Being looked through now; asked for again meanwhile: one more after.
    scanning: bool,
    again: bool,
    /// 0 «События», 1 «Библиотека».
    pub(crate) tab: usize,
    filter: usize,
    /// 0 every kind, else the kind at that place of [`Library::kinds`] less one.
    kind: usize,
    /// The chosen row, by file.
    cur: Option<String>,
    /// 0 none, else the event at that place of [`nova_sound::Sound::ALL`] less one.
    pub(crate) event: usize,
    pub(crate) menu: Option<LibraryMenu>,
}

/// What a view of the library needs to know of the rest of the sounds.
pub(crate) struct Around<'a> {
    pub prefs: &'a LibraryPrefs,
    /// The names of the events that play a file.
    pub users: &'a dyn Fn(&str) -> Vec<&'static str>,
    /// The event names for its menu, «Просто слушаю» first.
    pub events: Vec<String>,
    /// What the chosen event plays now, as read.
    pub now: String,
}

impl Library {
    /// Whether the folder should be looked through: the tab came up. A
    /// scan running now is followed by one more, for what came meanwhile.
    pub(crate) fn want_scan(&mut self) -> bool {
        if self.scanning {
            self.again = true;
            return false;
        }
        self.scanning = true;
        true
    }

    /// The folder was looked through; whether to look again at once.
    pub(crate) fn scanned(&mut self, entries: Vec<Entry>) -> bool {
        (self.found, self.scanning) = (entries, false);
        if self.cur.as_deref().is_some_and(|f| !self.entries().iter().any(|e| e.file == f)) {
            self.cur = None;
        }
        std::mem::take(&mut self.again)
    }

    pub(crate) fn entries(&self) -> &[Entry] {
        &self.found
    }

    /// Each kind the files have, with how many, in the library's order.
    fn kinds(&self) -> Vec<(&'static str, usize)> {
        let mut kinds: Vec<(&'static str, usize)> = Vec::new();
        for e in self.entries() {
            match kinds.iter_mut().find(|k| k.0 == e.kind) {
                Some(k) => k.1 += 1,
                None => kinds.push((e.kind, 1)),
            }
        }
        kinds
    }

    /// The files the filters let through: the chosen one too while it is
    /// chosen, so a sound just heard stays under «Не прослушаны» (and one
    /// just unstarred under «Избранные») until the user moves on.
    pub(crate) fn shown(&self, prefs: &LibraryPrefs) -> Vec<&Entry> {
        let kind = self.kind.checked_sub(1).and_then(|k| self.kinds().get(k).map(|k| k.0));
        self.entries()
            .iter()
            .filter(|e| kind.is_none_or(|k| e.kind == k))
            .filter(|e| self.cur.as_deref() == Some(e.file.as_str()) || match self.filter {
                1 => !prefs.heard.contains(&e.file),
                2 => prefs.stars.contains(&e.file),
                _ => true,
            })
            .collect()
    }

    /// The file of the shown row `i`.
    pub(crate) fn file_at(&self, prefs: &LibraryPrefs, i: usize) -> Option<String> {
        self.shown(prefs).get(i).map(|e| e.file.clone())
    }

    /// The chosen file.
    pub(crate) fn cur(&self) -> Option<&str> {
        self.cur.as_deref()
    }

    pub(crate) fn choose(&mut self, file: Option<String>) {
        self.cur = file;
    }

    /// The chosen row's place among the shown ones.
    fn cur_at(&self, prefs: &LibraryPrefs) -> Option<usize> {
        let cur = self.cur.as_deref()?;
        self.shown(prefs).iter().position(|e| e.file == cur)
    }

    /// The row `by` places from the chosen one (the first or last if none
    /// is), among the shown ones.
    pub(crate) fn step(&self, prefs: &LibraryPrefs, by: isize) -> Option<String> {
        let shown = self.shown(prefs);
        let last = shown.len().checked_sub(1)?;
        let at = match self.cur_at(prefs) {
            Some(at) => at.saturating_add_signed(by).min(last),
            None if by < 0 => last,
            None => 0,
        };
        Some(shown[at].file.clone())
    }

    pub(crate) fn set_filter(&mut self, filter: usize) {
        self.filter = filter.min(FILTERS - 1);
    }

    pub(crate) fn set_kind(&mut self, kind: usize) {
        self.kind = kind.min(self.kinds().len());
    }

    /// The tab's model.
    pub(crate) fn model(&self, around: Around<'_>) -> LibraryModel {
        let prefs = around.prefs;
        let all = self.entries();
        let kinds = self.kinds();
        let rows = self
            .shown(prefs)
            .into_iter()
            .map(|e| {
                let users = (around.users)(&e.file);
                let mut about = e.kind.to_string();
                if !users.is_empty() {
                    about += &format!(" · ✓ {}", users.join(", "));
                }
                let given = self.event > 0 && users.contains(&around.events.get(self.event).map_or("", String::as_str));
                let (heard, star) = (prefs.heard.contains(&e.file), prefs.stars.contains(&e.file));
                LibraryRow { name: e.name.clone(), about, secs: e.secs.map(secs).unwrap_or_default(), heard, star, given }
            })
            .collect();
        let cut = self.cur.as_deref().map(|f| prefs.cut(f)).unwrap_or_default();
        let len = LENS.iter().position(|l| (l - cut.len).abs() < 0.01).unwrap_or(2);
        LibraryModel {
            dir: library::dir().display().to_string(),
            // Only the first look shows: a new one keeps the list it had.
            scanning: self.scanning && all.is_empty(),
            rows,
            total: all.len(),
            heard: all.iter().filter(|e| prefs.heard.contains(&e.file)).count(),
            stars: all.iter().filter(|e| prefs.stars.contains(&e.file)).count(),
            filter: self.filter,
            kinds: std::iter::once("Все разделы".to_string()).chain(kinds.iter().map(|(k, n)| format!("{k} · {n}"))).collect(),
            kind: self.kind.min(kinds.len()),
            events: around.events,
            event: self.event,
            now: around.now,
            menu: self.menu,
            cur: self.cur_at(prefs),
            cut: CutModel { lens: LENS.iter().map(|&l| secs(l)).collect(), len, fade: cut.fade },
        }
    }
}

/// `s` seconds as read: «900 мс», «2,5 с».
fn secs(s: f32) -> String {
    if s < 1.0 {
        format!("{} мс", (s * 1000.0).round())
    } else {
        format!("{:.1} с", s).replace('.', ",")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(file: &str, kind: &'static str) -> Entry {
        Entry { file: file.into(), name: file.trim_end_matches(".mp3").into(), kind, secs: Some(2.5) }
    }

    fn library() -> Library {
        let mut l = Library::default();
        assert!(l.want_scan());
        l.scanned(vec![entry("a.mp3", "Вжух"), entry("b.mp3", "Вжух"), entry("c.mp3", "Удар")]);
        l
    }

    fn around(prefs: &LibraryPrefs) -> Around<'_> {
        Around { prefs, users: &|f| if f == "b.mp3" { vec!["Смена рабочего стола"] } else { vec![] }, events: vec!["Просто слушаю".into(), "Смена рабочего стола".into()], now: String::new() }
    }

    #[test]
    fn the_filters_show_what_is_new_and_what_is_starred() {
        let mut l = library();
        let mut p = LibraryPrefs::default();
        p.heard.insert("a.mp3".into());
        p.toggle_star("c.mp3");
        let names = |l: &Library, p: &LibraryPrefs| l.shown(p).iter().map(|e| e.file.clone()).collect::<Vec<_>>();
        assert_eq!(names(&l, &p), ["a.mp3", "b.mp3", "c.mp3"]);
        l.set_filter(1);
        assert_eq!(names(&l, &p), ["b.mp3", "c.mp3"], "not heard yet");
        l.set_filter(2);
        assert_eq!(names(&l, &p), ["c.mp3"], "starred");
        l.set_filter(0);
        l.set_kind(2);
        assert_eq!(names(&l, &p), ["c.mp3"], "the second kind: Удар");
        let m = l.model(around(&p));
        assert_eq!((m.total, m.heard, m.stars), (3, 1, 1), "counts are of the whole library");
        assert_eq!(m.kinds, ["Все разделы", "Вжух · 2", "Удар · 1"]);
    }

    #[test]
    fn a_sound_just_heard_stays_among_the_new_ones_until_the_next() {
        let mut l = library();
        let mut p = LibraryPrefs::default();
        l.set_filter(1);
        l.choose(Some("a.mp3".into()));
        p.heard.insert("a.mp3".into());
        let names = |l: &Library, p: &LibraryPrefs| l.shown(p).iter().map(|e| e.file.clone()).collect::<Vec<_>>();
        assert_eq!(names(&l, &p), ["a.mp3", "b.mp3", "c.mp3"], "heard, and still chosen");
        let next = l.step(&p, 1).unwrap();
        assert_eq!(next, "b.mp3", "the arrow goes on to the next new one");
        l.choose(Some(next));
        assert_eq!(names(&l, &p), ["b.mp3", "c.mp3"], "the heard one has gone");
    }

    #[test]
    fn arrows_walk_the_shown_rows_and_stop_at_their_ends() {
        let mut l = library();
        let p = LibraryPrefs::default();
        assert_eq!(l.step(&p, 1).as_deref(), Some("a.mp3"), "the first, when none is chosen");
        assert_eq!(l.step(&p, -1).as_deref(), Some("c.mp3"), "up from none: the last");
        l.choose(Some("b.mp3".into()));
        assert_eq!(l.step(&p, 1).as_deref(), Some("c.mp3"));
        l.choose(Some("c.mp3".into()));
        assert_eq!(l.step(&p, 1).as_deref(), Some("c.mp3"), "no further than the last");
        assert_eq!(l.step(&p, -5).as_deref(), Some("a.mp3"));
        assert!(Library::default().step(&p, 1).is_none(), "an empty library");
    }

    #[test]
    fn a_row_says_who_plays_it_and_whether_the_chosen_event_does() {
        let mut l = library();
        let p = LibraryPrefs::default();
        l.event = 1;
        let m = l.model(around(&p));
        assert_eq!(m.rows[1].about, "Вжух · ✓ Смена рабочего стола");
        assert!(m.rows[1].given && !m.rows[0].given);
        assert_eq!(m.rows[0].secs, "2,5 с");
    }

    #[test]
    fn a_file_keeps_its_own_length_and_the_usual_one_is_no_entry() {
        let mut p = LibraryPrefs::default();
        assert_eq!(p.cut("a.mp3"), Cut::default());
        p.set_cut("a.mp3", Cut { len: 1.5, fade: false });
        assert_eq!(p.clip("a.mp3").len(), 1.5);
        assert!(!p.clip("a.mp3").fade);
        p.set_cut("a.mp3", Cut::default());
        assert!(p.cuts.is_empty());
        let json = serde_json::to_string(&LibraryPrefs { stars: ["x.mp3".to_string()].into(), ..Default::default() }).unwrap();
        assert_eq!(serde_json::from_str::<LibraryPrefs>(&json).unwrap().stars.len(), 1);
        assert_eq!(serde_json::from_str::<LibraryPrefs>("{}").unwrap(), LibraryPrefs::default());
    }

    #[test]
    fn a_scan_asked_for_while_one_runs_runs_after_it() {
        let mut l = Library::default();
        assert!(l.want_scan());
        assert!(!l.want_scan(), "one at a time");
        assert!(l.scanned(Vec::new()), "and one more after it");
        assert!(l.want_scan());
        assert!(!l.scanned(Vec::new()));
    }

    #[test]
    fn a_chosen_file_that_went_away_is_chosen_no_more() {
        let mut l = library();
        l.choose(Some("b.mp3".into()));
        l.want_scan();
        l.scanned(vec![entry("a.mp3", "Вжух")]);
        assert_eq!(l.cur(), None);
    }

    #[test]
    fn lengths_read_as_people_say_them() {
        assert_eq!(secs(0.3), "300 мс");
        assert_eq!(secs(2.54), "2,5 с");
    }
}
