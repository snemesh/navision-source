// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! While a connection starts: its steps, which one is under way and, if
//! it failed, why (the mockup's «Подключение»); and the banner over the
//! session when the link drops (the mockup's «Сеанс», lost).

use super::{text, Act, Look, Page};
use nova_anim::RectF;
use nova_paint::{Icon, Measure, Prim};
use nova_remote_client::State;

const STEPS: [(&str, &str); 4] = [
    ("Вход по SSH", "ключ из агента SSH"),
    ("Сервер Remote Navision", "его версия и порт"),
    ("Защищённый канал", "QUIC, TLS 1.3"),
    ("Интерфейс", "стол, окна, Dock"),
];
/// The height of a line of the failure.
const LINE: f32 = 18.0;

/// How far the start got: steps before it are done, it is under way.
/// While the desk restarts, SSH for a new one is under way between tries too.
fn reached(state: &State, restarting: bool) -> usize {
    match state {
        State::Lost { .. } if restarting => 0,
        State::Idle | State::Ssh | State::Failed(_) => 0,
        State::Connecting | State::Lost { .. } => 2,
        State::Live { .. } => 4,
    }
}

pub fn build(look: &Look, size: (f32, f32), name: &str, host: &str, state: &State, failed_at: usize, m: &mut dyn Measure) -> Page {
    steps(look, size, (name, host), state, failed_at, false, m)
}

/// The steps while the desk on the server restarts ([`nova_remote_client::Session::restarting`]):
/// SSH waits for the new one, and the page says so.
pub fn restarting(look: &Look, size: (f32, f32), name: &str, host: &str, state: &State, m: &mut dyn Measure) -> Page {
    steps(look, size, (name, host), state, 0, true, m)
}

fn steps(look: &Look, size: (f32, f32), (name, host): (&str, &str), state: &State, failed_at: usize, restarting: bool, m: &mut dyn Measure) -> Page {
    let p = look.p();
    let mut page = Page::default();
    look.fill(&mut page.prims, "bg", RectF::new(0.0, 0.0, size.0, size.1), 0.0, p.solid_window);
    let w = 440.0;
    let x = ((size.0 - w) / 2.0).max(16.0);
    let mut y = (size.1 / 2.0 - 170.0).max(24.0);
    text(&mut page.prims, x, y, name, look.text(20.0, 600, p.text));
    text(&mut page.prims, x, y + 28.0, host, look.mono(12.0, p.text_secondary));
    y += 64.0;
    let list = RectF::new(x, y, w, 4.0 * 52.0 + 16.0);
    look.tile(&mut page.prims, "steps", list, 14.0);
    let failed = matches!(state, State::Failed(_));
    let now = if failed { failed_at } else { reached(state, restarting) };
    for (i, (label, note)) in STEPS.iter().enumerate() {
        let row_y = y + 8.0 + i as f32 * 52.0;
        let mark = RectF::new(x + 18.0, row_y + 16.0, 20.0, 20.0);
        let a = &look.theme.accent;
        let (fill, ink) = if i < now {
            (a.success, p.text)
        } else if i == now && failed {
            (a.danger, p.text)
        } else if i == now {
            (look.accent(), p.text)
        } else {
            (p.track, p.text_tertiary)
        };
        look.fill(&mut page.prims, &format!("step{i}"), mark, 10.0, fill);
        if i < now {
            let tick = RectF::new(mark.x + 4.0, mark.y + 4.0, 12.0, 12.0);
            page.prims.push(Prim::Icon { rect: tick, icon: Icon::Check, color: look.theme.accent.on_accent });
        }
        text(&mut page.prims, x + 52.0, row_y + 10.0, label, look.text(14.0, 500, ink));
        text(&mut page.prims, x + 52.0, row_y + 28.0, note, look.text(12.0, 400, p.text_secondary));
    }
    y = list.y + list.h + 20.0;
    if let State::Failed(why) = state {
        // All of why, in lines: a path to a log is read whole.
        let style = look.text(13.0, 500, look.theme.accent.danger);
        let lines = nova_paint::wrap::lines(why, w, usize::MAX, &style, m).lines;
        for (i, line) in lines.iter().enumerate() {
            text(&mut page.prims, x, y + i as f32 * LINE, line, style);
        }
        y += lines.len().saturating_sub(1) as f32 * LINE + 28.0;
        let again = look.button(&mut page, "again", "Повторить", true, (x, y), Act::Connect(name.to_owned()), m);
        look.button(&mut page, "back", "К списку", false, (again.x + again.w + 8.0, y), Act::Cancel, m);
    } else {
        if restarting {
            text(&mut page.prims, x, y + 8.0, "Стол перезапускается, жду сервер", look.text(13.0, 400, p.text_secondary));
        }
        look.button(&mut page, "cancel", "Отмена", false, (x + w - look.button_w("Отмена", m), y), Act::Cancel, m);
    }
    page
}

