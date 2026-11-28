// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use crate::local::testkit::Mono;
use nova_anim::RectF;
use nova_paint::{Bitmap, Icon};
use nova_remote_protocol::scene::local::command::{Ask, AskOption as WireOption, Step};
use nova_remote_protocol::scene::BitmapRef;
use nova_remote_protocol::BlobId;
use nova_theme::{Mode, Theme};
use std::time::Duration;

fn theme() -> Theme {
    Theme::from_json(include_str!("../../../../../design/tokens.json")).unwrap()
}

const SCREEN: (f32, f32) = (1280.0, 800.0);
const ZONE: RectF = RectF { x: 0.0, y: 0.0, w: 1280.0, h: 800.0 };
const PILL: RectF = RectF { x: 500.0, y: 8.0, w: 280.0, h: 34.0 };

fn look() -> Look {
    Look { theme: theme(), mode: Mode::Light, blur: true, solid: false, motion: true, recolor: None }
}

fn icon() -> Bitmap {
    static ICON: std::sync::OnceLock<Bitmap> = std::sync::OnceLock::new();
    ICON.get_or_init(|| Bitmap::new(2, 2, vec![90; 16])).clone()
}

fn wire_icon() -> BitmapRef {
    BitmapRef { width: 2, height: 2, blob: BlobId::of(&[90; 16]) }
}

fn bitmaps(r: &BitmapRef) -> Option<Bitmap> {
    (*r == wire_icon()).then(icon)
}

fn rows(keys: &[u64]) -> Vec<Row> {
    keys.iter()
        .map(|&key| match key {
            u64::MAX => Row { key, title: "Спросить Nova «тер»".into(), tag: "Tab".into(), face: Face::Nova },
            1 => {
                let face = Face::Program { icon: Some(wire_icon()), app_id: "org.telegram".into() };
                Row { key, title: "Телеграм".into(), tag: "Приложение".into(), face }
            }
            k => Row { key, title: format!("Строка {k}"), tag: "Окно".into(), face: Face::Glyph(Icon::Grid) },
        })
        .collect()
}

fn model(keys: &[u64], selected: u32) -> CommandModel {
    let (text, caret, rows) = ("тер".to_string(), 6, rows(keys));
    CommandModel { state: BarState::Open, zone: ZONE, screen: SCREEN, pill: PILL, motion: true, text, caret, rows, selected, ..CommandModel::default() }
}

/// What the server's own shell draws for `model` at `live`'s pose.
fn server(model: &CommandModel, live: &CommandLive) -> Vec<Prim> {
    let t = theme();
    let rows: Vec<CommandRow> = model.rows.iter().map(|r| row(r, &mut bitmaps)).collect();
    let shown = model.answer.as_ref().map(Shown::of);
    let view = CommandBarView {
        text: &model.text,
        caret: model.caret as usize,
        selection: None,
        rows: &rows,
        selected: model.selected as usize,
        answer: model.answer.as_ref().zip(shown.as_ref()).map(|(a, s)| s.view(a)),
        pose: Some(live.pose()),
    };
    let input = ShellInput { command_bar: Some(view), blur: true, ..ShellInput::bare(SCREEN, ZONE, &t, Mode::Light, false) };
    let scene = nova_shell_ui::build(&input, &mut Mono);
    scene.prims[scene.parts.command.clone()].to_vec()
}

fn at(t: Instant, ms: u64) -> Instant {
    t + Duration::from_millis(ms)
}

/// The server's bar for the same events, ticked with the same drawn height.
struct Server {
    live: CommandLive,
    model: CommandModel,
}

impl Server {
    fn open(model: CommandModel) -> Self {
        let mut live = CommandLive::opening(PILL, None, true);
        live.rows(&keys(&model), &[]);
        Server { live, model }
    }

    fn tick(&mut self, now: Instant, drawn: Option<f32>) -> Vec<Prim> {
        self.live.tick(now, self.model.selected as usize, drawn);
        server(&self.model, &self.live)
    }
}

