// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Prints of Помощник's `Prim`s (`nova_app::prints`) in the states it is
//! seen in, compared with `prints.txt` beside `Cargo.toml`: a move of
//! shared code (the scroller, T18; the plates, T19) must leave every list
//! as it was, bit for bit. `NOVA_PRINTS_WRITE=1 cargo test -p
//! nova-brain-app prints` rewrites the etalon after a change meant to show.
//!
//! The window is the one the app makes, over no service; what it would
//! read of the user and the machine (profiles, projects, the empty chat's
//! hints, «Разговор»'s choices) is replaced by the test's own, and a chat
//! is put in its model as the service would have told it. The sidebar
//! stays empty: it names days and hours by the wall clock. The window is
//! driven through [`App`] on the frames of [`Frames`]; what its threads
//! make comes back through the waker, and a frame is taken once that is
//! quiet.

use crate::window::{BrainWindow, Launch};
use nova_agent::profiles::{MemoryKeyring, Profiles};
use nova_app::prints::Frames;
use nova_app::{App, Cx, Event, Mode, Prim, Strip};
use nova_brain::hints::{Facts, Hints, Probe};
use nova_brain::tree::{ByProjects, Known};
use nova_brain::{Approval, Entry, Event as AgentEvent, Item, Tool};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[test]
fn prints_match_the_etalon() {
    nova_app::prints::check(&Path::new(env!("CARGO_MANIFEST_DIR")).join("prints.txt"), &scenes());
}

/// Each scene prints the same run to run, and shows what the others do not.
#[test]
fn prints_are_steady_and_distinct() {
    nova_app::prints::assert_steady(&scenes(), &scenes());
}

/// The settings file is one file: one window at a time.
static ONE: Mutex<()> = Mutex::new(());

const HOME: &str = "/home/nova";

/// A machine with two packages to upgrade and a full disk.
struct Machine;
impl Probe for Machine {
    fn facts(&self, _: &Path) -> Facts {
        Facts { upgradable: 2, disks: vec![("/".into(), 93)], ..Facts::default() }
    }
}

/// The window over no service, with the test's own profiles, projects,
/// hints and «Разговор» choices; its frames.
fn shown() -> (BrainWindow, Frames) {
    shown_at((1040.0, 680.0))
}

fn shown_at(size: (f32, f32)) -> (BrainWindow, Frames) {
    let dir = std::env::temp_dir().join("nova-brain-prints");
    let _ = std::fs::create_dir_all(&dir);
    let settings = dir.join("settings.json");
    std::fs::write(&settings, r#"{"assistant":1,"codex_model":"gpt-5","autonomy":1}"#).unwrap();
    let f = Frames::new(size, Some(Strip { height: crate::ui::STRIP as f32, controls: 84.0 })).counted();
    let absent = absent();
    let mut w = BrainWindow::new(absent.join("service.sock"), settings, f.waker(), &Launch::default());
    w.app.set_talk_prefs(Default::default(), absent.join("talk.json"));
    w.app.set_profiles_store(Profiles::new(absent.join("profiles.json"), Arc::new(MemoryKeyring::default())));
    w.app.run(nova_brain::profiles::Job::List);
    let known = Known::default();
    w.app.grouping = Box::new(ByProjects::new(HOME, known.clone()));
    w.app.projects = nova_brain::project::ProjectPage::new(known);
    w.app.hints = Hints::with_probe(Arc::new(Machine));
    w.app.new_chat.cwd = format!("{HOME}/проект");
    (w, f)
}

/// A folder that is not there, in the test's own temporary one: no service
/// listens in it and nothing is read from it. Not `/nonexistent`: the machine
/// may have it (root made it, 700, on the build server, 23.11), and then the
/// socket answers «permission denied», not «no such file», and the window
/// says another thing of its service in every scene (#2104).
fn absent() -> PathBuf {
    let dir = std::env::temp_dir().join("nova-brain-prints-absent");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!dir.exists(), "{} must not be there", dir.display());
    dir
}

fn entry(seq: u64, item: Item) -> Entry {
    Entry { seq, at: 0, item }
}

fn said(seq: u64, text: &str) -> Entry {
    entry(seq, Item::User { relayed: false, aloud: None, delivery: None,
        text: text.into(), attachments: vec![], source: None, aside: None, reaction: None })
}

fn answered(seq: u64, text: &str) -> Entry {
    entry(seq, Item::Agent { event: AgentEvent::Text { id: format!("t{seq}"), delta: text.into() } })
}

