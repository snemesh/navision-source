// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Builds one frame of one output: shell scene → GPU elements, front to back.
//!
//! Every output gets a frame of its own, in its own coordinates (its top
//! left corner at 0, 0): the windows overlapping it, its layer surfaces,
//! its lock surface, its top bar; the dock on the primary output; the
//! panels (Settings, «Программы», the power menu) on the output they were
//! opened on; the Vox orb on the active one. With one output this is the
//! frame it always was. The shell's glass shows what is under it ([`glass`]).

pub mod compose;
mod content;
pub(crate) mod cursor;
mod frame;
mod framed;
mod glass;
mod keep;
mod locked;
mod picture;
mod shot;
mod tab_reveal;
mod wallpaper;
mod windows;

use content::content_elements;
pub use cursor::{cursor_elements, plane as cursor_plane, pointer_elements, Pointed};
pub use frame::{frame_elements, frame_elements_at, FrameElements};
pub use framed::{framed, framed_at, framed_elements, Framed};
pub use picture::{picture, screen_picture, Picture};
pub use keep::{bring, lend, Brought, Changed, Kept, Live, Marks, Refused};
use wallpaper::{wallpaper_elements, WallOf};
use windows::{picture_elements, Sliding};
pub(crate) use windows::{other_desks, window_infos, window_infos_where};

use crate::{
    frame::profile::steps::{time, Step},
    state::NovaState,
};
use nova_core::{OutputId, Rect};
use nova_render::{Canvas, Clipped};
use nova_shell_ui::{LayerSlot, Prim, Scene, ShellInput, WinInfo};
use smithay::{
    backend::renderer::{
        element::{
            memory::MemoryRenderBufferRenderElement,
            surface::{render_elements_from_surface_tree, WaylandSurfaceRenderElement},
            utils::RescaleRenderElement,
            AsRenderElements, Kind,
        },
        gles::{element::PixelShaderElement, GlesRenderer},
    },
    desktop::{layer_map_for_output, PopupManager},
    utils::{Logical, Point, Scale},
};

smithay::backend::renderer::element::render_elements! {
    pub NovaElement<=GlesRenderer>;
    Surface=WaylandSurfaceRenderElement<GlesRenderer>,
    Clipped=Clipped<WaylandSurfaceRenderElement<GlesRenderer>>,
    Rescaled=RescaleRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>,
    Dialog=Clipped<RescaleRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>>,
    Shader=PixelShaderElement,
    Hollow=nova_render::Hollow<PixelShaderElement>,
    Texture=nova_render::TextureElement,
    Memory=MemoryRenderBufferRenderElement<GlesRenderer>,
    SharpTexture=nova_render::Sharp<nova_render::TextureElement>,
    SharpMemory=nova_render::Sharp<MemoryRenderBufferRenderElement<GlesRenderer>>,
    Tint=crate::chrome::night::TintElement,
    Revealed=Clipped<nova_render::TextureElement>,
    Glass=nova_render::BackdropElement,
    Wall=nova_render::Occluded<nova_render::TextureElement>,
}

impl NovaElement {
    /// What kind of element it is, for the log ([`crate::backend`]'s
    /// direct scan-out tells what lies over a window kept off a plane).
    pub fn label(&self) -> &'static str {
        match self {
            NovaElement::Surface(_) => "surface",
            NovaElement::Clipped(_) => "rounded surface",
            NovaElement::Rescaled(_) => "scaled surface",
            NovaElement::Dialog(_) => "dialog",
            NovaElement::Shader(_) => "shader",
            NovaElement::Hollow(_) => "hollow shader",
            NovaElement::Texture(_) => "texture",
            NovaElement::Memory(_) => "memory buffer",
            NovaElement::SharpTexture(_) => "sharp texture",
            NovaElement::SharpMemory(_) => "sharp memory buffer",
            NovaElement::Tint(_) => "night tint",
            NovaElement::Revealed(_) => "revealed texture",
            NovaElement::Glass(_) => "glass",
            NovaElement::Wall(_) => "wallpaper",
            #[allow(unreachable_patterns, reason = "the macro's hidden catch-all variant")]
            _ => "other",
        }
    }
}

/// Glass holds over a window's shadow while focus dissolves it into
/// another ([`nova_render::Underlay`]).
impl nova_render::Underlay for NovaElement {
    fn is_look(&self) -> bool {
        matches!(self, NovaElement::SharpTexture(e) if e.is_look())
    }
}

