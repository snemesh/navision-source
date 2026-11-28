// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Background file system work for the window.
//!
//! The window never touches the disk itself: it sends requests here and
//! picks the answers up on its next frame ([`crate::FilesApp::pump`]). A
//! slow disk, a huge folder or a long copy therefore never holds up the
//! shell, which draws every window from one thread.
//!
//! - Reads (listings, columns, previews, free space) run on a small pool.
//!   A folder the window shows nothing of yet comes in batches as it is
//!   read ([`Res::Batch`], see `ops/stream.rs`), so a huge one shows its
//!   first items at once.
//! - Folder sizes run on a pool of their own, so walking a big tree never
//!   delays a listing; so do thumbnails (`ops::thumb`).
//! - Every copy, move, trash or rename is a job, with progress and cancel
//!   (see [`crate::ops::Progress`]). Long ones wait their turn on their
//!   disk, one at a time there, side by side across disks (`lanes`); quick
//!   ones (renames, new files and folders, permissions) run at once. Each
//!   counts its work first and refuses a copy with no room for it (`run`).
//!
//! Answers that nobody waits for any more (the user already left that
//! folder) are dropped before the work starts. Each answer calls the waker,
//! so the shell wakes up and redraws.

mod ask;
mod lanes;
mod run;

use crate::{
    app::{Places, Preview, XDG},
    entry::{Entry, Kind},
    listing::{remap, Listing, Part, RemapOf},
    ops::{self, Progress, Report},
    pins::{Keeper, Pins},
    tags::{self, work::Edit, Catalog, Index, TagKeeper},
};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc, Mutex, PoisonError,
    },
    time::{Duration, SystemTime},
};

/// Quick Look's pictures fit a square this big, px: sharp on a 4K screen
/// at the panel's largest.
const PREVIEW_SIDE: u32 = 1800;
/// A Word document's paragraphs Quick Look reads, and a sheet's rows and columns.
const PREVIEW_PARAS: usize = 60;
const PREVIEW_ROWS: usize = 60;
const PREVIEW_COLS: usize = 20;

/// A Word document's or a spreadsheet's Quick Look, told by its name.
fn office(path: &std::path::Path) -> Option<Preview> {
    match nova_office::kind(path)? {
        "docx" => nova_office::docx::paragraphs(path, PREVIEW_PARAS).filter(|p| !p.is_empty()).map(Preview::Document),
        _ => nova_office::sheet::first(path, PREVIEW_ROWS, PREVIEW_COLS).map(Preview::Table),
    }
}

/// Called from worker threads when an answer is ready; the shell turns it
/// into a wake-up of its event loop.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

const READ_WORKERS: usize = 3;
const SIZE_WORKERS: usize = 2;
/// Thumbnails have workers of their own: decoding a folder of photos never
/// delays a listing or Quick Look.
pub(crate) const THUMB_WORKERS: usize = 2;
/// Folders bigger than this many entries show "—" instead of a size.
pub(crate) const SIZE_BUDGET: usize = 20_000;

/// Generations: a request carries the generation it was made in and is
/// skipped when the window has moved on since.
#[derive(Default)]
pub(crate) struct Gens {
    /// Per pane: bumped on every new listing of that pane.
    pub panes: [AtomicU64; 2],
    /// Bumped when the shown folder changes: pending sizes are dropped.
    pub sizes: AtomicU64,
}

impl Gens {
    pub fn bump_pane(&self, i: usize) -> u64 {
        self.panes[i].fetch_add(1, Ordering::Relaxed) + 1
    }

    fn pane_is(&self, i: usize, gen: u64) -> bool {
        self.panes[i].load(Ordering::Relaxed) == gen
    }
}