/// An answer without code blocks, tables or quotes: their backdrops are
/// named by where the answer's layout lies in memory
/// (`ui::md::draw`), which no two runs share.
const ANSWER: &str = "Вот что в папке:\n\n- **src** — код\n- `Cargo.toml` — сборка\n\n1. Собери\n2. Запусти `cargo run`.\n\nГотово: _ничего_ не сломано.";

fn scenes() -> Vec<(&'static str, Vec<Prim>)> {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut out = Vec::new();
    let (mut w, mut f) = shown();

    out.push(("покой", f.quiet(&mut w)));
    f.mode = Mode::Dark;
    out.push(("покой, тёмная", f.quiet(&mut w)));
    f.mode = Mode::Light;
    f.quiet(&mut w);

    w.event(&mut Cx::default(), Event::Text("Что в этой папке?".into()));
    out.push(("набран текст", f.quiet(&mut w)));

    // A chat as the service tells it: a question and its answer.
    w.app.current = Some(1);
    w.app.transcript = vec![said(1, "Что в этой папке?"), answered(2, ANSWER)];
    out.push(("переписка", f.quiet(&mut w)));

    // A long chat, scrolled back by the wheel.
    for i in 0..12 {
        let seq = 3 + 2 * i;
        w.app.transcript.push(said(seq, &format!("Вопрос {i}: а что в src/{i}?")));
        w.app.transcript.push(answered(seq + 1, ANSWER));
    }
    f.quiet(&mut w);
    f.wheel(&mut w, (700.0, 300.0), 0.0, -80.0);
    f.wheel(&mut w, (700.0, 300.0), 0.0, -80.0);
    out.push(("после прокрутки", f.quiet(&mut w)));

    // The agent asks leave to run a command; «Запретить» held down.
    let tool = Tool::Command { command: "sudo apt install docker.io".into(), cwd: None };
    w.app.transcript = vec![said(1, "Поставь docker"), entry(2, Item::Agent { event: AgentEvent::Approval(Approval { id: "ap".into(), tool, reason: None }) })];
    w.app.pending.insert("ap".into());
    out.push(("вопрос разрешения", f.quiet(&mut w)));
    let deny = f.node(&mut w, |n| n.key.contains("Answer") && n.key.contains("Deny")).centre();
    f.hold(&mut w, deny);
    out.push(("нажата кнопка", f.frame(&mut w, 16)));
    out
}


// T57, the rule of rest: drawn for a viewer that took every kind of hint
// (`nova_app::prints::Frames::remote`), Brain holds no button pressed and
// no chat or panel pulled past its edge (the Mac moves them); each glass
// the Mac may press is pressed here too, at the same place.

/// The window drawn remotely, at rest.
fn remote() -> (BrainWindow, Frames, Vec<Prim>) {
    let (mut w, mut f) = shown();
    f.remote = true;
    let rest = f.quiet(&mut w);
    (w, f, rest)
}

/// The agent asks leave to run a command: the question at rest.
fn asked(w: &mut BrainWindow, f: &mut Frames) -> Vec<Prim> {
    let tool = Tool::Command { command: "sudo apt install docker.io".into(), cwd: None };
    w.app.transcript = vec![said(1, "Поставь docker"), entry(2, Item::Agent { event: AgentEvent::Approval(Approval { id: "ap".into(), tool, reason: None }) })];
    w.app.pending.insert("ap".into());
    f.quiet(w)
}

#[test]
fn remote_rest_press() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut w, mut f, _) = remote();
    asked(&mut w, &mut f);
    let deny = f.node(&mut w, |n| n.key.contains("Answer") && n.key.contains("Deny")).centre();
    f.assert_press_rests(&mut w, deny, "Brain: «Запретить»");
}

#[test]
fn remote_rest_presses() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut w, mut f, rest) = remote();
    let tried = f.assert_presses_local(&mut w, &rest, "Brain, покой");
    assert!(tried > 0, "Brain lets the Mac press its glass buttons (Hint::Press): none seen");
    let question = asked(&mut w, &mut f);
    f.assert_presses_local(&mut w, &question, "Brain, вопрос разрешения");
}

