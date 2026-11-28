// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One file pane: a folder, its visible items, selection and history.
//!
//! A pane never reads the disk: changing folder only asks for a listing
//! (`want_load`), and [`crate::FilesApp`] fetches it in the background and
//! hands it over with [`Pane::apply_listing`] — a big folder first in
//! batches as it is read ([`Pane::apply_part`]).
//!
//! The selection, the cursor and the Shift anchor are held by item index
//! in the [`Listing`] (`select`), which never changes while the listing
//! lives: the search, hidden files or another order change what is shown
//! (`shown`), never which items are chosen. A new listing of the folder
//! maps them over with [`crate::listing::remap`]. Rows on screen are
//! positions in the shown list.

mod band;
mod choose;
mod nav;
mod select;
mod shown;

use crate::{
    entry::Entry,
    listing::{Listing, Part, RemapOf, NONE},
    only::Only,
    sort::{Sort, SortBy},
};
use select::Bits;
use shown::Query;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

#[derive(Debug, Clone, Default)]
pub struct Pane {
    pub cwd: PathBuf,
    /// Everything in the folder (hidden files included). Shared, so the
    /// renderer can copy a pane every frame for free.
    all: Arc<Listing>,
    /// Indices into `all` that are shown, in order.
    shown: Arc<Vec<u32>>,
    /// Per item of `all`, its place in `shown` ([`NONE`]: not shown).
    at: Arc<Vec<u32>>,
    /// What `shown` was made for.
    query: Query,
    /// Selected items, by index in `all`; only shown ones.
    selection: Arc<Bits>,
    /// Changes whenever the selection may have.
    sel_rev: u64,
    /// What a Shift range or a band adds to: the selection as it stood
    /// when the anchor was set (by a ⌘ click) or the band began; None: nothing.
    kept: Option<Arc<Bits>>,
    /// A band is being dragged over the items.
    banding: bool,
    /// Keyboard focus and the anchor of Shift ranges, by index in `all`.
    cursor: Option<u32>,
    anchor: Option<u32>,
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
    pub show_hidden: bool,
    /// Search text: shown items must contain it (case-insensitive).
    pub filter: String,
    /// What else shown items must be (picking for another app).
    only: Only,
    /// The standard folders' labels by path («Документы» for `~/Documents`):
    /// the search finds them as the window shows them.
    labels: Vec<(PathBuf, String)>,
    /// The order of the shown items.
    sort: Sort,
    /// The pending preference read for this visit. A user choice invalidates
    /// its ticket, so a late read cannot undo the choice.
    pub(crate) sort_ticket: Option<u64>,
    pub(crate) view_ticket: Option<u64>,
    pub error: Option<String>,
    /// A special place (Недавние, Корзина, tags) instead of `cwd`.
    special: bool,
    /// A listing has been asked for and has not arrived yet: since when.
    pub loading: Option<Instant>,
    /// The listing must be (re)fetched.
    pub(crate) want_load: bool,
    /// Generation of the listing asked for; older answers are ignored.
    pub(crate) gen: u64,
    /// Item to select once the listing arrives.
    focus_on_load: Option<FocusOnLoad>,
    /// More items selected with it, the cursor staying on that one (what a
    /// copy or a move brought into the folder).
    pub(crate) also_on_load: Vec<PathBuf>,
    /// The folder being read may turn out to be a file (`FilesApp::show_typed`,
    /// [`Self::file_instead`]): its path, and whether one that is not there
    /// counts too.
    pub(crate) maybe_file: Option<(PathBuf, bool)>,
    /// The cursor moved by keyboard or landed on the folder we came from:
    /// the renderer scrolls it into view once and clears this.
    pub reveal: bool,
    /// Changed again while a listing was on its way: read it once more when
    /// that one arrives.
    refresh_after: bool,
    /// Changes whenever the shown items do, so the renderer can keep a
    /// layout until then. Unique across panes.
    rev: u64,
    /// The items are the start of a big folder still being read.
    partial: bool,
    /// Every item was selected (⌘A) while the folder was being read: the
    /// items still to come get selected too.
    all_selected: bool,
    /// The first item drawn and its offset from the top of the view, while
    /// the view is scrolled (the renderer sets it every frame).
    top: Option<(usize, f32)>,
    /// Where that item went when a batch moved it, for the renderer to keep
    /// it where it was on screen.
    top_moved: Option<(usize, f32)>,
}

