// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What an empty chat offers to ask, from the machine as it is: a service
//! that failed, updates waiting, a disk nearly full, a project with
//! uncommitted work, a load higher than the cores — the usual questions
//! fill the rest. The facts are gathered on a short thread of its own when
//! an empty chat is shown and the last gathering is older than [`STALE`];
//! what gathers them is behind [`Probe`] ([`System`] asks systemd, apt,
//! the file systems, git and `/proc`, each command killed past [`WAIT`]),
//! and [`compose`] is pure. A gathering that never answers (or whose thread
//! died) is given up once it is [`STALE`] itself: the next one starts then.
//! The facts are kept between launches ([`cache`]): a new window shows the
//! last gathering's hints at once and gathers again only when they are stale.

mod cache;

use crate::words::composer as w;
use nova_words::lang::Lang;
use crate::Waker;
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        mpsc::{channel, Receiver, TryRecvError},
        Arc,
    },
    time::{Duration, Instant, SystemTime},
};

/// Facts older than this are gathered again when an empty chat shows.
const STALE: Duration = Duration::from_secs(5 * 60);
/// How many hints an empty chat offers.
pub const SHOWN: usize = 4;
/// A disk this full is worth a question.
const FULL: u8 = 85;
/// How long one command may take (a `df` on a dead network mount hangs).
const WAIT: Duration = Duration::from_secs(10);

/// A hint: the words on its chip and what it sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hint {
    pub label: String,
    pub prompt: String,
}

impl Hint {
    fn new(label: impl Into<String>, prompt: impl Into<String>) -> Self {
        Hint { label: label.into(), prompt: prompt.into() }
    }
}

/// The questions an empty chat offers when the machine says nothing.
pub use crate::words::composer::usual;

/// What the machine says.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    /// Systemd units that failed (system and the user's).
    pub failed: Vec<String>,
    /// Packages apt can upgrade.
    pub upgradable: usize,
    /// Mount points and how full they are, in percent.
    pub disks: Vec<(String, u8)>,
    /// Projects (folders with git) and how many files of each are changed
    /// and not committed, the latest touched first.
    pub dirty: Vec<(String, usize)>,
    /// The load of the last minute over the number of cores.
    pub load: f32,
}

/// The hints for `facts`: the machine's first, the usual ones after,
/// [`SHOWN`] in all.
pub fn compose(facts: &Facts) -> Vec<Hint> {
    let mut out = Vec::new();
    if let Some(unit) = facts.failed.first() {
        let more = facts.failed.len() - 1;
        let name = unit.strip_suffix(".service").unwrap_or(unit);
        let label = if more > 0 { w::units_failed(name, more) } else { w::unit_failed(name) };
        out.push(Hint::new(label, w::unit_failed_ask(unit)));
    }
    if let Some((mount, used)) = facts.disks.iter().filter(|(_, used)| *used >= FULL).max_by_key(|(_, used)| *used) {
        out.push(Hint::new(w::disk_full(mount, *used), w::disk_full_ask(mount, *used)));
    }
    if facts.upgradable > 0 {
        let n = facts.upgradable;
        out.push(Hint::new(w::upgrade(n), w::upgrade_ask()));
    }
    if let Some((project, files)) = facts.dirty.first() {
        out.push(Hint::new(w::uncommitted(project, *files), w::uncommitted_ask(project)));
    }
    if facts.load > 1.0 {
        out.push(Hint::new(usual()[1], w::busy_ask()));
    }
    for usual in usual() {
        if out.len() >= SHOWN {
            break;
        }
        if !out.iter().any(|h| h.label == usual) {
            out.push(Hint::new(usual, usual));
        }
    }
    out.truncate(SHOWN);
    out
}

/// Gathers the facts; blocks, so it runs on a thread of its own.
pub trait Probe: Send + Sync {
    fn facts(&self, projects: &Path) -> Facts;
}

/// The machine itself.
pub struct System;

