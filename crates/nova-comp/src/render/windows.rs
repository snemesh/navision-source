// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The windows an output's frame draws, as the shell lays them out: each in
//! its pose (a window or a dialog coming in grows about its middle as it
//! fades in, its frame lit as far as focus has got; one morphing to a new
//! size is pictures of it), the desktops of a
//! monitor whose strip slides where it puts them ([`crate::windows::desk_slide`]),
//! and over them the pictures of windows that closed, fading out where
//! they were. While a strip slides, what each window's glass lies over
//! ([`Sliding`]).

use super::{draws_no_shadow, glass::Over, overlaps, NovaElement};
use nova_anim::RectF;
use crate::state::NovaState;
use crate::windows::motion::Pose;
use nova_core::{OutputId, Placement, Rect, WindowId};
use nova_shell_ui::WinInfo;
use smithay::backend::renderer::gles::GlesRenderer;

/// The windows drawn on `output` (its screen at `screen` in the shared
/// space), bottom to top, in its coordinates.
pub fn window_infos(state: &NovaState, output: OutputId, screen: Rect) -> Vec<WinInfo> {
    let single = state.wm.heads().len() <= 1;
    window_infos_where(state, output, screen, &|p| drawn_on(state, p, screen, single))
}

/// The same, the windows placed on `output` being those `shows` keeps of
/// the ones there with something drawn ([`placed_on`]), with no regard for
/// the flights out of the dock: for a Remote Navision client that flies
/// them itself.
pub fn window_infos_where(state: &NovaState, output: OutputId, screen: Rect, shows: &dyn Fn(&Placement) -> bool) -> Vec<WinInfo> {
    let single = state.wm.heads().len() <= 1;
    // The window focused on this output: a fullscreen one hides its bars
    // even while the keyboard is on another output.
    let output_focus = state.wm.desktop().output(output).and_then(|o| o.focus());
    let mut windows: Vec<WinInfo> = placed(state, output, single)
        .iter()
        .filter(|(p, _)| placed_on(state, p, screen, single) && shows(p))
        .map(|(p, at)| info(state, p, screen, output_focus, *at))
        .collect();
    // The closed ones over the rest, where they were.
    for (framed, pose) in state.window_motion.closed() {
        let frame = posed(Rect::new(framed.origin.0 as f32, framed.origin.1 as f32, framed.size.0, framed.size.1), pose, screen);
        if !single && !overlaps(frame, Rect::new(0.0, 0.0, screen.w, screen.h)) {
            continue;
        }
        windows.push(WinInfo { frame, input: frame, alpha: pose.alpha, scale: pose.scale, picture: true, focused: false, app_id: String::new(), ..framed.info.clone() });
    }
    windows
}

/// The windows of each desktop `output` does not show, by its place, as
/// [`window_infos`] would lay them out were it shown: for a Remote
/// Navision client that slides desktops itself.
pub fn other_desks(state: &NovaState, output: OutputId) -> impl Iterator<Item = (usize, Vec<WinInfo>)> + '_ {
    let screen = state.wm.screen(output);
    let single = state.wm.heads().len() <= 1;
    let d = state.wm.desktop();
    let shown = d.output(output).map(|o| (o.active_workspace(), o.focus()));
    (0..d.workspace_count()).filter(move |w| shown.is_some_and(|(s, _)| s != *w)).map(move |w| {
        let placed = d.workspace_placements(output, w).into_iter().map(|p| state.wm.shown(p));
        let focus = shown.and_then(|(_, f)| f);
        (w, placed.filter(|p| drawn_on(state, p, screen, single)).map(|p| info(state, &p, screen, focus, Slid::REST)).collect())
    })
}

/// Window `id` as [`window_infos`] lays it out on `output`; `None` when
/// that output does not draw it.
pub fn window_info(state: &NovaState, output: OutputId, id: WindowId) -> Option<WinInfo> {
    let screen = state.wm.screen(output);
    let single = state.wm.heads().len() <= 1;
    let output_focus = state.wm.desktop().output(output).and_then(|o| o.focus());
    let p = state.wm.shown(state.wm.desktop().placements().into_iter().find(|p| p.id == id)?);
    drawn_on(state, &p, screen, single).then(|| info(state, &p, screen, output_focus, Slid::REST))
}

/// Where a desktop's strip has a window: `dx` logical pixels to the side
/// of its frame, seen through `alpha`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Slid {
    dx: f32,
    alpha: f32,
    /// Drawn this part of its size about `about`, the middle of its
    /// monitor ([`crate::windows::desk_slide::Look::Depth`]).
    scale: f32,
    about: (f32, f32),
}

