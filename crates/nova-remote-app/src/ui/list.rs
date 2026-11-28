// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The first page: the servers the person added, each with how it is now
//! and its one action, and the button that adds another (the mockup's
//! «Список серверов»).

use super::{text, Act, Look, Page};
use nova_anim::RectF;
use nova_paint::button::Size;
use nova_paint::{Icon, Measure, Prim};
use nova_remote_client::Server;
use nova_theme::Color;

/// How a server is, as the app knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Not connected now.
    Idle,
    Connecting,
    Live,
    /// The last try failed, and why.
    Failed(String),
    /// «Развернуть» installs on it: the step.
    Deploying(String),
}

pub struct Row<'a> {
    pub server: &'a Server,
    pub status: Status,
}

const PAD: f32 = 32.0;
const GAP: f32 = 16.0;
const CARD_H: f32 = 148.0;
const HEAD: f32 = 96.0;
/// The height of a line under the name past the first: a card with a
/// longer failure grows by it, and so does its neighbour in the row.
const LINE: f32 = 17.0;
/// A card's side padding, the gap between its buttons, and the least room
/// between «Развернуть» and the round buttons at the right.
const SIDE: f32 = 18.0;
const BETWEEN: f32 = 8.0;
const APART: f32 = 16.0;
const DEPLOY: &str = "Развернуть";

pub fn build(look: &Look, size: (f32, f32), rows: &[Row], m: &mut dyn Measure) -> Page {
    let mut page = Page::default();
    let p = look.p();
    look.fill(&mut page.prims, "bg", RectF::new(0.0, 0.0, size.0, size.1), 0.0, p.solid_window);
    let mut eyebrow = look.mono(11.0, p.text_secondary);
    eyebrow.tracking = 0.14;
    text(&mut page.prims, PAD, PAD, "СЕРВЕРЫ", eyebrow);
    text(&mut page.prims, PAD, PAD + 18.0, "К чему подключиться", look.text(22.0, 600, p.text));
    let add = "Добавить сервер";
    look.button(&mut page, "add", add, true, (size.0 - PAD - look.button_w(add, m), PAD + 8.0), Act::Add, m);

    if rows.is_empty() {
        let y = size.1 / 2.0 - 30.0;
        text(&mut page.prims, PAD, y, "Серверов пока нет", look.text(17.0, 600, p.text));
        let hint = "Добавьте машину с Ubuntu, на которую вы входите по SSH: приложение поставит туда сервер само.";
        text(&mut page.prims, PAD, y + 28.0, hint, look.text(13.0, 400, p.text_secondary));
        return page;
    }
    // Two cards in a row while each holds its actions side by side; a
    // narrower window has one in a row, and no card is narrower than its
    // actions: they would lie one on another, and a press on «Развернуть»
    // would change the server instead.
    let (full, least) = (size.0 - 2.0 * PAD, least_w(look, m));
    let half = (full - GAP) / 2.0;
    let (cols, w) = if half >= least { (2, half) } else { (1, full.max(least)) };
    let details: Vec<Vec<String>> = rows.iter().map(|row| detail(look, &row.status, w - 2.0 * SIDE, m)).collect();
    let mut y = HEAD + PAD;
    for (line, (two, their)) in rows.chunks(cols).zip(details.chunks(cols)).enumerate() {
        let more = their.iter().map(|d| d.len().saturating_sub(1)).max().unwrap_or(0);
        let h = CARD_H + more as f32 * LINE;
        for (col, (row, detail)) in two.iter().zip(their).enumerate() {
            let rect = RectF::new(PAD + col as f32 * (w + GAP), y, w, h);
            card(look, &mut page, line * cols + col, rect, row, detail, m);
        }
        y += h + GAP;
    }
    page
}

/// The least width of a card whose actions do not meet: the widest main
/// action of a server not connected, «Развернуть», and the two round
/// buttons at the right.
fn least_w(look: &Look, m: &mut dyn Measure) -> f32 {
    let main = [Status::Idle, Status::Failed(String::new())].iter().map(|s| look.button_w(say(look, s).3, m)).fold(0.0, f32::max);
    let round = 2.0 * Size::M.height() + BETWEEN;
    SIDE + main + BETWEEN + look.button_w(DEPLOY, m) + APART + round + SIDE
}

/// The line under the name, `max` wide: a failure in as many lines as it
/// takes (a path to a log is read whole), anything else on one.
fn detail(look: &Look, status: &Status, max: f32, m: &mut dyn Measure) -> Vec<String> {
    let (_, _, said, ..) = say(look, status);
    let small = look.text(13.0, 400, look.p().text_secondary);
    match status {
        Status::Failed(_) => nova_paint::wrap::lines(&said, max, usize::MAX, &small, m).lines,
        _ => vec![m.ellipsize(&said, max, &small)],
    }
}