fn drawn(prims: &[Prim]) -> Option<f32> {
    prims.iter().find_map(|p| match p {
        Prim::Plate { id, rect, .. } if id == "cmd" => Some(rect.h),
        _ => None,
    })
}

#[test]
fn it_opens_and_its_rows_move_as_on_the_server() {
    let (l, t0) = (look(), Instant::now());
    let mut client = LocalCommand::default();
    client.model(Model::Command(Box::new(model(&[1, 2, 3, u64::MAX], 0))), t0);
    let mut server = Server::open(model(&[1, 2, 3, u64::MAX], 0));
    let mut last = None;
    for ms in (0..1500).step_by(16) {
        client.step(at(t0, ms));
        let mine = client.prims(&l, &mut Mono, &mut bitmaps, t0);
        let theirs = server.tick(at(t0, ms), last);
        assert!(!mine.is_empty());
        assert_eq!(mine, theirs, "{ms} ms in");
        last = drawn(&theirs);
    }
    // A query keeps one row, drops two, and moves the selection: the
    // one that stays slides, the others fade where they were, the plate glides.
    let next = model(&[3, 1, u64::MAX], 2);
    client.model(Model::Command(Box::new(next.clone())), t0);
    let old: Vec<CommandRow> = server.model.rows.iter().map(|r| row(r, &mut bitmaps)).collect();
    server.live.rows(&keys(&next), &old);
    server.model = next;
    for ms in (1504..3000).step_by(16) {
        client.step(at(t0, ms));
        let mine = client.prims(&l, &mut Mono, &mut bitmaps, t0);
        let theirs = server.tick(at(t0, ms), last);
        assert_eq!(mine, theirs, "{ms} ms in, after the query");
        last = drawn(&theirs);
    }
    assert!(!client.step(at(t0, 3008)), "at rest nothing ticks");
}

#[test]
fn a_launch_grows_and_fades_and_then_it_is_gone() {
    let (l, t0) = (look(), Instant::now());
    let mut client = LocalCommand::default();
    client.model(Model::Command(Box::new(model(&[1, 2], 0))), t0);
    let mut server = Server::open(model(&[1, 2], 0));
    for ms in (0..1500).step_by(16) {
        client.step(at(t0, ms));
        server.tick(at(t0, ms), None);
    }
    client.model(Model::Command(Box::new(CommandModel::ended(BarState::Launched))), t0);
    server.live.end(true);
    for ms in (1504..1700).step_by(16) {
        client.step(at(t0, ms));
        assert_eq!(client.prims(&l, &mut Mono, &mut bitmaps, t0), server.tick(at(t0, ms), None), "{ms} ms in");
    }
    for ms in (1700..3000).step_by(16) {
        client.step(at(t0, ms));
    }
    assert!(client.prims(&l, &mut Mono, &mut bitmaps, t0).is_empty(), "gone after its fade");
}

#[test]
fn opened_again_on_its_way_out_it_turns_back() {
    let (l, t0) = (look(), Instant::now());
    let mut client = LocalCommand::default();
    client.model(Model::Command(Box::new(model(&[2], 0))), t0);
    for ms in (0..1500).step_by(16) {
        client.step(at(t0, ms));
    }
    client.model(Model::Command(Box::new(CommandModel::ended(BarState::Closed))), t0);
    client.step(at(t0, 1560));
    client.model(Model::Command(Box::new(model(&[2], 0))), t0);
    client.step(at(t0, 1570));
    let open = client.live.as_ref().map(|l| l.pose().open).unwrap();
    assert!(open > 0.0 && open < 1.0, "from where it was, not from the pill: {open}");
    assert!(!client.prims(&l, &mut Mono, &mut bitmaps, t0).is_empty());
}

