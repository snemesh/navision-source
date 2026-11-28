// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use crate::{Autonomy, Draft, NewChat, Provider};
use std::sync::Mutex;

/// The CLI as a test answers it: what it was told, an answer of its own.
#[derive(Default)]
struct Fake {
    said: Mutex<Vec<(String, String, String)>>,
}

impl CloudCli for Fake {
    fn start(&self, task: &str) -> Vec<OsString> {
        vec!["claude".into(), "--cloud".into(), task.into()]
    }
    fn teleport(&self, id: &str) -> Vec<OsString> {
        vec!["claude".into(), "--teleport".into(), id.into()]
    }
    fn say(&self, id: &str, text: &str, folder: &str) -> Result<String, String> {
        self.said.lock().unwrap().push((id.into(), text.into(), folder.into()));
        if text == "fail" { Err("session is archived".into()) } else { Ok(cli::url(id)) }
    }
}

fn app(fake: Arc<Fake>) -> BrainApp {
    let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/srv/shop".into(), profile: None };
    let mut a = BrainApp::new("/nonexistent/nova-brain-cloud-test.sock".into(), chat, Arc::new(|| {}));
    a.cloud = Clouds::with(store::Store::default(), fake);
    a.terminals.keeper.exe = "/nonexistent/nova-keeper".into();
    a
}

/// Wait for the CLI's thread to answer (it answers at once).
fn told(a: &mut BrainApp) {
    for _ in 0..200 {
        if a.take_cloud() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the CLI did not answer");
}

#[test]
fn the_next_chat_in_the_cloud_starts_a_session_and_shows_its_page() {
    let fake = Arc::new(Fake::default());
    let mut a = app(fake.clone());
    a.pick_cloud(true);
    a.composer.draft = Draft::new("Почини вход\nподробности");
    a.send();
    assert!(!a.cloud.next, "one chat");
    let t = a.cloud_shown().expect("its page").clone();
    assert_eq!((t.title.as_str(), t.folder.as_str(), t.session.as_deref()), ("Почини вход", "/srv/shop", None));
    assert_eq!(t.said[0].sent, Sent::Sending, "until the tab shows its link");
    assert!(a.layout.is_open(crate::terminal::TERMINAL), "the tab it starts in");
    assert_eq!(a.session_folder(), "/srv/shop");
    assert!(!a.starting && a.current.is_none(), "no chat of the service");
    // Told more before its link: it waits.
    a.composer.draft = Draft::new("ещё");
    a.send();
    assert_eq!(a.status.as_deref(), Some(w::wait_link()));
    assert_eq!(a.composer.draft.text(), "ещё", "the draft stays");
}

#[test]
fn a_session_is_told_more_and_says_whether_it_went() {
    let fake = Arc::new(Fake::default());
    let mut a = app(fake.clone());
    let said = vec![Said { text: "task".into(), at: 1, sent: Sent::Sent }];
    a.cloud.tasks = vec![Task { key: 7, session: Some("session_7".into()), title: "task".into(), folder: "/srv/shop".into(), started: 1, said }];
    a.open_cloud(7);
    a.composer.draft = Draft::new("и тесты");
    a.send();
    assert_eq!(a.cloud_shown().unwrap().said[1].sent, Sent::Sending);
    told(&mut a);
    assert_eq!(a.cloud_shown().unwrap().said[1].sent, Sent::Sent);
    assert_eq!(fake.said.lock().unwrap()[0], ("session_7".into(), "и тесты".into(), "/srv/shop".into()));
    a.composer.draft = Draft::new("fail");
    a.send();
    told(&mut a);
    assert_eq!(a.cloud_shown().unwrap().said[2].sent, Sent::Failed("session is archived".into()));
    // A chat shown takes the page's place; «Убрать из списка» lets it go.
    a.start_new(None);
    assert!(a.cloud_shown().is_none());
    a.open_cloud(7);
    a.cloud_forget(7);
    assert!(a.cloud.tasks.is_empty() && a.cloud.open.is_none());
}

#[test]
fn the_sidebar_lists_them_under_cloud() {
    let mut c = Clouds::with(store::Store::default(), Arc::new(Fake::default()));
    assert_eq!(with_clouds(Vec::new(), &c, ""), [], "none: no group");
    let task = |key, title: &str, folder: &str| Task { key, session: None, title: title.into(), folder: folder.into(), started: 0, said: Vec::new() };
    c.tasks = vec![task(2, "Почини вход", "/p/shop"), task(1, "Обнови README", "/p/site")];
    assert_eq!(with_clouds(Vec::new(), &c, ""), [Side::Head(head()), Side::Cloud(2), Side::Cloud(1)]);
    assert_eq!(with_clouds(Vec::new(), &c, "SITE"), [Side::Head(head()), Side::Cloud(1)], "by folder too");
    assert!(is_head(&head()));
    assert_eq!(title_of(&format!("\n  {}", "я".repeat(90))).chars().count(), 81);
}

#[test]
fn a_link_the_pane_wrapped_is_read_whole() {
    use nova_term_view::Screen;
    // What `claude --cloud` prints, in a pane narrower than its link, and
    // with enough after it to push it into the history.
    let printed = "Created cloud session: Rust toolchain\r\n\
        View: https://claude.ai/code/session_demo0003?from=cli&m=0\r\n\
        Resume with: claude --teleport session_demo0003\r\n\r\n\r\n\r\n";
    let mut s = nova_term_view::alacritty::Alacritty::new(30, 3);
    s.feed(printed.as_bytes());
    assert!(s.history() > 0, "the link went into the history");
    assert_eq!(link_on(&s).as_deref(), Some("session_demo0003"));
}