pub(crate) enum Req {
    /// A folder for pane `pane`. `stream`: the pane shows nothing of it
    /// yet, so a big folder is sent in batches as it is read. `prev`: the
    /// listing on screen, matched against the new one here, off the
    /// window's thread.
    List { pane: usize, gen: u64, dir: PathBuf, stream: bool, prev: Option<Arc<Listing>> },
    /// What pane 0 shows in a special place.
    Recent { gen: u64, home: PathBuf },
    /// `prev`: what the trash shows now, matched here with what it holds.
    Trash { gen: u64, prev: Arc<Listing> },
    /// A parent folder of the columns view.
    Column { dir: PathBuf },
    Size { path: PathBuf, modified: Option<SystemTime>, gen: u64 },
    Preview { path: PathBuf, modified: Option<SystemTime>, kind: Kind },
    /// A file's thumbnail, `px` on its longer side at most.
    Thumb { path: PathBuf, px: u32, modified: Option<SystemTime> },
    Free { path: PathBuf },
    Places { home: PathBuf },
    /// «Свойства»: owner, permissions, dates.
    Info { path: PathBuf },
    /// «Свойства»: the programs of a file's type.
    OpenWith { path: PathBuf },
    /// Open `path` (or, `all`, every file of `mime`) with program `id`.
    Choose { path: PathBuf, mime: String, id: String, all: bool },
    ReadView { ticket: u64, file: PathBuf },
    SaveView { file: PathBuf, view: crate::View },
    ReadOrder { pane: usize, ticket: u64, file: PathBuf },
    SaveOrder { file: PathBuf, sort: crate::Sort },
    /// The sidebar's arrangement, read from where it is kept.
    Pins { keeper: Arc<Keeper> },
    /// …kept: change number `gen` of the window's.
    SavePins { keeper: Arc<Keeper>, gen: u64, pins: Pins },
    /// The tag catalog and index, read from where they are kept.
    Tags { keeper: Arc<TagKeeper> },
    /// …kept: change number `gen` of the window's.
    SaveTags { keeper: Arc<TagKeeper>, gen: u64, catalog: Catalog, index: Index },
    /// Change the tags of `paths`.
    Retag { paths: Vec<PathBuf>, edit: Edit },
    /// What a tag's page shows: those of `paths` that still carry all `names`.
    TagPage { gen: u64, paths: Vec<PathBuf>, names: Vec<String> },
}

pub(crate) enum Res {
    /// The whole folder, or the rest of a streamed one: the last answer to
    /// a listing.
    Listed { pane: usize, gen: u64, dir: PathBuf, result: std::io::Result<Got> },
    /// What a big folder read so far adds, ahead of its `Listed` (not an
    /// answer: the request is still on its way).
    Batch { pane: usize, gen: u64, dir: PathBuf, part: Part },
    /// `dirs`: the folders the items come from, watched for changes.
    Virtual { gen: u64, items: Listing, dirs: Vec<PathBuf>, remap: Option<RemapOf> },
    Column { dir: PathBuf, items: Vec<Entry> },
    /// `size` None: the folder is over [`SIZE_BUDGET`].
    Size { path: PathBuf, modified: Option<SystemTime>, size: Option<u64> },
    /// A size nobody waits for any more.
    SizeDropped { path: PathBuf },
    Preview { path: PathBuf, modified: Option<SystemTime>, preview: Preview },
    /// `picture` None: the file has no thumbnail.
    Thumb { path: PathBuf, px: u32, modified: Option<SystemTime>, picture: Option<ops::Picture> },
    Free { path: PathBuf, space: Option<ops::Space> },
    Places(Places),
    Info { path: PathBuf, info: Result<ops::Info, String> },
    OpenWith { path: PathBuf, with: Option<ops::OpenWith> },
    Chosen { path: PathBuf, id: String, all: bool, result: Result<(), String> },
    FolderView { ticket: u64, view: std::io::Result<Option<crate::View>> },
    ViewSaved(std::io::Result<()>),
    Order { pane: usize, ticket: u64, sort: std::io::Result<crate::Sort> },
    OrderSaved(std::io::Result<()>),
    Pins(Pins),
    /// The sidebar's arrangement was kept, or why not.
    PinsSaved(u64, Result<Option<Pins>, String>),
    Tags(Catalog, Index),
    TagsSaved(Result<(), String>),
    Retagged { edit: Edit, done: tags::work::Done },
    /// A tag's page: its items, and every file looked at with its tags now.
    TagPage { gen: u64, items: Listing, dirs: Vec<PathBuf>, seen: Vec<(PathBuf, Vec<String>)> },
    /// The request was out of date and skipped.
    Stale,
    /// Other programs changed these watched folders (not an answer to a
    /// request).
    Changed { dirs: Vec<PathBuf> },
    Job { id: u64, job: JobKind, report: Report },
    /// Job `id` meets a taken name and waits for the person's answer,
    /// sent through `reply` (dropped: the job ends as cancelled).
    Ask { id: u64, question: ops::Question, reply: ops::Reply },
}

/// A folder read.
pub(crate) enum Got {
    /// In one piece; with how the listing on screen maps onto it.
    Whole(Listing, Option<RemapOf>),
    /// The last part of a folder sent in batches.
    Rest(Part),
}

