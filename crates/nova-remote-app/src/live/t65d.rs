// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T65d: what checks of T65b and T65c found. (0) Every time the session gives up (`State::Failed`) the
//! app's log says why: the app opened from Finder has no terminal, and
//! the log (`main.rs`: `EnvFilter` with no `RUST_LOG`) takes errors only.
//! While SSH for a new desk is tried again after the desk ended, the
//! window shows one page, «Подключение», saying «Стол перезапускается,
//! жду сервер»: not the ended desk dimmed under «Программы и агенты на
//! сервере продолжают работать», which is not true there, and not steps
//! that go back each round (2 between tries, 0 while SSH runs).
//!
//! The window is driven as the app drives it: the connection's news
//! through [`Live::news`], the session's waits through [`Live::due`],
//! SSH's end through [`Live::ssh`]; SSH runs the direct way (no `ssh`
//! here). What it shows is decided as `app.rs` decides it
//! ([`shown`]), the page as `app.rs` builds it ([`Pages::build`]).

use super::testkit::*;
use super::*;
use crate::pages::{Pages, View};
use nova_paint::Icon;
use nova_raster::text::TextShaper;
use nova_remote_client::servers::FileStore;
use nova_remote_client::session::SSH_RETRY_FOR;
use nova_remote_client::Servers;
use nova_remote_protocol::hello::{Offers, Peer, Refusal, Welcome};
use nova_remote_protocol::Leave;
use nova_theme::{Mode, Theme};
use std::sync::Mutex;

/// What the page «Подключение» says while the desk restarts.
const CAPTION: &str = "Стол перезапускается, жду сервер";
/// What the banner over a dimmed session promises.
const GOES_ON: &str = "Программы и агенты на сервере продолжают работать";
/// The window's size, as it opens.
const SIZE: (f32, f32) = (1280.0, 800.0);
/// What `ssh` says while the machine reboots: it passes by itself.
const REFUSED: &str = "ssh: connect to host web-01 port 22: Connection refused";

/// What the window shows.
#[derive(Debug, Clone, PartialEq)]
enum Shown {
    /// The server's desk as last drawn, dimmed under the banner while the
    /// link is down.
    Desk { dimmed: bool },
    /// One of the app's pages: its texts and the steps marked done.
    Page { texts: Vec<String>, marks: usize },
}

/// The Mac's window on server «web», its SSH run the direct way.
struct Mac {
    live: Live,
    pages: Pages,
    theme: Theme,
    shaper: TextShaper,
    /// How many times SSH was started.
    ssh: Arc<Mutex<usize>>,
}

impl Mac {
    fn new() -> Self {
        let ssh = Arc::new(Mutex::new(0));
        let runs = ssh.clone();
        let mut live = Live::new(Arc::new(move |wake: Wake| {
            if let Wake::Ssh(..) = wake {
                *runs.lock().unwrap() += 1;
            }
        }));
        live.direct = Some((attach("t0"), "web-01".into()));
        // Never written: the pages are only built.
        let store = FileStore(std::env::temp_dir().join("nova-remote-app-t65d-servers.json"));
        let mut pages = Pages::new(Servers::default(), store);
        pages.view = View::Connecting;
        let theme = crate::app::theme();
        let shaper = TextShaper::new(&theme.fonts.ui, &theme.fonts.mono);
        Self { live, pages, theme, shaper, ssh }
    }

    /// On the desk since `t0`, its picture drawn.
    fn on_the_desk(t0: Instant) -> Self {
        let mut mac = Self::new();
        mac.live.server = Some(server());
        welcomed(&mut mac.live, Offers::default(), t0);
        arrive(&mut mac.live, frame(1, &[], vec![]), t0);
        assert_eq!(mac.shown(), Shown::Desk { dimmed: false }, "the harness: the desk is on the screen");
        mac
    }

    /// What the window shows now.
    fn shown(&mut self) -> Shown {
        shown(&self.live, &self.pages, &self.theme, &mut self.shaper)
    }

    fn ssh_runs(&self) -> usize {
        *self.ssh.lock().unwrap()
    }

    /// The desk ends: the server says it stops, then the link drops.
    fn the_desk_ends(&mut self, at: Instant) {
        hear(&mut self.live, FromNet::Left(Leave::Stopping), None, at);
        hear(&mut self.live, FromNet::Dropped("the compositor went away".into()), None, at);
    }

