// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The parts of a screen's frame the client draws itself
//! (`nova_remote_protocol::scene::local`), when its hello asked: the dock,
//! left out of the frame's pieces and sent as its model, with the look to
//! lay it out in; and the window the pointer drags, named with its pieces
//! and the last pointer motion the frame was laid out with. Pure: what the
//! compositor has now and what the client was last sent come in, the
//! frame's fields go out; a model or a look goes only when it changed.
//!
//! Every later part goes one way: the adapter gathers it ([`ORDER`], [`gatherer`], one
//! file each here: [`toast`], [`bar`], [`hud`], [`windows`], [`notice`], [`control`], [`command`], [`menus`], [`shot`], [`password`],
//! [`orb`], [`lock`]) as its span in the scene and its model ([`PartNow`]); this cuts the span out and names its [`Slot`].

mod bar;
mod command;
mod control;
mod hud;
mod lock;
mod notice;
mod menus;
mod orb;
mod password;
pub(super) mod port;
mod shot;
mod toast;
mod windows;

use nova_core::WindowId;
use nova_paint::Bitmap;
use nova_remote_protocol::{
    blob::BlobId,
    scene::{
        local::{Dock, DockModel, Draws, Look, Model, Moving, Part, RevealModel, Slot},
        BitmapRef,
    },
};
use nova_shell_ui::Scene;
use nova_theme::{Mode, Theme};
use std::collections::BTreeMap;
use std::ops::Range;

/// What gathers a part of a screen's scene for a client that draws it
/// itself: its span in the scene and what it shows, while it is drawn.
pub(super) type Gather = fn(&dyn port::Shell, nova_core::OutputId, &Scene) -> Option<PartNow>;

/// Every part on the one path, in the order the adapter gathers them.
pub(super) const ORDER: [Part; 12] = [
    Part::Toast,
    Part::Bar,
    Part::Hud,
    Part::Windows,
    Part::Notice,
    Part::Control,
    Part::Command,
    Part::Shot,
    Part::Password,
    Part::Orb,
    Part::Lock,
    // Last: the menus are over every other part (`Parts::leaving`).
    Part::Menus,
];

/// What gathers `part`.
pub(super) fn gatherer(part: Part) -> Gather {
    match part {
        Part::Toast => toast::gather,
        Part::Bar => bar::gather,
        Part::Hud => hud::gather,
        Part::Windows => windows::gather,
        Part::Notice => notice::gather,
        Part::Control => control::gather,
        Part::Command => command::gather,
        Part::Menus => menus::gather,
        Part::Shot => shot::gather,
        Part::Password => password::gather,
        Part::Orb => orb::gather,
        Part::Lock => lock::gather,
    }
}

/// A moment of the compositor as a number the client compares: nanoseconds
/// since the first one a part sent, so two that differ are two events (a
/// toast came, a key was pressed).
pub(super) fn serial(at: std::time::Instant) -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let start = *START.get_or_init(|| at);
    at.saturating_duration_since(start).as_nanos() as u64 + 1
}

/// A part of the scene the client draws itself, now.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct PartNow {
    pub span: Range<usize>,
    /// What it shows, its pictures not named yet.
    pub model: Model,
    /// The pixels of each of the model's pictures ([`Model::pictures_mut`]), in order.
    pub pictures: Vec<Option<Bitmap>>,
}

/// What the compositor has of a screen's local parts now.
#[derive(Default)]
pub(super) struct LocalNow<'a> {
    /// What the client draws itself.
    pub draws: Draws,
    pub dock: Option<DockNow<'a>>,
    pub look: Option<LookNow<'a>>,
    /// The window the pointer drags, its prims and the motion it went to.
    pub moving: Option<(WindowId, Range<usize>, u32)>,
    /// The other parts it draws itself, as gathered ([`ORDER`]).
    pub parts: Vec<PartNow>,
    /// The theme change opening now, in the screen's points.
    pub reveal: Option<RevealModel>,
}

/// The dock in the scene: its prims, what it shows (icons left out) and
/// the icons of `model.looks`, one each.
pub(super) struct DockNow<'a> {
    pub span: Range<usize>,
    pub model: DockModel,
    pub icons: Vec<Option<&'a Bitmap>>,
}

/// The look, borrowed from the shell.
#[derive(Clone, Copy)]
pub(super) struct LookNow<'a> {
    /// As the compositor draws it now: while a new accent eases in, its
    /// accent is midway.
    pub theme: &'a Theme,
    pub mode: Mode,
    pub solid: bool,
    /// «Меньше движения» is off.
    pub motion: bool,
    /// A new accent easing in now: the accent it goes to, and the change
    /// as the client is told of it ([`Look::recolor`]).
    pub recolor: Option<([nova_theme::Color; 2], nova_remote_protocol::scene::local::RecolorModel)>,
}

