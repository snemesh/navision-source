// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The test browser of this `nova-mcp`: at most one open at a time, and
//! the journal of the last one kept after it closes (a session that closed
//! the browser before `test_finish` still gets its section). Opening starts
//! it through a [`Launcher`], waits for its DevTools port and follows it;
//! closing asks it to close and removes its throwaway profile. Its window
//! is found as it opens and brought to the front ([`window`]). As a test
//! session's [`Witness`], it adds the browser's errors to the report.

use super::{
    client::{close_browser, now_ms, Client, Shared, LET_GO},
    journal::Journal,
    launch::{self, Launcher},
    report,
    signin::{self, Profile, Taken},
    window::{self, Screen},
};
use crate::tools::test::{Section, Span, Witness};
use nova_watch::folder::Folder;
use std::{
    path::PathBuf,
    sync::{atomic::AtomicU64, atomic::Ordering, Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

/// How long the browser may take to mark its profile as in use (its
/// `SingletonLock`, among the first things it does): one that has not by
/// then did not start.
const LOCK_WAIT: Duration = Duration::from_secs(60);
/// How long a browser that holds its profile may take to open DevTools:
/// seconds, tens of them on a machine busy with a build; alive and silent
/// this long, it is hung.
const PORT_PATIENCE: Duration = Duration::from_secs(180);
/// How often a starting browser that changes nothing in its profile is
/// looked at (it may have crashed).
const ALIVE_EVERY: Duration = Duration::from_secs(1);
/// How long a hung or closing browser has to go after SIGTERM.
const TERM_WAIT: Duration = Duration::from_secs(10);
/// How long opening waits for the first tab to be followed.
const FIRST_TAB: Duration = Duration::from_secs(5);
/// How long a closing browser may take to go.
const CLOSE_WAIT: Duration = Duration::from_secs(10);
/// Profiles younger than this are never swept (see [`launch::sweep`]).
const SWEEP_AGE: Duration = Duration::from_secs(120);

/// An open browser.
struct Open {
    name: &'static str,
    profile: PathBuf,
    /// The browser's process, when its profile lock told.
    pid: Option<u32>,
    port: u16,
    path: String,
    /// Its window, when it was seen to open.
    window: Option<u64>,
    /// It holds a copy of the user's sign-ins.
    user: bool,
    shared: Arc<Shared>,
    client: Client,
}

#[derive(Default)]
struct State {
    open: Option<Open>,
    /// The journal of the browser open now, else of the last one.
    journal: Option<Arc<Shared>>,
}

/// What `open` did.
pub struct Opened {
    pub name: &'static str,
    pub profile: PathBuf,
    pub port: u16,
    /// The first tab's address, once followed.
    pub tab: Option<String>,
    /// Its window, brought to the front, when it was seen to open.
    pub window: Option<u64>,
    /// Old profiles removed on the way.
    pub swept: usize,
    /// The user's sign-ins it was given ([`Profile::User`]).
    pub signed_in: Option<Taken>,
}

/// The open browser, as `web_page` tells it.
pub struct About {
    pub name: &'static str,
    pub port: u16,
    pub profile: PathBuf,
    pub window: Option<u64>,
    /// It holds a copy of the user's sign-ins.
    pub user: bool,
}

/// What `close` did.
pub struct Closed {
    pub name: &'static str,
    /// The browser had gone already (its window closed).
    pub gone_before: bool,
    pub profile_removed: bool,
    pub profile: PathBuf,
    /// It did not close when asked and was ended with signals: how.
    pub ended: Option<crate::process::Ended>,
}

pub struct Eyes {
    launcher: Box<dyn Launcher>,
    screen: Box<dyn Screen>,
    root: PathBuf,
    state: Mutex<State>,
    /// One open or close at a time; they wait seconds for the browser.
    busy: Mutex<()>,
    ids: AtomicU64,
}

impl Eyes {
    pub fn new(launcher: Box<dyn Launcher>, root: PathBuf) -> Self {
        Self { launcher, screen: Box::new(window::Unseen), root, state: Mutex::default(), busy: Mutex::new(()), ids: AtomicU64::new(1) }
    }

    /// Its windows on `screen` (none seen without one).
    pub fn on(mut self, screen: Box<dyn Screen>) -> Self {
        self.screen = screen;
        self
    }

    /// On this desktop: started by the compositor, profiles in the cache.
    pub fn nova() -> Self {
        Self::new(Box::new(launch::Nova), launch::root()).on(Box::new(window::Nova))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The journal of the open browser (`true`), else of the last one.
    pub fn journal(&self) -> Option<(Arc<Shared>, bool)> {
        let s = self.state();
        let open = s.open.as_ref().is_some_and(|o| o.shared.journal().ended.is_none());
        s.journal.clone().map(|j| (j, open))
    }

    /// The open browser.
    pub fn describe(&self) -> Option<About> {
        self.state().open.as_ref().filter(|o| o.shared.journal().ended.is_none()).map(|o| About { name: o.name, port: o.port, profile: o.profile.clone(), window: o.window, user: o.user })
    }

    /// Where window `id` stands now, for the model; `None` when the
    /// desktop does not answer.
    pub fn standing(&self, id: u64) -> Option<String> {
        let (windows, outputs) = self.screen.windows().ok()?;
        Some(window::standing(id, &windows, &outputs).say(id))
    }

    /// Start `browser` at `url` with a fresh profile — empty, or with a copy
    /// of the user's sign-ins — and follow it.
    pub fn open(&self, browser: &str, url: &str, kind: Profile) -> Result<Opened, String> {
        let _busy = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        let url = launch::address(url)?;
        let program = launch::program(browser)?;
        if let Some(o) = self.state().open.as_ref() {
            if o.shared.journal().ended.is_none() {
                return Err(format!("A test browser is open already ({}, profile {}): browser_close it first.", o.name, o.profile.display()));
            }
        }
        // The last one went by itself (its window closed): forget it; its
        // thread clears its profile.
        self.state().open = None;
        let swept = launch::sweep(&self.root, SWEEP_AGE);
        let id = format!("{}-{}-{}", now_ms(), std::process::id(), self.ids.fetch_add(1, Ordering::Relaxed));
        let profile = launch::profile(&self.root, &id)?;
        let signed_in = match kind {
            Profile::Test => None,
            Profile::User => Some(signin::take(&signin::user_data(&program), &profile).inspect_err(|_| {
                let _ = std::fs::remove_dir_all(&profile);
            })?),
        };
        let user = signed_in.as_ref().map(|t| launch::Signed::new(&t.profile));
        let name = if program.to_string_lossy().contains("chromium") { "Chromium" } else { "Google Chrome" };
        // Watch before starting: neither the port file nor the window can
        // be missed. A desktop that cannot be watched only costs the window.
        let folder = Folder::watch(&profile);
        let arrivals = self.screen.watch().ok();
        let opened_ms = now_ms();
        // After `watch`: its connection opened the testing desktop if need
        // be, so the target — and with it whether the browser is caged — is known.
        if let Err(e) = self.launcher.launch(&launch::command(&program, &profile, &url, launch::caged(), user.as_ref())) {
            let _ = std::fs::remove_dir_all(&profile);
            return Err(e);
        }
        let (port, path) = match devtools_port(&folder, &profile) {
            Ok(found) => found,
            Err(why) => {
                // A browser that is there but hung is ended: its profile is ours.
                let ended = launch::holder(&profile).map(|pid| format!(" It was ended ({:?}).", crate::process::end(pid, TERM_WAIT))).unwrap_or_default();
                if !launch::locked(&profile) || !launch::alive(&profile) {
                    let _ = std::fs::remove_dir_all(&profile);
                }
                return Err(format!("{name} {why} ({}).{ended}", program.display()));
            }
        };
        // The browser's process, from its profile lock: its profile is
        // removed once it has exited.
        let pid = launch::holder(&profile);
        let shared = Shared::new(Journal::new(opened_ms));
        let client = Client::follow(port, &path, shared.clone(), profile.clone(), pid).inspect_err(|_| {
            if !launch::locked(&profile) {
                let _ = std::fs::remove_dir_all(&profile);
            }
        })?;
        shared.wait(FIRST_TAB, |j| !j.pages.is_empty() && j.active().is_some_and(|p| !p.url.is_empty()));
        let tab = shared.journal().active().map(|p| p.url.clone());
        // The compositor focuses a new window, but the user may have
        // clicked elsewhere since: the hands need it on top. The window
        // opens about when DevTools do, however long that took.
        let window = arrivals.and_then(|mut a| window::first(&mut *a, pid, Instant::now() + window::WINDOW_WAIT));
        let window = window.filter(|&id| self.screen.front(id).is_ok());
        let mut s = self.state();
        s.journal = Some(shared.clone());
        let user = signed_in.is_some();
        s.open = Some(Open { name, profile: profile.clone(), pid, port, path, window, user, shared, client });
        Ok(Opened { name, profile, port, tab, window, swept, signed_in })
    }

    /// Close the browser and remove its profile.
    pub fn close(&self) -> Result<Closed, String> {
        let _busy = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        let open = self.state().open.take().ok_or("No test browser is open (browser_open starts one).")?;
        let gone_before = open.shared.journal().ended.is_some();
        if !gone_before {
            // Not answering is fine too: the wait below decides.
            let _ = close_browser(open.port, &open.path);
        }
        open.client.end(&open.shared, CLOSE_WAIT);
        let mut profile_removed = launch::clear(&open.profile, open.pid, LET_GO);
        // Still running after Browser.close and all that time: hung.
        let ended = match open.pid.filter(|_| !profile_removed && launch::holder(&open.profile).is_some()) {
            Some(pid) => {
                let how = crate::process::end(pid, TERM_WAIT);
                profile_removed = launch::clear(&open.profile, None, LET_GO);
                Some(how)
            }
            None => None,
        };
        Ok(Closed { name: open.name, gone_before, profile_removed, profile: open.profile, ended })
    }
}

/// Where the browser starting with `profile` opened DevTools, waiting as
/// long as it is alive: first for it to take its profile ([`LOCK_WAIT`]),
/// then, while it holds it, for the port ([`PORT_PATIENCE`]). Every change
/// in the profile folder wakes the wait. Why not, in words after its name.
fn devtools_port(folder: &Folder, profile: &std::path::Path) -> Result<(u16, String), String> {
    let port_file = profile.join("DevToolsActivePort");
    let port = || std::fs::read_to_string(&port_file).ok().and_then(|t| nova_devtools::active_port(&t));
    // Some(Ok(port)) found, Some(Err(())) it took its profile.
    match folder.until(LOCK_WAIT, || port().map(Ok).or_else(|| launch::locked(profile).then_some(Err(())))) {
        Some(Ok(found)) => return Ok(found),
        Some(Err(())) => {}
        None => return Err(format!("did not start: it had not taken its profile {} s after NovaOS was asked to start it (is NovaOS running, and does the browser start?)", LOCK_WAIT.as_secs())),
    }
    // A crash may change nothing in the folder: whether it runs is also
    // looked at every [`ALIVE_EVERY`] while it starts.
    let until = Instant::now() + PORT_PATIENCE;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        match folder.until(left.min(ALIVE_EVERY), || port().map(Ok).or_else(|| (!launch::alive(profile)).then_some(Err(())))) {
            Some(Ok(found)) => return Ok(found),
            Some(Err(())) => return Err("exited before it opened DevTools (a crash, or another browser took the address)".into()),
            None if left.is_zero() => return Err(format!("runs but did not open DevTools in {} s: it is hung", PORT_PATIENCE.as_secs())),
            None => {}
        }
    }
}

impl Witness for Eyes {
    fn section(&self, span: &Span) -> Option<Section> {
        let (shared, _) = self.journal()?;
        let j = shared.journal();
        report::section(&j, span)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// Writes the port file as a browser would, without one.
    struct Fake {
        argv: Mutex<Vec<Vec<String>>>,
        write: bool,
    }

    impl Launcher for Fake {
        fn launch(&self, argv: &[String]) -> Result<(), String> {
            self.argv.lock().unwrap().push(argv.to_vec());
            if self.write {
                let dir = argv.iter().find_map(|a| a.strip_prefix("--user-data-dir=")).unwrap().to_string();
                std::fs::write(Path::new(&dir).join("DevToolsActivePort"), "1\n/devtools/browser/x\n").unwrap();
            }
            Ok(())
        }
    }

    fn root(name: &str) -> PathBuf {
        let r = std::env::temp_dir().join(format!("nova-mcp-eyes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&r);
        r
    }

    #[test]
    fn nothing_open_says_so() {
        let eyes = Eyes::new(Box::new(Fake { argv: Mutex::default(), write: false }), root("none"));
        assert!(eyes.journal().is_none() && eyes.describe().is_none());
        assert!(eyes.close().err().unwrap().contains("browser_open"));
        let span = Span { begun_ms: 0, end_ms: 1, steps: vec![(0, String::new())] };
        assert!(eyes.section(&span).is_none(), "no browser, no section");
    }

    #[test]
    fn bad_addresses_never_start_a_browser() {
        let fake = Box::new(Fake { argv: Mutex::default(), write: false });
        let eyes = Eyes::new(fake, root("bad"));
        assert!(eyes.open("chrome", "--disable-web-security", Profile::Test).is_err());
        assert!(eyes.open("firefox", "http://x/", Profile::Test).is_err());
    }

    #[test]
    fn a_port_nobody_listens_on_fails_and_cleans_up() {
        if launch::program("chrome").is_err() {
            return;
        }
        let r = root("deaf");
        let eyes = Eyes::new(Box::new(Fake { argv: Mutex::default(), write: true }), r.clone());
        // Port 1: the port file is read, but nothing answers there.
        let err = eyes.open("chrome", "http://localhost:8000/", Profile::Test).err().unwrap();
        assert!(err.contains("DevTools on port 1"), "{err}");
        assert!(eyes.describe().is_none());
        assert_eq!(std::fs::read_dir(&r).unwrap().count(), 0, "the profile is removed");
        let _ = std::fs::remove_dir_all(&r);
    }

    /// Starts the browser headless, here, instead of a window on the desktop.
    struct Headless;

    impl Launcher for Headless {
        fn launch(&self, argv: &[String]) -> Result<(), String> {
            let args = argv[1..].iter().filter(|a| !a.starts_with("--ozone-platform"));
            std::process::Command::new(&argv[0])
                .args(args)
                .arg("--headless=new")
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map(drop)
                .map_err(|e| e.to_string())
        }
    }

    /// The whole path against a real Chrome, headless, and a page served by
    /// `python3 -m http.server` that logs an error, throws, and fetches a
    /// file that is not there: `cargo test -p nova-mcp -- --ignored live`.
    #[test]
    #[ignore = "starts Google Chrome headless and python3"]
    fn live_headless_chrome_is_watched() {
        use std::io::{BufRead, BufReader};
        let site = root("live-site");
        std::fs::create_dir_all(&site).unwrap();
        std::fs::write(
            site.join("index.html"),
            "<!doctype html><meta charset=utf-8><title>Живая проверка</title><script>console.error('nova-live-error', 42); fetch('/missing.json'); setTimeout(() => { throw new Error('nova-live-throw') }, 200);</script>",
        )
        .unwrap();
        let mut server = std::process::Command::new("python3")
            .args(["-u", "-m", "http.server", "0", "--bind", "127.0.0.1", "--directory"])
            .arg(&site)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(server.stdout.take().unwrap()).read_line(&mut line).unwrap();
        let port: u16 = line.split(" port ").nth(1).and_then(|r| r.split_whitespace().next()).unwrap().parse().unwrap();
        let profiles = root("live-profiles");
        let eyes = Eyes::new(Box::new(Headless), profiles.clone());
        let begun = now_ms();
        let opened = eyes.open("chrome", &format!("http://127.0.0.1:{port}/"), Profile::Test).unwrap();
        println!("opened {} port {} tab {:?}", opened.name, opened.port, opened.tab);
        assert!(eyes.open("chrome", "about:blank", Profile::Test).err().unwrap().contains("open already"));
        let (shared, open) = eyes.journal().unwrap();
        assert!(open);
        let seen = shared.wait(Duration::from_secs(15), |j| {
            // (Headless Chrome leaves a tab's title at its host, so the
            // title is not checked.)
            let tab = j.active().is_some_and(|p| p.load == super::super::journal::Load::Complete);
            // The first load's 404 ends before the tab is followed or after:
            // a network row, or the browser's replayed «Failed to load
            // resource».
            let missing = j.failures.iter().any(|e| e.url.ends_with("/missing.json") && e.status == Some(404))
                || j.console.iter().any(|e| e.place.as_deref().is_some_and(|p| p.ends_with("/missing.json")) && e.text.contains("404"));
            tab && missing && j.console.iter().any(|e| e.text.contains("nova-live-error")) && j.console.iter().any(|e| e.text.contains("nova-live-throw"))
        });
        {
            let j = shared.journal();
            for e in j.console.iter() {
                println!("console {:?} {:?} {} {:?} page {}", e.level, e.source, e.text, e.place, e.page);
            }
            for e in j.traffic.iter() {
                println!("network {:?} {} {}", e.method, e.url, e.result());
            }
            for p in &j.pages {
                println!("page {} «{}» {:?}", p.url, p.title, p.load);
            }
            assert!(seen, "the console error, the exception, the 404, the title and the load state are all seen");
        }
        let span = Span { begun_ms: begun, end_ms: now_ms() - begun, steps: vec![(0, String::new()), (0, "Открыть страницу".into())] };
        let section = eyes.section(&span).unwrap();
        println!("{}", section.markdown);
        assert!(section.markdown.contains("nova-live-error") && section.markdown.contains("nova-live-throw") && section.markdown.contains("missing.json"), "{}", section.markdown);
        let closed = eyes.close().unwrap();
        assert!(!closed.gone_before && closed.profile_removed, "closed and its profile removed");
        std::thread::sleep(Duration::from_secs(1));
        assert!(!opened.profile.exists(), "the browser wrote nothing into it after it was removed");
        assert!(eyes.journal().is_some_and(|(_, open)| !open), "what it saw stays readable");
        let _ = server.kill();
        let _ = server.wait();
        let _ = std::fs::remove_dir_all(&site);
        let _ = std::fs::remove_dir_all(&profiles);
    }
}