fn card(look: &Look, page: &mut Page, i: usize, r: RectF, row: &Row, detail: &[String], m: &mut dyn Measure) {
    let p = look.p();
    let id = format!("card{i}");
    look.tile(&mut page.prims, &id, r, 14.0);
    let icon = RectF::new(r.x + 18.0, r.y + 18.0, 44.0, 44.0);
    let [top, bottom] = look.theme.apps.terminal.fill;
    page.prims.push(Prim::Plate { id: format!("{id}-icon"), rect: icon, style: nova_paint::PlateStyle::fill(11.0, top, bottom) });
    let glyph = RectF::new(icon.x + 12.0, icon.y + 12.0, 20.0, 20.0);
    page.prims.push(Prim::Icon { rect: glyph, icon: Icon::Server, color: look.theme.apps.terminal.fg });
    let x = icon.x + icon.w + 14.0;
    let name_max = r.x + r.w - x - 120.0;
    let name = look.text(15.0, 600, p.text);
    text(&mut page.prims, x, r.y + 20.0, &m.ellipsize(&row.server.name, name_max, &name), name);
    let host = look.mono(12.0, p.text_secondary);
    text(&mut page.prims, x, r.y + 42.0, &m.ellipsize(&row.server.ssh, name_max, &host), host);

    let (dot, said, _, action, main) = say(look, &row.status);
    let label = look.text(12.0, 500, p.text_secondary);
    let lw = m.text_width(said, &label);
    let lx = r.x + r.w - 18.0 - lw;
    look.fill(&mut page.prims, &format!("{id}-dot"), RectF::new(lx - 14.0, r.y + 25.0, 8.0, 8.0), 4.0, dot);
    text(&mut page.prims, lx, r.y + 21.0, said, label);
    let small = look.text(13.0, 400, p.text_secondary);
    for (n, line) in detail.iter().enumerate() {
        text(&mut page.prims, r.x + 18.0, r.y + 76.0 + n as f32 * LINE, line, small);
    }
    let name = row.server.name.clone();
    let act = match row.status {
        Status::Live => Act::Disconnect,
        Status::Deploying(_) => Act::Deploy(name.clone()),
        _ => Act::Connect(name.clone()),
    };
    let at = (r.x + 18.0, r.y + r.h - 18.0 - 32.0);
    let done = look.button(page, &format!("{id}-go"), action, main, at, act, m);
    if matches!(row.status, Status::Idle | Status::Failed(_)) {
        let at = (done.x + done.w + BETWEEN, at.1);
        look.button(page, &format!("{id}-deploy"), DEPLOY, false, at, Act::Deploy(name.clone()), m);
        // Change and remove: round icons at the card's right, out of the way.
        let s = done.h;
        let rm = RectF::new(r.x + r.w - SIDE - s, at.1, s, s);
        look.icon_button(page, &format!("{id}-rm"), Icon::Trash, rm, Act::Remove(name.clone()));
        let edit = RectF::new(rm.x - BETWEEN - s, at.1, s, s);
        look.icon_button(page, &format!("{id}-edit"), Icon::Edit, edit, Act::Edit(name));
    }
}