impl LookNow<'_> {
    /// Whether the client has this look: while a new accent eases in, the
    /// look it was told with that change (the accent it goes to), the
    /// accent midway being no new theme.
    fn is(&self, look: &Look) -> bool {
        let same_change = self.recolor.is_none_or(|(_, now)| look.recolor.is_some_and(|told| told.event == now.event));
        look.mode == self.mode && look.solid == self.solid && look.motion == self.motion && same_change && look.theme == self.theme()
    }

    fn owned(&self) -> Look {
        Look { theme: self.theme(), mode: self.mode, blur: !self.solid, solid: self.solid, motion: self.motion, recolor: self.recolor.map(|(_, r)| r) }
    }

    /// The theme the client is told of: in the accent a change goes to.
    fn theme(&self) -> Theme {
        let mut theme = self.theme.clone();
        if let Some((to, _)) = self.recolor {
            theme.accent.chosen = to;
        }
        theme
    }
}

/// What a screen was last sent of its local parts.
#[derive(Default, Clone)]
pub(super) struct Kept {
    dock_at: Option<u32>,
    dock: Option<DockModel>,
    look: Option<Look>,
    moving: Option<Moving>,
    slots: Vec<Slot>,
    /// The last model of each part sent: the client keeps it.
    models: BTreeMap<Part, Model>,
    /// The last theme change told.
    reveal: u64,
}

/// A frame's local parts.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Parts {
    /// The prims left out of the pieces, in order: the client draws them.
    pub skips: Vec<Range<usize>>,
    pub dock: Option<Dock>,
    pub look: Option<Box<Look>>,
    pub moving: Option<Moving>,
    pub slots: Vec<Slot>,
    pub models: Vec<Model>,
    /// A theme change the client has not heard of.
    pub reveal: Option<RevealModel>,
}

impl Parts {
    /// Whether the client must hear of them, though the pieces did not change.
    pub fn changed(&self, kept: &Kept) -> bool {
        self.dock.as_ref().map(|d| d.at) != kept.dock_at
            || self.dock.as_ref().is_some_and(|d| d.model.is_some())
            || self.look.is_some()
            || self.moving != kept.moving
            || self.slots != kept.slots
            || !self.models.is_empty()
            || self.reveal.is_some()
    }

    /// Whether the scene's prim `i` is the client's to draw.
    pub fn skips(&self, i: usize) -> bool {
        self.skips.iter().any(|s| s.contains(&i))
    }

    /// Where the scene's prim `i` is in the frame's list, the skipped ones out.
    fn left(skips: &[Range<usize>], i: usize) -> usize {
        i - skips.iter().map(|s| s.end.min(i).saturating_sub(s.start)).sum::<usize>()
    }

    /// They were sent.
    pub fn keep(&self, kept: &mut Kept) {
        kept.dock_at = self.dock.as_ref().map(|d| d.at);
        if let Some(model) = self.dock.as_ref().and_then(|d| d.model.as_deref()) {
            kept.dock = Some(model.clone());
        }
        if self.dock.is_none() {
            kept.dock = None;
        }
        if let Some(look) = &self.look {
            kept.look = Some((**look).clone());
        }
        kept.moving = self.moving;
        kept.slots = self.slots.clone();
        kept.models.retain(|part, _| self.slots.iter().any(|s| s.part == *part));
        if let Some(r) = self.reveal {
            kept.reveal = r.serial;
        }
        for model in &self.models {
            kept.models.insert(model.part(), model.clone());
        }
    }
}

/// The local parts of `now` against what `kept` says the client has;
/// `blob_of` names an icon's pixels (and offers them to the daemon).
pub(super) fn parts(now: &LocalNow, kept: &Kept, blob_of: &mut dyn FnMut(&Bitmap) -> BlobId) -> Parts {
    let mut out = Parts { reveal: now.reveal.filter(|r| now.draws.reveal && r.serial != kept.reveal), ..Parts::default() };
    let mut dock_at = None;
    if let Some(dock) = now.dock.as_ref().filter(|_| now.draws.dock) {
        let mut model = dock.model.clone();
        for (look, icon) in model.looks.iter_mut().zip(&dock.icons) {
            look.icon = icon.map(|b| BitmapRef { width: b.width, height: b.height, blob: blob_of(b) });
        }
        let fresh = kept.dock.as_ref().is_none_or(|k| !k.same(&model));
        out.skips.push(dock.span.clone());
        dock_at = Some((dock.span.start, fresh.then(|| Box::new(model))));
    }
    // An empty span still has its slot: a part the client is still letting
    // go (a control centre closing) after the server's own copy left.
    // In the scene's order, bottom first: parts at one place of the frame
    // go one over another as the slots name them.
    let mut asked: Vec<&PartNow> = now.parts.iter().filter(|p| now.draws.asks(p.model.part())).collect();
    asked.sort_by_key(|p| p.span.start);
    out.skips.extend(asked.iter().map(|p| p.span.clone()));
    out.skips.sort_by_key(|s| s.start);
    if let Some((at, model)) = dock_at {
        out.dock = Some(Dock { at: Parts::left(&out.skips, at) as u32, model });
    }
    for part in &asked {
        let name = part.model.part();
        out.slots.push(Slot { part: name, at: Parts::left(&out.skips, part.span.start) as u32 });
        let mut model = part.model.clone();
        for (named, pixels) in model.pictures_mut().into_iter().zip(&part.pictures) {
            *named = pixels.as_ref().map(|b| BitmapRef { width: b.width, height: b.height, blob: blob_of(b) });
        }
        let same = |k: &Model| match (k, &model) {
            (Model::Bar(k), Model::Bar(n)) => bar::same(k, n),
            (Model::Windows(k), Model::Windows(n)) => windows::same(k, n),
            _ => menus::same(k, &model),
        };
        if kept.models.get(&name).is_none_or(|k| !same(k)) {
            out.models.push(model);
        }
    }
    if !out.skips.is_empty() {
        // A client that does not ease the accent itself gets it as drawn, a look a tick.
        let look = now.look.map(|l| LookNow { recolor: l.recolor.filter(|_| now.draws.recolor), ..l });
        out.look = look.filter(|l| kept.look.as_ref().is_none_or(|k| !l.is(k))).map(|l| Box::new(l.owned()));
    }
    if let Some((window, span, seq)) = now.moving.clone().filter(|_| now.draws.drag) {
        let (from, to) = (Parts::left(&out.skips, span.start), Parts::left(&out.skips, span.end));
        out.moving = Some(Moving { window, from: from as u32, to: to as u32, seq });
    }
    out
}