/// The elements drawn here past `Shell::scene` — a Remote Navision client
/// gets none of them — by name; each has its mark in
/// [`crate::backend::remote::registry::OVERLAY_MARKS`]. A new one goes
/// here: windows flying to and from the dock ([`scene_elements`]), the
/// screenshot overlay and the night's layer ([`overlay_elements`]), the
/// agent's halo (`cursor`), a new tab's circle (`tab_reveal`), a new theme
/// opening over the old one ([`crate::chrome::reveal`]).
pub(crate) const PAST_THE_SCENE: &[&str] = &["dock flights", "shot overlay", "night tint", "halo", "tab reveal", "theme reveal"];

/// The compositor's canvas: [`Canvas`] with the orb's frames waking the
/// event loop, the pictures of windows flying to and from the dock, and
/// what lies under the shell's glass.
pub struct Chrome {
    canvas: Canvas,
    pub(crate) snaps: crate::windows::minimize::Snaps,
    glass: glass::Glass,
    /// A client's cursor made ready for the cursor plane.
    client_cursor: cursor::ClientCursor,
    /// How its frames are drawn: every element, or over a flat layer.
    compose: Box<dyn compose::Compose>,
}

impl Chrome {
    pub fn new(renderer: &mut GlesRenderer, state: &NovaState) -> anyhow::Result<Self> {
        let canvas = Canvas::new(renderer, &state.shell.theme().fonts.ui, &state.shell.theme().fonts.mono).map_err(|e| anyhow::anyhow!("compiling shell shaders: {e:?}"))?;
        // A finished orb frame wakes the loop; the backend's frame picks it up.
        let (ping, source) = smithay::reexports::calloop::ping::make_ping()?;
        state.loop_handle.insert_source(source, |_, _, _| {}).map_err(|e| anyhow::anyhow!("event source: {}", e.error))?;
        canvas.orb.set_waker(move || ping.ping());
        let glass = glass::Glass::new(renderer).map_err(|e| anyhow::anyhow!("compiling glass shaders: {e:?}"))?;
        Ok(Self { canvas, snaps: Default::default(), glass, client_cursor: Default::default(), compose: compose::adapter() })
    }

    /// Call once per rendered frame: caches drop what nobody drew lately.
    pub fn end_frame(&mut self) {
        self.canvas.end_frame();
        self.glass.end_frame();
    }

    /// How many backdrops of glass are kept, and how many were made anew
    /// since the last call.
    pub fn glass_made(&mut self) -> (usize, u64) {
        self.glass.made()
    }

    /// The glass this frame made: (backdrops made anew, of them made again
    /// only in part).
    /// A backend takes it after every frame it draws, profiled or not: the
    /// counts run «since the last call», and taken only while a profile ran,
    /// the first profiled frame got all the glass made before it — the start,
    /// the windows opening — and a period's glass per frame grew with how
    /// long the setup took in frames (#1080).
    pub fn frame_glass(&mut self) -> (u64, u64) {
        (self.glass.made().1, self.glass.parts())
    }

    /// What a frame of `elements` (first = topmost, the scene's from
    /// `scene`) on an output of `size` physical px is drawn from
    /// ([`compose`]).
    pub fn compose<'a>(&mut self, renderer: &mut GlesRenderer, elements: &'a [NovaElement], scene: usize, size: (i32, i32), scale: f64, clear: [f32; 4]) -> compose::Composition<'a> {
        self.compose.compose(renderer, elements, scene, size.into(), scale, clear)
    }

    /// All glass is made again on the next frame (benchmarks).
    pub fn glass_stale(&mut self) {
        self.glass.stale();
    }
}

/// Whether the shell's glass shows what is under it, blurred: not with
/// «Меньше прозрачности», which makes it nearly opaque.
fn glass_blur(state: &NovaState) -> bool {
    // A virtual machine's GPU makes the blur through its host: plain glass
    // there unless asked for ([`nova_render::gpu::plain_glass`]); nor where
    // the frames showed the GPU cannot carry it ([`crate::frame::quality`]).
    let asked = state.settings.look().glass.blur_in_vm;
    !state.settings.solid() && !nova_render::gpu::plain_glass(asked) && (asked == Some(true) || state.frame.quality().level().blurs())
}

