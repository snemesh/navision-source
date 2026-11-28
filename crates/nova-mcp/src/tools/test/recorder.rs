// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The running test session of this `nova-mcp`: at most one, shared by the
//! calls' threads behind a mutex. It opens the session folder, hears every
//! gesture of the hands (as their [`Watcher`]), takes the pictures and at
//! the end writes the report, with a section from each [`Witness`].
//!
//! The picture after a gesture is taken on a thread of its own once the
//! screen settles, so the hands answer at once; `finish` waits for those
//! still being taken. The video ([`super::video`]) records from the start
//! to the picture after; `finish` stops it and makes its player. Disk and
//! compositor are never touched with the lock held.

use super::{
    desk::{mark_in_place, to_picture, Clock, Desk, Nova, SystemClock},
    folder, report,
    session::{Capture, Kind, Outcome, Plan, Session},
    video::{self, Recording},
    witness::{Span, Witness},
};
use crate::{
    host::Target,
    tools::{agent_desk::Hold, input::Watcher, manner::Human},
};
use nova_ipc::GestureOutcome;
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Condvar, Mutex, MutexGuard,
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Pictures after gestures a session takes at most: a long session does
/// not fill the disk; notes still get theirs.
pub const MAX_STEP_SHOTS: usize = 400;
/// How long `finish` waits for pictures still being taken: a backstop,
/// as each is bounded by the control socket's own limits (a settle of a
/// few seconds, a screenshot's reply) and ends well before; past it the
/// report says how many are missing.
const FINISH_WAIT: Duration = Duration::from_secs(300);
const NONE: &str = "No test session is running: test_start one first.";

/// The session under way and where it is kept.
struct Active {
    /// Tells a picture of an older session from one of this.
    id: u64,
    session: Session,
    folder: PathBuf,
    /// The desktop it started on: its pictures and video are of it.
    on: Target,
    /// The clock's reading at the start.
    begun: u64,
    /// The wall clock at the start, ms since the epoch: where witnesses
    /// place what they saw.
    wall_ms: u64,
    step_shots: usize,
    /// The video being recorded, and when it began (ms into the session).
    video: Option<(Box<dyn Recording>, u64)>,
}

/// Pictures being taken on their threads.
#[derive(Default)]
struct Pending {
    count: Mutex<usize>,
    done: Condvar,
}

impl Pending {
    fn add(&self) {
        *self.count.lock().unwrap_or_else(|e| e.into_inner()) += 1;
    }

    fn sub(&self) {
        let mut n = self.count.lock().unwrap_or_else(|e| e.into_inner());
        *n = n.saturating_sub(1);
        self.done.notify_all();
    }

    /// Until none is left or `limit` passes → how many are left.
    fn wait(&self, limit: Duration) -> usize {
        let n = self.count.lock().unwrap_or_else(|e| e.into_inner());
        let (n, _) = self.done.wait_timeout_while(n, limit, |n| *n > 0).unwrap_or_else(|e| e.into_inner());
        *n
    }
}

/// One picture being taken: counted from its making until it is dropped,
/// however its thread ends (a panic too, or a thread that never started).
struct Taking(Arc<Pending>);

impl Taking {
    fn new(pending: &Arc<Pending>) -> Self {
        pending.add();
        Self(pending.clone())
    }
}

impl Drop for Taking {
    fn drop(&mut self) {
        self.0.sub();
    }
}

/// What `start` made.
pub struct Started {
    pub folder: PathBuf,
    /// Why the picture before could not be taken.
    pub before_failed: Option<String>,
    /// The video: recording, or why not; `None` when not asked for.
    pub video: Option<Result<(), String>>,
}

/// What `note` kept.
pub struct Noted {
    /// From 1.
    pub number: usize,
    /// The picture, or why there is none.
    pub picture: Result<PathBuf, String>,
    /// The place is marked on it.
    pub marked: bool,
}

/// What `finish` wrote.
pub struct Finished {
    pub folder: PathBuf,
    pub report: PathBuf,
    pub brief: String,
    /// Files showed the folder.
    pub shown: bool,
}

pub struct Recorder {
    desk: Arc<dyn Desk>,
    clock: Arc<dyn Clock>,
    /// Where session folders go unless `start` names a place.
    root: PathBuf,
    state: Arc<Mutex<Option<Active>>>,
    pending: Arc<Pending>,
    ids: AtomicU64,
    witnesses: Vec<Arc<dyn Witness>>,
}