/// A job that changes files.
#[derive(Debug, Clone)]
pub(crate) enum JobKind {
    Copy { paths: Vec<PathBuf>, dest: PathBuf },
    Move { paths: Vec<PathBuf>, dest: PathBuf },
    /// ⌘Z of a move: back into `dest`, made again when it is gone (the
    /// folder a merge emptied, #490 п.7), each of `paths` under its name of
    /// `names` again (a move that kept both renamed it «… копия»).
    MoveBack { paths: Vec<PathBuf>, dest: PathBuf, names: Vec<OsString> },
    Trash { paths: Vec<PathBuf> },
    EmptyTrash,
    /// `name` as it is, byte for byte: typed, or the name it had (⌘Z).
    Rename { path: PathBuf, name: OsString },
    MakeDirs { dirs: Vec<PathBuf> },
    NewFolder { dir: PathBuf },
    /// `name` at a free name in `dir`, a copy of `template` if given.
    NewFile { dir: PathBuf, name: String, template: Option<PathBuf> },
    /// A new folder in `dir` with `paths` moved into it.
    NewFolderWith { dir: PathBuf, paths: Vec<PathBuf> },
    /// A file with these bytes (a pasted picture).
    Save { dir: PathBuf, name: String, bytes: Arc<[u8]> },
    /// Out of the trash, back where each came from.
    Restore { paths: Vec<PathBuf> },
    /// Gone for good, not into the trash.
    Delete { paths: Vec<PathBuf> },
    /// Permission bits set and cleared; `old`: the mode before, when one
    /// item changes (so it can be undone).
    Chmod { paths: Vec<PathBuf>, set: u32, clear: u32, recursive: bool, old: Option<u32> },
    Compress { paths: Vec<PathBuf>, dest: PathBuf },
    Extract { archive: PathBuf, dest: PathBuf },
}

pub(crate) struct Io {
    reads: Sender<Req>,
    /// FIFO for preferences. Closing a window drains its last user choice.
    orders: Option<Sender<Req>>,
    order_thread: Option<std::thread::JoinHandle<()>>,
    sizes: Sender<Req>,
    thumbs: Sender<Req>,
    results_tx: Sender<Res>,
    pub results: Receiver<Res>,
    pub gens: Arc<Gens>,
    pub wake: Waker,
    pub watcher: crate::watch::Watcher,
    queues: Queues,
}

impl Drop for Io {
    fn drop(&mut self) {
        drop(self.orders.take());
        if let Some(worker) = self.order_thread.take() {
            let _ = worker.join();
        }
    }
}

impl Io {
    pub fn new(wake: Waker) -> Self {
        let (results_tx, results) = mpsc::channel();
        let gens = Arc::new(Gens::default());
        let pool = |name: &str, n: usize| {
            let (tx, rx) = mpsc::channel::<Req>();
            let rx = Arc::new(Mutex::new(rx));
            for _ in 0..n {
                let (rx, out, gens, wake) = (rx.clone(), results_tx.clone(), gens.clone(), wake.clone());
                if let Err(err) = std::thread::Builder::new().name(name.into()).spawn(move || worker(&rx, &out, &gens, &wake)) {
                    tracing::warn!(%err, name, "cannot start a file worker");
                }
            }
            tx
        };
        let reads = pool("nova-files-read", READ_WORKERS);
        let sizes = pool("nova-files-size", SIZE_WORKERS);
        let thumbs = pool("nova-files-thumb", THUMB_WORKERS);
        let (orders, rx) = mpsc::channel();
        let (out, state, notify) = (results_tx.clone(), gens.clone(), wake.clone());
        let order_thread = std::thread::Builder::new().name("nova-files-order".into()).spawn(move || worker(&Mutex::new(rx), &out, &state, &notify))
            .inspect_err(|e| tracing::warn!(%e, "cannot start sort preference worker")).ok();
        let watcher = crate::watch::Watcher::new(results_tx.clone(), wake.clone());
        Self { reads, orders: Some(orders), order_thread, sizes, thumbs, results_tx, results, gens, wake, watcher, queues: Queues::default() }
    }

