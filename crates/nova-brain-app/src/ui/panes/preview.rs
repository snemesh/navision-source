// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Превью»: the chat's dev servers, as Claude Code's preview pane — the
//! servers of the folder's `.claude/launch.json` with ▶ «Запустить» (a tab
//! of «Терминал» runs it), ■ «Остановить» and «Открыть» (its port in the
//! browser beside the window), then the pages seen in the conversation (a
//! server the agent started, an HTML file it changed). A folder with no
//! launch file is offered to have the agent write one. «Выбрать элемент»
//! waits for a click on the page and gives the element to the draft
//! ([`nova_brain::preview::pick`]). What it shows is the
//! model's ([`nova_brain::preview`]): drawing it asks for what is missing.

use crate::words::ui as w;
use super::{BrainAction, Pane, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::layout::PaneId;
use nova_brain::preview::launch::Server;
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, Icon, PlateStyle, Tint};

pub(super) struct Preview;

pub(crate) const ID: PaneId = PaneId("preview");

/// A server's card, a page's row, a section's head.
const CARD: f32 = 56.0;
const ROW: f32 = 34.0;
const HEAD: f32 = 30.0;
const PAD: f32 = 14.0;

impl Pane for Preview {
    fn id(&self) -> PaneId {
        ID
    }
    fn title(&self) -> &'static str {
        w::preview_pane()
    }
    fn icon(&self) -> Icon {
        Icon::Eye
    }
    fn name(&self, app: &BrainApp, what: &str) -> String {
        let server = |i: &str| servers(app).get(i.parse::<usize>().unwrap_or(usize::MAX)).map(|s| s.name.clone()).unwrap_or_default();
        match what.split_once(':') {
            Some(("start", i)) => format!("{} {}", w::preview_start(), server(i)),
            Some(("stop", i)) => format!("{} {}", w::preview_stop(), server(i)),
            Some(("open", url)) => format!("{} {url}", w::preview_open()),
            _ if what == "ask" => w::preview_ask().into(),
            _ if what == "pick" => if app.picking() { w::preview_pick_cancel() } else { w::preview_pick() }.into(),
            _ => format!("{}: {what}", self.title()),
        }
    }
    fn act(&self, app: &mut BrainApp, what: &str) {
        let server = |app: &BrainApp, i: &str| servers(app).get(i.parse::<usize>().unwrap_or(usize::MAX)).cloned();
        match what.split_once(':') {
            Some(("start", i)) => {
                if let Some(s) = server(app, i) {
                    app.start_server(&s);
                }
            }
            Some(("stop", i)) => {
                if let Some(s) = server(app, i) {
                    app.stop_server(&s);
                }
            }
            Some(("open", url)) => app.open_preview(url),
            _ if what == "ask" => app.say(&w::preview_ask_prompt(nova_brain::preview::launch::FILE)),
            _ if what == "pick" => app.pick_element(),
            _ => {}
        }
    }
    fn draw(&self, b: &mut B, app: &mut BrainApp, r: RectF, m: &mut dyn Measure) {
        app.want_launches();
        app.want_terminals();
        b.hit(r, BrainAction::Pane(ID, String::new()));
        let (x, w) = (r.x + PAD, r.w - 2.0 * PAD);
        let mut y = r.y + 12.0;
        let pick = match app.picking() {
            true => Button::new(w::preview_pick_cancel(), Size::S).icon(Icon::Close),
            false => Button::new(w::preview_pick(), Size::S).icon(Icon::Pointer),
        };
        b.button("preview-pick", x, y, pick, BrainAction::Pane(ID, "pick".into()), m);
        // The hint is over the composer (the pane may be closed meanwhile).
        y += Size::S.height() + 8.0;
        y = section(b, w::preview_servers(), x, y, w, m);
        match app.launches() {
            None => y = quiet(b, w::files_reading(), x, y, w, m),
            Some(Some(Err(why))) => y = quiet(b, &w::preview_bad(why), x, y, w, m),
            Some(None) => {
                y = quiet(b, w::preview_no_file(), x, y, w, m);
                if app.current.is_some() {
                    let ask = Button::new(w::preview_ask(), Size::S).icon(Icon::Spark);
                    b.button("preview-ask", x, y, ask, BrainAction::Pane(ID, "ask".into()), m);
                    y += Size::S.height() + 12.0;
                }
            }
            Some(Some(Ok(list))) if list.is_empty() => y = quiet(b, w::preview_no_file(), x, y, w, m),
            Some(Some(Ok(list))) => {
                for (i, s) in list.clone().iter().enumerate() {
                    let running = app.server_tab(s).is_some();
                    card(b, s, i, running, RectF::new(x, y, w, CARD), m);
                    y += CARD + 8.0;
                }
            }
        }
        y += 8.0;
        let pages = app.preview_targets();
        y = section(b, w::preview_seen(), x, y, w, m);
        if pages.is_empty() {
            quiet(b, w::preview_none_seen(), x, y, w, m);
        }
        for t in pages.iter().take(8) {
            page(b, &t.label, &t.url, RectF::new(x, y, w, ROW), m);
            y += ROW;
        }
    }
}

/// The servers of the chat's folder, as the pane shows them.
fn servers(app: &BrainApp) -> Vec<Server> {
    match app.launches() {
        Some(Some(Ok(list))) => list.clone(),
        _ => Vec::new(),
    }
}

/// A section's head at `y`; where what is under it starts.
fn section(b: &mut B, title: &str, x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    let st = b.ts(11.5, 600, b.text2());
    b.line(x + 2.0, y, HEAD, m.ellipsize(&title.to_uppercase(), w, &st), st);
    y + HEAD
}

