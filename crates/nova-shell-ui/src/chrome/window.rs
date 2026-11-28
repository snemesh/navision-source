// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A window's frame as NovaOS draws it: plate, title, the —, □ and ×
//! controls and the resize band, or all of them but the title for a client
//! that took the title strip; a client that decorates itself gets only its shadow,
//! a dialog the rounded one of a frame. A modal dialog's scrim goes over the
//! frame of its parent. Focus lights the frame up by degrees ([`WinInfo::lit`]),
//! and a window coming in fades as a whole; a closed one is only its picture.

use super::*;

/// Between the —, □ and × controls (the kit's `.wbtns`).
const CONTROL_GAP: f32 = 6.0;
/// From the × to the frame's right edge.
const CONTROL_MARGIN: f32 = 10.0;
/// Past the corner and the widest edge line, logical px, before the glass
/// takes the frame's fill: room for both to be snapped to whole pixels.
const VEIL_MARGIN: f32 = 2.0;

/// How much of the title strip's right end the —, □ and × controls take,
/// with their margin to the frame's edge: a client that took the strip
/// leaves it empty.
pub fn controls_width(theme: &Theme) -> f32 {
    theme.shell.window_control * 3.0 + CONTROL_GAP * 2.0 + CONTROL_MARGIN
}

pub(super) fn window(c: &mut Ctx, w: &WinInfo, m: &mut dyn Measure) {
    if w.picture {
        // Frame, shadow and all are in the picture the compositor draws.
        c.prims.push(Prim::Content { window: w.id });
        return;
    }
    let theme = c.input.theme;
    let p = theme.palette(c.input.mode);
    let r = theme.radius.outer;
    let f = w.frame;
    let id = w.id.0;
    let lit = w.lit.clamp(0.0, 1.0);
    // Everything of ours fades with the window; what its app shows the
    // compositor fades itself.
    let from = c.prims.len();
    let term = is_terminal(&w.app_id);
    // The title and the controls' glyphs as focus lights them, a span of
    // their own inside the window's: the glyphs keep their pixels while it
    // moves ([`Ink`]).
    let ink = Ink { window: w.alpha.clamp(0.0, 1.0), lit: 0.62 + 0.38 * lit };
    let (top, bottom, rim, rim_low, fg, fg2) = if term {
        // `--term` over the blurred wallpaper, as the prototype renders it;
        // the terminal itself draws a transparent background over this.
        let t = &theme.terminal;
        let [top, bottom] = if c.input.blur { [t.frame_blur; 2] } else { p.terminal_frame };
        (top, bottom, t.rim, t.rim_low, t.title, t.title_secondary)
    } else {
        let fill = if c.input.solid { p.solid_window } else { p.window_dim.mix(p.window, lit) };
        let fill = c.frosted(fill);
        (fill, fill, p.rim, p.rim_low, c.text_color(), c.text2())
    };
    let mut plate = PlateStyle { rim, edge_in: rim_low, ..PlateStyle::fill(r, top, bottom) };
    if w.decorated {
        // Frosted glass over what is under the window: all of a terminal,
        // whose text goes straight over its frame, and of a window whose
        // body is glass; the title bar of any other, down under the top
        // corners of its content. Where the frame's plate lies over all of
        // it in one colour, the glass takes that fill in the middle of the
        // frame (one pass there, not two); not while the window fades or a
        // spark runs round it, whose glints go under the plate.
        let under = if w.clear || term { f } else { RectF::new(f.x, f.y, f.w, (TITLEBAR_H + r).min(f.h)) };
        let whole = under == f && top == bottom && w.alpha >= 1.0 && w.spark.is_none();
        let inset = r + plate.rim_w.max(plate.edge_w).max(plate.ring_w) + VEIL_MARGIN;
        c.frost_veiled(&format!("w{id}-frame"), under, r, whole.then_some((&mut plate, inset)));
    }
    if w.shadow {
        // Our frame is rounded, and so is a dialog; a client's own frame is taken as square.
        let radius = if w.decorated || w.dialog { r } else { 0.0 };
        frame_shadows(c, w, f, radius, lit);
    }
    if let Some(s) = w.spark.filter(|_| w.decorated) {
        super::spark::spark(c, id, f, r, s, lit, w.alpha.clamp(0.0, 1.0));
    }
    if !w.decorated {
        // The client draws its own frame and starts moves and resizes
        // from it (xdg_toplevel move / resize requests), its edges often
        // in its shadow. Under a scrim it is darkened where it is drawn.
        c.prims.push(Prim::Content { window: w.id });
        c.hits.push(Hit { rect: w.input, action: Action::Client(w.id) });
        c.fade_from(from, w.alpha);
        return;
    }
    c.plate(format!("w{id}-frame"), f, plate);
    c.prims.push(Prim::Content { window: w.id });
    let scrim = (w.shade > 0.0).then(|| p.scrim.with_alpha(p.scrim.a * w.shade.min(1.0)));

    // Title bar: app name in bold, then the window title; controls on the
    // right. A client that took the strip draws the rest of it.
    let control = theme.shell.window_control;
    let strip = w.strip.unwrap_or(TITLEBAR_H);
    if w.strip.is_none() {
        ink.on(c);
        if w.tabs.len() > 1 {
            super::tabs::draw(c, w, fg, fg2, m);
        } else {
            title(c, w, fg, fg2, m);
        }
        ink.off(c);
    }

    let cy = f.y + (strip - control) / 2.0;
    let close = RectF::new(f.x + f.w - CONTROL_MARGIN - control, cy, control, control);
    let max = RectF::new(close.x - CONTROL_GAP - control, cy, control, control);
    let min = RectF::new(max.x - CONTROL_GAP - control, cy, control, control);
    let controls = [
        (min, Icon::Min, 13.0, "min", Action::Minimize(w.id)),
        (max, Icon::Max, 12.0, "max", Action::ToggleMaximize(w.id)),
        (close, Icon::Close, 13.0, "close", Action::Close(w.id)),
    ];
    // A system dialog is answered or closed, never put away or grown.
    let dialog = nova_apps::is_dialog(&w.app_id);
    for (rect, icon, glyph_w, name, action) in controls.into_iter().filter(|c| !dialog || c.3 == "close") {
        // The kit's `.wbtn`: round Liquid Glass, its glyph secondary until
        // the pointer is on it; a terminal's frame is dark in both themes.
        // Over a strip the app took they float over its toolbar.
        let (hovered, press) = c.touch(rect, &action);
        if w.strip.is_some() {
            c.glass_floating(format!("w{id}-{name}"), rect, term, hovered, press);
        } else {
            c.glass_round(format!("w{id}-{name}"), rect, term, hovered, press);
        }
        let glyph = if hovered { fg } else { fg2 };
        let at = RectF::new(rect.x + (control - glyph_w) / 2.0, rect.y + (control - glyph_w) / 2.0, glyph_w, glyph_w);
        ink.on(c);
        c.icon(at, icon, glyph.with_alpha(1.0));
        ink.off(c);
    }

    // Hits, bottom to top (reversed later): content, resize band, title bar, controls.
    // Under a strip the client took, all of the frame is its own.
    let top = if w.strip.is_some() { 0.0 } else { TITLEBAR_H };
    let body = RectF::new(f.x, f.y + top, f.w, (f.h - top).max(0.0));
    c.hits.push(Hit { rect: body, action: Action::Client(w.id) });
    if !w.maximized && !dialog {
        let b = theme.shell.resize_band;
        let corner = 18.0;
        let edges = [
            (RectF::new(f.x + corner, f.y - b, f.w - 2.0 * corner, b * 2.0), Edge::Top),
            (RectF::new(f.x + corner, f.y + f.h - b, f.w - 2.0 * corner, b * 2.0), Edge::Bottom),
            (RectF::new(f.x - b, f.y + corner, b * 2.0, f.h - 2.0 * corner), Edge::Left),
            (RectF::new(f.x + f.w - b, f.y + corner, b * 2.0, f.h - 2.0 * corner), Edge::Right),
            (RectF::new(f.x - b, f.y - b, corner + b, corner + b), Edge::TopLeft),
            (RectF::new(f.x + f.w - corner, f.y - b, corner + b, corner + b), Edge::TopRight),
            (RectF::new(f.x - b, f.y + f.h - corner, corner + b, corner + b), Edge::BottomLeft),
            (RectF::new(f.x + f.w - corner, f.y + f.h - corner, corner + b, corner + b), Edge::BottomRight),
        ];
        for (rect, edge) in edges {
            c.hits.push(Hit { rect, action: Action::Resize(w.id, edge) });
        }
    }
    if w.strip.is_none() {
        c.hits.push(Hit { rect: RectF::new(f.x, f.y, f.w, TITLEBAR_H), action: Action::Grab(w.id) });
        if w.tabs.len() > 1 {
            super::tabs::hits(c, w);
        }
    }
    if !dialog {
        c.hits.push(Hit { rect: min, action: Action::Minimize(w.id) });
        c.hits.push(Hit { rect: max, action: Action::ToggleMaximize(w.id) });
    }
    c.hits.push(Hit { rect: close, action: Action::Close(w.id) });
    c.fade_from(from, w.alpha);
    // Over all of the frame, under the dialog drawn next.
    if let Some(color) = scrim {
        c.plate(format!("w{id}-scrim"), f, PlateStyle::fill(r, color, color));
    }
}