    /// Queue a request; false if no worker is there to take it.
    pub fn send(&self, req: Req) -> bool {
        let queue = match req {
            Req::ReadOrder { .. } | Req::SaveOrder { .. } | Req::ReadView { .. } | Req::SaveView { .. }
            | Req::Pins { .. } | Req::SavePins { .. } => self.orders.as_ref().expect("live worker channel"),
            Req::Size { .. } => &self.sizes,
            Req::Thumb { .. } => &self.thumbs,
            _ => &self.reads,
        };
        queue.send(req).is_ok()
    }

    /// Start a job. Its thread finds the disk it works on (a stat, never on
    /// the window's thread) and waits its turn there, or runs at once: a
    /// quick job, or the first on an idle disk, which its thread then
    /// serves until that disk's queue is empty. Jobs on one disk run in the
    /// order they were started here (`id`s grow in that order).
    pub fn job(&self, id: u64, job: JobKind, progress: Arc<Progress>) {
        let queued = job.queued();
        if queued {
            progress.queue();
            self.queues.lock().unwrap_or_else(PoisonError::into_inner).expect(id);
        }
        let runner = Runner { out: self.results_tx.clone(), wake: self.wake.clone(), queues: self.queues.clone() };
        let task = Task { id, job: job.clone(), progress };
        let spawned = std::thread::Builder::new().name("nova-files-job".into()).spawn(move || {
            if !queued {
                return runner.finish(task);
            }
            let lane = run::lane_of(&task.job);
            let gone = task.progress.cancelled();
            let starts = runner.queues.lock().unwrap_or_else(PoisonError::into_inner).arrive(id, lane, task, gone);
            runner.launch(starts);
        });
        if let Err(err) = spawned {
            // No thread: the job never arrives, so it must not hold others back.
            let starts = self.queues.lock().unwrap_or_else(PoisonError::into_inner).forget(id);
            Runner { out: self.results_tx.clone(), wake: self.wake.clone(), queues: self.queues.clone() }.spawn_all(starts);
            let _ = self.results_tx.send(Res::Job { id, job, report: Report { failed: vec![(PathBuf::new(), err)], ..Default::default() } });
            (self.wake)();
        }
    }

    /// End job `id` at once if it is waiting in a disk's queue (cancelled
    /// before its turn): it is answered as cancelled and never starts. One
    /// still finding its disk stops holding back the jobs after it and ends
    /// when it gets there. A running job stops by its [`Progress`] instead.
    pub fn drop_waiting(&self, id: u64) {
        let (taken, starts) = {
            let mut q = self.queues.lock().unwrap_or_else(PoisonError::into_inner);
            (q.take(|t| t.id == id), q.forget(id))
        };
        Runner { out: self.results_tx.clone(), wake: self.wake.clone(), queues: self.queues.clone() }.spawn_all(starts);
        if taken.is_empty() {
            return;
        }
        for t in taken {
            let _ = self.results_tx.send(Res::Job { id: t.id, job: t.job, report: run::cancelled() });
        }
        (self.wake)();
    }
}

/// What runs jobs and answers the window: shared by the job threads.
#[derive(Clone)]
struct Runner {
    out: Sender<Res>,
    wake: Waker,
    queues: Queues,
}

impl Runner {
    /// Run one job and send its report.
    fn finish(&self, t: Task) {
        let asker = ask::WindowAsker { id: t.id, out: &self.out, wake: &self.wake };
        let report = run::run(&t.job, &t.progress, &asker);
        let _ = self.out.send(Res::Job { id: t.id, job: t.job, report });
        (self.wake)();
    }

    /// Run what may start: the first on this thread, the rest (lanes that
    /// waited only for this job) each on a thread of its own.
    fn launch(&self, starts: Vec<lanes::Start<u64, Task>>) {
        let mut starts = starts.into_iter();
        let first = starts.next();
        self.spawn_all(starts.collect());
        if let Some(s) = first {
            self.start(s);
        }
    }

    /// Each of `starts` on a thread of its own (from the window's thread,
    /// which must not run them).
    fn spawn_all(&self, starts: Vec<lanes::Start<u64, Task>>) {
        for s in starts {
            let me = self.clone();
            if let Err(err) = std::thread::Builder::new().name("nova-files-job".into()).spawn(move || me.start(s)) {
                tracing::warn!(%err, "cannot start a file job thread");
            }
        }
    }

    fn start(&self, s: lanes::Start<u64, Task>) {
        match s {
            lanes::Start::Lane(disk, t) => lanes::serve(&self.queues, disk, t, |t| self.finish(t)),
            lanes::Start::Now(t) => self.finish(t),
        }
    }
}