/// The tests' check of a chain of full `match` (every_part here, every_start
/// in rest.rs, every_motion in the registry).
#[cfg(test)]
pub(super) mod chain_check;

#[cfg(test)]
mod tests {
    use super::*;
    use nova_anim::RectF;
    use nova_remote_protocol::scene::local::AppLook;

    fn model(peak: f32) -> DockModel {
        DockModel {
            zone: RectF::new(0.0, 0.0, 800.0, 600.0),
            windows: vec![(WindowId(1), "foot".into())],
            minimized: vec![],
            elsewhere: vec![],
            looks: vec![AppLook { app_id: "org.example.Tool".into(), name: "Tool".into(), icon: None }],
            starting: vec![],
            away: (0.0, 1.0),
            toast: false,
            peak,
        }
    }

    fn theme() -> Theme {
        Theme::load(concat!(env!("CARGO_MANIFEST_DIR"), "/../../design/tokens.json")).unwrap()
    }

    #[test]
    fn nothing_is_drawn_by_a_client_that_did_not_ask() {
        let t = theme();
        let now = LocalNow {
            draws: Draws::default(),
            dock: Some(DockNow { span: 4..9, model: model(1.5), icons: vec![None] }),
            look: Some(LookNow { theme: &t, mode: Mode::Light, solid: false, motion: true, recolor: None }),
            moving: Some((WindowId(1), 1..3, 7)),
            parts: vec![],
            reveal: Some(RevealModel { serial: 1, x: 10.0, y: 10.0, r0: 4.0, secs: 0.42, ago_ms: 0 }),
        };
        assert_eq!(parts(&now, &Kept::default(), &mut |_| BlobId::of(&[])), Parts::default());
    }

    #[test]
    fn the_dock_goes_as_its_model_once_and_the_look_with_it() {
        let t = theme();
        let icon = Bitmap::new(1, 1, vec![1, 2, 3, 4]);
        let now = |peak| LocalNow {
            draws: Draws::ALL,
            dock: Some(DockNow { span: 4..9, model: model(peak), icons: vec![Some(&icon)] }),
            look: Some(LookNow { theme: &t, mode: Mode::Dark, solid: false, motion: true, recolor: None }),
            moving: None,
            parts: vec![],
            reveal: None,
        };
        let mut kept = Kept::default();
        let first = parts(&now(1.5), &kept, &mut |b| BlobId::of(&b.rgba));
        assert_eq!((first.skips.len(), first.skips[0].clone()), (1, 4..9), "its prims are the client's");
        let dock = first.dock.as_ref().unwrap();
        assert_eq!(dock.at, 4);
        let sent = dock.model.as_ref().expect("the first frame has the model");
        assert_eq!(sent.looks[0].icon, Some(BitmapRef { width: 1, height: 1, blob: BlobId::of(&[1, 2, 3, 4]) }), "an icon by its hash");
        assert!(first.look.as_ref().is_some_and(|l| l.mode == Mode::Dark && l.blur));
        assert!(first.changed(&kept));
        first.keep(&mut kept);
        let again = parts(&now(1.5), &kept, &mut |b| BlobId::of(&b.rgba));
        assert!(again.dock.as_ref().is_some_and(|d| d.model.is_none()) && again.look.is_none(), "neither again");
        assert!(!again.changed(&kept), "nothing to tell");
        let bigger = parts(&now(2.0), &kept, &mut |b| BlobId::of(&b.rgba));
        assert!(bigger.dock.unwrap().model.is_some_and(|m| m.peak == 2.0), "a changed dock goes again");
    }

    #[test]
    fn a_dragged_window_is_named_by_its_pieces_and_the_motion() {
        let now = LocalNow { draws: Draws::ALL, moving: Some((WindowId(2), 3..8, 41)), ..LocalNow::default() };
        let out = parts(&now, &Kept::default(), &mut |_| BlobId::of(&[]));
        assert_eq!(out.moving, Some(Moving { window: WindowId(2), from: 3, to: 8, seq: 41 }));
        let mut kept = Kept::default();
        assert!(out.changed(&kept));
        out.keep(&mut kept);
        assert!(!parts(&now, &kept, &mut |_| BlobId::of(&[])).changed(&kept), "the same motion: nothing new");
        let next = LocalNow { moving: Some((WindowId(2), 3..8, 42)), ..now };
        assert!(parts(&next, &kept, &mut |_| BlobId::of(&[])).changed(&kept), "the pointer went on");
    }