/// The dot, the word, the line under the name, the action and whether it
/// is the main one.
fn say(look: &Look, status: &Status) -> (Color, &'static str, String, &'static str, bool) {
    let a = &look.theme.accent;
    match status {
        Status::Idle => (look.p().text_tertiary, "Не подключён", "Вход по SSH, затем свой быстрый канал.".into(), "Подключиться", true),
        Status::Connecting => (a.warning, "Подключаюсь", "Вхожу по SSH и открываю канал…".into(), "Отмена", false),
        Status::Live => (a.success, "В сеансе", "Окна и агенты работают на сервере.".into(), "Отключиться", false),
        Status::Failed(why) => (a.danger, "Не вышло", why.clone(), "Повторить", true),
        Status::Deploying(step) => (a.warning, "Разворачиваю", step.clone(), "Ход установки", false),
    }
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;
    use nova_theme::Mode;

    fn servers() -> Vec<Server> {
        vec![Server::new("", "user@build-node", 22).unwrap(), Server::new("web", "deploy@web-01", 22).unwrap()]
    }

    #[test]
    fn each_server_has_its_card_and_its_action() {
        let theme = theme();
        let look = Look { theme: &theme, mode: Mode::Light };
        let servers = servers();
        let rows = [Row { server: &servers[0], status: Status::Live }, Row { server: &servers[1], status: Status::Idle }];
        let page = build(&look, (920.0, 600.0), &rows, &mut Mono);
        let texts = texts(&page);
        for t in ["К чему подключиться", "build-node", "user@build-node", "В сеансе", "web", "Не подключён"] {
            assert!(texts.contains(&t), "{t} in {texts:?}");
        }
        assert_eq!(page.hit(press(&page, &Act::Disconnect)), Some(&Act::Disconnect));
        assert_eq!(page.hit(press(&page, &Act::Connect("web".into()))), Some(&Act::Connect("web".into())));
        assert!(page.hits.iter().all(|(_, a)| *a != Act::Remove("build-node".into())), "a live server is not removed from under the person");
        assert_eq!(page.hit(press(&page, &Act::Add)), Some(&Act::Add));
        assert_eq!(page.hit(press(&page, &Act::Deploy("web".into()))), Some(&Act::Deploy("web".into())));
        assert_eq!(page.hit(press(&page, &Act::Edit("web".into()))), Some(&Act::Edit("web".into())));
        assert_eq!(page.hit(press(&page, &Act::Remove("web".into()))), Some(&Act::Remove("web".into())));
        assert_eq!(page.hit((1.0, 590.0)), None);
    }

    #[test]
    fn in_a_narrow_window_no_action_lies_on_another() {
        let theme = theme();
        let look = Look { theme: &theme, mode: Mode::Light };
        let servers = servers();
        let failed = Status::Failed("нет связи".into());
        for width in [320.0, 600.0, 760.0, 920.0, 1280.0] {
            let rows = [Row { server: &servers[0], status: failed.clone() }, Row { server: &servers[1], status: Status::Idle }];
            let page = build(&look, (width, 600.0), &rows, &mut Mono);
            for (i, (a, act)) in page.hits.iter().enumerate() {
                assert_eq!(page.hit(press(&page, act)), Some(act), "{act:?} at {width}");
                for (b, other) in &page.hits[i + 1..] {
                    let apart = a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
                    assert!(apart, "{act:?} and {other:?} meet at {width}");
                }
            }
        }
        // One card in a row where two would not hold their actions, two where they do.
        let rows = [Row { server: &servers[0], status: Status::Idle }, Row { server: &servers[1], status: Status::Idle }];
        let at = |width: f32| {
            let page = build(&look, (width, 600.0), &rows, &mut Mono);
            let y = |name: &str| page.hits.iter().find(|(_, a)| *a == Act::Deploy(name.into())).unwrap().0.y;
            (y("build-node"), y("web"))
        };
        let (first, second) = at(600.0);
        assert!(second > first, "the second card is under the first");
        let (first, second) = at(1280.0);
        assert_eq!(first, second, "side by side");
    }

    #[test]
    fn a_failure_says_why() {
        let theme = theme();
        let look = Look { theme: &theme, mode: Mode::Dark };
        let servers = servers();
        let rows = [Row { server: &servers[1], status: Status::Failed("На web-01 нет сервера Remote Navision".into()) }];
        let texts_of = build(&look, (920.0, 600.0), &rows, &mut Mono);
        assert!(texts(&texts_of).contains(&"На web-01 нет сервера Remote Navision"));
        assert!(texts(&texts_of).contains(&"Повторить"));
    }

    /// T65c acceptance (1): the server's card shows all of why the Mac gave
    /// up after three quick desk ends, the path to the desk's log whole,
    /// within the card and above its buttons.
    #[test]
    fn t65c_the_card_shows_the_quick_desk_failure_whole() {
        use super::super::connect::t65c::{all_of, quick_desk_failure, said, SIZES};
        let why = quick_desk_failure();
        let theme = theme();
        let look = Look { theme: &theme, mode: Mode::Dark };
        let servers = servers();
        let rows = [Row { server: &servers[1], status: Status::Failed(why.clone()) }];
        let fixed = ["СЕРВЕРЫ", "К чему подключиться", "Добавить сервер", "web", "deploy@web-01", "Не вышло", "Повторить", "Развернуть"];
        for size in SIZES {
            let page = build(&look, size, &rows, &mut Mono);
            let lines = said(&page, &fixed);
            all_of(&why, &lines, &format!("{size:?}"));
            let hit = |act: Act| page.hits.iter().find(|(_, a)| *a == act).unwrap_or_else(|| panic!("{act:?} on the card")).0;
            let (go, rm) = (hit(Act::Connect("web".into())), hit(Act::Remove("web".into())));
            for (text, pos, style) in &lines {
                let right = pos.0 + Mono.text_width(text, style);
                assert!(right <= rm.x + rm.w, "{size:?}: {text:?} ends at {right}, past the card (to {})", rm.x + rm.w);
                assert!(pos.1 + style.size <= go.y, "{size:?}: {text:?} (at {}) is above the card's buttons (at {})", pos.1, go.y);
            }
        }
    }

    #[test]
    fn an_empty_list_says_what_to_do() {
        let theme = theme();
        let page = build(&Look { theme: &theme, mode: Mode::Light }, (920.0, 600.0), &[], &mut Mono);
        assert!(texts(&page).contains(&"Серверов пока нет"));
        assert_eq!(page.hit(press(&page, &Act::Add)), Some(&Act::Add));
    }
}