/// A window's shadow and outline as focus lights it, `lit` 0 → 1: two
/// looks baked once each, the dim one and the lit one, and between them
/// the one fading out under the other fading in. Each frame of the change
/// only their opacity moves — no shadow is baked again, and the glass
/// over them (the bar's, the dock's, the controls') keeps its backdrop,
/// which the compositor holds while as many elements as before are under
/// it. At rest it is the one look alone.
///
/// The outline in the accent is baked on its own: a new accent bakes that
/// thin ring again, not the wide soft shadow under the glass of the bar,
/// the dock and the window's controls, which would all be blurred again
/// with it.
fn frame_shadows(c: &mut Ctx, w: &WinInfo, f: RectF, radius: f32, lit: f32) {
    let p = c.input.theme.palette(c.input.mode);
    let accent = c.accent()[1];
    let window = w.alpha.clamp(0.0, 1.0);
    let id = w.id.0;
    let look = |c: &mut Ctx, lit: bool| {
        let drops = frame_drops(p, accent, if lit { 1.0 } else { 0.0 });
        let (ring, depth) = drops.split_at(1);
        let name = if lit { "-lit" } else { "" };
        c.shadows(&format!("w{id}{name}-shadow"), f, radius, depth);
        c.shadows(&format!("w{id}{name}-ring"), f, radius, ring);
    };
    if lit <= 0.0 || lit >= 1.0 {
        return look(c, lit >= 1.0);
    }
    c.prims.push(Prim::Opacity(window * (1.0 - lit)));
    look(c, false);
    c.prims.push(Prim::Opacity(window * lit));
    look(c, true);
    // Back to the window's span ([`Ctx::fade_from`] opens it).
    c.prims.push(Prim::Opacity(window));
}