/// A job on its way to its thread, or waiting in its disk's queue.
struct Task {
    id: u64,
    job: JobKind,
    progress: Arc<Progress>,
}

/// The disks' queues, by st_dev.
type Queues = Arc<Mutex<lanes::Lanes<u64, Task>>>;

fn worker(rx: &Mutex<Receiver<Req>>, out: &Sender<Res>, gens: &Gens, wake: &Waker) {
    loop {
        let req = rx.lock().unwrap_or_else(PoisonError::into_inner).recv();
        let Ok(req) = req else { return };
        let batch = |res: Res| {
            if out.send(res).is_ok() {
                wake();
            }
        };
        if out.send(answer(req, gens, &batch)).is_err() {
            return;
        }
        wake();
    }
}

/// `batch` takes what goes out ahead of the answer: a big folder's batches.
fn answer(req: Req, gens: &Gens, batch: &dyn Fn(Res)) -> Res {
    match req {
        Req::List { pane, gen, dir, stream, prev } => {
            if !gens.pane_is(pane, gen) {
                return Res::Stale;
            }
            let result = if stream {
                // A newer listing of the pane stops this one between batches.
                let alive = || gens.pane_is(pane, gen);
                match ops::list_in_batches(&dir, &alive, &mut |part| batch(Res::Batch { pane, gen, dir: dir.clone(), part })) {
                    Ok(None) => return Res::Stale,
                    Ok(Some(rest)) => Ok(Got::Rest(rest)),
                    Err(err) => Err(err),
                }
            } else {
                ops::listing(&dir).map(|new| {
                    let map = prev.map(|old| {
                        let r = remap(&old, &new);
                        (old, r)
                    });
                    Got::Whole(new, map)
                })
            };
            if let Err(err) = &result {
                tracing::debug!(%err, dir = %dir.display(), "cannot list");
            }
            Res::Listed { pane, gen, dir, result }
        }
        Req::Recent { gen, home } => {
            if !gens.pane_is(0, gen) {
                return Res::Stale;
            }
            let since = SystemTime::now() - Duration::from_secs(2 * 86_400);
            let items = ops::recent(&home, since, 20_000, &|| gens.pane_is(0, gen));
            Res::Virtual { gen, items: Listing::given(items), dirs: Vec::new(), remap: None }
        }
        Req::Trash { gen, prev } => {
            // The home trash and the trashes at the top of other disks.
            let dirs: Vec<PathBuf> = ops::trash_roots().iter().map(|t| t.join("files")).collect();
            let mut items: Vec<Entry> = dirs.iter().filter_map(|d| ops::list(d).ok()).flatten().collect();
            items.sort_by_key(|e| std::cmp::Reverse(e.modified));
            let items = Listing::given(items);
            let r = remap(&prev, &items);
            Res::Virtual { gen, items, dirs, remap: Some((prev, r)) }
        }
        Req::Column { dir } => {
            let items = ops::list(&dir).unwrap_or_else(|err| {
                tracing::debug!(%err, dir = %dir.display(), "cannot list a column");
                Vec::new()
            });
            Res::Column { dir, items }
        }
        Req::Size { path, modified, gen } => {
            let alive = || gens.sizes.load(Ordering::Relaxed) == gen;
            if !alive() {
                return Res::SizeDropped { path };
            }
            match ops::dir_size(&path, SIZE_BUDGET, &alive) {
                None if !alive() => Res::SizeDropped { path },
                size => Res::Size { path, modified, size },
            }
        }
        Req::Preview { path, modified, kind } => {
            let preview = match kind {
                Kind::Dir => Preview::Folder { items: ops::list(&path).map(|v| v.iter().filter(|x| !x.hidden).count()).unwrap_or(0), size: None },
                Kind::File => ops::picture_head(&path, PREVIEW_SIDE).map(Preview::Picture).or_else(|| office(&path)).or_else(|| ops::text_head(&path, 24).map(Preview::Text)).unwrap_or(Preview::Icon),
                Kind::Broken | Kind::Special => Preview::Icon,
            };
            Res::Preview { path, modified, preview }
        }
        Req::Thumb { path, px, modified } => Res::Thumb { picture: ops::thumb::thumb(&path, px), path, px, modified },
        Req::Free { path } => Res::Free { space: ops::disk_space(&path), path },
        Req::Places { home } => Res::Places(places(&home)),
        Req::Info { path } => Res::Info { info: ops::info(&path).map_err(|e| e.to_string()), path },
        Req::OpenWith { path } => Res::OpenWith { with: ops::open_with(&path), path },
        Req::Choose { path, mime, id, all } => Res::Chosen { result: ops::choose_program(&path, &mime, &id, all).map_err(|e| e.to_string()), path, id, all },
        Req::ReadView { ticket, file } => Res::FolderView { ticket, view: crate::order_store::load_view(&file) },
        Req::SaveView { file, view } => Res::ViewSaved(crate::order_store::save_view(&file, view)),
        Req::ReadOrder { pane, ticket, file } => Res::Order { pane, ticket, sort: crate::order_store::load(&file) },
        Req::SaveOrder { file, sort } => Res::OrderSaved(crate::order_store::save(&file, sort)),
        Req::Pins { keeper } => Res::Pins(keeper.load()),
        Req::SavePins { keeper, gen, pins } => Res::PinsSaved(gen, keeper.save(gen, &pins).map_err(|e| e.to_string())),
        Req::Tags { keeper } => {
            let (catalog, index) = keeper.load();
            Res::Tags(catalog, index)
        }
        Req::SaveTags { keeper, gen, catalog, index } => Res::TagsSaved(keeper.save(gen, &catalog, &index).map_err(|e| e.to_string())),
        Req::Retag { paths, edit } => Res::Retagged { done: tags::work::retag(&paths, &edit), edit },
        Req::TagPage { gen, paths, names } => {
            if !gens.pane_is(0, gen) {
                return Res::Stale;
            }
            let (items, seen) = tags::work::page(&paths, &names);
            let dirs = tags::work::folders(&items);
            Res::TagPage { gen, items: Listing::given(items), dirs, seen }
        }
    }
}