    /// The wait the session asked for is over: when it was due.
    fn wait(&mut self) -> Instant {
        let due = self.live.wake_at.unwrap_or_else(|| panic!("the harness: the Mac waits to try again, now {:?}", self.live.state()));
        self.live.due(due);
        due
    }

    /// SSH ended with `failed`.
    fn ssh_fails(&mut self, failed: Failed, at: Instant) {
        self.live.ssh(Err(failed), "web-01".into(), self.live.ssh_run, at);
    }

    /// SSH found the new desk and its server welcomed the Mac: the
    /// connection is made with no network, as [`welcomed`] makes it.
    fn on_a_new_desk(&mut self, token: &str, at: Instant) {
        assert_eq!(self.live.state(), &State::Ssh, "the harness: SSH runs");
        self.live.session.on(Event::Ssh(Ok(attach(token))), at);
        let welcome = Welcome { version: 1, session: "s".into(), ticket: format!("tk-{token}"), server: Peer::default() };
        hear(&mut self.live, FromNet::Answered(Answer::Welcome(welcome)), None, at);
        assert!(matches!(self.live.state(), State::Live { .. }), "the harness: on the new desk, now {:?}", self.live.state());
    }
}

fn server() -> Server {
    Server::new("web", "deploy@web-01", 22).expect("the harness: an address")
}

fn attach(token: &str) -> Attach {
    Attach { port: 60001, fingerprint: "fp".into(), token: token.into(), versions: (1, 1), build: String::new() }
}

fn refused() -> Failed {
    Failed::Ssh { host: "web-01".into(), detail: REFUSED.into() }
}

/// What the window shows, as `app.rs` decides it: the session's view
/// (`in_session`) while it is live or lost and has the desk's picture,
/// dimmed under the banner while lost; else the page.
fn shown(live: &Live, pages: &Pages, theme: &Theme, shaper: &mut TextShaper) -> Shown {
    if matches!(live.state(), State::Live { .. } | State::Lost { .. }) && live.screen_scene().is_some() {
        return Shown::Desk { dimmed: matches!(live.state(), State::Lost { .. }) };
    }
    let page = pages.build(theme, Mode::Dark, SIZE, live, shaper);
    let texts = page.prims.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.clone()) } else { None }).collect();
    let marks = page.prims.iter().filter(|p| matches!(p, Prim::Icon { icon: Icon::Check, .. })).count();
    Shown::Page { texts, marks }
}

/// Guard: [`shown`] decides as the window does.
#[test]
fn t65d_the_window_decides_what_it_shows_as_these_tests_do() {
    let app = include_str!("../app.rs");
    assert!(
        app.contains("matches!(self.live.state(), State::Live { .. } | State::Lost { .. }) && self.live.screen_scene().is_some()"),
        "app.rs shows the session while it is live or lost and has the desk's picture: `shown` here is to follow it"
    );
    assert!(app.contains("self.pages.build(&self.theme, mode, size, &self.live, &mut self.shaper)"), "off the session, app.rs draws the page");
}

/// Acceptance: SSH tried again round after round behind the ended desk
/// (the machine reboots); from the drop on, the window shows the page
/// «Подключение» saying the desk restarts, with the same steps marked
/// each round and «Отмена» to stop.
#[test]
fn t65d_while_ssh_is_tried_again_after_the_desk_ended_one_page_says_the_desk_restarts() {
    let t0 = Instant::now();
    let mut mac = Mac::on_the_desk(t0);
    let mut at = t0 + Duration::from_secs(300);
    mac.the_desk_ends(at);
    let mut seen = vec![(format!("{:?}", mac.live.state()), mac.shown())];
    for round in 1..=3 {
        at = mac.wait();
        assert_eq!(mac.live.state(), &State::Ssh, "the harness: round {round}, SSH for a new desk");
        assert_eq!(mac.ssh_runs(), round, "the harness: SSH started once a round");
        seen.push((format!("{:?}", mac.live.state()), mac.shown()));
        mac.ssh_fails(refused(), at);
        assert!(matches!(mac.live.state(), State::Lost { .. }), "the harness: a refused connection is tried again, now {:?}", mac.live.state());
        seen.push((format!("{:?}", mac.live.state()), mac.shown()));
    }
    let mut marks = Vec::new();
    for (state, shown) in &seen {
        match shown {
            Shown::Desk { dimmed } => {
                let banner = if *dimmed { format!(", dimmed under «{GOES_ON}»") } else { String::new() };
                panic!("{state}: the ended desk{banner} instead of the page «Подключение»; all along: {seen:?}")
            }
            Shown::Page { texts, marks: m } => {
                assert!(texts.iter().any(|t| t.contains(CAPTION)), "{state}: the page says «{CAPTION}»: {texts:?}");
                assert!(texts.iter().any(|t| t == "Отмена"), "{state}: «Отмена» stops the waiting: {texts:?}");
                assert!(!texts.iter().any(|t| t == "Повторить"), "{state}: nothing failed yet: {texts:?}");
                marks.push(*m);
            }
        }
    }
    assert!(marks.windows(2).all(|w| w[0] == w[1]), "the same steps are done each round, none goes back: {marks:?} along {seen:?}");
}