impl Slid {
    /// Where `frame` stands for its middle to be where the desktop's
    /// scale about the monitor's middle puts it (its size is the pose's).
    fn place(&self, frame: Rect) -> Rect {
        let k = 1.0 - self.scale;
        let (cx, cy) = (frame.x + frame.w / 2.0, frame.y + frame.h / 2.0);
        Rect { x: frame.x + self.dx + (self.about.0 - cx) * k, y: frame.y + (self.about.1 - cy) * k, ..frame }
    }

    const REST: Slid = Slid { dx: 0.0, alpha: 1.0, scale: 1.0, about: (0.0, 0.0) };
}

/// The windows of every monitor's shown desktop, bottom to top as
/// [`nova_core::Desktop::placements`] has them; a monitor whose strip
/// slides gives the windows of the desktops it straddles, where the strip
/// has them, and only to its own frame (`output`).
fn placed(state: &NovaState, output: OutputId, single: bool) -> Vec<(Placement, Slid)> {
    let d = state.wm.desktop();
    let active = d.active_output();
    let order = d.outputs().iter().filter(|o| o.id != active).chain(d.outputs().iter().filter(|o| o.id == active));
    let mut out = Vec::new();
    for o in order {
        match state.desk_shown(o.id) {
            None => out.extend(d.output_placements(o.id).into_iter().map(|p| (state.wm.shown(p), Slid::REST))),
            Some(shown) if single || o.id == output => {
                for s in shown {
                    let r = o.screen();
                    let at = Slid { dx: s.shift * r.w, alpha: s.alpha, scale: s.scale, about: (r.x + r.w / 2.0, r.y + r.h / 2.0) };
                    out.extend(d.workspace_placements(o.id, s.workspace).into_iter().map(|p| (state.wm.shown(p), at)));
                }
            }
            Some(_) => {}
        }
    }
    out
}

/// Beyond a window's frame, logical px, what still reaches the glass of a
/// window over it, besides the blur's own reach: the window's shadow (the
/// deepest drop of the kit's window shadow, 24 down and 60 wide).
const SHADOW_REACH: f32 = 84.0;

/// The windows drawn on an output whose strip slides, bottom to top, each
/// with the desktop it is on (`None`: a closed one fading).
#[derive(Debug, Default)]
pub struct Sliding {
    windows: Vec<(Rect, Option<usize>)>,
}

impl Sliding {
    /// `windows` as [`window_infos`] gives them for `output`; `None` while
    /// its strip stands still.
    pub fn of(state: &NovaState, output: OutputId, windows: &[WinInfo]) -> Option<Self> {
        let shown = state.desk_shown(output)?;
        let d = state.wm.desktop();
        let desk = |id: WindowId| shown.iter().map(|s| s.workspace).find(|&w| d.workspace_placements(output, w).iter().any(|p| p.id == id));
        Some(Self { windows: windows.iter().map(|w| (w.frame, if w.picture { None } else { desk(w.id) })).collect() })
    }

    /// What the glass at `rect`, blurred by `blur` px, lies over: `None`
    /// when it is not a window's (the bars, the dock, a panel stay where
    /// they are). A window's own glass — its frame's, from its top left
    /// corner across its width — lies over whatever is under the window:
    /// other windows of the desktop of the topmost window it is part of,
    /// or only the wallpaper. Glass on a window's body (the lenses of its
    /// controls over a toolbar) lies over the window itself.
    pub fn over(&self, rect: RectF, blur: f32) -> Option<Over> {
        let inside = |f: &Rect| rect.x >= f.x - 0.5 && rect.y >= f.y - 0.5 && rect.x + rect.w <= f.x + f.w + 0.5 && rect.y + rect.h <= f.y + f.h + 0.5;
        let i = self.windows.iter().rposition(|(f, _)| inside(f))?;
        let desk = self.windows[i].1?;
        let f = self.windows[i].0;
        if (rect.x - f.x).abs() > 0.5 || (rect.y - f.y).abs() > 0.5 || (rect.w - f.w).abs() > 0.5 {
            return Some(Over::Windows);
        }
        let reach = 3.0 * blur + SHADOW_REACH;
        let near = Rect::new(rect.x - reach, rect.y - reach, rect.w + 2.0 * reach, rect.h + 2.0 * reach);
        let under = self.windows[..i].iter().any(|(f, d)| *d == Some(desk) && overlaps(*f, near));
        Some(if under { Over::Windows } else { Over::Wallpaper })
    }
}