/// A quiet note at `y`; where what is under it starts.
fn quiet(b: &mut B, text: &str, x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    let st = b.ts(13.0, 400, b.text2());
    let lines = nova_paint::wrap::lines(text, w - 4.0, 3, &st, m).lines;
    let mut y = y;
    for line in lines {
        b.line(x + 2.0, y, 20.0, line, st);
        y += 20.0;
    }
    y + 8.0
}

/// A server's card: a dot lit while it runs, its name, its command and
/// port; ▶ «Запустить», else «Открыть» and ■ «Остановить».
fn card(b: &mut B, s: &Server, i: usize, running: bool, r: RectF, m: &mut dyn Measure) {
    b.frost("preview-card", r, 12.0);
    let on = b.theme.accent.success;
    let dot = if running { on } else { b.text2().with_alpha(0.35) };
    b.plate("preview-dot", RectF::new(r.x + 14.0, r.y + 16.0, 8.0, 8.0), PlateStyle::fill(4.0, dot, dot));
    let by = r.y + (CARD - Size::S.height()) / 2.0;
    let mut right = r.x + r.w - 12.0;
    let mut put = |b: &mut B, button: Button, what: String, m: &mut dyn Measure| {
        right -= button.width(m);
        b.button("preview-run", right, by, button, BrainAction::Pane(ID, what), m);
        right -= 8.0;
    };
    if running {
        put(b, Button::new(w::preview_stop(), Size::S).icon(Icon::Stop), format!("stop:{i}"), m);
        if let Some(url) = s.url() {
            put(b, Button::new(w::preview_open(), Size::S).icon(Icon::Eye), format!("open:{url}"), m);
        }
    } else {
        let start = Button::new(w::preview_start(), Size::S).icon(Icon::Play).tint(Tint::Accent(b.theme.accent.chosen[1]));
        put(b, start, format!("start:{i}"), m);
    }
    let x = r.x + 30.0;
    let room = right - 8.0 - x;
    let ns = b.ts(13.5, 600, b.text1());
    // «работает» by the name, in the dot's green: the command line under it is cut first.
    let rs = b.ts(12.0, 500, on);
    let state = if running { w::preview_running() } else { "" };
    let sw = if running { m.text_width(state, &rs) + 8.0 } else { 0.0 };
    let name = m.ellipsize(&s.name, (room - sw).max(0.0), &ns);
    let nw = m.text_width(&name, &ns);
    b.line(x, r.y + 8.0, 22.0, name, ns);
    if running {
        b.line(x + nw + 8.0, r.y + 8.0, 22.0, state, rs);
    }
    let what = match s.port {
        Some(p) => format!("{} · :{p}", s.command()),
        None => s.command(),
    };
    let cs = b.mono(11.5, b.text2());
    b.line(x, r.y + 30.0, 18.0, m.ellipsize(&what, room, &cs), cs);
}

/// A page seen in the conversation, and «Открыть».
fn page(b: &mut B, label: &str, url: &str, r: RectF, m: &mut dyn Measure) {
    crate::ui::sidebar::lit(b, "preview-lit", r);
    let c = b.text2();
    b.icon(RectF::new(r.x + 8.0, r.y + (r.h - 14.0) / 2.0, 14.0, 14.0), Icon::Globe, c);
    let open = Button::new(w::preview_open(), Size::S);
    let ow = open.width(m);
    b.button("preview-open", r.x + r.w - 8.0 - ow, r.y + (r.h - Size::S.height()) / 2.0, open, BrainAction::Pane(ID, format!("open:{url}")), m);
    let st = b.ts(13.0, 400, b.text1());
    b.line(r.x + 30.0, r.y, r.h, m.ellipsize(label, r.w - 30.0 - ow - 16.0, &st), st);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draft::DraftView;
    use crate::select::Selection;
    use crate::ui::tests::{app, marks, theme, Mono};
    use crate::ui::{brain_body, FieldSpots, TranscriptRows};

    fn hits(a: &mut BrainApp) -> Vec<BrainAction> {
        let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
        let body = brain_body(a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (1400.0, 800.0), &theme(), nova_theme::Mode::Light, true, &mut Mono);
        body.hits.into_iter().map(|h| h.action).collect()
    }

    #[test]
    fn the_folders_servers_start_from_the_pane_and_a_folder_without_them_asks_the_agent() {
        let dir = std::env::temp_dir().join(format!("nova-brain-preview-pane-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(".claude")).unwrap();
        let mut a = app();
        a.new_chat.cwd = dir.to_string_lossy().into_owned();
        a.layout.toggle(ID);
        let read = |a: &mut BrainApp| {
            hits(a);
            // Read on a thread, a job of the window.
            a.rest();
            assert!(a.launches().is_some(), "the launch file was never read");
            hits(a)
        };
        let none = read(&mut a);
        assert!(!none.iter().any(|h| matches!(h, BrainAction::Pane(ID, w) if w.starts_with("start"))), "no file: nothing to start");
        assert!(!none.contains(&BrainAction::Pane(ID, "ask".into())), "no chat open: no agent to ask");
        std::fs::write(dir.join(".claude/launch.json"), r#"{"configurations":[{"name":"docs","runtimeExecutable":"python3","runtimeArgs":["-m","http.server"],"port":8123}]}"#).unwrap();
        a.preview.launches.stale();
        let found = read(&mut a);
        assert!(found.contains(&BrainAction::Pane(ID, "start:0".into())), "its server, to start: {found:?}");
        assert_eq!(Preview.name(&a, "start:0"), format!("{} docs", w::preview_start()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