/// Guard: the new desk comes up and shows; a drop of its link with no
/// word of the server (Wi‑Fi) then dims it under the banner, as before.
#[test]
fn t65d_the_new_desk_shows_and_a_plain_drop_dims_it_as_before() {
    let t0 = Instant::now();
    let mut mac = Mac::on_the_desk(t0);
    let mut at = t0 + Duration::from_secs(300);
    mac.the_desk_ends(at);
    at = mac.wait();
    mac.ssh_fails(refused(), at);
    at = mac.wait();
    mac.on_a_new_desk("t2", at);
    arrive(&mut mac.live, frame(2, &[], vec![]), at);
    assert_eq!(mac.shown(), Shown::Desk { dimmed: false }, "the new desk is on the screen");
    hear(&mut mac.live, FromNet::Dropped("timeout".into()), None, at + Duration::from_secs(600));
    assert!(matches!(mac.live.state(), State::Lost { .. }), "the harness: the link is lost");
    assert_eq!(mac.shown(), Shown::Desk { dimmed: true }, "a plain drop keeps the desk, dimmed under the banner: the server goes on");
}

/// Guard: the person's own start shows the steps with no word of a
/// restart, and its failure says why.
#[test]
fn t65d_a_start_by_the_persons_press_says_nothing_of_a_restart() {
    let t0 = Instant::now();
    let mut mac = Mac::new();
    mac.live.connect(server(), t0);
    assert_eq!(mac.live.state(), &State::Ssh, "the harness: SSH runs");
    let Shown::Page { texts, marks } = mac.shown() else { panic!("a page while SSH runs") };
    assert_eq!(marks, 0, "nothing done yet");
    assert!(!texts.iter().any(|t| t.contains(CAPTION)), "no desk restarts: {texts:?}");
    mac.ssh_fails(Failed::NoServer("web-01".into()), t0);
    let Shown::Page { texts, .. } = mac.shown() else { panic!("a page when it failed") };
    assert!(texts.iter().any(|t| t == "На web-01 нет сервера Remote Navision"), "{texts:?}");
    assert!(!texts.iter().any(|t| t.contains(CAPTION)), "{texts:?}");
}

/// Guard: SSH behind the ended desk that keeps failing ends on the page
/// with why, «Повторить», and no word of waiting any more.
#[test]
fn t65d_ssh_that_never_comes_back_ends_on_the_failure() {
    let t0 = Instant::now();
    let mut mac = Mac::on_the_desk(t0);
    let ended = t0 + Duration::from_secs(300);
    mac.the_desk_ends(ended);
    let mut at = ended;
    while !matches!(mac.live.state(), State::Failed(_)) {
        assert!(at <= ended + SSH_RETRY_FOR * 2, "the harness: SSH is not tried for ever, now {:?}", mac.live.state());
        at = mac.wait();
        mac.ssh_fails(refused(), at);
    }
    let Shown::Page { texts, .. } = mac.shown() else { panic!("a page when it failed") };
    assert!(texts.join(" ").contains("Connection refused"), "why: {texts:?}");
    assert!(texts.iter().any(|t| t == "Повторить"), "{texts:?}");
    assert!(!texts.iter().any(|t| t.contains(CAPTION)), "it waits no more: {texts:?}");
}

// ---- (0) the log ----

/// The errors among `lines` that say `why`.
fn errors_saying(lines: &[(tracing::Level, String)], why: &str) -> usize {
    lines.iter().filter(|(level, text)| *level == tracing::Level::ERROR && text.contains(why)).count()
}

fn failed_why(live: &Live) -> String {
    match live.state() {
        State::Failed(why) => why.clone(),
        other => panic!("the harness: the session gave up, now {other:?}"),
    }
}