    #[test]
    fn a_part_on_the_one_path_is_cut_out_and_named_by_its_slot() {
        use nova_remote_protocol::scene::local::toast::ToastModel;
        let t = theme();
        let toast = |serial| PartNow {
            span: 12..15,
            model: Model::Toast(ToastModel { serial, text: "Скоро".into(), zone: RectF::new(0.0, 0.0, 800.0, 600.0) }),
            pictures: vec![],
        };
        let now = |serial| LocalNow {
            draws: Draws::ALL,
            dock: Some(DockNow { span: 4..9, model: model(1.5), icons: vec![None] }),
            look: Some(LookNow { theme: &t, mode: Mode::Dark, solid: false, motion: true, recolor: None }),
            moving: Some((WindowId(2), 1..3, 5)),
            parts: vec![toast(serial)],
            reveal: None,
        };
        let mut kept = Kept::default();
        let first = parts(&now(1), &kept, &mut |_| BlobId::of(&[]));
        assert_eq!(first.skips, [4..9, 12..15], "the dock's prims and the toast's are the client's");
        assert_eq!(first.dock.as_ref().map(|d| d.at), Some(4));
        assert_eq!(first.slots, [Slot { part: Part::Toast, at: 7 }], "after the dock's five prims went");
        assert_eq!(first.models.len(), 1, "the model with the first frame");
        assert_eq!(first.moving.map(|m| (m.from, m.to)), Some((1, 3)), "under the dock: where it was");
        first.keep(&mut kept);
        let again = parts(&now(1), &kept, &mut |_| BlobId::of(&[]));
        assert!(again.models.is_empty() && !again.changed(&kept), "the same toast: nothing to tell");
        assert_eq!(parts(&now(2), &kept, &mut |_| BlobId::of(&[])).models.len(), 1, "a new toast goes");
        let gone = LocalNow { parts: vec![], ..now(1) };
        let out = parts(&gone, &kept, &mut |_| BlobId::of(&[]));
        assert!(out.slots.is_empty() && out.changed(&kept), "its slot is gone: the client stops drawing it");
        out.keep(&mut kept);
        assert_eq!(parts(&now(1), &kept, &mut |_| BlobId::of(&[])).models.len(), 1, "one that comes back goes again");
        let asked_none = LocalNow { draws: Draws { toast: false, ..Draws::ALL }, ..now(1) };
        assert!(parts(&asked_none, &Kept::default(), &mut |_| BlobId::of(&[])).slots.is_empty(), "a client that did not ask gets the prims");
    }

    /// «Мониторинг» on its own desk, its frame the whole screen, with the
    /// bar and the dock: the scene has the windows, the bar over them and
    /// the dock over that, one after another (`nova_shell_ui::build`), and
    /// the adapter gathers the parts in [`PARTS`]' order, the bar first.
    /// All three have the same place in the frame: the slots must say
    /// which goes over which, as the scene does.
    #[test]
    fn the_slots_go_in_the_scenes_order() {
        use nova_remote_protocol::scene::local::bar::{Agents, BarModel, Lit};
        use nova_remote_protocol::scene::local::windows::WindowsModel;
        let screen = RectF::new(0.0, 0.0, 1280.0, 800.0);
        let bar = BarModel {
            output: (1280.0, 800.0),
            zone: screen,
            workspaces: 3,
            active_workspace: 2,
            own_desks: vec![(2, "nova-monitor".into())],
            game: (false, false, false),
            focused: Some(("nova-monitor".into(), "Мониторинг".into())),
            looks: vec![],
            clock: "14:20".into(),
            date: "вс 1 нояб.".into(),
            layout: "RU".into(),
            agents: Agents { count: 0, busy: false, service: 0, sessions: 0, working: 0, waiting: 0, ..Agents::default() },
            tray: vec![],
            pins: vec![],
            pin_drop: 0,
            music: None,
            lit: Lit::default(),
            dev_build: false,
            recording: None,
            focus: None,
            away: (0.0, 1.0),
            away_to: None,
        };
        let windows = WindowsModel { zone: RectF::new(0.0, 32.0, 1280.0, 768.0), windows: vec![], starts: vec![], spark: false, desks: Default::default() };
        let now = LocalNow {
            draws: Draws::ALL,
            dock: Some(DockNow { span: 20..25, model: model(1.5), icons: vec![None] }),
            parts: vec![
                PartNow { span: 10..20, model: Model::Bar(Box::new(bar)), pictures: vec![] },
                PartNow { span: 3..10, model: Model::Windows(Box::new(windows)), pictures: vec![] },
            ],
            ..LocalNow::default()
        };
        let out = parts(&now, &Kept::default(), &mut |_| BlobId::of(&[]));
        assert_eq!(out.skips, [3..10, 10..20, 20..25], "the windows', the bar's and the dock's prims are the client's");
        assert_eq!(out.dock.as_ref().map(|d| d.at), Some(3), "the dock where the windows begin: nothing of the frame's between");
        assert_eq!(
            out.slots,
            [Slot { part: Part::Windows, at: 3 }, Slot { part: Part::Bar, at: 3 }],
            "bottom first, as the scene has them: the bar over the windows"
        );
    }