/// The banner over the session while the link is down: the session shows
/// what it last showed, dimmed, and says the server goes on.
pub fn lost(look: &Look, size: (f32, f32), name: &str, mut under: Page, m: &mut dyn Measure) -> Page {
    let p = look.p();
    under.hits.clear();
    look.fill(&mut under.prims, "dim", RectF::new(0.0, 0.0, size.0, size.1), 0.0, p.scrim);
    let w = 420.0_f32.min(size.0 - 32.0);
    let r = RectF::new((size.0 - w) / 2.0, 70.0, w, 136.0);
    look.tile(&mut under.prims, "lost", r, 16.0);
    text(&mut under.prims, r.x + 22.0, r.y + 20.0, &format!("Связь с {name} прервалась"), look.text(15.0, 600, p.text));
    let note = look.text(13.0, 400, p.text_secondary);
    let say = "Переподключаюсь сам. Программы и агенты на сервере продолжают работать.";
    text(&mut under.prims, r.x + 22.0, r.y + 46.0, &m.ellipsize(say, w - 44.0, &note), note);
    let label = "Отключиться";
    look.button(&mut under, "leave", label, false, (r.x + r.w - 22.0 - look.button_w(label, m), r.y + r.h - 22.0 - 32.0), Act::Disconnect, m);
    under
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;
    use nova_theme::Mode;

    fn marks(page: &Page) -> usize {
        page.prims.iter().filter(|p| matches!(p, Prim::Icon { icon: Icon::Check, .. })).count()
    }

    #[test]
    fn the_steps_follow_the_session() {
        let theme = theme();
        let look = Look { theme: &theme, mode: Mode::Light };
        let at = |state: &State| build(&look, (920.0, 600.0), "web", "deploy@web-01", state, 0, &mut Mono);
        assert_eq!(marks(&at(&State::Ssh)), 0);
        assert_eq!(marks(&at(&State::Connecting)), 2);
        let page = at(&State::Connecting);
        assert_eq!(page.hit(press(&page, &Act::Cancel)), Some(&Act::Cancel));
    }

    #[test]
    fn a_failure_says_why_and_offers_another_try() {
        let theme = theme();
        let look = Look { theme: &theme, mode: Mode::Dark };
        let state = State::Failed("На web-01 нет сервера Remote Navision".into());
        let page = build(&look, (920.0, 600.0), "web", "deploy@web-01", &state, 1, &mut Mono);
        assert_eq!(marks(&page), 1, "SSH went through");
        assert!(texts(&page).contains(&"На web-01 нет сервера Remote Navision"));
        assert_eq!(page.hit(press(&page, &Act::Connect("web".into()))), Some(&Act::Connect("web".into())));
    }

    #[test]
    fn the_lost_banner_takes_the_presses_from_the_session() {
        let theme = theme();
        let look = Look { theme: &theme, mode: Mode::Light };
        let mut under = Page::default();
        under.hits.push((RectF::new(0.0, 0.0, 920.0, 600.0), Act::Add));
        let page = lost(&look, (920.0, 600.0), "build-node", under, &mut Mono);
        assert!(texts(&page).contains(&"Связь с build-node прервалась"));
        assert_eq!(page.hit((5.0, 5.0)), None);
        assert_eq!(page.hit(press(&page, &Act::Disconnect)), Some(&Act::Disconnect));
    }
}

/// T65c: the Mac gave up after the desk ended as soon as it
/// was up, three times in a row (T65b): the person reads all of why on the
/// page «Подключение» and on the server's card, the path to the desk's log
/// whole, nothing cut off with «…».
#[cfg(test)]
pub(crate) mod t65c {
    use super::super::testkit::*;
    use super::*;
    use nova_remote_client::session::{Do, Event, Session};
    use nova_remote_protocol::control::Leave;
    use nova_remote_protocol::hello::{Answer, Attach, Peer, Welcome};
    use nova_theme::Mode;
    use std::time::{Duration, Instant};

    /// Where the desk's log is on the server.
    pub const DESK_LOG: &str = "~/.local/state/nova/remote/desk.log";
    /// The window as it opens (app.rs) and as the other pages' tests draw it.
    pub const SIZES: [(f32, f32); 2] = [(1280.0, 800.0), (920.0, 600.0)];