impl std::ops::Deref for Chrome {
    type Target = Canvas;
    fn deref(&self) -> &Canvas {
        &self.canvas
    }
}

impl std::ops::DerefMut for Chrome {
    fn deref_mut(&mut self) -> &mut Canvas {
        &mut self.canvas
    }
}

/// One output's frame without the pointer and the screenshot overlay
/// ([`scene_elements`]).
pub struct SceneFrame {
    /// First = topmost.
    pub elements: Vec<NovaElement>,
    /// The shell scene, for hit testing.
    pub scene: Scene,
    /// Where the wallpaper and the windows' content stand among the
    /// elements, to bring them up to date in place ([`Kept`]); the
    /// wallpaper is not drawn while the session is locked, or where
    /// another program's wallpaper covers the output.
    pub marks: Marks,
}

/// The screenshot overlay of `output` (first = topmost) over `scene`, the
/// scene's elements (first = topmost): the picker, a countdown, the flash
/// and the thumbnail ([`crate::screen::shot`]). It goes over the scene and under
/// the pointer, and never into a capture: backends keep it out of the
/// frame they hand to [`crate::screen::capture::serve`]. Its buttons are kept for
/// the pointer ([`crate::screen::shot::Shots::hits`]); its glass shows the scene.
pub fn overlay_elements(renderer: &mut GlesRenderer, chrome: &mut Chrome, state: &NovaState, output: OutputId, scale: f64, scene: &[NovaElement]) -> Vec<NovaElement> {
    // The night's warm layer and the software brightness over everything
    // but the pointer, and out of captures as the rest of the overlay.
    let screen = state.wm.screen(output);
    let size = ((f64::from(screen.w) * scale).round() as i32, (f64::from(screen.h) * scale).round() as i32);
    let mut out: Vec<NovaElement> = state.tint_element(size).into_iter().map(NovaElement::from).collect();
    out.extend(shot::shot_overlay(renderer, chrome, state, output, scale, scene));
    out
}