/// How strong the words and glyphs of a window's frame are: the window's
/// own opacity times how lit focus has it. Their colours stay whole and a
/// [`Prim::Opacity`] span fades them, so a focus change does not make
/// their text and icons again each frame.
#[derive(Clone, Copy)]
struct Ink {
    window: f32,
    lit: f32,
}

impl Ink {
    fn on(self, c: &mut Ctx) {
        if self.lit < 1.0 {
            c.prims.push(Prim::Opacity(self.window * self.lit));
        }
    }

    /// Back to the window's span ([`Ctx::fade_from`] opens it).
    fn off(self, c: &mut Ctx) {
        if self.lit < 1.0 {
            c.prims.push(Prim::Opacity(self.window));
        }
    }
}

/// The title bar's words: the app's name in bold, then the window's title.
fn title(c: &mut Ctx, w: &WinInfo, fg: Color, fg2: Color, m: &mut dyn Measure) {
    let f = w.frame;
    let controls_w = controls_width(c.input.theme);
    let name_style = c.ts(13.0, 600, fg.with_alpha(1.0));
    let rest_style = c.ts(13.0, 400, fg2.with_alpha(1.0));
    let name = app_name(&w.app_id);
    let ty = f.y + (TITLEBAR_H - 13.0 * 1.3) / 2.0;
    let mut tx = f.x + 16.0;
    let max_x = f.x + f.w - controls_w - 12.0;
    let detail = if w.title.is_empty() || w.title == w.app_id || w.title == name { String::new() } else { w.title.clone() };
    if !name.is_empty() {
        let name = m.ellipsize(&name, (max_x - tx).max(0.0), &name_style);
        let nw = m.text_width(&name, &name_style);
        c.text((tx, ty), name, name_style);
        tx += nw;
        if !detail.is_empty() {
            let rest = m.ellipsize(&format!(" · {detail}"), (max_x - tx).max(0.0), &rest_style);
            c.text((tx, ty), rest, rest_style);
        }
    } else {
        let title = m.ellipsize(&detail, (max_x - tx).max(0.0), &name_style);
        c.text((tx, ty), title, name_style);
    }
}

/// `.win` / `.win.focused` box-shadows (the 0.5 px hairline sits outside).
pub(super) fn window_drops(p: &Palette, focused: bool) -> Vec<Drop> {
    if focused {
        vec![(0.0, 0.0, 0.5, p.hair), (4.0, 12.0, 0.0, p.shadow_soft), (34.0, 80.0, -14.0, p.shadow), (10.0, 24.0, -8.0, p.shadow_soft)]
    } else {
        vec![(0.0, 0.0, 0.5, p.hair), (2.0, 8.0, 0.0, p.shadow_soft), (16.0, 36.0, -12.0, p.shadow)]
    }
}