impl Probe for System {
    /// Each fact on a thread of its own: the gathering takes as long as
    /// the slowest (`apt list`), not the sum.
    fn facts(&self, projects: &Path) -> Facts {
        std::thread::scope(|s| {
            let failed = s.spawn(failed);
            let upgradable = s.spawn(upgradable);
            let disks = s.spawn(disks);
            let dirty = s.spawn(|| dirty(projects));
            Facts {
                failed: failed.join().unwrap_or_default(),
                upgradable: upgradable.join().unwrap_or_default(),
                disks: disks.join().unwrap_or_default(),
                dirty: dirty.join().unwrap_or_default(),
                load: load(),
            }
        })
    }
}

/// What a command prints, or nothing when it fails or takes too long.
fn output(program: &str, args: &[&str]) -> String {
    run(Command::new(program).args(args).stdin(Stdio::null()).stderr(Stdio::null()))
}

fn run(command: &mut Command) -> String {
    nova_agent::run::stdout_within(command, WAIT).unwrap_or_default()
}

fn failed() -> Vec<String> {
    let list = |user: bool| {
        let mut args = vec!["--failed", "--no-legend", "--plain", "--no-pager"];
        if user {
            args.insert(0, "--user");
        }
        output("systemctl", &args).lines().filter_map(|l| l.split_whitespace().next().map(str::to_string)).collect::<Vec<_>>()
    };
    list(false).into_iter().chain(list(true)).collect()
}

fn upgradable() -> usize {
    output("apt", &["list", "--upgradable"]).lines().filter(|l| l.contains("upgradable")).count()
}

/// The real file systems (not tmpfs and the like), from `df`.
fn disks() -> Vec<(String, u8)> {
    output("df", &["--output=target,pcent", "-x", "tmpfs", "-x", "devtmpfs", "-x", "squashfs", "-x", "overlay", "-x", "efivarfs"])
        .lines()
        .skip(1)
        .filter_map(|l| {
            let (target, pcent) = l.trim().rsplit_once(char::is_whitespace)?;
            Some((target.trim().to_string(), pcent.trim().trim_end_matches('%').parse().ok()?))
        })
        .filter(|(target, _)| !target.starts_with("/boot") && !target.starts_with("/snap"))
        .collect()
}

/// The projects in `folder` with uncommitted changes: the six latest
/// touched are asked. A folder that is a project itself (a chat aimed at
/// it in the sidebar) is the one asked.
fn dirty(folder: &Path) -> Vec<(String, usize)> {
    let own = folder.join(".git").exists().then(|| vec![folder.to_path_buf()]);
    let Some(found) = own.or_else(|| Some(std::fs::read_dir(folder).ok()?.flatten().map(|e| e.path()).collect())) else { return Vec::new() };
    let mut repos: Vec<(std::time::SystemTime, PathBuf)> = found
        .into_iter()
        .filter(|p| p.join(".git").exists())
        .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
        .collect();
    repos.sort_by_key(|r| std::cmp::Reverse(r.0));
    // Asked side by side, kept in the order of the latest touched.
    std::thread::scope(|s| {
        let asked: Vec<_> = repos
            .into_iter()
            .take(6)
            .map(|(_, p)| s.spawn(move || (run(nova_agent::run::git().arg("-C").arg(&p).args(["status", "--porcelain"])).lines().count(), p)))
            .collect();
        asked
            .into_iter()
            .filter_map(|h| {
                let (changed, p) = h.join().ok()?;
                let name = p.file_name()?.to_string_lossy().into_owned();
                (changed > 0).then_some((name, changed))
            })
            .collect()
    })
}

fn load() -> f32 {
    let one: f32 = std::fs::read_to_string("/proc/loadavg").ok().and_then(|s| s.split_whitespace().next()?.parse().ok()).unwrap_or(0.0);
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f32;
    one / cores
}

/// The hints and their gathering, kept by the model.
pub struct Hints {
    probe: Arc<dyn Probe>,
    list: Vec<Hint>,
    /// The facts the hints are made of, to say them again in another language.
    facts: Facts,
    /// The language the hints are said in.
    spoken: Lang,
    /// Facts as they come, and how long ago they were gathered: the kept
    /// ones first, then a new gathering's.
    gathering: Option<Receiver<(Facts, Duration)>>,
    /// When the facts shown were gathered (or the last gathering started).
    gathered: Option<Instant>,
    /// When the gathering on its way started: kept stale facts it sends
    /// first make the shown ones stale, not the gathering (#2509).
    asked: Option<Instant>,
    stale: Duration,
    /// Where the facts are kept between launches ([`cache`]); none in tests.
    kept: Option<PathBuf>,
}