    /// What the session says when desks end as soon as they are up, as it
    /// says it: each desk ends a second after the Mac came on it.
    pub fn quick_desk_failure() -> String {
        let mut s = Session::new();
        let mut at = Instant::now();
        s.on(Event::Connect, at);
        for n in 1..=10 {
            let attach = Attach { port: 60001, fingerprint: "fp".into(), token: format!("t{n}"), versions: (1, 1), build: String::new() };
            s.on(Event::Ssh(Ok(attach)), at);
            let welcome = Welcome { version: 1, session: "s".into(), ticket: format!("tk{n}"), server: Peer::default() };
            s.on(Event::Answered(Answer::Welcome(welcome)), at);
            assert!(matches!(s.state(), State::Live { .. }), "the harness: on desk {n}, now {:?}", s.state());
            at += Duration::from_secs(1);
            let mut did = s.on(Event::Left(Leave::Stopping), at);
            did.extend(s.on(Event::Dropped("the compositor went away".into()), at));
            while !did.contains(&Do::RunSsh) {
                if let State::Failed(why) = s.state() {
                    return why.clone();
                }
                let Some(due) = did.iter().find_map(|d| if let Do::WakeAt(due) = d { Some(*due) } else { None }) else {
                    panic!("the harness: the session neither waits, starts nor gives up: {did:?}, now {:?}", s.state())
                };
                at = due;
                did = s.on(Event::Due, at);
            }
            at += Duration::from_secs(1);
        }
        panic!("the harness: ten quick desk ends and the session still goes on: {:?}", s.state())
    }

    /// The texts of `page` that are not in `fixed`: what it says of the
    /// failure, with where each is drawn and how.
    pub fn said<'a>(page: &'a Page, fixed: &[&str]) -> Vec<(&'a str, (f32, f32), nova_paint::TextStyle)> {
        page.prims
            .iter()
            .filter_map(|p| match p {
                Prim::Text { pos, text, style } if !fixed.contains(&text.as_str()) => Some((text.as_str(), *pos, *style)),
                _ => None,
            })
            .collect()
    }

    /// Every word of `why` is among the lines, the path to the log whole in
    /// one of them, and none is cut off.
    pub fn all_of(why: &str, lines: &[(&str, (f32, f32), nova_paint::TextStyle)], what: &str) {
        let texts: Vec<&str> = lines.iter().map(|(t, ..)| *t).collect();
        assert!(texts.iter().all(|t| !t.contains('…')), "{what}: nothing cut off: {texts:?}");
        assert!(texts.iter().any(|t| t.contains(DESK_LOG)), "{what}: the path to the desk's log whole in one line: {texts:?}");
        let joined = texts.join(" ");
        for word in why.split_whitespace() {
            assert!(joined.contains(word), "{what}: «{word}» of {why:?} is drawn: {texts:?}");
        }
    }

    /// Acceptance (1): the page «Подключение» shows all of the failure
    /// within the window, the path to the log whole, the buttons under it.
    #[test]
    fn t65c_the_connect_page_shows_the_quick_desk_failure_whole() {
        let why = quick_desk_failure();
        assert!(why.contains(DESK_LOG), "the harness: the session names the log: {why:?}");
        let theme = theme();
        let look = Look { theme: &theme, mode: Mode::Dark };
        let mut fixed = vec!["web", "deploy@web-01", "Повторить", "К списку"];
        fixed.extend(STEPS.iter().flat_map(|(label, note)| [*label, *note]));
        for size in SIZES {
            let page = build(&look, size, "web", "deploy@web-01", &State::Failed(why.clone()), 0, &mut Mono);
            let lines = said(&page, &fixed);
            all_of(&why, &lines, &format!("{size:?}"));
            for (text, pos, style) in &lines {
                let right = pos.0 + Mono.text_width(text, style);
                assert!(right <= size.0 - 16.0, "{size:?}: {text:?} ends at {right}, past the window");
            }
            let again = page.hits.iter().find(|(_, a)| *a == Act::Connect("web".into())).expect("«Повторить» is on the page").0;
            let last = lines.iter().map(|(_, pos, style)| pos.1 + style.size).fold(0.0, f32::max);
            assert!(last <= again.y, "{size:?}: the failure's last line (to {last}) is above «Повторить» (at {})", again.y);
        }
    }

    /// Guard: a short failure is drawn as it is, on one line.
    #[test]
    fn t65c_a_short_failure_is_one_line() {
        let theme = theme();
        let look = Look { theme: &theme, mode: Mode::Light };
        let why = "На web-01 нет сервера Remote Navision";
        let page = build(&look, (920.0, 600.0), "web", "deploy@web-01", &State::Failed(why.into()), 1, &mut Mono);
        let mut fixed = vec!["web", "deploy@web-01", "Повторить", "К списку"];
        fixed.extend(STEPS.iter().flat_map(|(label, note)| [*label, *note]));
        let texts: Vec<&str> = said(&page, &fixed).iter().map(|(t, ..)| *t).collect();
        assert_eq!(texts, [why]);
    }
}