impl Recorder {
    pub fn new(desk: Arc<dyn Desk>, clock: Arc<dyn Clock>, root: PathBuf) -> Self {
        Self { desk, clock, root, state: Arc::default(), pending: Arc::default(), ids: AtomicU64::new(1), witnesses: Vec::new() }
    }

    /// `witness` adds its section to every report.
    pub fn witnessed(mut self, witness: Arc<dyn Witness>) -> Self {
        self.witnesses.push(witness);
        self
    }

    /// On this desktop, sessions in «NovaOS Tests» of the pictures folder.
    pub fn nova() -> Self {
        Self::new(Arc::new(Nova), Arc::new(SystemClock::new()), folder::root())
    }

    fn lock(&self) -> MutexGuard<'_, Option<Active>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn running(a: &Active) -> String {
        format!("A test session is running already (\"{}\", {}): test_finish it first.", a.session.plan.goal, a.folder.display())
    }

    /// Open a session on the desktop `on`: its folder (in `parent`, else
    /// the root), `session.json` and the picture before.
    pub fn start(&self, plan: Plan, parent: Option<PathBuf>, on: Target) -> Result<Started, String> {
        if let Some(a) = self.lock().as_ref() {
            return Err(Self::running(a));
        }
        let begun = self.clock.ms();
        let wall_ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        let local = self.clock.local();
        let dir = folder::create(&parent.unwrap_or_else(|| self.root.clone()), &folder::name(local, &plan.goal))?;
        let mut session = Session::new(plan, local.strftime("%Y-%m-%d %H:%M:%S").to_string());
        write(&dir.join("session.json"), &serde_json::to_string_pretty(&session).unwrap_or_default())?;
        let recording = session.plan.video.then(|| self.desk.record(&on, &dir.join(video::FRAMES)).map(|r| (r, self.clock.ms().saturating_sub(begun))));
        let before_failed = self.desk.shoot(&on, &dir.join("before.png"), true).err();
        let mut state = self.lock();
        if let Some(a) = state.as_ref() {
            return Err(Self::running(a));
        }
        let id = self.ids.fetch_add(1, Ordering::Relaxed);
        let (video, recording) = match recording {
            None => (None, None),
            Some(Ok(r)) => (Some(Ok(())), Some(r)),
            Some(Err(why)) => {
                session.video = Some(video::Video::none(format!("the recording did not start: {why}")));
                (Some(Err(why)), None)
            }
        };
        *state = Some(Active { id, session, folder: dir.clone(), on, begun, wall_ms, step_shots: 0, video: recording });
        Ok(Started { folder: dir, before_failed, video })
    }

    /// Name the next scenario step → its number and the session folder.
    pub fn step(&self, name: &str) -> Result<usize, String> {
        let now = self.clock.ms();
        let mut state = self.lock();
        let a = state.as_mut().ok_or(NONE)?;
        Ok(a.session.step(name, now.saturating_sub(a.begun)))
    }

    /// An observation, with a picture of the screen (marked at `at`).
    pub fn note(&self, kind: Kind, text: &str, at: Option<(f64, f64)>) -> Result<Noted, String> {
        let now = self.clock.ms();
        let (id, i, name, path, on) = {
            let mut state = self.lock();
            let a = state.as_mut().ok_or(NONE)?;
            let i = a.session.note(kind, text, at, now.saturating_sub(a.begun));
            let name = format!("note-{:02}-{}.png", i + 1, kind.name());
            (a.id, i, name.clone(), a.folder.join(name), a.on.clone())
        };
        let mut marked = false;
        let picture = self.desk.shoot(&on, &path, false).and_then(|shot| {
            if let Some(p) = at.and_then(|at| to_picture(&shot, at)) {
                mark_in_place(&path, p)?;
                marked = true;
            }
            Ok(path)
        });
        if picture.is_ok() {
            if let Some(a) = self.lock().as_mut().filter(|a| a.id == id) {
                a.session.notes[i].shot = Some(name);
            }
        }
        Ok(Noted { number: i + 1, picture, marked })
    }

    /// End the session: the picture after, `report.md`, `steps.jsonl`,
    /// `session.json`, and the folder shown in Files.
    pub fn finish(&self, summary: Option<String>, verdict: Option<String>) -> Result<Finished, String> {
        let (folder, on) = self.lock().as_ref().map(|a| (a.folder.clone(), a.on.clone())).ok_or(NONE)?;
        let missing = self.pending.wait(FINISH_WAIT);
        // Missing, the report's link to it just shows nothing.
        let _ = self.desk.shoot(&on, &folder.join("after.png"), true);
        let now = self.clock.ms();
        let mut a = self.lock().take().ok_or(NONE)?;
        let end = now.saturating_sub(a.begun);
        a.session.end(end, summary, verdict);
        if let Some((recording, offset)) = a.video.take() {
            a.session.video = Some(video::build(&a.folder, &a.session, offset, recording.stop()));
        }
        let span = Span { begun_ms: a.wall_ms, end_ms: end, steps: a.session.steps.iter().map(|s| (s.at_ms, s.name.clone())).collect() };
        let sections: Vec<_> = self.witnesses.iter().filter_map(|w| w.section(&span)).collect();
        let mut md = report::markdown(&a.session, end);
        let mut brief = report::brief(&a.session, end);
        if missing > 0 {
            let note = format!("{missing} picture(s) after gestures were still being taken after {} s and are missing.", FINISH_WAIT.as_secs());
            md.push_str(&format!("
{note}
"));
            brief.push(' ');
            brief.push_str(&note);
        }
        for s in &sections {
            md.push('\n');
            md.push_str(&s.markdown);
            brief.push(' ');
            brief.push_str(&s.brief);
        }
        let report = a.folder.join("report.md");
        write(&report, &md)?;
        write(&a.folder.join("steps.jsonl"), &report::jsonl(&a.session, end))?;
        write(&a.folder.join("session.json"), &serde_json::to_string_pretty(&a.session).unwrap_or_default())?;
        let shown = self.desk.show_folder(&a.on, &a.folder).is_ok();
        Ok(Finished { brief, folder: a.folder, report, shown })
    }

    /// The session under way in a few lines, or that there is none.
    pub fn status(&self) -> String {
        let now = self.clock.ms();
        let state = self.lock();
        let Some(a) = state.as_ref() else { return "No test session is running.".into() };
        let s = &a.session;
        let step = match s.steps[s.current()].name.as_str() {
            "" => "none named yet".to_string(),
            name => format!("{} \"{name}\"", s.current()),
        };
        format!(
            "Test session \"{}\" since {} ({}), folder `{}`{}.\nStep: {step}. Actions: {}, taken over by the user: {}, notes: {}, pictures after gestures: {}.",
            s.plan.goal,
            s.started,
            report::human(now.saturating_sub(a.begun)),
            a.folder.display(),
            if a.video.is_some() { ", the screen is being recorded" } else { "" },
            s.actions.len(),
            s.took_over(),
            s.notes.len(),
            a.step_shots
        )
    }
}

impl Watcher for Recorder {
    fn acted(&self, tool: &str, args: &Value, took: Duration, outcome: Result<&GestureOutcome, &str>) {
        let outcome = match outcome {
            Ok(o) if o.completed => Outcome::Completed,
            Ok(o) => match o.interrupted.as_deref() {
                Some("the user took over") => Outcome::TookOver,
                Some(why) => Outcome::Interrupted(why.into()),
                None => Outcome::Interrupted("stopped".into()),
            },
            Err(why) => Outcome::Failed(why.into()),
        };
        let now = self.clock.ms();
        let shoot = {
            let mut state = self.lock();
            let Some(a) = state.as_mut() else { return };
            let failed = matches!(outcome, Outcome::Failed(_));
            let i = a.session.act(tool, args, took.as_millis() as u64, outcome, now.saturating_sub(a.begun));
            let want = a.session.plan.capture == Capture::EveryStep && !failed && a.step_shots < MAX_STEP_SHOTS;
            want.then(|| {
                a.step_shots += 1;
                (a.id, i, format!("{:03}-{tool}.png", i + 1), a.folder.clone(), a.on.clone())
            })
        };
        let Some((id, i, name, folder, on)) = shoot else { return };
        let taking = Taking::new(&self.pending);
        let (desk, state) = (self.desk.clone(), self.state.clone());
        let _ = thread::Builder::new().name("nova-mcp-test-shot".into()).spawn(move || {
            let _taking = taking;
            if desk.shoot(&on, &folder.join(&name), true).is_ok() {
                if let Some(a) = state.lock().unwrap_or_else(|e| e.into_inner()).as_mut().filter(|a| a.id == id) {
                    a.session.actions[i].shot = Some(name);
                }
            }
        });
    }
}

/// A session records one desktop: switching the tools to another meanwhile
/// would split its gestures from its pictures and video.
/// A test session is about a person's experience: the human manner while it runs.
impl Human for Recorder {
    fn needs_human(&self) -> Option<String> {
        self.lock().as_ref().map(|a| format!("a test session runs (\"{}\")", a.session.plan.goal))
    }
}

impl Hold for Recorder {
    fn held(&self) -> Option<String> {
        self.lock().as_ref().map(|a| {
            format!(
                "A test session (\"{}\") is running on {}: its pictures and video are of that desktop. test_finish it first, then switch desktops.",
                a.session.plan.goal,
                a.on.name()
            )
        })
    }
}

/// Write `text` to `path`, saying which file failed.
fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::super::{desk::Shot, witness::Section};
    use super::*;
    use nova_shot::image as picture;
    use serde_json::json;

    #[test]
    fn a_picture_whose_thread_panics_is_not_waited_for() {
        let pending = Arc::new(Pending::default());
        let taking = Taking::new(&pending);
        let _ = thread::spawn(move || {
            let _taking = taking;
            panic!("a picture failed badly");
        })
        .join();
        assert_eq!(pending.wait(Duration::from_millis(10)), 0);
        let _held = Taking::new(&pending);
        assert_eq!(pending.wait(Duration::from_millis(10)), 1, "one still being taken is counted");
    }

    /// Time the test moves by hand.
    struct FakeClock(AtomicU64);

    impl Clock for FakeClock {
        fn ms(&self) -> u64 {
            self.0.load(Ordering::SeqCst)
        }
        fn local(&self) -> jiff::civil::DateTime {
            jiff::civil::date(2026, 10, 25).at(14, 3, 12, 0)
        }
    }

    /// Writes a blank picture of a 1920×1080 monitor; remembers what it did.
    #[derive(Default)]
    struct FakeDesk {
        shots: Mutex<Vec<(PathBuf, bool)>>,
        shown: Mutex<Vec<PathBuf>>,
        /// The desktop of every picture and recording.
        on: Mutex<Vec<Target>>,
    }

    impl Desk for FakeDesk {
        fn shoot(&self, on: &Target, path: &Path, settle: bool) -> Result<Shot, String> {
            std::fs::write(path, picture::encode_png(320, 180, &[250u8; 320 * 180 * 4])?).map_err(|e| e.to_string())?;
            self.shots.lock().unwrap().push((path.to_owned(), settle));
            self.on.lock().unwrap().push(on.clone());
            Ok(Shot { width: 320, height: 180, monitor: Some((0.0, 0.0, 1920.0, 1080.0)) })
        }
        fn show_folder(&self, on: &Target, folder: &Path) -> Result<(), String> {
            self.shown.lock().unwrap().push(folder.to_owned());
            self.on.lock().unwrap().push(on.clone());
            Ok(())
        }
        fn record(&self, on: &Target, frames: &Path) -> Result<Box<dyn Recording>, String> {
            self.on.lock().unwrap().push(on.clone());
            Ok(Box::new(FakeRecording(frames.to_owned())))
        }
    }

    /// Writes one whole frame when stopped, as the compositor would.
    struct FakeRecording(PathBuf);

    impl Recording for FakeRecording {
        fn stop(self: Box<Self>) -> Result<nova_ipc::Recorded, String> {
            std::fs::create_dir_all(&self.0).unwrap();
            let e = nova_record::Entry { t: 0, file: nova_record::Entry::file_name(0), x: 0, y: 0, w: 32, h: 18, key: true };
            std::fs::write(self.0.join(&e.file), picture::encode_png(32, 18, &[90u8; 32 * 18 * 4])?).unwrap();
            std::fs::write(self.0.join(nova_record::index::INDEX), e.line()).unwrap();
            Ok(nova_ipc::Recorded { id: 1, frames: 1, path: self.0.display().to_string(), duration_ms: 15_000, width: 32, height: 18, ..Default::default() })
        }
    }

    fn rig(name: &str) -> (Recorder, Arc<FakeDesk>, Arc<FakeClock>, PathBuf) {
        let root = std::env::temp_dir().join(format!("nova-mcp-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (desk, clock) = (Arc::new(FakeDesk::default()), Arc::new(FakeClock(AtomicU64::new(50_000))));
        (Recorder::new(desk.clone(), clock.clone(), root.clone()), desk, clock, root)
    }

    fn plan(capture: Capture) -> Plan {
        Plan { goal: "Оформить заказ".into(), persona: Some("Новичок".into()), app: None, capture, video: capture == Capture::EveryStep }
    }

    fn done() -> GestureOutcome {
        GestureOutcome { completed: true, interrupted: None, pointer: (0.0, 0.0) }
    }

    #[test]
    fn a_whole_session_leaves_a_folder_with_its_report() {
        let (rec, desk, clock, root) = rig("whole");
        let tick = |ms| clock.0.fetch_add(ms, Ordering::SeqCst);
        let started = rec.start(plan(Capture::EveryStep), None, Target::User).unwrap();
        assert_eq!(started.folder, root.join("2026-10-25 14.03.12 Оформить заказ"));
        assert!(started.before_failed.is_none());
        assert_eq!(started.video, Some(Ok(())));
        assert!(rec.status().contains("the screen is being recorded"), "{}", rec.status());
        assert!(rec.start(plan(Capture::EveryStep), None, Target::User).err().unwrap().contains("running already"));
        tick(1_000);
        rec.step("Открыть корзину").unwrap();
        tick(2_000);
        rec.acted("click", &json!({ "x": 100, "y": 100 }), Duration::from_millis(600), Ok(&done()));
        tick(500);
        rec.acted("click", &json!({ "x": 400, "y": 100 }), Duration::from_millis(400), Ok(&done()));
        tick(3_000);
        let stopped = GestureOutcome { completed: false, interrupted: Some("the user took over".into()), pointer: (0.0, 0.0) };
        rec.acted("type_text", &json!({ "text": "куртка" }), Duration::from_millis(900), Ok(&stopped));
        rec.acted("press_keys", &json!({ "combo": "enter" }), Duration::ZERO, Err("NovaOS: refused"));
        let noted = rec.note(Kind::Confusing, "Где кнопка оплаты?", Some((960.0, 540.0))).unwrap();
        assert_eq!((noted.number, noted.marked), (1, true));
        assert!(rec.status().contains("Step: 1 \"Открыть корзину\". Actions: 4, taken over by the user: 1, notes: 1"), "{}", rec.status());
        tick(10_000);
        let fin = rec.finish(Some("Корзину нашла не сразу.".into()), Some("Доработать".into())).unwrap();
        let dir = &started.folder;
        assert_eq!(fin.report, dir.join("report.md"));
        assert!(fin.shown);
        assert_eq!(*desk.shown.lock().unwrap(), vec![dir.clone()]);
        for f in ["session.json", "before.png", "after.png", "steps.jsonl", "001-click.png", "002-click.png", "003-type_text.png", "note-01-confusing.png", "player.html", "session.apng", "video/frames.jsonl"] {
            assert!(dir.join(f).is_file(), "{f}");
        }
        assert!(!dir.join("004-press_keys.png").exists(), "a failed gesture has no picture");
        let md = std::fs::read_to_string(&fin.report).unwrap();
        assert!(md.contains("| Длительность | 16 с |"), "{md}");
        assert!(md.contains("[после](001-click.png)"), "{md}");
        assert!(md.contains("готово, похоже на промах"), "{md}");
        assert!(md.contains("![Непонятно](note-01-confusing.png)"), "{md}");
        assert!(md.contains("ошибка: NovaOS: refused"), "{md}");
        assert!(md.contains("[Открыть плеер](player.html)") && md.contains("[00:01](player.html#t=1.0)"), "the steps link to the video: {md}");
        let player = std::fs::read_to_string(dir.join("player.html")).unwrap();
        assert!(player.contains("\"base\":\"video/\"") && player.contains("Открыть корзину"), "the steps are markers");
        assert!(fin.brief.contains("4 action(s)"), "{}", fin.brief);
        let jsonl = std::fs::read_to_string(dir.join("steps.jsonl")).unwrap();
        assert_eq!(jsonl.lines().count(), 1 + 1 + 4 + 1 + 1);
        let shots = desk.shots.lock().unwrap();
        assert!(shots.iter().any(|(p, settle)| p.ends_with("001-click.png") && *settle), "after a gesture, once settled");
        assert!(shots.iter().any(|(p, settle)| p.ends_with("note-01-confusing.png") && !*settle), "a note as it is");
        drop(shots);
        assert_eq!(rec.status(), "No test session is running.");
        assert!(rec.finish(None, None).is_err());
        assert!(rec.step("x").is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn on_note_takes_no_pictures_after_gestures() {
        let (rec, desk, _clock, root) = rig("onnote");
        let started = rec.start(plan(Capture::OnNote), None, Target::User).unwrap();
        rec.acted("click", &json!({ "x": 1, "y": 1 }), Duration::from_millis(10), Ok(&done()));
        // Off the monitor: a picture, no mark.
        let noted = rec.note(Kind::Info, "Видно", Some((5000.0, 5000.0))).unwrap();
        assert!(noted.picture.is_ok() && !noted.marked);
        rec.finish(None, None).unwrap();
        let names: Vec<_> = desk.shots.lock().unwrap().iter().map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["before.png", "note-01-info.png", "after.png"]);
        assert!(started.folder.join("report.md").is_file());
        assert_eq!(started.video, None, "no video asked for");
        assert!(!started.folder.join("player.html").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Says what steps it was given.
    struct Eyes;

    impl Witness for Eyes {
        fn section(&self, span: &Span) -> Option<Section> {
            let steps: Vec<&str> = span.steps.iter().map(|(_, n)| n.as_str()).collect();
            Some(Section { markdown: format!("## Свидетель\n\nШаги: {}; {} мс.\n", steps.join(", "), span.end_ms), brief: "Witness: seen.".into() })
        }
    }

    /// Took no part.
    struct Absent;

    impl Witness for Absent {
        fn section(&self, _: &Span) -> Option<Section> {
            None
        }
    }

    #[test]
    fn witnesses_add_their_sections() {
        let (rec, _desk, clock, root) = rig("witness");
        let rec = rec.witnessed(Arc::new(Absent)).witnessed(Arc::new(Eyes));
        rec.start(plan(Capture::OnNote), None, Target::User).unwrap();
        rec.step("Войти").unwrap();
        clock.0.fetch_add(4_000, Ordering::SeqCst);
        let fin = rec.finish(None, None).unwrap();
        let md = std::fs::read_to_string(&fin.report).unwrap();
        assert!(md.contains("\n## Свидетель\n\nШаги: , Войти; 4000 мс.\n"), "{md}");
        assert!(fin.brief.ends_with(" Witness: seen."), "{}", fin.brief);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_session_keeps_to_the_desk_it_started_on_and_holds_it() {
        let (rec, desk, _clock, root) = rig("desk");
        let agent = Target::Agent(PathBuf::from("/run/comp-agent.sock"));
        assert_eq!(rec.held(), None, "no session, nothing held");
        rec.start(plan(Capture::EveryStep), None, agent.clone()).unwrap();
        let why = rec.held().expect("a session holds the desktop");
        assert!(why.contains("Оформить заказ") && why.contains("Стол агента") && why.contains("test_finish"), "{why}");
        // Whatever the tools act on meanwhile, the session's pictures are of its desk.
        rec.acted("click", &json!({ "x": 1, "y": 1 }), Duration::ZERO, Ok(&done()));
        rec.note(Kind::Info, "Видно", None).unwrap();
        rec.finish(None, None).unwrap();
        let on = desk.on.lock().unwrap();
        assert_eq!(on.len(), 6, "video, before, after the click, the note, after, report folder: {on:?}");
        assert!(on.iter().all(|t| *t == agent), "{on:?}");
        drop(on);
        assert_eq!(rec.held(), None, "finished, the desktop is free");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn gestures_outside_a_session_are_not_recorded() {
        let (rec, desk, _clock, root) = rig("idle");
        rec.acted("click", &json!({ "x": 1, "y": 1 }), Duration::ZERO, Ok(&done()));
        assert!(desk.shots.lock().unwrap().is_empty());
        assert!(rec.note(Kind::Bug, "x", None).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