impl Default for Hints {
    fn default() -> Self {
        Hints {
            probe: Arc::new(System),
            list: compose(&Facts::default()),
            facts: Facts::default(),
            spoken: nova_words::lang::current(),
            gathering: None, gathered: None, asked: None, stale: STALE,
            kept: Some(cache::path()),
        }
    }
}

impl Hints {
    pub fn with_probe(probe: Arc<dyn Probe>) -> Self {
        Hints { probe, kept: None, ..Hints::default() }
    }

    /// An empty chat shows: gather the facts unless they are fresh or
    /// being gathered; `projects`: where the user's projects are. A
    /// gathering still unanswered once stale is given up for a new one.
    pub fn want(&mut self, projects: &str, wake: &Waker) {
        if self.gathered.is_some_and(|at| at.elapsed() < self.stale) {
            return;
        }
        if self.gathering.is_some() && self.asked.is_some_and(|at| at.elapsed() < self.stale) {
            return;
        }
        let (tx, rx) = channel();
        let (probe, projects, wake, kept, stale) = (self.probe.clone(), PathBuf::from(projects), wake.clone(), self.kept.clone(), self.stale);
        let spawned = nova_jobs::spawn("nova-brain-hints", wake.clone(), move || {
            // The last launch's facts, at once; gathered again only when stale.
            if let Some(k) = kept.as_deref().and_then(|p| cache::read(p, &projects, SystemTime::now())) {
                let fresh = k.age < stale;
                let _ = tx.send((k.facts, k.age));
                wake();
                if fresh {
                    return;
                }
            }
            let facts = probe.facts(&projects);
            if let Some(path) = &kept {
                cache::write(path, &projects, &facts, SystemTime::now());
            }
            let _ = tx.send((facts, Duration::ZERO));
        });
        if spawned.is_ok() {
            self.gathering = Some(rx);
            self.gathered = Some(Instant::now());
            self.asked = self.gathered;
        }
    }

    /// Take in gathered facts. True when the hints changed.
    pub fn pump(&mut self) -> bool {
        let mut changed = false;
        while let Some(rx) = &self.gathering {
            let (facts, age) = match rx.try_recv() {
                Ok(got) => got,
                Err(TryRecvError::Empty) => break,
                // Done, or the thread died: the hints stay, the next gathering is due when stale.
                Err(TryRecvError::Disconnected) => {
                    self.gathering = None;
                    break;
                }
            };
            // Kept facts are as old as they are.
            let now = Instant::now();
            self.gathered = Some(now.checked_sub(age).unwrap_or(now));
            let list = compose(&facts);
            changed |= list != self.list;
            self.list = list;
            self.facts = facts;
            self.spoken = nova_words::lang::current();
        }
        changed
    }

    /// Say the hints again if the language changed since they were made.
    pub fn speak(&mut self) {
        let now = nova_words::lang::current();
        if now != self.spoken {
            self.list = compose(&self.facts);
            self.spoken = now;
        }
    }

    pub fn list(&self) -> &[Hint] {
        &self.list
    }
}

