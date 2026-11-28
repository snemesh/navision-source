// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! [`FileWatch`] on Linux's inotify. One thread waits on inotify,
//! watching the folders the files are in (a save by rename replaces the
//! file, so a watch on the file itself would go with it — as `notify` and
//! watchman watch the folder too); changes are gathered for a moment, so
//! a tool writing a file in many pieces makes one report. A folder that is
//! gone (a branch switched away) is waited for by a watch on the nearest
//! folder above it that exists, so its return is an event too: nothing is
//! ever polled. The thread runs only while files are open: it starts with
//! the first and ends with the last. Looking files up on the disk (links,
//! folders) is the thread's, never the window's.

use super::FileWatch;
use nova_app::Waker;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};

/// How long changes are gathered before they are reported. Why: a tool
/// writes a file in pieces (truncate, writes, close, chmod) and `git
/// checkout` touches many; one report reads the file once. What it costs:
/// a change shows this much later — short of what a person notices, and
/// nothing is cut off by it: on a busy machine events wait in the kernel's
/// queue and are all read; one that overflows it reports every file.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const SETTLE_MS: u64 = 120;

/// The running thread: the files it is to watch go in, changed ones come out.
struct Thread {
    tx: Sender<Vec<PathBuf>>,
    #[cfg(target_os = "linux")]
    kick: std::sync::Arc<std::os::fd::OwnedFd>,
}

pub struct Inotify {
    wake: Waker,
    thread: Option<Thread>,
    out: Sender<PathBuf>,
    changed: Receiver<PathBuf>,
    /// The files watched now, to send only a change of them.
    files: Vec<PathBuf>,
}

impl Inotify {
    pub fn new(wake: Waker) -> Self {
        let (out, changed) = mpsc::channel();
        Self { wake, thread: None, out, changed, files: Vec::new() }
    }
}

impl FileWatch for Inotify {
    fn set(&mut self, mut files: Vec<PathBuf>) {
        files.sort();
        files.dedup();
        if files == self.files {
            return;
        }
        self.files = files.clone();
        if files.is_empty() {
            // The thread wakes up, finds its channel closed and ends.
            self.stop();
            return;
        }
        if self.thread.is_none() {
            self.thread = self.start();
        }
        if let Some(t) = &self.thread {
            if t.tx.send(files).is_ok() {
                t.kick();
            }
        }
    }

    fn changed(&mut self) -> Vec<PathBuf> {
        let mut all: Vec<PathBuf> = self.changed.try_iter().collect();
        all.sort();
        all.dedup();
        all
    }
}

impl Inotify {
    fn stop(&mut self) {
        if let Some(t) = self.thread.take() {
            drop(t.tx);
            #[cfg(target_os = "linux")]
            linux::kick(&t.kick);
        }
    }

    #[cfg(target_os = "linux")]
    fn start(&self) -> Option<Thread> {
        let (tx, rx) = mpsc::channel();
        let kick = linux::start(rx, self.out.clone(), self.wake.clone())?;
        Some(Thread { tx, kick })
    }

    #[cfg(not(target_os = "linux"))]
    fn start(&self) -> Option<Thread> {
        let _ = (&self.out, &self.wake);
        None
    }
}

impl Thread {
    fn kick(&self) {
        #[cfg(target_os = "linux")]
        linux::kick(&self.kick);
    }
}

impl Drop for Inotify {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::collections::{HashMap, HashSet};
    use std::ffi::{CString, OsString};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::path::Path;
    use std::sync::{mpsc::TryRecvError, Arc};
    use std::time::{Duration, Instant};

    /// What happens to a file in a folder: written, made, replaced by a
    /// rename, deleted or renamed away, its mode or times changed.
    const MASK: u32 = libc::IN_CLOSE_WRITE | libc::IN_MODIFY | libc::IN_CREATE | libc::IN_MOVED_TO | libc::IN_MOVED_FROM | libc::IN_DELETE | libc::IN_ATTRIB | libc::IN_DELETE_SELF | libc::IN_MOVE_SELF | libc::IN_ONLYDIR;