#[test]
fn novas_answer_is_drawn_as_on_the_server() {
    let (l, t0) = (look(), Instant::now());
    let mut asked = model(&[u64::MAX], 0);
    asked.answer = Some(Answer {
        text: "Открыла терминал".into(),
        steps: vec![Step { icon: Icon::Grid, summary: "foot".into(), ok: Some(true) }],
        phase: Phase::Done,
        question: Some(Ask {
            text: "Какой?".into(),
            options: vec![WireOption { label: "foot".into(), description: "лёгкий".into(), picked: true }],
            of: 1,
            focus: WireFocus::Reply,
            ..Ask::default()
        }),
        ..Answer::default()
    });
    let mut client = LocalCommand::default();
    client.model(Model::Command(Box::new(asked.clone())), t0);
    let mut server = Server::open(asked);
    client.step(t0);
    let mine = client.prims(&l, &mut Mono, &mut bitmaps, t0);
    assert_eq!(mine, server.tick(t0, None));
    assert!(mine.iter().any(|p| matches!(p, Prim::Text { text, .. } if text.contains("Открыла"))));
}

#[test]
fn novas_glass_button_lights_under_this_pointer_as_on_the_server() {
    use nova_paint::press::share;
    use nova_paint::Presses;
    use nova_shell_ui::{Action, NovaAction, Pressed};
    let (l, t0) = (look(), Instant::now());
    let mut asking = model(&[u64::MAX], 0);
    asking.answer = Some(Answer { text: "Можно поставить docker?".into(), approval: Some("apt install docker".into()), ..Answer::default() });
    let mut client = LocalCommand::default();
    client.model(Model::Command(Box::new(asking.clone())), t0);
    let mut server = Server::open(asking);
    for ms in (0..1500).step_by(16) {
        client.step(at(t0, ms));
        server.tick(at(t0, ms), None);
    }
    client.prims(&l, &mut Mono, &mut bitmaps, t0);
    let allow = client.laid().hits.iter().find(|h| h.action == Action::Nova(NovaAction::Allow)).cloned().expect("«Разрешить»");
    let pointer = (allow.rect.x + allow.rect.w * 0.25, allow.rect.y + allow.rect.h / 2.0);
    // The server's own glass button, pressed and let go at the same moments.
    let mut glows = Presses::default();
    let down = at(t0, 1500);
    assert_eq!(client.click(pointer, down), None, "the press goes to the server where it is");
    glows.press(allow.action.clone(), share(allow.rect, pointer), down, true);
    let drawn_alike = |client: &mut LocalCommand, glows: &Presses<Action>, now: Instant, what: &str| {
        let pressed: Vec<Pressed> = glows.view().into_iter().map(|(action, press)| Pressed { action, press, by_key: false }).collect();
        assert!(!pressed.is_empty(), "{what}: the button is lit");
        let theirs = {
            let t = theme();
            let model = &server.model;
            let rows: Vec<CommandRow> = model.rows.iter().map(|r| row(r, &mut bitmaps)).collect();
            let shown = model.answer.as_ref().map(Shown::of);
            let view = CommandBarView {
                text: &model.text,
                caret: model.caret as usize,
                selection: None,
                rows: &rows,
                selected: model.selected as usize,
                answer: model.answer.as_ref().zip(shown.as_ref()).map(|(a, s)| s.view(a)),
                pose: Some(server.live.pose()),
            };
            let input = ShellInput { command_bar: Some(view), pressed: &pressed, blur: true, ..ShellInput::bare(SCREEN, ZONE, &t, Mode::Light, false) };
            let scene = nova_shell_ui::build(&input, &mut Mono);
            scene.prims[scene.parts.command.clone()].to_vec()
        };
        client.step(now);
        assert_eq!(client.prims(&l, &mut Mono, &mut bitmaps, now), theirs, "{what}");
    };
    for ms in (1516..1700).step_by(16) {
        glows.tick(at(t0, ms), |_| true);
        drawn_alike(&mut client, &glows, at(t0, ms), &format!("held, {ms} ms in"));
    }
    assert!(client.release(at(t0, 1700)), "it springs back");
    glows.release(at(t0, 1700), true);
    for ms in (1716..1800).step_by(16) {
        glows.tick(at(t0, ms), |_| true);
        drawn_alike(&mut client, &glows, at(t0, ms), &format!("let go, {ms} ms in"));
    }
}