    #[test]
    fn a_theme_change_is_told_once() {
        let opening = RevealModel { serial: 3, x: 100.0, y: 20.0, r0: 12.0, secs: 0.42, ago_ms: 0 };
        let now = LocalNow { draws: Draws::ALL, reveal: Some(opening), ..LocalNow::default() };
        let mut kept = Kept::default();
        let first = parts(&now, &kept, &mut |_| BlobId::of(&[]));
        assert_eq!(first.reveal, Some(opening));
        assert!(first.changed(&kept), "a frame goes for it");
        first.keep(&mut kept);
        let again = parts(&now, &kept, &mut |_| BlobId::of(&[]));
        assert_eq!(again.reveal, None, "it opens once");
        let next = RevealModel { serial: 4, ..opening };
        assert_eq!(parts(&LocalNow { reveal: Some(next), ..now }, &kept, &mut |_| BlobId::of(&[])).reveal, Some(next), "the next change opens too");
        let asked_none = LocalNow { draws: Draws { reveal: false, ..Draws::ALL }, reveal: Some(next), ..LocalNow::default() };
        assert_eq!(parts(&asked_none, &Kept::default(), &mut |_| BlobId::of(&[])).reveal, None);
    }

    // T30: a new accent eases in on the Mac on its own clock
    // (`nova_theme::Recolor`). A client that asks for it (`Draws::recolor`)
    // hears of the change once, with the accent it goes to; the theme the
    // compositor draws in, its accent midway on every tick, is no new look
    // while it eases. A client that does not ask gets the look as now: a
    // look a tick, the frames carry the motion.

    use nova_remote_protocol::scene::local::RecolorModel;
    use nova_theme::Color;

    const INDIGO: [Color; 2] = [Color::hex(0x7F97F8), Color::hex(0x4B5DDF)];
    const ROSE: [Color; 2] = [Color::hex(0xF28CB4), Color::hex(0xE3578E)];

    /// The theme as the compositor draws it with `accent`.
    fn in_accent(t: &Theme, accent: [Color; 2]) -> Theme {
        let mut t = t.clone();
        t.accent.chosen = accent;
        t
    }

    /// The accent `ms` into 300 ms from `from` to `to` (any point between
    /// does: what matters is that it is new on every tick); at 300 ms
    /// exactly the accent, as `Recolor::now` is.
    fn midway(from: [Color; 2], to: [Color; 2], ms: u32) -> [Color; 2] {
        let k = ms as f32 / 300.0;
        if k >= 1.0 {
            return to;
        }
        [from[0].mix_oklab(to[0], k), from[1].mix_oklab(to[1], k)]
    }