/// A frame's scene: everything but the pointer and the overlay, which
/// [`frame_elements`] puts over it, or over the scene of an earlier frame.
///
/// While the session is locked this is the locked screen and nothing else:
/// every frame, and anything that captures the screen, goes through here.
pub fn scene_elements(renderer: &mut GlesRenderer, chrome: &mut Chrome, state: &NovaState, output: OutputId, scale: f64) -> SceneFrame {
    if state.lock.hides_desktop() {
        return locked::locked_frame(renderer, chrome, state, output, scale);
    }
    let screen = state.wm.screen(output);
    let single = state.wm.heads().len() <= 1;
    let windows = window_infos(state, output, screen);
    let sliding = Sliding::of(state, output, &windows);
    chrome.glass.begin(sliding.is_some(), state.window_motion.lighting(), state.window_motion.posing());
    chrome.glass.saw_wallpaper(state.shell.ambient().phase());
    if !glass_blur(state) {
        chrome.glass.plain();
    }
    let shown = (output, state.wm.desktop().output(output).map_or(0, |o| o.active_workspace()));
    let now = std::time::Instant::now();
    let starting: Vec<(nova_apps::DockEntry, f32)> =
        state.shell.starting().iter().filter(|s| s.slot() == shown).map(|s| (*s.entry(), nova_anim::clock::between(s.since(), now))).collect();
    let (clock, date) = crate::top_bar::clock::now();
    let orb_time = nova_anim::clock::between(state.frame.started(), now);
    let head = state.wm.head(output);
    let zone = head.map_or(screen, |h| h.zone);
    // Panels stay on the output they were opened on; the orb is where the user works.
    let panels = single || state.shell.panel_output() == Some(output);
    let orb = single || state.wm.desktop().active_output() == output;
    let dock = single || head.is_some_and(|h| h.dock);
    // The minimized windows of the desktops shown, for bright dots in the
    // dock; every other window, for its pale dots.
    let minimized: Vec<(nova_core::WindowId, &str)> =
        state.wm.desktop().outputs().iter().flat_map(|o| state.wm.desktop().minimized_on(o.id)).map(|id| (id, state.wm.app_id(id))).collect();
    let elsewhere: Vec<(nova_core::WindowId, &str)> = state
        .wm
        .desktop()
        .all_windows()
        .filter(|id| !windows.iter().any(|w| w.id == *id) && !minimized.iter().any(|(m, _)| m == id))
        .map(|id| (id, state.wm.app_id(id)))
        .collect();
    let own_desks: Vec<(usize, &str)> = state.wm.desktop().own_desks(output).into_iter().map(|(k, id)| (k, state.wm.app_id(id))).collect();
    let pressed = state.press_view();
    let (tray, pins) = (state.tray_shown(), state.pins_view());
    let slides = state.segment_view(output);
    let leaving = state.menus.leaving(output);
    let system_view = state.system_view();
    // The indicator of a key, where the user works; the open control centre shows the level itself.
    let hud = state.hud_view(std::time::Instant::now()).filter(|_| orb && state.shell.control().is_none());
    // The modifiers sticky keys hold, where the user works.
    let stuck = if orb { state.stuck_keys_view() } else { Vec::new() };
    let input = ShellInput {
        output: (screen.w, screen.h),
        zone: Rect::new(zone.x - screen.x, zone.y - screen.y, zone.w, zone.h),
        theme: state.shell.theme(),
        mode: state.shell.mode(),
        workspaces: state.wm.desktop().workspace_count(),
        active_workspace: state.wm.desktop().output(output).map_or(0, |o| o.active_workspace()),
        own_desks: &own_desks,
        game: state.game_view(),
        windows: &windows,
        dock,
        dock_away: state.shell.dock_bar().dock_away(),
        dock_lens: state.dock_lens(),
        bar_away: state.shell.dock_bar().bar_away(),
        starting: &starting,
        elsewhere: &elsewhere,
        minimized: &minimized,
        looks: state.shell.looks().all(),
        // Over the dock, where the click was.
        toast: state.shell.toast().as_ref().filter(|_| dock).and_then(|t| t.view(std::time::Instant::now())),
        // Over the dock, as the toast.
        launch: state.shell.launches().view(std::time::Instant::now()).filter(|_| dock),
        // Where the user works, as the key's indicator.
        notice: state.notice_view().filter(|_| orb),
        hud: hud.as_ref().map(|(look, shown, bar)| nova_shell_ui::HudView {
            icon: look.icon,
            label: &look.label,
            detail: &look.detail,
            value: &look.value,
            level: *bar,
            faint: look.faint,
            shown: *shown,
            top: None,
        }),
        stuck_keys: &stuck,
        clock: &clock,
        date: &date,
        layout: state.shell.layout_label(),
        agents: state.shell.agents().view(),
        blur: glass_blur(state),
        settings: None,
        settings_nav: None,
        field_tops: &[],
        solid: state.settings.solid(),
        voice_orb: if orb { state.voice.hud().view(orb_time, state.settings.motion()) } else { Default::default() },
        voice_caption: if orb { state.voice.hud().caption() } else { "" },
        mac_keys: state.mac_layout(),
        apps: None,
        tray: &tray,
        pins: &pins,
        pin_drop: state.pins.drop(),
        music: state.music_view(),
        tray_menu: state.tray_menu_view(output),
        menus: state.menus.poses(),
        leaving: &leaving,
        power: state.power_view().filter(|_| panels),
        window_menu: state.window_menu_view().filter(|_| panels),
        pop: state.shell.pop().filter(|_| panels).map(|p| nova_shell_ui::PopView {
            kind: p.kind(),
            system: &system_view,
            agents: state.shell.agents().pop(),
            music: state.music_view(),
            ring: p.ring(),
            sliding: state.shell.sliding() == Some(nova_shell_ui::SliderKey::Volume),
        }),
        control: state.shell.control().as_ref().filter(|_| panels).map(|c| nova_shell_ui::ControlView {
            system: &system_view,
            focus: state.settings.focus_mode(),
            night: state.settings.night(),
            autonomy: state.settings.autonomy(),
            screens: state.screens(),
            ring: c.ring(),
            sliding: state.shell.sliding(),
            sheet: c.sheet(),
            pose: Some(c.motion().pose()),
        }),
        password: state.passwords.shown().map(crate::chrome::password::PasswordAsk::view),
        command_bar: state.command_bar_view().filter(|_| panels),
        hover: state.input.pointed().hover_on(output),
        pointer: (state.input.pointer_pos().x as f32 - screen.x, state.input.pointer_pos().y as f32 - screen.y),
        pressed: &pressed,
        slides: &slides,
        dev_build: crate::session::dev_build::on(),
        recording: state.screencast_seconds(),
        focus: state.settings.focus_mode(),
        bar_lit: None,
    };
    // Settings are made only while they show, and only for this build.
    let scene = time(Step::Shell, || nova_shell_ui::build(&input, &mut chrome.text));

    let wallpaper = time(Step::Wallpaper, || wallpaper_elements(renderer, chrome, state, output, scale, WallOf::Desktop));
    let mut back: Vec<NovaElement> = Vec::new();
    let look = content::Look::of(&state.shell);
    let wall = wallpaper.as_ref().map_or(&[][..], |w| w.under_glass());
    // Where each window's content goes among the elements, bottom first.
    let mut spans: Vec<(WinInfo, Option<std::ops::Range<usize>>)> = Vec::new();
    let Chrome { canvas, glass, .. } = &mut *chrome;
    canvas.draw(renderer, &scene.prims, scale, &mut back, &mut |renderer, painter, prim, back| {
        let window = match prim {
            Prim::Layers(slot) => return time(Step::Windows, || layer_elements(renderer, state, output, *slot, scale, back)),
            Prim::Content { window } => *window,
            Prim::Backdrop { id, rect, style } => {
                let pane = time(Step::Glass, || match sliding.as_ref().and_then(|s| s.over(*rect, style.blur)) {
                    Some(over) => glass.sliding(renderer, wall, back, over, id, (Rect::new(0.0, 0.0, screen.w, screen.h), *rect), style, scale),
                    None => glass.pane(renderer, wall, back, id, (Rect::new(0.0, 0.0, screen.w, screen.h), *rect), style, scale),
                });
                return back.extend(pane);
            }
            _ => return,
        };
        let Some(p) = windows.iter().find(|x| x.id == window) else { return };
        if p.picture {
            return picture_elements(renderer, state, p, scale, back);
        }
        let start = back.len();
        time(Step::Windows, || {
            if let Some(w) = state.wm.window(p.id) {
                // A new tab's screen opening over the one before.
                let reveal = p.tab_drop.and_then(|d| {
                    let (k, x) = d.reveal(state.shell.theme(), p.frame, p.tabs.len()).filter(|(k, _)| *k < 1.0)?;
                    Some(tab_reveal::Reveal { under: state.wm.window(d.from_id), k, x })
                });
                content_elements(renderer, painter, w, p, reveal.as_ref(), look, scale, back);
            }
            x11_overlays(renderer, state, Some(window), &windows, screen, scale, back);
        });
        spans.push((p.clone(), Some(start..back.len())));
    });
    // The windows the shell draws none of (a fullscreen one covers them):
    // their buffers change nothing on screen.
    for w in windows.iter().filter(|w| !w.picture) {
        if !spans.iter().any(|(s, _)| s.id == w.id) {
            spans.push((w.clone(), None));
        }
    }
    x11_overlays(renderer, state, None, &windows, screen, scale, &mut back);
    let drawn = back.len();
    back.reverse();
    // Windows flying to or from the dock go over the rest of the scene,
    // and the theme it is leaving over all of it.
    let mut over = crate::chrome::reveal::reveal_elements(renderer, chrome, state, output, scale);
    over.extend(crate::windows::minimize::flight_elements(renderer, chrome, state, output, scale));
    if !over.is_empty() {
        over.append(&mut back);
        back = over;
    }
    // Under everything else: a frame in which only it changed replaces just
    // these last elements.
    let above = back.len() - drawn;
    chrome.glass.settle(drawn, above);
    let marks = Marks { wallpaper: wallpaper.as_ref().map(|w| (w.elements.len(), w.stars)), windows: keep::turned(spans, drawn, above), let_go: Vec::new() };
    back.extend(wallpaper.into_iter().flat_map(|w| w.elements));
    SceneFrame { elements: back, scene, marks }
}