/// A window's own drops as focus lights it up, `lit` 0 → 1: the
/// unfocused `.win` shadows deepen into the focused ones, and the hairline
/// around it turns into the kit's accent outline (`.win.active`: `0 0 0
/// 1px` of the accent at 55 %). Other panels keep [`window_drops`].
fn frame_drops(p: &Palette, accent: Color, lit: f32) -> Vec<Drop> {
    let t = lit.clamp(0.0, 1.0);
    let ring = (0.0, 0.0, 0.5 + 0.5 * t, p.hair.mix(accent.with_alpha(0.55), t));
    // The focused list's third drop is not there yet while unfocused.
    let dim = [(2.0, 8.0, 0.0, p.shadow_soft), (16.0, 36.0, -12.0, p.shadow), (10.0, 24.0, -8.0, p.shadow_soft.with_alpha(0.0))];
    let deep = [(4.0, 12.0, 0.0, p.shadow_soft), (34.0, 80.0, -14.0, p.shadow), (10.0, 24.0, -8.0, p.shadow_soft)];
    let lerp = |a: f32, b: f32| a + (b - a) * t;
    let depth = dim.iter().zip(&deep).map(|(a, b)| (lerp(a.0, b.0), lerp(a.1, b.1), lerp(a.2, b.2), a.3.mix(b.3, t)));
    std::iter::once(ring).chain(depth.filter(|d| d.3.a > 0.0)).collect()
}

/// How far a focused window's shadow shows past its frame: (left, top,
/// right, bottom), logical px. The room a screenshot of a window leaves
/// around it; past 2.5 σ of a drop's blur nothing of it shows.
pub fn shadow_reach(theme: &Theme, mode: Mode) -> [f32; 4] {
    let reach = window_drops(theme.palette(mode), true).iter().fold([0.0f32; 4], |r, d| {
        let out = (1.25 * d.1 + d.2).max(0.0);
        [r[0].max(out), r[1].max(out - d.0), r[2].max(out), r[3].max(out + d.0)]
    });
    reach.map(f32::ceil)
}

/// The windows of `input` alone, with their frames and shadows: what a
/// screenshot of a window shows (nothing of the shell around them).
///
/// A window alone at a `scale` other than 1 is its picture scaled: its
/// shadows shrink with it, as the compositor's flying picture of a window
/// scaled down whole (`nova-comp` render/framed.rs), not at their full
/// reach under a window a third of its size.
pub fn windows_alone(input: &ShellInput<'_>, m: &mut dyn Measure) -> Vec<Prim> {
    let mut c = Ctx::new(input);
    for w in input.windows {
        let from = c.prims.len();
        window(&mut c, w, m);
        if w.scale != 1.0 {
            let k = w.scale;
            for p in &mut c.prims[from..] {
                if let Prim::Shadow { style, .. } = p {
                    (style.radius, style.offset_y, style.blur, style.spread) = (style.radius * k, style.offset_y * k, style.blur * k, style.spread * k);
                }
            }
        }
    }
    c.prims
}

#[cfg(test)]
mod tests {
    use super::super::testkit::{input, theme, win, Mono};
    use super::*;

    #[test]
    fn the_input_scene_identifies_the_drawn_focused_frame() {
        let theme = theme();
        let mut target = win(2, true);
        let behind = win(1, false);
        let shown = |w: &WinInfo| build(&input(&theme, &[behind.clone(), w.clone()]), &mut Mono).parts.focused_frame;
        assert_eq!(shown(&target), Some((target.id, target.frame)));
        target.frame.x += 37.5;
        assert_eq!(shown(&target), Some((target.id, target.frame)));
        let transitioning = [
            WinInfo { focused: false, ..target.clone() },
            WinInfo { picture: true, ..target.clone() },
            WinInfo { scale: 0.95, ..target.clone() },
            WinInfo { alpha: 0.5, ..target },
        ];
        assert!(transitioning.iter().all(|w| shown(w).is_none()));
    }

    #[test]
    fn a_window_alone_has_its_frame_and_shadow_and_room_for_it() {
        let theme = theme();
        let [left, top, right, bottom] = shadow_reach(&theme, Mode::Light);
        assert!(left > 40.0 && left == right, "{left} {right}");
        assert!(bottom > top && top > 0.0, "the shadow falls down: {top} {bottom}");
        let windows = [win(7, true)];
        let prims = windows_alone(&input(&theme, &windows), &mut Mono);
        assert!(prims.iter().any(|p| matches!(p, Prim::Shadow { .. })));
        assert!(prims.iter().any(|p| matches!(p, Prim::Content { window } if window.0 == 7)));
        assert!(prims.iter().any(|p| matches!(p, Prim::Text { text, .. } if text.contains("Терминал"))), "the title bar");
        assert!(!prims.iter().any(|p| matches!(p, Prim::Layers(_))), "nothing of the shell");
    }