    /// The dock on screen (a look goes only with something the client
    /// draws) in `theme`, `mode`, with `recolor` under way.
    fn with_look<'a>(draws: Draws, theme: &'a Theme, mode: Mode, recolor: Option<([Color; 2], RecolorModel)>) -> LocalNow<'a> {
        LocalNow {
            draws,
            dock: Some(DockNow { span: 4..9, model: model(1.5), icons: vec![None] }),
            look: Some(LookNow { theme, mode, solid: false, motion: true, recolor }),
            ..LocalNow::default()
        }
    }

    /// The looks sent over a change from `from` to `to` (event `event`),
    /// a tick each 16 ms, and the theme it ends in; `kept` as it goes.
    fn ease(draws: Draws, t: &Theme, kept: &mut Kept, from: [Color; 2], to: [Color; 2], event: u32) -> Vec<(u32, Look)> {
        let mut sent = Vec::new();
        for ms in (0..300).step_by(16).chain([300, 316]) {
            let drawn = in_accent(t, midway(from, to, ms));
            let recolor = (ms < 300).then_some((to, RecolorModel { from, event, ago_ms: ms }));
            let out = parts(&with_look(draws, &drawn, Mode::Dark, recolor), kept, &mut |_| BlobId::of(&[]));
            if let Some(look) = &out.look {
                sent.push((ms, (**look).clone()));
            }
            out.keep(kept);
        }
        sent
    }

    #[test]
    fn look_sent_once_per_recolor() {
        let t = theme();
        let draws = Draws { recolor: true, ..Draws::ALL };
        let mut kept = Kept::default();
        let resting = in_accent(&t, INDIGO);
        let first = parts(&with_look(draws, &resting, Mode::Dark, None), &kept, &mut |_| BlobId::of(&[]));
        assert!(first.look.as_ref().is_some_and(|l| l.recolor.is_none()), "the first frame has the look, nothing easing");
        first.keep(&mut kept);

        let sent = ease(draws, &t, &mut kept, INDIGO, ROSE, 1);
        assert_eq!(sent.len(), 1, "one look for the whole change, not one a tick: sent at {:?} ms", sent.iter().map(|(ms, _)| *ms).collect::<Vec<_>>());
        let (at, look) = &sent[0];
        assert_eq!(*at, 0, "it goes as the change starts");
        assert_eq!(look.theme.accent.chosen, ROSE, "the look has the accent it goes to, not where it is");
        assert_eq!(look.theme, in_accent(&t, ROSE), "and is otherwise the theme drawn");
        assert_eq!(look.recolor, Some(RecolorModel { from: INDIGO, event: 1, ago_ms: 0 }), "and the change: from, its number, how long ago");

        let after = parts(&with_look(draws, &in_accent(&t, ROSE), Mode::Dark, None), &kept, &mut |_| BlobId::of(&[]));
        assert!(after.look.is_none() && !after.changed(&kept), "at rest in the new accent: the client has it already");

        let back = ease(draws, &t, &mut kept, ROSE, INDIGO, 2);
        assert_eq!(back.len(), 1, "the next change goes too, once");
        assert_eq!(back[0].1.recolor, Some(RecolorModel { from: ROSE, event: 2, ago_ms: 0 }));
        assert_eq!(back[0].1.theme.accent.chosen, INDIGO);
    }

    #[test]
    fn a_change_under_way_is_no_new_theme() {
        // `LookNow::is`: the client was told of the change; the accent
        // midway is that change, not a theme to send again.
        let t = theme();
        let draws = Draws { recolor: true, ..Draws::ALL };
        let mut kept = Kept::default();
        let start = in_accent(&t, INDIGO);
        let told = (ROSE, RecolorModel { from: INDIGO, event: 1, ago_ms: 0 });
        parts(&with_look(draws, &start, Mode::Dark, Some(told)), &kept, &mut |_| BlobId::of(&[])).keep(&mut kept);
        let sent = kept.look.clone().expect("the look was sent");
        let drawn = in_accent(&t, midway(INDIGO, ROSE, 150));
        let now = LookNow { theme: &drawn, mode: Mode::Dark, solid: false, motion: true, recolor: Some((ROSE, RecolorModel { ago_ms: 150, ..told.1 })) };
        assert!(now.is(&sent), "150 ms into the change the client has this look");
        let moved = LookNow { mode: Mode::Light, ..now };
        assert!(!moved.is(&sent), "a change of mode midway is a new look");
    }

    #[test]
    fn a_new_look_midway_goes_with_the_same_change() {
        // Light mode set while the accent eases: the look goes again (the
        // mode changed), with the accent it goes to and no new change for
        // the client to start.
        let t = theme();
        let draws = Draws { recolor: true, ..Draws::ALL };
        let mut kept = Kept::default();
        let told = RecolorModel { from: INDIGO, event: 1, ago_ms: 0 };
        let start = in_accent(&t, INDIGO);
        parts(&with_look(draws, &start, Mode::Dark, Some((ROSE, told))), &kept, &mut |_| BlobId::of(&[])).keep(&mut kept);
        let drawn = in_accent(&t, midway(INDIGO, ROSE, 100));
        let out = parts(&with_look(draws, &drawn, Mode::Light, Some((ROSE, RecolorModel { ago_ms: 100, ..told }))), &kept, &mut |_| BlobId::of(&[]));
        let look = out.look.as_ref().expect("the mode changed: a look goes");
        assert_eq!(look.mode, Mode::Light);
        assert_eq!(look.theme.accent.chosen, ROSE, "the accent it goes to, not the one midway");
        assert!(look.recolor.is_none_or(|r| r.event == 1 && r.from == INDIGO), "no other change: {:?}", look.recolor);
        out.keep(&mut kept);
        let next = in_accent(&t, midway(INDIGO, ROSE, 116));
        let again = parts(&with_look(draws, &next, Mode::Light, Some((ROSE, RecolorModel { ago_ms: 116, ..told }))), &kept, &mut |_| BlobId::of(&[]));
        assert!(again.look.is_none(), "and then no more while it eases");
    }

    #[test]
    fn a_client_without_recolor_gets_the_accent_frame_by_frame() {
        // A client that does not ease the accent itself (an older one, or
        // `Draws::recolor` off) gets the look as it is drawn, every tick:
        // its own parts follow the server's frames, as before.
        let t = theme();
        let draws = Draws { recolor: false, ..Draws::ALL };
        let mut kept = Kept::default();
        parts(&with_look(draws, &in_accent(&t, INDIGO), Mode::Dark, None), &kept, &mut |_| BlobId::of(&[])).keep(&mut kept);
        let sent = ease(draws, &t, &mut kept, INDIGO, ROSE, 1);
        let mut drawn = INDIGO;
        let moved: Vec<u32> = (0..300).step_by(16).chain([300, 316]).filter(|&ms| std::mem::replace(&mut drawn, midway(INDIGO, ROSE, ms)) != drawn).collect();
        assert!(moved.len() >= 19, "the accent moves on every tick of the change: {moved:?}");
        assert_eq!(sent.iter().map(|(ms, _)| *ms).collect::<Vec<_>>(), moved, "a look each tick the accent moved");
        for (ms, look) in &sent {
            assert_eq!(look.recolor, None, "at {ms} ms: no change it would not play");
            assert_eq!(look.theme.accent.chosen, midway(INDIGO, ROSE, *ms), "at {ms} ms: the accent as drawn");
        }
    }

    // T28b (obs-w4-c): while the agents' popover is open its rings turn on
    // the client, and every frame of the server's would carry how long
    // they have turned by then. The run they are in (`spin_event`) is what
    // the client keeps: its model goes once a run, and again only when the
    // run or anything else of it changes.

    /// A screen with one popover open: `which`, its rings in run `run`
    /// turned `ms` (none at rest), `working` agents at work.
    fn popover_now(which: nova_remote_protocol::scene::local::menus::PopWhich, run: u32, ms: Option<u32>, working: u32) -> LocalNow<'static> {
        use nova_remote_protocol::scene::local::menus::{AgentsModel, MenuModel, MenusModel, PopModel};
        let agents = AgentsModel { count: working, busy: working > 0, sessions: 2, working, spinning_ms: ms, spin_event: run, ..AgentsModel::default() };
        let pop = PopModel { which, system: nova_system::SystemState::default(), agents, music: None, ring: None, sliding: false, layout: "RU".into() };
        let menus = MenusModel { size: (1280.0, 800.0), zone: RectF::new(0.0, 0.0, 1280.0, 800.0), open: vec![MenuModel::Pop(Box::new(pop))] };
        LocalNow { draws: Draws::ALL, parts: vec![PartNow { span: 30..44, model: Model::Menus(menus), pictures: vec![] }], ..LocalNow::default() }
    }

    /// How many menus' models each of `frames` sends, keeping what went.
    fn menus_sent(kept: &mut Kept, frames: impl IntoIterator<Item = LocalNow<'static>>) -> Vec<usize> {
        frames
            .into_iter()
            .map(|now| {
                let out = parts(&now, kept, &mut |_| BlobId::of(&[]));
                out.keep(kept);
                out.models.iter().filter(|m| m.part() == Part::Menus).count()
            })
            .collect()
    }

    #[test]
    fn t28b_the_agents_popover_goes_once_a_run_while_its_rings_turn() {
        use nova_remote_protocol::scene::local::menus::PopWhich::{Agents, Wifi};
        let mut kept = Kept::default();
        let turning = menus_sent(&mut kept, (0..20u32).map(|i| popover_now(Agents, 1, Some(1_000 + 16 * i), 1)));
        assert_eq!(turning, std::iter::once(1).chain([0; 19]).collect::<Vec<usize>>(), "frames 16 ms apart in one run: the popover goes with the first only");
        assert_eq!(menus_sent(&mut kept, [popover_now(Agents, 2, Some(10), 1)]), [1], "the rings started again: a new run goes");
        assert_eq!(menus_sent(&mut kept, [popover_now(Agents, 2, Some(60), 2)]), [1], "an agent more in the same run: it goes");
        assert_eq!(menus_sent(&mut kept, [popover_now(Agents, 2, Some(90), 2)]), [0], "and then not again");
        assert_eq!(menus_sent(&mut kept, [popover_now(Agents, 2, None, 2), popover_now(Agents, 2, None, 2)]), [1, 0], "the rings stop: once");
        let wifi = menus_sent(&mut Kept::default(), [popover_now(Wifi, 0, None, 0), popover_now(Wifi, 0, None, 0), popover_now(Wifi, 0, None, 1)]);
        assert_eq!(wifi, [1, 0, 1], "another popover: once, and again when it changes");
    }

    // T28c: the bar names the run of the agents' ring and how long it has
    // turned (`bar::Agents`), and every frame of ours would carry how long
    // by then: the bar goes once a run, as the agents' popover does, and
    // again only when the run or anything else of it changes.

    /// A screen with its bar: the agents' ring in run `run` turned `ms`
    /// (none at rest), `working` agents at work, the clock at `clock`.
    fn bar_turning(run: u32, ms: Option<u32>, working: u32, clock: &str) -> LocalNow<'static> {
        use nova_remote_protocol::scene::local::bar::{Agents, BarModel, Lit};
        let agents = Agents { count: 2, busy: working > 0, sessions: 2, working, spinning_ms: ms, spin_event: run, ..Agents::default() };
        let bar = BarModel {
            output: (1280.0, 800.0),
            zone: RectF::new(0.0, 0.0, 1280.0, 800.0),
            workspaces: 3,
            active_workspace: 1,
            own_desks: vec![],
            game: (false, false, false),
            focused: None,
            looks: vec![],
            clock: clock.into(),
            date: "вс 1 нояб.".into(),
            layout: "RU".into(),
            agents,
            tray: vec![],
            pins: vec![],
            pin_drop: 0,
            music: None,
            lit: Lit::default(),
            dev_build: false,
            recording: None,
            focus: None,
            away: (0.0, 1.0),
            away_to: Some(false),
        };
        LocalNow { draws: Draws::ALL, parts: vec![PartNow { span: 10..20, model: Model::Bar(Box::new(bar)), pictures: vec![] }], ..LocalNow::default() }
    }

    /// How many bars' models each of `frames` sends, keeping what went.
    fn bars_sent(kept: &mut Kept, frames: impl IntoIterator<Item = LocalNow<'static>>) -> Vec<usize> {
        frames
            .into_iter()
            .map(|now| {
                let out = parts(&now, kept, &mut |_| BlobId::of(&[]));
                out.keep(kept);
                out.models.iter().filter(|m| m.part() == Part::Bar).count()
            })
            .collect()
    }

    #[test]
    fn t28c_the_bar_goes_once_a_run_while_its_ring_turns() {
        let mut kept = Kept::default();
        let turning = bars_sent(&mut kept, (0..20u32).map(|i| bar_turning(1, Some(1_000 + 16 * i), 1, "14:20")));
        assert_eq!(turning, std::iter::once(1).chain([0; 19]).collect::<Vec<usize>>(), "frames 16 ms apart in one run: the bar goes with the first only");
        assert_eq!(bars_sent(&mut kept, [bar_turning(1, Some(1_400), 1, "14:21")]), [1], "the clock moved in the same run: it goes");
        assert_eq!(bars_sent(&mut kept, [bar_turning(1, Some(1_420), 1, "14:21")]), [0], "and then not again");
        assert_eq!(bars_sent(&mut kept, [bar_turning(2, Some(10), 1, "14:21")]), [1], "the ring started again: a new run goes");
        assert_eq!(bars_sent(&mut kept, [bar_turning(2, Some(60), 2, "14:21")]), [1], "an agent more in the same run: it goes");
        assert_eq!(bars_sent(&mut kept, [bar_turning(0, None, 0, "14:21"), bar_turning(0, None, 0, "14:21")]), [1, 0], "the ring stops: once");
        let still = bars_sent(&mut Kept::default(), [bar_turning(0, None, 1, "14:20"), bar_turning(0, None, 1, "14:20"), bar_turning(0, None, 1, "14:21")]);
        assert_eq!(still, [1, 0, 1], "a ring the client does not turn: once, and again when the bar changes");
    }

    /// Every part there is. A new [`Part`] does not build here until it is
    /// named: each part names the one after it, the last none.
    fn every_part() -> Vec<Part> {
        let mut all = Vec::new();
        let mut next = Some(Part::Toast);
        while let Some(part) = next {
            assert!(!all.contains(&part), "every_part names {part:?} twice: {all:?}");
            all.push(part);
            next = match part {
                Part::Toast => Some(Part::Menus),
                Part::Menus => Some(Part::Bar),
                Part::Bar => Some(Part::Hud),
                Part::Hud => Some(Part::Windows),
                Part::Windows => Some(Part::Notice),
                Part::Notice => Some(Part::Control),
                Part::Control => Some(Part::Command),
                Part::Command => Some(Part::Shot),
                Part::Shot => Some(Part::Password),
                Part::Password => Some(Part::Orb),
                Part::Orb => Some(Part::Lock),
                Part::Lock => None,
            };
        }
        all
    }

    #[test]
    fn every_part_has_a_gatherer() {
        // The gatherers are a `match` over `Part`, not a list: a new part
        // breaks the build here until it says what gathers it.
        let file = include_str!("mod.rs");
        let code = &file[..file.find("#[cfg(test)]").expect("the tests of local/mod.rs")];
        let lists: Vec<&str> = code.lines().filter(|l| l.contains("&[(Part,")).map(str::trim).collect();
        assert!(lists.is_empty(), "the parts are gathered from a list, which a new part slips past: {lists:?}");
        for part in every_part() {
            let arm = format!("Part::{part:?}");
            let named = code.match_indices(&arm).any(|(i, _)| {
                let rest = code[i + arm.len()..].trim_start();
                rest.starts_with("=>") || rest.starts_with('|')
            });
            assert!(named, "no arm of a match over Part names what gathers {arm}");
        }
    }

    #[test]
    fn t2b_order_is_every_part_once() {
        // The adapter gathers only what ORDER lists: a part with its arm in
        // `gatherer` but not in ORDER is never gathered, and the server
        // draws it in its frame while the client has no place for it.
        let mut listed = std::collections::BTreeSet::new();
        let twice: Vec<Part> = ORDER.into_iter().filter(|p| !listed.insert(*p)).collect();
        assert!(twice.is_empty(), "parts twice in ORDER: {twice:?}");
        let all: std::collections::BTreeSet<Part> = every_part().into_iter().collect();
        let missing: Vec<&Part> = all.difference(&listed).collect();
        assert!(missing.is_empty(), "parts the adapter never gathers (not in ORDER), so the server draws them in its frame: {missing:?}");
        assert_eq!(listed, all, "ORDER is every part there is");
    }

    // T2c: the chain of every_part reaches each of its arms. A new part
    // whose line is put past the end (`Part::X => None`, the old end left
    // as it was) builds, yet every_part does not list it, and the checks
    // above, ORDER's among them, never ask about it.

    #[test]
    fn t2c_every_part_reaches_every_arm() {
        super::chain_check::assert_chain(include_str!("mod.rs"), "every_part", "Part::", every_part);
    }
}