/// Whether the output at `screen` draws the window placed at `p`. A window
/// coming out of the dock shows once it lands, its dialogs with it. An
/// app's window shows once the app drew something in it: it is placed as
/// it is made, to be configured to its size, but its frame alone would
/// flash up before its content comes in on its own ([`crate::windows::motion`]).
fn drawn_on(state: &NovaState, p: &Placement, screen: Rect, single: bool) -> bool {
    placed_on(state, p, screen, single) && !state.shell.flights().hides(state.wm.desktop().root(p.id))
}

/// Whether the window placed at `p` is on the output at `screen` with
/// something drawn in it, wherever a flight has it.
fn placed_on(state: &NovaState, p: &Placement, screen: Rect, single: bool) -> bool {
    (single || overlaps(p.frame, screen)) && state.wm.window(p.id).is_none_or(crate::xwayland::drawn)
}

/// The window placed at `p` on the screen at `screen`, whose output
/// focuses `output_focus`.
fn info(state: &NovaState, p: &Placement, screen: Rect, output_focus: Option<WindowId>, slid: Slid) -> WinInfo {
    let dialog = p.parent.is_some();
    let pose = if dialog {
        let (scale, alpha) = state.dialogs.pose(p.id);
        Pose { scale, drop: 0.0, alpha, shift: (0.0, 0.0) }
    } else {
        state.window_motion.pose(p.id)
    };
    // A window morphing to a new size is drawn as pictures of it, stretched.
    let morph = state.window_motion.morphing(p.id).filter(|_| !dialog);
    let at = morph.unwrap_or(p.frame);
    let frame = posed(slid.place(at), Pose { scale: pose.scale * slid.scale, ..pose }, screen);
    let window = state.wm.window(p.id);
    // A window that has drawn nothing yet (or no longer) has no size to fit.
    if let Some(w) = window.filter(|w| morph.is_none() && p.framed && !dialog && !p.maximized && !p.fullscreen && !w.geometry().is_empty()) {
        state.wm.sizes().drawn(fits(state, p, w));
    }
    let focused = p.focused || (p.fullscreen && output_focus == Some(p.id));
    WinInfo {
        id: p.id,
        frame,
        title: state.wm.desktop().window(p.id).map(|w| w.title.clone()).unwrap_or_default(),
        app_id: state.wm.app_id(p.id).to_owned(),
        focused,
        maximized: p.maximized,
        fullscreen: p.fullscreen,
        decorated: p.framed,
        strip: state.wm.strip(p.id).filter(|_| p.framed),
        clear: p.framed && window.is_some_and(crate::windows::see_through::shows_through),
        // A dialog's own shadow is cut away for the shell's.
        shadow: p.framed || dialog || (!p.fullscreen && window.is_some_and(draws_no_shadow)),
        input: window.filter(|_| !p.framed && !dialog).map_or(frame, |w| crate::pointer::reach::input_rect(frame, w)),
        dialog,
        alpha: pose.alpha * slid.alpha,
        shade: state.dialogs.shade(p.id),
        scale: pose.scale * slid.scale,
        lit: state.window_motion.lit(p.id, focused),
        picture: morph.is_some(),
        spark: state.spark_for(state.wm.app_id(p.id)),
        tabs: tab_infos(state, p.id),
        tab_drop: state.tab_drops.look(p.id, state.wm.desktop()),
    }
}

/// The tabs of window `id` as its title bar shows them; none for a window
/// without tabs.
pub(super) fn tab_infos(state: &NovaState, id: WindowId) -> Vec<nova_shell_ui::TabInfo> {
    let d = state.wm.desktop();
    d.tabs(id).map_or_else(Vec::new, |(ids, _)| ids.iter().map(|&t| nova_shell_ui::TabInfo { id: t, title: d.window(t).map(|w| w.title.clone()).unwrap_or_default() }).collect())
}

/// Whether `p`'s frame is the size of what its client `w` committed
/// (`NOVA_PROFILE` counts the frames drawn that are not).
fn fits(state: &NovaState, p: &Placement, w: &smithay::desktop::Window) -> bool {
    let size = w.geometry().size;
    let (fw, fh) = crate::windows::decor::frame_size((size.w, size.h), state.wm.decor(p.id, p.framed));
    (fw - p.frame.w).abs() < 0.5 && (fh - p.frame.h).abs() < 0.5
}