    #[test]
    fn the_accent_outline_is_a_shadow_of_its_own() {
        // A new accent bakes the thin ring again, not the wide soft shadow
        // that the glass of the bar, the dock and the controls lies over.
        let theme = theme();
        let windows = [win(7, true)];
        let prims = windows_alone(&input(&theme, &windows), &mut Mono);
        let groups = |prims: &[Prim]| prims.iter().filter_map(|p| if let Prim::Shadow { id, style, .. } = p { Some((Prim::shadow_group(id).to_owned(), style.color)) } else { None }).collect::<Vec<_>>();
        let shadows = groups(&prims);
        assert_eq!(shadows.iter().filter(|(g, _)| g == "w7-lit-ring").count(), 1, "{shadows:?}");
        let mut other = theme.clone();
        other.accent.chosen = [nova_theme::Color::hex(0xff3333); 2];
        let again = groups(&windows_alone(&input(&other, &windows), &mut Mono));
        let soft = |s: &[(String, nova_theme::Color)]| s.iter().filter(|(g, _)| g == "w7-lit-shadow").cloned().collect::<Vec<_>>();
        assert_eq!(soft(&shadows), soft(&again), "the soft shadow keeps its colours");
        assert!(!soft(&shadows).is_empty());
    }

    #[test]
    fn focus_lights_the_title_up_without_its_glyphs_changing_colour() {
        let theme = theme();
        let at = |lit: f32, alpha: f32| {
            let windows = [WinInfo { lit, alpha, app_id: "nova-files".into(), title: "Загрузки".into(), ..win(4, true) }];
            windows_alone(&input(&theme, &windows), &mut Mono)
        };
        let glyphs = |prims: &[Prim]| -> Vec<String> {
            prims
                .iter()
                .filter_map(|p| match p {
                    Prim::Text { text, style, .. } => Some(format!("{text} {:?}", style.color.to_rgba8())),
                    Prim::Icon { icon, color, .. } => Some(format!("{icon:?} {:?}", color.to_rgba8())),
                    _ => None,
                })
                .collect()
        };
        let frames = [at(0.0, 1.0), at(0.4, 1.0), at(1.0, 1.0), at(0.4, 0.5)];
        for f in &frames[1..] {
            assert_eq!(glyphs(f), glyphs(&frames[0]), "the textures of the title and the glyphs are kept");
        }
        // A span fades them instead, inside the window's own.
        assert!(frames[1].contains(&Prim::Opacity(0.62 + 0.38 * 0.4)));
        assert!(!frames[2].iter().any(|p| matches!(p, Prim::Opacity(a) if *a < 1.0)), "lit: no span at all");
        assert!(frames[3].contains(&Prim::Opacity(0.5 * (0.62 + 0.38 * 0.4))) && frames[3].contains(&Prim::Opacity(0.5)));
    }

    #[test]
    fn the_edges_of_a_window_with_its_own_frame_are_its_own() {
        let theme = theme();
        // A framed window below, and over its title bar the edge of one
        // that draws its own frame and is resized from 10 px of its shadow.
        let below = WinInfo { frame: RectF::new(300.0, 610.0, 800.0, 400.0), ..win(1, false) };
        let input = RectF::new(290.0, 190.0, 820.0, 420.0);
        let own = WinInfo { decorated: false, shadow: false, input, ..win(2, true) };
        let windows = [below, own];
        let scene = crate::build(&super::super::testkit::input(&theme, &windows), &mut Mono);
        // What the pointer is over with no other program's layers there.
        let at = |x, y| scene.hits_at(x, y).find(|a| !matches!(a, Action::Layers(_)));
        // Its bottom resize edge, over the title bar of the one below.
        assert_eq!(at(700.0, 605.0), Some(&Action::Client(WindowId(2))));
        assert_eq!(scene.top_hit(700.0, 605.0), None, "nothing of ours lights up there");
        // Past the edge the title bar below is ours again.
        assert_eq!(at(700.0, 615.0), Some(&Action::Grab(WindowId(1))));
        // NovaOS's own frame keeps its resize band.
        assert_eq!(at(400.0, 1012.0), Some(&Action::Resize(WindowId(1), Edge::Bottom)));
    }

    #[test]
    fn the_windows_alone_are_the_windows_of_the_whole_scene() {
        let theme = theme();
        let behind = WinInfo { frame: RectF::new(80.0, 120.0, 600.0, 400.0), ..win(1, false) };
        let full = WinInfo { frame: RectF::new(0.0, 0.0, 1280.0, 800.0), fullscreen: true, ..win(2, true) };
        let front = WinInfo { strip: Some(52.0), ..win(3, true) };
        for windows in [vec![behind.clone(), front], vec![behind, full]] {
            let hover = Hit { rect: RectF::new(0.0, 0.0, 1.0, 1.0), action: Action::Close(WindowId(3)) };
            let input = ShellInput { hover: Some(&hover), ..input(&theme, &windows) };
            let scene = crate::build(&input, &mut Mono);
            let alone = crate::build_windows(&input, &mut Mono);
            let spans: Vec<Prim> = scene.parts.windows.iter().flat_map(|(_, r)| scene.prims[r.clone()].to_vec()).collect();
            assert_eq!(alone.prims, spans, "prim for prim");
            let ids = |p: &crate::Parts| p.windows.iter().map(|(id, _)| *id).collect::<Vec<_>>();
            assert_eq!(ids(&alone.parts), ids(&scene.parts), "a fullscreen window hides those under it");
            let windows_hits: Vec<&Hit> = scene.hits.iter().filter(|h| alone.hits.iter().any(|a| a == *h)).collect();
            assert_eq!(windows_hits.len(), alone.hits.len(), "its hits are the scene's");
            assert_eq!(alone.hits.first().map(|h| &h.action), windows_hits.first().map(|h| &h.action), "topmost first");
        }
    }