#[test]
fn remote_rest_stretch() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut w, mut f, _) = remote();
    f.assert_no_stretch(&mut w, (120.0, 300.0), -90.0, "Brain: боковая панель у верха");
    // A long chat, at its foot: pulled further down.
    w.app.current = Some(1);
    w.app.transcript = vec![said(1, "Что в этой папке?"), answered(2, ANSWER)];
    for i in 0..12 {
        let seq = 3 + 2 * i;
        w.app.transcript.push(said(seq, &format!("Вопрос {i}: а что в src/{i}?")));
        w.app.transcript.push(answered(seq + 1, ANSWER));
    }
    f.quiet(&mut w);
    f.assert_no_stretch(&mut w, (700.0, 300.0), 90.0, "Brain: переписка у низа");
}

/// #1595: a command that printed fine and then failed is told under its
/// folded line by its error, not by the first line it printed.
#[test]
fn a_failed_command_is_told_by_its_error() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut w, mut f) = shown();
    let output = "Exit code 1\nrole_models {\"chats\": {\"claude\": \"opus\"}}\nrole_agents null\nTraceback (most recent call last):\n  \
        File \"<string>\", line 1, in <module>\njson.decoder.JSONDecodeError: Expecting value: line 1 column 1 (char 0)";
    let tool = Tool::Command { command: "python3 -c 'import json,sys; json.load(sys.stdin)'".into(), cwd: None };
    w.app.current = Some(1);
    w.app.transcript = vec![
        said(1, "Что в настройках?"),
        entry(2, Item::Agent { event: AgentEvent::ToolStarted { id: "c".into(), tool } }),
        entry(3, Item::Agent { event: AgentEvent::ToolFinished { id: "c".into(), ok: false, output: output.into() } }),
        answered(4, "Файла нет."),
    ];
    // The step is the work between the question and the answer: opened, its line tells the error.
    w.app.expanded.insert("work:2".into());
    let shown = format!("{:?}", f.quiet(&mut w));
    assert!(shown.contains("JSONDecodeError: Expecting value"), "the error is told");
    assert!(!shown.contains("role_models"), "not what printed fine before it");
}

/// A check's shot as the service keeps it (a file beside the journal,
/// `nova-agentd`'s `shots`): a tile about three times the old thumbnail,
/// the screen whole in it (not cropped), its caption under it — in both
/// themes and in a narrow window.
#[test]
fn a_checks_shot_shows_big_and_whole_with_its_caption() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("nova-brain-prints-shot-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("s1-1.png");
    let mut png = Vec::new();
    let mut enc = png::Encoder::new(&mut png, 1280, 800);
    enc.set_color(png::ColorType::Rgba);
    enc.write_header().unwrap().write_image_data(&[120u8; 1280 * 800 * 4]).unwrap();
    std::fs::write(&path, png).unwrap();
    let shot = nova_agent::shot::Shot { path: path.to_string_lossy().into_owned(), media_type: "image/png".into(), bytes: vec![] };
    let call = Tool::Other { name: "nova · screenshot".into(), input: serde_json::json!({"caption": "Окно настроек открылось"}) };
    let chat = vec![
        said(1, "Проверь окно"),
        entry(2, Item::Agent { event: AgentEvent::ToolStarted { id: "s1".into(), tool: call } }),
        entry(3, Item::Agent { event: AgentEvent::ToolFinished { id: "s1".into(), ok: true, output: "Window 4".into() } }),
        entry(4, Item::Agent { event: AgentEvent::Shots { id: "s1".into(), shots: vec![shot] } }),
        answered(5, "Готово."),
    ];
    for (size, mode) in [((1040.0, 680.0), Mode::Light), ((1040.0, 680.0), Mode::Dark), ((560.0, 680.0), Mode::Light)] {
        let (mut w, mut f) = shown_at(size);
        f.mode = mode;
        w.app.current = Some(1);
        w.app.transcript = chat.clone();
        let prims = f.quiet(&mut w);
        let tile = prims.iter().find_map(|p| match p {
            Prim::Bitmap { rect, src: None, .. } if rect.w > 100.0 => Some(*rect),
            _ => None,
        });
        let tile = tile.unwrap_or_else(|| panic!("the shot is drawn at {size:?} {mode:?}"));
        assert!(tile.w >= 3.0 * 52.0 && tile.w <= 354.5, "{tile:?}: big, within the tile");
        assert!(((tile.w / tile.h) - 1.6).abs() < 0.02, "{tile:?}: the screen whole, its shape kept");
        assert!(format!("{prims:?}").contains("Окно настроек открылось"), "its caption under it");
    }
    let _ = std::fs::remove_dir_all(dir);
}