/// `frame` (in the shared space) as `pose` draws it on the screen at `screen`.
fn posed(frame: Rect, pose: Pose, screen: Rect) -> Rect {
    let (w, h) = (frame.w * pose.scale, frame.h * pose.scale);
    let (sx, sy) = pose.shift;
    Rect::new(frame.x + (frame.w - w) / 2.0 + sx - screen.x, frame.y + (frame.h - h) / 2.0 + pose.drop + sy - screen.y, w, h)
}

/// The pictures of the window `p` morphing to a new size, or of the
/// closed one where it fades, onto `back`.
pub fn picture_elements(renderer: &GlesRenderer, state: &NovaState, p: &WinInfo, scale: f64, back: &mut Vec<NovaElement>) {
    if state.window_motion.morphing(p.id).is_some() {
        for (picture, rect, alpha) in state.window_motion.morph_pictures(p.id, p.frame) {
            back.push(picture.element(renderer, rect, p.alpha * alpha, scale));
        }
        return;
    }
    if let Some(picture) = state.window_motion.picture(p.id) {
        back.push(picture.element(renderer, p.frame, p.alpha, scale));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sliding_glass_knows_what_it_lies_over() {
        let r = |x: f32, y: f32, w: f32, h: f32| Rect::new(x, y, w, h);
        // Desktop 0 going out with a window over another, desktop 1 coming in.
        let s = Sliding { windows: vec![(r(-900.0, 100.0, 800.0, 600.0), Some(0)), (r(-700.0, 300.0, 800.0, 600.0), Some(0)), (r(400.0, 100.0, 800.0, 600.0), Some(1)), (r(1300.0, 100.0, 300.0, 300.0), None)] };
        assert_eq!(s.over(RectF::new(-900.0, 100.0, 800.0, 40.0), 24.0), Some(Over::Wallpaper), "the lowest window has only the wallpaper under it");
        assert_eq!(s.over(RectF::new(-700.0, 300.0, 800.0, 40.0), 24.0), Some(Over::Windows), "the one over it sees it");
        assert_eq!(s.over(RectF::new(400.0, 100.0, 800.0, 600.0), 24.0), Some(Over::Wallpaper), "the other desktop's windows are not under it at rest");
        assert_eq!(s.over(RectF::new(0.0, 0.0, 2560.0, 30.0), 24.0), None, "the top bar is no window's");
        assert_eq!(s.over(RectF::new(1300.0, 100.0, 300.0, 40.0), 24.0), None, "a closed window's picture is not on a desktop");
        assert_eq!(s.over(RectF::new(-200.0, 110.0, 30.0, 30.0), 2.5), Some(Over::Windows), "a control's lens lies over the window's own toolbar");
        // A window near another, its shadow and blur reaching it.
        let near = Sliding { windows: vec![(r(0.0, 0.0, 500.0, 500.0), Some(0)), (r(560.0, 0.0, 500.0, 500.0), Some(0))] };
        assert_eq!(near.over(RectF::new(560.0, 0.0, 500.0, 40.0), 24.0), Some(Over::Windows));
        let far = Sliding { windows: vec![(r(0.0, 0.0, 500.0, 500.0), Some(0)), (r(900.0, 0.0, 500.0, 500.0), Some(0))] };
        assert_eq!(far.over(RectF::new(900.0, 0.0, 500.0, 40.0), 24.0), Some(Over::Wallpaper));
    }

    #[test]
    fn a_pose_scales_about_the_middle_and_drops_below() {
        let screen = Rect::new(1920.0, 0.0, 1920.0, 1080.0);
        let frame = Rect::new(2020.0, 100.0, 400.0, 200.0);
        assert_eq!(posed(frame, Pose::REST, screen), Rect::new(100.0, 100.0, 400.0, 200.0), "in the output's coordinates");
        let r = posed(frame, Pose { scale: 0.9, drop: 10.0, alpha: 0.5, shift: (0.0, 0.0) }, screen);
        assert_eq!((r.w, r.h), (360.0, 180.0));
        assert_eq!((r.x + r.w / 2.0, r.y + r.h / 2.0), (300.0, 210.0), "about its middle, 10 px lower");
        let r = posed(frame, Pose { shift: (-50.0, 20.0), ..Pose::REST }, screen);
        assert_eq!((r.x, r.y), (50.0, 120.0), "gliding: off its frame by the shift");
    }
}