    #[test]
    fn a_client_with_the_title_strip_draws_it_under_our_controls() {
        let theme = theme();
        let frame = RectF::new(100.0, 100.0, 900.0, 600.0);
        let windows = [WinInfo { frame, strip: Some(52.0), app_id: "nova-files".into(), title: "Загрузки".into(), ..win(3, true) }];
        let alone = windows_alone(&input(&theme, &windows), &mut Mono);
        assert!(!alone.iter().any(|p| matches!(p, Prim::Text { .. })), "no title of ours");
        assert!(alone.iter().any(|p| matches!(p, Prim::Icon { icon: Icon::Close, .. })), "the controls stay");
        let scene = crate::build(&input(&theme, &windows), &mut Mono);
        let at = |x, y| scene.hits_at(x, y).find(|a| !matches!(a, Action::Layers(_))).cloned();
        assert_eq!(at(400.0, 110.0), Some(Action::Client(WindowId(3))), "the empty strip is the client's, which moves the window");
        let control = theme.shell.window_control;
        let close = (frame.x + frame.w - 10.0 - control / 2.0, frame.y + 26.0);
        assert_eq!(at(close.0, close.1), Some(Action::Close(WindowId(3))), "centred in the strip");
        assert_eq!(at(close.0, frame.y + 10.0), Some(Action::Client(WindowId(3))), "above them, the client again");
        assert_eq!(at(400.0, frame.y - 2.0), Some(Action::Resize(WindowId(3), Edge::Top)), "the resize band stays");
        assert_eq!(controls_width(&theme), control * 3.0 + 22.0);
    }

    #[test]
    fn a_system_dialog_is_only_closed_and_not_resized() {
        let theme = theme();
        let frame = RectF::new(100.0, 100.0, 460.0, 230.0);
        let windows = [WinInfo { frame, app_id: "nova-polkit-agent".into(), title: "Разрешение для агента".into(), ..win(4, true) }];
        let icons = |prims: &[Prim]| prims.iter().filter(|p| matches!(p, Prim::Icon { icon: Icon::Min | Icon::Max | Icon::Close, .. })).count();
        assert_eq!(icons(&windows_alone(&input(&theme, &windows), &mut Mono)), 1, "only ×");
        let scene = crate::build(&input(&theme, &windows), &mut Mono);
        assert!(scene.hits.iter().any(|h| h.action == Action::Close(WindowId(4))));
        let put_away = |a: &Action| matches!(a, Action::Minimize(_) | Action::ToggleMaximize(_) | Action::Resize(..));
        assert!(!scene.hits.iter().any(|h| put_away(&h.action)), "neither put away, grown nor resized");
        let app = [WinInfo { app_id: "nova-disks".into(), ..windows[0].clone() }];
        assert_eq!(icons(&windows_alone(&input(&theme, &app), &mut Mono)), 3, "an app keeps all three");
    }

    #[test]
    fn without_blur_no_glass_of_a_window_is_drawn_again() {
        // A virtual machine's GPU (or «Меньше прозрачности»): neither the
        // frame nor its floating buttons ask for what is under them, even
        // while an agent's light runs round the window.
        let theme = theme();
        let windows = [WinInfo { spark: Some(Spark { at: 0.3, glow: 1.0 }), ..win(3, true) }, win(4, false)];
        let backdrops = |blur: bool| {
            let scene = crate::build(&ShellInput { blur, ..input(&theme, &windows) }, &mut Mono);
            scene.prims.iter().filter(|p| matches!(p, Prim::Backdrop { .. })).count()
        };
        assert!(backdrops(true) > 0, "with blur the frames and their buttons are glass");
        assert_eq!(backdrops(false), 0);
    }