impl crate::BrainApp {
    /// The hints of an empty chat; showing them gathers the facts when
    /// they are stale (in the new chat's folder, where projects live).
    pub fn hints(&mut self) -> &[Hint] {
        let folder = self.new_chat.cwd.clone();
        self.hints.want(&folder, &self.wake);
        self.hints.speak();
        self.hints.list()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_is_a_project_is_asked_itself() {
        let dir = std::env::temp_dir().join(format!("nova-brain-dirty-{}", std::process::id()));
        let repo = dir.join("shop");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&repo).unwrap();
        if !nova_agent::run::git().arg("-C").arg(&repo).arg("init").arg("-q").status().is_ok_and(|s| s.success()) {
            return; // No git here.
        }
        std::fs::write(repo.join("a.txt"), "a").unwrap();
        assert_eq!(dirty(&dir), [("shop".to_string(), 1)], "the projects in the folder");
        assert_eq!(dirty(&repo), [("shop".to_string(), 1)], "the project the folder is");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_hints_are_said_again_in_the_language_chosen() {
        let mut hints = Hints::with_probe(Arc::new(System));
        let english = nova_words::lang::with(Lang::En, || {
            hints.speak();
            (hints.list().iter().map(|h| h.label.clone()).collect::<Vec<_>>(), usual().map(String::from).to_vec())
        });
        assert_eq!(english.0, english.1, "the window shown before the language changed speaks the new one");
        assert_ne!(english.0, nova_words::lang::with(Lang::Ru, || usual().map(String::from).to_vec()));
    }

    #[test]
    fn the_machine_speaks_first_and_the_usual_fill_up() {
        assert_eq!(compose(&Facts::default()).iter().map(|h| h.label.as_str()).collect::<Vec<_>>(), usual(), "a quiet machine: the usual questions");
        let facts = Facts {
            failed: vec!["nginx.service".into(), "x.service".into()],
            upgradable: 23,
            disks: vec![("/".into(), 40), ("/srv/storage".into(), 93)],
            dirty: vec![("NovaOS".into(), 3)],
            load: 0.2,
        };
        let labels: Vec<String> = compose(&facts).into_iter().map(|h| h.label).collect();
        assert_eq!(labels, ["Почему упала служба nginx (и ещё 1)?", "Что занимает место на /srv/storage (93%)?", "Обнови систему: 23 пакета", "Что не закоммичено в NovaOS (3 файла)?"]);
        let busy = compose(&Facts { load: 2.5, ..Facts::default() });
        assert_eq!(busy[0].prompt, "Что сейчас грузит сервер? Покажи самые тяжёлые процессы.");
        assert_eq!(busy.len(), SHOWN, "the usual question is not offered twice");
    }

    struct Fixed;
    impl Probe for Fixed {
        fn facts(&self, _: &Path) -> Facts {
            Facts { upgradable: 1, ..Facts::default() }
        }
    }

    #[test]
    fn facts_are_gathered_off_the_thread_once_while_fresh() {
        let mut h = Hints::with_probe(Arc::new(Fixed));
        let wake: Waker = Arc::new(|| {});
        h.want("/", &wake);
        nova_jobs::rest(&wake);
        assert!(h.pump(), "the facts come");
        assert_eq!(h.list()[0].label, "Обнови систему: 1 пакет");
        h.want("/", &wake);
        assert!(h.gathering.is_none(), "fresh: not gathered again");
    }

    /// Answers only when let go; its thread dies when the sender is dropped.
    struct Stuck(std::sync::Mutex<Receiver<Facts>>);
    impl Probe for Stuck {
        fn facts(&self, _: &Path) -> Facts {
            self.0.lock().unwrap().recv().unwrap()
        }
    }

    #[test]
    fn a_gathering_that_never_answers_is_given_up_and_a_dead_one_forgotten() {
        let (answer, stuck) = channel();
        let mut h = Hints::with_probe(Arc::new(Stuck(std::sync::Mutex::new(stuck))));
        let wake: Waker = Arc::new(|| {});
        h.want("/", &wake);
        let first = h.gathered;
        assert!(h.gathering.is_some() && !h.pump(), "on its way");
        h.want("/", &wake);
        assert_eq!(h.gathered, first, "fresh: not started again");
        // Stale while still gathering: given up, a new one starts.
        h.stale = Duration::ZERO;
        h.want("/", &wake);
        assert!(h.gathered > first && h.gathering.is_some(), "a new gathering");
        // Its thread dies (the probe's sender is gone): forgotten, the list stays.
        h.stale = STALE;
        drop(answer);
        nova_jobs::rest(&wake);
        h.pump();
        assert!(h.gathering.is_none(), "the dead gathering is noticed");
        assert_eq!(h.list(), compose(&Facts::default()));
    }

    /// Counts its gatherings.
    struct Counted(std::sync::atomic::AtomicUsize);
    impl Probe for Counted {
        fn facts(&self, _: &Path) -> Facts {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Facts { upgradable: 7, ..Facts::default() }
        }
    }

    #[test]
    fn a_new_window_shows_the_kept_facts_and_gathers_only_when_stale() {
        let dir = std::env::temp_dir().join(format!("nova-hints-kept-{}", std::process::id()));
        let path = dir.join("brain-hints.json");
        cache::write(&path, Path::new("/p"), &Facts { upgradable: 2, ..Facts::default() }, SystemTime::now());
        let probe = Arc::new(Counted(Default::default()));
        let wake: Waker = Arc::new(|| {});
        let settle = |h: &mut Hints| {
            nova_jobs::rest(&wake);
            h.pump();
            assert!(h.gathering.is_none(), "the gathering ends");
        };
        let mut h = Hints { kept: Some(path.clone()), ..Hints::with_probe(probe.clone()) };
        h.want("/p", &wake);
        settle(&mut h);
        assert_eq!(h.list()[0].label, "Обнови систему: 2 пакета", "the kept facts, at once");
        assert_eq!(probe.0.load(std::sync::atomic::Ordering::SeqCst), 0, "fresh: the machine is not asked");
        // Stale: shown, then gathered again and kept.
        let mut h = Hints { kept: Some(path.clone()), stale: Duration::ZERO, ..Hints::with_probe(probe.clone()) };
        h.want("/p", &wake);
        settle(&mut h);
        assert_eq!(h.list()[0].label, "Обнови систему: 7 пакетов");
        assert_eq!(probe.0.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(cache::read(&path, Path::new("/p"), SystemTime::now()).map(|k| k.facts.upgradable), Some(7));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    #[ignore = "asks this machine: systemd, apt, df, git"]
    fn this_machine() {
        let home = std::env::var("HOME").unwrap_or_default();
        let facts = System.facts(&Path::new(&home).join("projects"));
        println!("{facts:#?}\n{:#?}", compose(&facts));
    }

    /// Takes as long as the test holds it, as `apt list` takes a while, and counts its gatherings.
    struct Held {
        asked: std::sync::atomic::AtomicUsize,
        go: std::sync::Mutex<Receiver<()>>,
    }

    impl Probe for Held {
        fn facts(&self, _: &Path) -> Facts {
            self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            // Let go when the test drops its end.
            let _ = self.go.lock().unwrap_or_else(std::sync::PoisonError::into_inner).recv();
            Facts { upgradable: 7, ..Facts::default() }
        }
    }

    /// #2509: stale kept facts come first, and the gathering they start is
    /// still on its way: the next draws (`hints()` → `want`) start no other.
    #[test]
    fn stale_kept_facts_start_one_gathering_for_many_draws() {
        let dir = std::env::temp_dir().join(format!("nova-brain-hints-stale-{}", std::process::id()));
        let path = dir.join("brain-hints.json");
        let old = SystemTime::now() - Duration::from_secs(600);
        cache::write(&path, Path::new("/p"), &Facts { upgradable: 2, ..Facts::default() }, old);
        let (go, held) = channel();
        let probe = Arc::new(Held { asked: Default::default(), go: std::sync::Mutex::new(held) });
        let (woke, woken) = channel();
        let wake: Waker = Arc::new(move || {
            let _ = woke.send(());
        });
        let mut h = Hints { kept: Some(path.clone()), ..Hints::with_probe(probe.clone()) };
        h.want("/p", &wake);
        woken.recv_timeout(nova_jobs::PATIENCE).expect("the kept facts come");
        assert!(h.pump(), "the kept facts are shown");
        // Four more draws while the gathering is on its way.
        for _ in 0..4 {
            h.want("/p", &wake);
        }
        drop(go);
        nova_jobs::rest(&wake);
        let n = probe.asked.load(std::sync::atomic::Ordering::SeqCst);
        let _ = std::fs::remove_dir_all(dir);
        assert_eq!(n, 1, "the machine was asked {n} times at once");
    }
}