    /// Start the thread; returns the descriptor that wakes it.
    pub fn start(rx: Receiver<Vec<PathBuf>>, out: Sender<PathBuf>, wake: Waker) -> Option<Arc<OwnedFd>> {
        // Safety: plain syscalls; the results are checked and owned below.
        let (ifd, efd) = unsafe { (libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC), libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC)) };
        if ifd < 0 || efd < 0 {
            tracing::warn!("editor: no inotify, files changed on the disk are noticed only on a save");
            // Safety: closes only what was opened just now.
            unsafe {
                if ifd >= 0 {
                    libc::close(ifd);
                }
                if efd >= 0 {
                    libc::close(efd);
                }
            }
            return None;
        }
        // Safety: both descriptors were just created and are owned here only.
        let (ifd, efd) = unsafe { (OwnedFd::from_raw_fd(ifd), Arc::new(OwnedFd::from_raw_fd(efd))) };
        let thread_efd = efd.clone();
        let spawned = std::thread::Builder::new().name("nova-editor-watch".into()).spawn(move || run(&ifd, &thread_efd, &rx, &out, &wake));
        match spawned {
            Ok(_) => Some(efd),
            Err(err) => {
                tracing::warn!(%err, "editor: cannot start the file watcher");
                None
            }
        }
    }

    pub fn kick(fd: &OwnedFd) {
        let one = 1u64.to_ne_bytes();
        // Safety: writes 8 bytes from a valid buffer to an eventfd.
        unsafe { libc::write(fd.as_raw_fd(), one.as_ptr().cast(), one.len()) };
    }

    /// Files by their name in a folder, as the window knows them (a file
    /// seen through a link is in two folders).
    type Names = HashMap<OsString, Vec<PathBuf>>;

    /// The watches of the folders the files are in, and of the folders
    /// above those that are gone.
    #[derive(Default)]
    struct Watches {
        /// Per watch: its folder and the files in it it is for (none: it
        /// only waits for a lost folder below to come back).
        wds: HashMap<i32, (PathBuf, Names)>,
        /// Folders of open files that are not there.
        lost: HashMap<PathBuf, Names>,
    }

    impl Watches {
        /// Watch the folders of exactly `files` from now on.
        fn set(&mut self, ifd: &OwnedFd, files: &[PathBuf]) {
            let mut want: HashMap<PathBuf, Names> = HashMap::new();
            for f in files {
                // The file as named and, through links, the file itself.
                let mut places = vec![f.clone()];
                if let Some(real) = std::fs::canonicalize(f).ok().filter(|r| r != f) {
                    places.push(real);
                }
                for p in places {
                    if let (Some(dir), Some(name)) = (p.parent(), p.file_name()) {
                        want.entry(dir.to_path_buf()).or_default().entry(name.to_os_string()).or_default().push(f.clone());
                    }
                }
            }
            for entry in self.wds.values_mut() {
                entry.1.clear();
            }
            self.lost.clear();
            for (dir, names) in want {
                if !self.add(ifd, &dir, names.clone()) {
                    self.lost.insert(dir, names);
                }
            }
            let _ = self.tidy(ifd);
        }

        /// Watch `dir` for `names` (a folder already watched — another
        /// path to it — gets them added). False when it cannot be watched.
        fn add(&mut self, ifd: &OwnedFd, dir: &Path, names: Names) -> bool {
            let Ok(c) = CString::new(dir.as_os_str().as_bytes()) else { return false };
            // Safety: a valid C string and our own inotify descriptor.
            let wd = unsafe { libc::inotify_add_watch(ifd.as_raw_fd(), c.as_ptr(), MASK) };
            if wd < 0 {
                return false;
            }
            let entry = self.wds.entry(wd).or_insert_with(|| (dir.to_path_buf(), Names::new()));
            for (name, files) in names {
                entry.1.entry(name).or_default().extend(files);
            }
            true
        }

        /// The nearest folder above a lost one that is there is watched,
        /// so the lost one's return is an event; watches nothing needs
        /// any more go. True when a new watch went up.
        fn tidy(&mut self, ifd: &OwnedFd) -> bool {
            let mut above: HashSet<PathBuf> = HashSet::new();
            let mut raised = false;
            for dir in self.lost.keys().cloned().collect::<Vec<_>>() {
                for up in dir.ancestors().skip(1) {
                    let watched = self.wds.values().any(|(d, _)| d == up);
                    if watched || self.add(ifd, up, Names::new()) {
                        raised |= !watched;
                        above.insert(up.to_path_buf());
                        break;
                    }
                }
            }
            self.wds.retain(|wd, (dir, names)| {
                let keep = !names.is_empty() || above.contains(dir);
                if !keep {
                    // Safety: removes a watch of our own inotify descriptor.
                    unsafe { libc::inotify_rm_watch(ifd.as_raw_fd(), *wd) };
                }
                keep
            });
            raised
        }

        /// Something changed while folders are lost: watch those that are
        /// back (their files changed), and wait for the rest further down
        /// as their folders come.
        fn retry(&mut self, ifd: &OwnedFd, dirty: &mut HashSet<PathBuf>) {
            // Again while one comes back or a new watch above went up: a
            // folder made between a failed look and that watch (`mkdir -p
            // a/b`) is not missed. Ends: each pass adds a watch or a
            // folder, and there are as many as the paths have levels.
            loop {
                let mut back = false;
                for (dir, names) in std::mem::take(&mut self.lost) {
                    if self.add(ifd, &dir, names.clone()) {
                        dirty.extend(names.into_values().flatten());
                        back = true;
                    } else {
                        self.lost.insert(dir, names);
                    }
                }
                let raised = self.tidy(ifd);
                if !back && !raised {
                    return;
                }
            }
        }

        /// The folder of watch `wd` is gone: its files changed, and its
        /// return is waited for.
        fn drop_watch(&mut self, ifd: &OwnedFd, wd: i32, dirty: &mut HashSet<PathBuf>) {
            if let Some((dir, names)) = self.wds.remove(&wd) {
                if !names.is_empty() {
                    dirty.extend(names.values().flatten().cloned());
                    self.lost.insert(dir, names);
                }
            }
            let _ = self.tidy(ifd);
        }

        /// Every file watched (the kernel's queue overflowed: anything may
        /// have changed).
        fn all(&self) -> impl Iterator<Item = &PathBuf> {
            self.wds.values().map(|e| &e.1).chain(self.lost.values()).flat_map(|n| n.values().flatten())
        }
    }

    fn run(ifd: &OwnedFd, efd: &OwnedFd, rx: &Receiver<Vec<PathBuf>>, out: &Sender<PathBuf>, wake: &Waker) {
        let mut w = Watches::default();
        let mut dirty: HashSet<PathBuf> = HashSet::new();
        let mut settle: Option<Instant> = None;
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            // Asleep until an event or the window; awake on a timer only
            // while changes are being gathered.
            let timeout = settle.map_or(-1, |t| t.saturating_duration_since(Instant::now()).as_millis() as i32);
            let mut fds = [libc::pollfd { fd: ifd.as_raw_fd(), events: libc::POLLIN, revents: 0 }, libc::pollfd { fd: efd.as_raw_fd(), events: libc::POLLIN, revents: 0 }];
            // Safety: `fds` is a valid array of two pollfd.
            unsafe { libc::poll(fds.as_mut_ptr(), 2, timeout) };
            if fds[1].revents != 0 {
                let mut n = [0u8; 8];
                // Safety: reads 8 bytes into a valid buffer.
                unsafe { libc::read(efd.as_raw_fd(), n.as_mut_ptr().cast(), n.len()) };
                let mut latest = None;
                loop {
                    match rx.try_recv() {
                        Ok(files) => latest = Some(files),
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => return,
                    }
                }
                if let Some(files) = latest {
                    w.set(ifd, &files);
                }
            }
            let before = dirty.len();
            if fds[0].revents != 0 && read_events(ifd, &mut buf, &mut w, &mut dirty) && !w.lost.is_empty() {
                w.retry(ifd, &mut dirty);
            }
            if dirty.len() > before {
                settle.get_or_insert_with(|| Instant::now() + Duration::from_millis(SETTLE_MS)); // why: at SETTLE_MS
            }
            if settle.is_some_and(|t| Instant::now() >= t) {
                settle = None;
                for f in dirty.drain() {
                    if out.send(f).is_err() {
                        return;
                    }
                }
                wake();
            }
        }
    }

    /// Read every pending event; the files they touched go to `dirty`.
    /// True when there was any.
    fn read_events(ifd: &OwnedFd, buf: &mut [u8], w: &mut Watches, dirty: &mut HashSet<PathBuf>) -> bool {
        let head = std::mem::size_of::<libc::inotify_event>();
        let mut any = false;
        loop {
            // Safety: reads into a valid buffer of `buf.len()` bytes.
            let n = unsafe { libc::read(ifd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                return any;
            }
            any = true;
            let mut at = 0;
            while at + head <= n as usize {
                // Safety: the kernel wrote whole events; read unaligned.
                let ev: libc::inotify_event = unsafe { std::ptr::read_unaligned(buf[at..].as_ptr().cast()) };
                let name_bytes = &buf[at + head..at + head + ev.len as usize];
                let name = OsString::from_vec(name_bytes.iter().copied().take_while(|&b| b != 0).collect());
                at += head + ev.len as usize;
                if ev.mask & libc::IN_Q_OVERFLOW != 0 {
                    let all: Vec<PathBuf> = w.all().cloned().collect();
                    dirty.extend(all);
                    continue;
                }
                if ev.mask & (libc::IN_DELETE_SELF | libc::IN_MOVE_SELF | libc::IN_IGNORED) != 0 {
                    if ev.mask & libc::IN_IGNORED == 0 {
                        // Safety: removes a watch of our own inotify descriptor.
                        unsafe { libc::inotify_rm_watch(ifd.as_raw_fd(), ev.wd) };
                    }
                    w.drop_watch(ifd, ev.wd, dirty);
                    continue;
                }
                if let Some(files) = w.wds.get(&ev.wd).and_then(|(_, names)| names.get(&name)) {
                    dirty.extend(files.iter().cloned());
                }
            }
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-editor-watch-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// How long a report may take on a loaded machine.
    const PATIENCE: Duration = Duration::from_secs(30);

    /// Change `file` with `change` until a report names it: the watch is
    /// added on the thread, so a change made before that is not seen.
    fn reported(w: &mut Inotify, file: &PathBuf, change: impl Fn(u32)) -> bool {
        let until = Instant::now() + PATIENCE;
        for n in 0.. {
            if Instant::now() >= until {
                return false;
            }
            change(n);
            // Several settle windows (SETTLE_MS) for one change to be reported
            // before it is made again; PATIENCE bounds the whole wait.
            let wait = Instant::now() + Duration::from_millis(SETTLE_MS * 4);
            while Instant::now() < wait {
                if w.changed().contains(file) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(10)); // a look between polls of the test's watcher, not a wait
            }
        }
        false
    }

    #[test]
    fn writes_replacements_and_deletions_of_open_files_are_reported() {
        let d = tmp("files");
        let (a, b) = (d.join("a.rs"), d.join("b.rs"));
        fs::write(&a, "1").unwrap();
        fs::write(&b, "1").unwrap();
        let mut w = Inotify::new(Arc::new(|| {}));
        w.set(vec![a.clone()]);
        assert!(reported(&mut w, &a, |n| fs::write(&a, n.to_string()).unwrap()), "written in place");
        assert!(
            reported(&mut w, &a, |n| {
                let tmp = d.join(".a.rs.tmp");
                fs::write(&tmp, format!("r{n}")).unwrap();
                fs::rename(&tmp, &a).unwrap();
            }),
            "replaced by a rename"
        );
        // Another file in the folder is not reported.
        fs::write(&b, "2").unwrap();
        std::thread::sleep(Duration::from_millis(SETTLE_MS * 3));
        assert!(!w.changed().contains(&b));
        assert!(reported(&mut w, &a, |_| { let _ = fs::remove_file(&a); }), "deleted");
        w.set(vec![]);
        assert!(w.thread.is_none(), "no files: no thread");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_file_through_a_link_and_a_folder_made_again_are_watched() {
        let d = tmp("link");
        let real = d.join("real");
        fs::create_dir(&real).unwrap();
        fs::write(real.join("x.txt"), "1").unwrap();
        let link = d.join("x.txt");
        std::os::unix::fs::symlink(real.join("x.txt"), &link).unwrap();
        let mut w = Inotify::new(Arc::new(|| {}));
        w.set(vec![link.clone()]);
        assert!(reported(&mut w, &link, |n| fs::write(real.join("x.txt"), n.to_string()).unwrap()), "the file the link points to");
        let sub = d.join("sub");
        fs::create_dir(&sub).unwrap();
        let f = sub.join("f.md");
        fs::write(&f, "1").unwrap();
        w.set(vec![f.clone()]);
        assert!(reported(&mut w, &f, |n| fs::write(&f, n.to_string()).unwrap()));
        fs::remove_dir_all(&sub).unwrap();
        assert!(
            reported(&mut w, &f, |n| {
                let _ = fs::create_dir(&sub);
                fs::write(&f, n.to_string()).unwrap();
            }),
            "the folder deleted and made again"
        );
        // Two levels gone and made again at once.
        let deep = d.join("x/y");
        fs::create_dir_all(&deep).unwrap();
        let g = deep.join("g.rs");
        fs::write(&g, "1").unwrap();
        w.set(vec![g.clone()]);
        assert!(reported(&mut w, &g, |n| fs::write(&g, n.to_string()).unwrap()));
        fs::remove_dir_all(d.join("x")).unwrap();
        assert!(
            reported(&mut w, &g, |n| {
                let _ = fs::create_dir_all(&deep);
                fs::write(&g, n.to_string()).unwrap();
            }),
            "two folders made again: the file is watched again"
        );
        fs::remove_dir_all(d).unwrap();
    }
}