    #[test]
    fn a_window_whose_body_is_glass_is_frosted_all_over_as_blur_says() {
        // «Размытие» as settings.json says: an app that draws its window as
        // glass (Files) is blurred under all of its frame, an opaque one
        // under its title bar only, both as much as the slider says.
        let base = theme();
        let frame = RectF::new(100.0, 100.0, 900.0, 600.0);
        let frosted = |settings: &str, clear: bool| {
            let theme = base.styled(&nova_theme::Appearance::parse(settings));
            let windows = [WinInfo { frame, clear, app_id: "nova-files".into(), ..win(3, true) }];
            let scene = crate::build(&ShellInput { blur: true, ..input(&theme, &windows) }, &mut Mono);
            scene.prims.iter().find_map(|p| if let Prim::Backdrop { id, rect, style } = p { (id == "w3-frame-backdrop").then_some((*rect, style.blur)) } else { None }).expect("frosted")
        };
        assert_eq!(frosted(r#"{"glass":{"blur":60}}"#, true), (frame, 60.0));
        assert_eq!(frosted(r#"{"glass":{"blur":0}}"#, true), (frame, 8.0));
        let (strip, blur) = frosted(r#"{"glass":{"blur":24}}"#, false);
        assert_eq!(blur, 24.0);
        assert!(strip.y == frame.y && strip.w == frame.w && strip.h < 80.0, "only the title bar: {strip:?}");
    }

    #[test]
    fn the_glass_takes_the_fill_of_the_frame_over_it_in_its_middle() {
        // A window of glass: its frame's fill is laid on the glass deeper
        // than its corner and edge lines, and the plate gives that middle
        // up; not while it fades, a spark runs round it or under a title
        // bar's glass only, nor without blur.
        let theme = theme();
        let frame = RectF::new(100.0, 100.0, 900.0, 600.0);
        let veil = |w: WinInfo, blur: bool| {
            let windows = [WinInfo { frame, app_id: "nova-files".into(), ..w }];
            let prims = crate::build(&ShellInput { blur, ..input(&theme, &windows) }, &mut Mono).prims;
            let glass = prims.iter().find_map(|p| if let Prim::Backdrop { id, style, .. } = p { (id == "w3-frame-backdrop").then_some(*style) } else { None });
            let plate = prims.iter().find_map(|p| if let Prim::Plate { id, style, .. } = p { (id == "w3-frame").then_some(*style) } else { None }).expect("a frame");
            (glass, plate)
        };
        let (glass, plate) = veil(WinInfo { clear: true, ..win(3, true) }, true);
        let glass = glass.expect("frosted");
        assert_eq!(glass.veil, plate.top, "the plate's one colour");
        assert!(plate.hollow == glass.veil_in && plate.hollow > theme.radius.outer, "past the corners: {}", plate.hollow);
        for (w, blur) in [
            (WinInfo { clear: true, alpha: 0.5, ..win(3, true) }, true),
            (WinInfo { clear: true, spark: Some(Spark { at: 0.3, glow: 1.0 }), ..win(3, true) }, true),
            (WinInfo { clear: false, ..win(3, true) }, true),
            (WinInfo { clear: true, ..win(3, true) }, false),
        ] {
            let (glass, plate) = veil(w, blur);
            assert!(glass.is_none_or(|g| g.veil.a == 0.0) && plate.hollow == 0.0, "whole as it was");
        }
    }

    #[test]
    fn a_dialog_fades_in_with_a_rounded_shadow_over_its_darkened_parent() {
        let theme = theme();
        let parent = WinInfo { shade: 0.5, ..win(1, false) };
        let dialog = WinInfo { frame: RectF::new(500.0, 300.0, 400.0, 200.0), decorated: false, dialog: true, alpha: 0.4, input: RectF::new(500.0, 300.0, 400.0, 200.0), ..win(2, true) };
        let windows = [parent, dialog];
        let prims = crate::build(&input(&theme, &windows), &mut Mono).prims;
        let at = |want: &dyn Fn(&Prim) -> bool| prims.iter().position(want).unwrap();
        let scrim = at(&|p| matches!(p, Prim::Plate { id, .. } if id == "w1-scrim"));
        let close = at(&|p| matches!(p, Prim::Icon { icon: Icon::Close, .. }));
        let shadow = at(&|p| matches!(p, Prim::Shadow { id, .. } if id.starts_with("w2-")));
        let content = at(&|p| *p == Prim::Content { window: WindowId(2) });
        assert!(close < scrim && scrim < shadow && shadow < content, "the scrim covers all of the parent's frame, under the dialog");
        let Prim::Plate { style, .. } = &prims[scrim] else { unreachable!() };
        let full = theme.palette(Mode::Light).scrim;
        assert!((style.top.a - full.a * 0.5).abs() < 1e-6, "half of the scrim");
        assert_eq!(prims[shadow - 1], Prim::Opacity(0.4), "the shadow fades in with the dialog");
        assert_eq!(prims[content + 1], Prim::Opacity(1.0), "its content fades by itself, the compositor's");
        let Prim::Shadow { style, .. } = &prims[shadow] else { unreachable!() };
        assert_eq!(style.radius, theme.radius.outer, "rounded like a frame");
    }

    #[test]
    fn focus_lights_the_frame_up_by_degrees_into_the_accent_outline() {
        let theme = theme();
        let p = theme.palette(Mode::Light);
        let accent = theme.accent.chosen[1];
        // At rest the frames are what they were: a hairline and the `.win` drops.
        let unfocused = frame_drops(p, accent, 0.0);
        assert_eq!(unfocused, window_drops(p, false), "the unseen drop is left out");
        let focused = frame_drops(p, accent, 1.0);
        assert_eq!(focused[1..], window_drops(p, true)[1..]);
        assert_eq!(focused[0], (0.0, 0.0, 1.0, accent.with_alpha(0.55)), "the kit's `.win.active` outline");
        // Halfway the outline and the depth are halfway.
        let half = frame_drops(p, accent, 0.5);
        assert_eq!(half[0].2, 0.75);
        assert!(half[2].0 > 16.0 && half[2].0 < 34.0, "{:?}", half[2]);
        let fill = |lit: f32| {
            let windows = [WinInfo { lit, app_id: "org.nova.files".into(), ..win(1, lit > 0.5) }];
            let prims = crate::build(&input(&theme, &windows), &mut Mono).prims;
            prims.iter().find_map(|x| match x { Prim::Plate { id, style, .. } if id == "w1-frame" => Some(style.top), _ => None }).unwrap()
        };
        let (dim, half, full) = (fill(0.0), fill(0.5), fill(1.0));
        assert_ne!(dim, full);
        assert!((half.g - (dim.g + full.g) / 2.0).abs() < 0.02, "the plate grows denser with it: {dim:?} {half:?} {full:?}");
    }

    #[test]
    fn focus_dissolves_two_baked_looks_of_the_shadow_into_each_other() {
        let theme = theme();
        let at = |lit: f32, alpha: f32| {
            let windows = [WinInfo { lit, alpha, ..win(5, lit > 0.5) }];
            windows_alone(&input(&theme, &windows), &mut Mono)
        };
        // The shadows as baked: their group and styles, each with the opacity it is drawn at.
        let shadows = |prims: &[Prim]| {
            let mut alpha = 1.0;
            let mut out = Vec::new();
            for p in prims {
                match p {
                    Prim::Opacity(a) => alpha = *a,
                    Prim::Shadow { id, style, .. } if id.contains("shadow") || id.contains("ring") => out.push((Prim::shadow_group(id).to_owned(), format!("{style:?}"), alpha)),
                    _ => {}
                }
            }
            out
        };
        let (dim, lit) = (shadows(&at(0.0, 1.0)), shadows(&at(1.0, 1.0)));
        assert!(dim.iter().all(|s| s.2 == 1.0 && !s.0.contains("-lit")), "at rest the dim look alone: {dim:?}");
        assert!(lit.iter().all(|s| s.2 == 1.0 && s.0.contains("-lit")), "and the lit one: {lit:?}");
        for (t, alpha) in [(0.3, 1.0), (0.7, 0.5)] {
            let mid = shadows(&at(t, alpha));
            let (out, in_) = mid.split_at(dim.len());
            // The same bakes as at rest, only their opacity moves.
            let baked = |s: &[(String, String, f32)]| s.iter().map(|(g, st, _)| (g.clone(), st.clone())).collect::<Vec<_>>();
            assert_eq!(baked(out), baked(&dim));
            assert_eq!(baked(in_), baked(&lit));
            assert!(out.iter().all(|s| (s.2 - alpha * (1.0 - t)).abs() < 1e-6) && in_.iter().all(|s| (s.2 - alpha * t).abs() < 1e-6), "{mid:?}");
        }
    }

    #[test]
    fn a_window_coming_in_fades_as_a_whole() {
        let theme = theme();
        let windows = [WinInfo { alpha: 0.3, ..win(1, true) }];
        let prims = crate::build(&input(&theme, &windows), &mut Mono).prims;
        let at = |want: &dyn Fn(&Prim) -> bool| prims.iter().position(want).unwrap();
        let shadow = at(&|p| matches!(p, Prim::Shadow { id, .. } if id.starts_with("w1-")));
        let close = at(&|p| matches!(p, Prim::Icon { icon: Icon::Close, .. }));
        assert_eq!(prims[shadow - 1], Prim::Opacity(0.3));
        let back = prims[shadow..].iter().position(|p| *p == Prim::Opacity(1.0)).unwrap() + shadow;
        assert!(back > close, "the title bar and its controls fade with it");
    }

    #[test]
    fn a_closed_windows_picture_is_only_a_slot_for_it() {
        let theme = theme();
        let windows = [WinInfo { picture: true, focused: false, ..win(9, false) }];
        let scene = crate::build(&input(&theme, &windows), &mut Mono);
        let own: Vec<&Prim> = scene.prims.iter().filter(|p| matches!(p, Prim::Content { .. }) || matches!(p, Prim::Shadow { id, .. } | Prim::Plate { id, .. } if id.starts_with("w9-"))).collect();
        assert_eq!(own, [&Prim::Content { window: WindowId(9) }]);
        assert!(!scene.hits.iter().any(|h| matches!(h.action, Action::Client(_) | Action::Grab(_) | Action::Close(_))), "nothing to click");
    }
}