/// X11 menus, tooltips and drag icons (override-redirect windows) where
/// they put themselves: above `parent`, or with `None` those above
/// everything — drag icons, and those whose window is not on screen.
/// `screen` is the output drawn, in the shared logical space.
pub(super) fn x11_overlays(renderer: &mut GlesRenderer, state: &NovaState, parent: Option<nova_core::WindowId>, windows: &[WinInfo], screen: Rect, scale: f64, back: &mut Vec<NovaElement>) {
    for (w, of) in state.wm.unmanaged() {
        let on_top = of.is_none_or(|id| !windows.iter().any(|x| x.id == id));
        if (parent.is_some() && *of != parent) || (parent.is_none() && !on_top) {
            continue;
        }
        let Some(x11) = w.x11_surface() else { continue };
        let origin = Point::<f64, Logical>::from((screen.x as f64, screen.y as f64));
        let loc = (x11.geometry().loc.to_f64() - origin).to_physical(scale).to_i32_round();
        let elems: Vec<WaylandSurfaceRenderElement<GlesRenderer>> = w.render_elements(renderer, loc, Scale::from(scale), 1.0);
        back.extend(elems.into_iter().rev().map(NovaElement::from));
    }
}

/// Other programs' layer surfaces of a slot on `output`, bottom to top,
/// onto `back` (which runs bottom to top): their surfaces, then the popups
/// drawn there ([`crate::windows::layers::slot_layers`]; the pointer meets them in
/// reverse).
fn layer_elements(renderer: &mut GlesRenderer, state: &NovaState, output: OutputId, slot: LayerSlot, scale: f64, back: &mut Vec<NovaElement>) {
    let Some(head) = state.wm.head(output) else { return };
    let map = layer_map_for_output(&head.output);
    if map.len() == 0 {
        return;
    }
    let (surfaces, popups) = crate::windows::layers::slot_layers(slot);
    let scale = Scale::from(scale);
    // Smithay hands each surface tree over front to back.
    let mut push = |elems: Vec<WaylandSurfaceRenderElement<GlesRenderer>>| back.extend(elems.into_iter().rev().map(NovaElement::from));
    for kind in surfaces {
        for layer in map.layers_on(*kind) {
            let Some(origin) = crate::windows::layers::layer_origin(&map, layer) else { continue };
            let at = origin.to_f64().to_physical(scale).to_i32_round();
            push(render_elements_from_surface_tree(renderer, layer.wl_surface(), at, scale, 1.0, Kind::Unspecified));
        }
    }
    for kind in popups {
        for layer in map.layers_on(*kind) {
            let Some(origin) = crate::windows::layers::layer_origin(&map, layer) else { continue };
            let mut elems = Vec::new();
            for (popup, offset) in PopupManager::popups_for_surface(layer.wl_surface()) {
                let at = (origin + offset - popup.geometry().loc).to_f64().to_physical(scale).to_i32_round();
                elems.extend(render_elements_from_surface_tree(renderer, popup.wl_surface(), at, scale, 1.0, Kind::Unspecified));
            }
            push(elems);
        }
    }
}