/// Acceptance (0): SSH behind the ended desk is refused for good (no
/// key): the session gives up, and the log has one error with why. The
/// rounds before, while it is tried again, are no error; news after it
/// adds none.
#[test]
fn t65d_giving_up_after_the_desk_ended_is_one_error_in_the_log() {
    let t0 = Instant::now();
    let mut mac = Mac::on_the_desk(t0);
    let (why, lines) = logged(|| {
        let mut at = t0 + Duration::from_secs(300);
        mac.the_desk_ends(at);
        for _ in 0..2 {
            at = mac.wait();
            mac.ssh_fails(refused(), at);
        }
        at = mac.wait();
        mac.ssh_fails(Failed::Ssh { host: "web-01".into(), detail: "deploy@web-01: Permission denied (publickey).".into() }, at);
        let why = failed_why(&mac.live);
        hear(&mut mac.live, FromNet::Dropped("late news".into()), None, at);
        mac.live.due(at + Duration::from_secs(60));
        why
    });
    let errors: Vec<&String> = lines.iter().filter(|(l, _)| *l == tracing::Level::ERROR).map(|(_, t)| t).collect();
    assert_eq!(errors_saying(&lines, &why), 1, "one error says why the Mac gave up ({why:?}); errors: {errors:?}");
    assert_eq!(errors.len(), 1, "the tries before it and the news after it log no error: {errors:?}");
}

/// Acceptance (0): desks that end as soon as they are up, three in a
/// row: the log has the failure with the path to the desk's log.
#[test]
fn t65d_quick_desk_ends_are_in_the_log_with_the_desks_log() {
    let t0 = Instant::now();
    let mut mac = Mac::on_the_desk(t0);
    let (why, lines) = logged(|| {
        let mut at = t0;
        for n in 2..=10 {
            at += Duration::from_secs(1);
            mac.the_desk_ends(at);
            if matches!(mac.live.state(), State::Failed(_)) {
                break;
            }
            at = mac.wait();
            mac.on_a_new_desk(&format!("t{n}"), at);
        }
        failed_why(&mac.live)
    });
    assert!(why.contains("~/.local/state/nova/remote/desk.log"), "the harness: the session names the desk's log: {why:?}");
    assert_eq!(errors_saying(&lines, &why), 1, "one error says why, the desk's log with it: {lines:?}");
}

/// Acceptance (0): a start the server refuses is in the log.
#[test]
fn t65d_a_refused_start_is_in_the_log() {
    let t0 = Instant::now();
    let mut mac = Mac::new();
    let (why, lines) = logged(|| {
        mac.live.connect(server(), t0);
        mac.live.session.on(Event::Ssh(Ok(attach("t1"))), t0);
        assert_eq!(mac.live.state(), &State::Connecting, "the harness: QUIC connects");
        let no_desk = "NovaOS на сервере не запущена в режиме Remote Navision (nova-comp --backend remote).";
        hear(&mut mac.live, FromNet::Answered(Answer::Refused(Refusal::Other(no_desk.into()))), None, t0);
        failed_why(&mac.live)
    });
    assert_eq!(errors_saying(&lines, &why), 1, "one error says why: {lines:?}");
}

/// Acceptance (0): the person's own start that SSH refuses is in the log.
#[test]
fn t65d_the_persons_start_that_ssh_refuses_is_in_the_log() {
    let t0 = Instant::now();
    let mut mac = Mac::new();
    let (why, lines) = logged(|| {
        mac.live.connect(server(), t0);
        mac.ssh_fails(Failed::NoServer("web-01".into()), t0);
        failed_why(&mac.live)
    });
    assert_eq!(errors_saying(&lines, &why), 1, "one error says why: {lines:?}");
}

/// Guard: a link that drops and is tried again is no error.
#[test]
fn t65d_a_plain_drop_is_no_error() {
    let t0 = Instant::now();
    let mut mac = Mac::on_the_desk(t0);
    let ((), lines) = logged(|| {
        hear(&mut mac.live, FromNet::Dropped("timeout".into()), None, t0);
        assert!(matches!(mac.live.state(), State::Lost { .. }), "the harness: the link is lost");
    });
    let errors: Vec<_> = lines.iter().filter(|(l, _)| *l == tracing::Level::ERROR).collect();
    assert!(errors.is_empty(), "{errors:?}");
}