/// Listings this big are freed on a thread of their own: a million names
/// and paths take tens of milliseconds to free, a frame's time, while
/// 50 thousand free in about a millisecond — less than starting a thread.
/// Not a limit: smaller listings are freed here, bigger ones there.
const FREE_APART: usize = 50_000;

/// Let go of a listing no longer shown.
fn retire(old: Arc<Listing>) {
    if old.len() < FREE_APART || Arc::strong_count(&old) > 1 {
        return;
    }
    if let Err(err) = std::thread::Builder::new().name("nova-files-free".into()).spawn(move || drop(old)) {
        tracing::debug!(%err, "freeing a listing here");
    }
}

fn next_rev() -> u64 {
    static REV: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    REV.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// What stays on the same items when the listing changes under them.
struct Held {
    top: Option<(u32, f32)>,
}

#[derive(Debug, Clone)]
enum FocusOnLoad {
    /// The folder we came from, a renamed file, or another visible item.
    Shown(PathBuf),
    /// An explicitly requested file may also need its hidden row shown.
    RevealFile(PathBuf),
}

impl Pane {
    /// A pane in `dir` that has asked for nothing yet (tests).
    #[cfg(test)]
    pub(crate) fn at(dir: &Path) -> Self {
        Pane { cwd: dir.to_owned(), ..Default::default() }
    }

    pub fn open(dir: &Path) -> Self {
        let mut p = Pane { cwd: dir.to_owned(), ..Default::default() };
        p.reload();
        p
    }

    /// Ask for a fresh listing. The current items stay on screen until it
    /// arrives; selection and focus are then kept on the same items.
    pub fn reload(&mut self) {
        self.want_load = true;
        self.loading.get_or_insert_with(Instant::now);
    }

    /// Read again because another program changed the folder. While a
    /// listing is on its way it is asked for once more only after it
    /// arrives: a folder that keeps changing and takes long to read would
    /// otherwise never be shown, each new request making the one on its
    /// way out of date.
    pub(crate) fn refresh(&mut self) {
        if self.loading.is_some() && !self.want_load {
            self.refresh_after = true;
        } else {
            self.reload();
        }
    }

    /// A listing would show nothing until read whole (a folder just
    /// entered, or one still coming in): ask for it in batches.
    pub(crate) fn wants_batches(&self) -> bool {
        self.all.is_empty() || self.partial
    }

    /// The listing on screen, for the worker to match a new one against.
    pub(crate) fn listing(&self) -> Arc<Listing> {
        self.all.clone()
    }

    /// The items are the start of a big folder still being read.
    pub fn is_partial(&self) -> bool {
        self.partial
    }

    /// A batch of a big folder. Used only while nothing better is on
    /// screen: a folder read again keeps its old full listing until the
    /// new one is complete. Selection, focus and the first item on screen
    /// stay on the same items. A first batch over the start of an older
    /// reading replaces it.
    pub(crate) fn apply_part(&mut self, part: Part) {
        if !self.wants_batches() {
            return;
        }
        self.partial = true;
        self.error = None;
        let held = self.hold();
        let first = self.all.len() as u32;
        let added = part.items.len() as u32;
        if part.base == 0 && !self.all.is_empty() {
            let mut fresh = Listing::default();
            if fresh.add(part) {
                self.replace(fresh, None, held);
            }
        } else if Arc::make_mut(&mut self.all).add(part) {
            let fresh: Vec<u32> = (first..first + added).collect();
            let kept = std::mem::take(Arc::make_mut(&mut self.shown));
            let shown = shown::merged(&self.all, &self.query, kept, &fresh);
            self.set_shown(shown, held);
        } else {
            tracing::warn!(dir = %self.cwd.display(), "a batch out of turn: reading again");
            self.reload();
            return;
        }
        self.focus_loaded();
    }

    /// Add the items at `paths` to the selection, those shown.
    fn select_also(&mut self, paths: &[PathBuf]) {
        let found: Vec<u32> = paths.iter().filter_map(|p| self.position_of(p)).map(|i| self.shown[i]).collect();
        if found.is_empty() {
            return;
        }
        let sel = self.sel();
        found.into_iter().for_each(|k| sel.insert(k));
    }

    /// Note what must stay on its item through a change of the listing.
    fn hold(&self) -> Held {
        let top = self.top.filter(|&(i, _)| i < self.shown.len()).map(|(i, off)| (self.shown[i], off));
        Held { top }
    }

    /// Show `shown`; selection, cursor and anchor drop what is not shown.
    fn set_shown(&mut self, shown: Vec<u32>, held: Held) {
        self.at = Arc::new(shown::places(self.all.len(), &shown));
        self.shown = Arc::new(shown);
        if self.selection.iter().any(|i| self.at[i as usize] == NONE) {
            let at = &self.at;
            let keep: Vec<u32> = self.selection.iter().filter(|&i| at[i as usize] != NONE).collect();
            self.sel_rev = next_rev();
            let sel = Arc::make_mut(&mut self.selection);
            sel.clear();
            keep.into_iter().for_each(|i| sel.insert(i));
        }
        if let Some(base) = self.kept.as_mut().filter(|b| b.iter().any(|i| self.at[i as usize] == NONE)) {
            let at = &self.at;
            let mut kept = Bits::default();
            base.iter().filter(|&i| at[i as usize] != NONE).for_each(|i| kept.insert(i));
            *base = Arc::new(kept);
        }
        if self.all_selected && self.partial {
            self.sel_rev = next_rev();
            let sel = Arc::make_mut(&mut self.selection);
            if self.shown.len() == self.all.len() {
                sel.fill(self.all.len());
            } else {
                self.shown.iter().for_each(|&i| sel.insert(i));
            }
        }
        let shown_or_none = |c: Option<u32>| c.filter(|&c| self.at.get(c as usize).is_some_and(|&p| p != NONE));
        self.cursor = shown_or_none(self.cursor);
        self.anchor = shown_or_none(self.anchor);
        if self.partial {
            self.top_moved = held.top.and_then(|(i, off)| Some((self.place(i)?, off)));
        }
        self.rev = next_rev();
    }

    /// Where item `i` of the listing is shown.
    fn place(&self, i: u32) -> Option<usize> {
        self.at.get(i as usize).filter(|&&p| p != NONE).map(|&p| p as usize)
    }

    /// A new listing in place of the old one; `remap` tells which old item
    /// is which new one — used only if it was made from the listing on
    /// screen, else made here.
    fn replace(&mut self, new: Listing, remap: Option<RemapOf>, held: Held) {
        let r = remap.filter(|(of, _)| Arc::ptr_eq(of, &self.all)).map(|(_, r)| r).unwrap_or_else(|| crate::listing::remap(&self.all, &new));
        let to = |i: u32| r.to.get(i as usize).copied().filter(|&j| j != NONE);
        let moved = self.selection.remapped(&r.to);
        *self.sel() = moved;
        if let Some(base) = &mut self.kept {
            *base = Arc::new(base.remapped(&r.to));
        }
        self.cursor = self.cursor.and_then(to);
        self.anchor = self.anchor.and_then(to);
        let held = Held { top: held.top.and_then(|(i, off)| Some((to(i)?, off))) };
        let fresh = Arc::new(new);
        let hidden_file = self.query.hidden_file.and_then(to).filter(|&i| {
            let e = &fresh.get(i).entry;
            !self.special && e.hidden && !e.is_dir()
        });
        let q = self.make_query(hidden_file);
        // Same view of a folder read again: only what is new or changed
        // is sorted and merged in.
        let shown = if q == self.query && !self.shown.is_empty() && fresh.is_natural() {
            let mut is_fresh = vec![false; fresh.len()];
            r.fresh.iter().for_each(|&j| is_fresh[j as usize] = true);
            let kept = self.shown.iter().filter_map(|&i| to(i)).filter(|&j| !is_fresh[j as usize]).collect();
            shown::merged(&fresh, &q, kept, &r.fresh)
        } else {
            shown::make(&fresh, &q)
        };
        retire(std::mem::replace(&mut self.all, fresh));
        self.query = q;
        self.set_shown(shown, held);
    }

    /// The renderer: the first item drawn and its offset from the top of
    /// the view, None when not scrolled.
    pub fn set_top(&mut self, top: Option<(usize, f32)>) {
        self.top = top;
    }

    /// Where the first item drawn went when a batch came in: the renderer
    /// scrolls so it stays where it was.
    pub fn take_top_moved(&mut self) -> Option<(usize, f32)> {
        self.top_moved.take()
    }

    /// Changes whenever the shown items change.
    pub fn revision(&self) -> u64 {
        self.rev
    }

    /// Changes whenever the selection may have changed.
    pub fn selection_revision(&self) -> u64 {
        self.sel_rev
    }

    /// The selection, to change it.
    fn sel(&mut self) -> &mut Bits {
        self.sel_rev = next_rev();
        Arc::make_mut(&mut self.selection)
    }

    /// The listing arrived (or failed). `remap`: how the listing on screen
    /// maps onto it, when the worker worked it out.
    pub(crate) fn apply_listing(&mut self, listing: std::io::Result<Listing>, remap: Option<RemapOf>) {
        let was_partial = self.partial;
        let held = self.hold();
        self.loading = None;
        let listing = match listing {
            Ok(l) => {
                self.error = None;
                l
            }
            Err(err) => {
                self.error = Some(match err.kind() {
                    std::io::ErrorKind::PermissionDenied => "Нет доступа к этой папке".into(),
                    std::io::ErrorKind::NotFound => "Папка не найдена".into(),
                    std::io::ErrorKind::NotADirectory => "Это не папка".into(),
                    _ => err.to_string(),
                });
                Listing::default()
            }
        };
        self.replace(listing, remap, held);
        self.partial = false;
        if !was_partial {
            self.top_moved = None;
        }
        self.focus_loaded();
        self.also_on_load.clear();
        if std::mem::take(&mut self.refresh_after) {
            self.reload();
        }
    }

    /// The last part of a big folder: the listing is complete.
    pub(crate) fn finish_parts(&mut self, rest: Part) {
        self.loading = None;
        self.apply_part(rest);
        self.partial = false;
        self.focus_on_load = None;
        self.also_on_load.clear();
        if std::mem::take(&mut self.refresh_after) {
            self.reload();
        }
    }

    fn make_query(&self, hidden_file: Option<u32>) -> Query {
        let here = self.labels.iter().filter(|(p, _)| p.parent() == Some(self.cwd.as_path()));
        let mut q = Query::new(&self.filter, self.show_hidden, &self.only, self.sort).with_labels(here.map(|(p, l)| (p, l.as_str())));
        q.hidden_file = hidden_file;
        q
    }

    /// The standard folders' labels by path, for the search.
    pub(crate) fn set_labels(&mut self, labels: Vec<(PathBuf, String)>) {
        if labels != self.labels {
            self.labels = labels;
            self.refilter();
        }
    }

    /// Apply the search, hidden files, what is let through and the order
    /// again: a letter added to the search looks only at the items shown.
    fn refilter(&mut self) {
        self.refilter_showing(self.query.hidden_file);
    }

    fn refilter_showing(&mut self, hidden_file: Option<u32>) {
        self.all_selected = false;
        let q = self.make_query(hidden_file);
        if q == self.query {
            return;
        }
        let shown = if q.narrows(&self.query) { shown::narrow(&self.all, &q, &self.shown) } else { shown::make(&self.all, &q) };
        self.query = q;
        self.set_shown(shown, Held { top: None });
    }

    pub fn len(&self) -> usize {
        self.shown.len()
    }

    pub fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }

    pub fn item(&self, i: usize) -> &Entry {
        &self.all.get(self.shown[i]).entry
    }

    pub fn items(&self) -> impl Iterator<Item = &Entry> {
        self.shown.iter().map(|&i| &self.all.get(i).entry)
    }

    /// Hidden items not shown right now.
    pub fn hidden_count(&self) -> usize {
        if self.show_hidden {
            return 0;
        }
        let shown = self.query.hidden_file.and_then(|i| self.place(i)).is_some();
        self.all.hidden() - usize::from(shown)
    }

    /// First row whose folded name starts with `prefix` (folded as names
    /// are): typing on the list, with no allocation per item.
    pub(crate) fn first_starting(&self, prefix: &str) -> Option<usize> {
        self.shown.iter().position(|&i| self.all.get(i).fold().starts_with(prefix))
    }

    /// First shown item called `name` (special places may have several).
    pub fn position(&self, name: &str) -> Option<usize> {
        self.shown.iter().position(|&i| self.all.get(i).entry.name == name)
    }

    fn index_of(&self, path: &Path) -> Option<u32> {
        // Bytes, not path components: a million paths compared quickly.
        let want = path.as_os_str().as_encoded_bytes();
        self.all.items().iter().position(|k| k.entry.path.as_os_str().as_encoded_bytes() == want).map(|i| i as u32)
    }

    pub fn position_of(&self, path: &Path) -> Option<usize> {
        self.place(self.index_of(path)?)
    }

    /// Where the item drawn at row `index` with `path` is now: still there
    /// unless a new listing arrived between drawing and the click; None when
    /// it is gone.
    pub fn locate(&self, index: usize, path: &Path) -> Option<usize> {
        if index < self.shown.len() && self.item(index).path == path {
            Some(index)
        } else {
            self.position_of(path)
        }
    }

    /// Never navigated: still in the folder it was opened with.
    pub(crate) fn untouched(&self) -> bool {
        self.back.is_empty() && self.forward.is_empty() && !self.special
    }

    pub fn set_filter(&mut self, text: &str) {
        self.filter = text.to_owned();
        self.refilter();
    }

    /// Show only what `only` lets through, besides the search.
    pub fn set_only(&mut self, only: Only) {
        if only != self.only {
            self.only = only;
            self.refilter();
        }
    }

    /// The order the items are shown in.
    pub fn sort(&self) -> Sort {
        self.sort
    }

    /// Show the items in another order; selection and focus stay on them,
    /// and the focused item is scrolled into view (as Finder does).
    pub fn set_sort(&mut self, sort: Sort) {
        if sort != self.sort {
            self.sort = sort;
            self.refilter();
            self.reveal |= self.cursor().is_some();
        }
    }

    /// A click on the column `by` (list view heads, the menu).
    pub fn sort_by(&mut self, by: SortBy) {
        self.set_sort(self.sort.clicked(by));
    }

    pub fn toggle_hidden(&mut self) {
        self.show_hidden = !self.show_hidden;
        self.refilter_showing(None);
    }

    /// Read the folder right here (tests only: the window never blocks).
    #[cfg(test)]
    pub(crate) fn load_now(&mut self) {
        if self.want_load && !self.special {
            self.want_load = false;
            let listing = crate::ops::listing(&self.cwd);
            self.apply_listing(listing, None);
        }
    }

    /// A listing of these entries, sorted as a folder's (tests only).
    #[cfg(test)]
    pub(crate) fn apply_entries(&mut self, entries: Vec<Entry>) {
        self.apply_listing(Ok(Listing::sorted(entries)), None);
    }
}

#[cfg(test)]
mod tests;