/// A window without our frame that draws no shadow of its own: none of
/// its surfaces reaches outside its window geometry. Such a window gets
/// ours; GTK and other clients that draw a shadow keep theirs.
fn draws_no_shadow(w: &smithay::desktop::Window) -> bool {
    let bbox = w.bbox();
    !bbox.is_empty() && w.geometry().contains_rect(bbox)
}

/// Whether two rectangles share some area.
/// The outputs whose scene holds window `id` ([`scene_elements`] draws a
/// window where its frame overlaps the screen); `None` when it is not
/// shown, so nothing can say where a change of it is seen.
pub fn outputs_drawing(state: &NovaState, id: nova_core::WindowId) -> Option<Vec<OutputId>> {
    let frame = state.wm.desktop().placements().into_iter().find(|p| p.id == id)?.frame;
    let single = state.wm.heads().len() <= 1;
    Some(state.wm.heads().iter().map(|h| h.id).filter(|&o| single || overlaps(frame, state.wm.screen(o))).collect())
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// Background behind everything (premultiplied); the wallpaper covers it.
/// While locked: opaque black wherever the lock surface is not; NovaOS's
/// own lock screen has the wallpaper.
pub fn clear_color(state: &NovaState) -> [f32; 4] {
    if state.lock.hides_desktop() && !state.own_lock_shown() {
        return [0.0, 0.0, 0.0, 1.0];
    }
    state.shell.theme().palette(state.shell.mode()).wallpaper_base.premultiplied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_are_drawn_on_the_outputs_they_overlap() {
        let left = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        assert!(overlaps(Rect::new(1800.0, 100.0, 400.0, 300.0), left));
        assert!(!overlaps(Rect::new(1920.0, 100.0, 400.0, 300.0), left), "touching is not overlapping");
        assert!(!overlaps(Rect::new(100.0, 1080.0, 400.0, 300.0), left));
    }
}