/// Sidebar folders and disks, and the start folder of the second pane.
fn places(home: &Path) -> Places {
    let configured = nova_paths::xdg::user_dirs_of(home);
    let folder = |key: &str| nova_paths::user_dirs::folder_in(&configured, home, key);
    let xdg = XDG
        .iter()
        .filter_map(|(key, icon)| {
            let path = folder(key);
            let label = nova_paths::user_dirs::by_key(key).map_or_else(String::new, |s| s.label.to_owned());
            path.is_dir().then_some((label, *icon, path))
        })
        .collect();
    let missing = XDG.iter().map(|(key, _)| folder(key)).filter(|p| !p.is_dir()).collect();
    let projects = home.join("projects");
    let second = [projects.join("NovaOS"), projects.clone()].into_iter().find(|p| p.is_dir());
    let templates = folder("TEMPLATES");
    Places { projects: projects.is_dir().then_some(projects), xdg, missing, second, templates: ops::templates(&templates), disks: ops::volumes(), media: ops::media_roots(), ready: true }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::MetadataExt, time::Instant};

    #[test]
    fn a_job_waits_behind_its_disk_and_a_cancel_ends_it_unstarted() {
        let d = std::env::temp_dir().join(format!("nova-files-queue-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("dest")).unwrap();
        fs::write(d.join("f"), "x").unwrap();
        let io = Io::new(Arc::new(|| {}));
        let disk = fs::metadata(&d).unwrap().dev();
        // As if a big copy held the disk: its lane runs.
        let holder = Task { id: 0, job: JobKind::EmptyTrash, progress: Arc::default() };
        assert!(io.queues.lock().unwrap().submit(disk, holder).is_some());
        let p = Arc::new(Progress::default());
        io.job(1, JobKind::Copy { paths: vec![d.join("f")], dest: d.join("dest") }, p.clone());
        assert_eq!(p.stage(), ops::Stage::Queued, "shown as waiting from the start");
        // Its thread finds the disk and joins the queue.
        let start = Instant::now();
        while io.queues.lock().unwrap().waiting() == 0 {
            assert!(start.elapsed() < Duration::from_secs(10), "the job never queued");
            std::thread::sleep(Duration::from_millis(5));
        }
        p.cancel();
        io.drop_waiting(1);
        match io.results.recv_timeout(Duration::from_secs(10)) {
            Ok(Res::Job { id: 1, report, .. }) => assert!(report.cancelled && report.done.is_empty()),
            _ => panic!("the cancelled job is answered at once"),
        }
        assert_eq!(fs::read_dir(d.join("dest")).unwrap().count(), 0, "it never started");
        assert!(io.queues.lock().unwrap().next(&disk).is_none(), "nothing else waits behind the holder");
        fs::remove_dir_all(d).unwrap();
    }
}
