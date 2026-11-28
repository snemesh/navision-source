// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Screenshots and screen sharing: what wlr-screencopy,
//! ext-image-copy-capture and the control socket ask to capture, drawn on
//! the render path.
//!
//! A capture never copies the monitor's buffer: with windows scanned out
//! on planes of their own and the pointer on the cursor plane, that buffer
//! is not what the user sees. Instead the backend hands each frame's
//! elements to [`serve`] right after drawing it, and every capture waiting
//! for that output draws them — all of it, a part of it, or (with whichever
//! output draws first) one window's surfaces
//! — into its own buffer: a client's dmabuf directly, a shm buffer or the
//! control socket's memory through an offscreen texture the GPU reads back.
//! A full 4K redraw costs the GPU about 1.5 ms, and nothing on the main
//! thread waits for it: the read-back is fenced, the fence's fd wakes the
//! loop once the pixels are there, and only then are they copied into the
//! client's buffer and the client told ([`finish`]).
//!
//! A capture that wants the next frame — a plain copy, a session's first
//! frame, a screenshot — makes the backend draw one ([`Capture::due_on`]);
//! `copy_with_damage` and a session's later frames wait for a frame in
//! which what they show changed, as the session's damage tracker tells.
//!
//! The output is captured from the frame's own elements — layer surfaces
//! included, and while the session is locked nothing but the lock screen
//! (`render::scene_elements` builds no more). Windows are not captured
//! while it is locked: their captures fail and their sessions stop.

mod gpu;
mod pixels;
mod pointer;

pub use gpu::finish;
pub use pixels::{physical_region, time_parts, Order, DMABUF_FORMATS, SHM_FORMATS};

use crate::{
    render::{framed, framed_elements, Chrome, Framed, NovaElement, Pointed},
    state::NovaState,
};
use gpu::{draw, launch, Drawn};
use nova_core::{OutputId, WindowId};
use smithay::{
    backend::{
        allocator::{dmabuf::Dmabuf, format::FormatSet, Buffer as _, Fourcc},
        renderer::{
            damage::OutputDamageTracker,
            element::{
                surface::WaylandSurfaceRenderElement,
                utils::{Relocate, RelocateRenderElement},
                AsRenderElements,
            },
            gles::{GlesMapping, GlesRenderer, GlesTexture},
        },
    },
    desktop::Window,
    reexports::{
        wayland_protocols::ext::foreign_toplevel_list::v1::server::ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1,
        wayland_server::{backend::ObjectId, protocol::wl_buffer::WlBuffer},
    },
    utils::{Physical, Point, Rectangle, Scale, Size},
    wayland::{dmabuf::get_dmabuf, foreign_toplevel_list::ForeignToplevelHandle, shm},
};
use std::{
    cell::Cell,
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant},
};

/// A capture session: frames of one source for one client, whose damage
/// is counted from the session's previous frame.
pub type SessionId = u64;

/// What a capture shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// An output, or the part of it in its physical pixels.
    Output { output: OutputId, region: Option<Rectangle<i32, Physical>> },
    /// A window as its app draws it, popups included, without NovaOS's
    /// frame. A built-in window has no surfaces and is cut out of the
    /// output while it is shown.
    Window(WindowId),
    /// A window as NovaOS shows it, alone: its frame and, with `shadow`,
    /// the shadow it casts, on transparency ([`crate::render::framed`]).
    /// A built-in window is captured as [`Source::Window`].
    Framed { window: WindowId, shadow: bool },
}

/// Where the pixels go.
pub enum Target {
    Shm(WlBuffer),
    /// Drawn into directly.
    Dmabuf(Dmabuf),
    /// Tightly packed RGBA rows, handed to the request ([`Captured::pixels`]).
    Memory,
}

/// Why a capture failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The buffer does not fit the source as it is now: its size changed.
    Constraints,
    /// The source is gone: the window closed, the output has no mode.
    Stopped,
    /// Drawing or copying failed; the client may try again.
    Unknown,
}

/// A finished capture.
pub struct Captured {
    /// What changed since the session's previous frame, in buffer pixels;
    /// everything without a session or for its first frame.
    pub damage: Vec<Rectangle<i32, Physical>>,
    pub size: Size<i32, Physical>,
    /// When the frame was drawn (`CLOCK_MONOTONIC`).
    pub time: Duration,
    /// The pixels of a [`Target::Memory`] capture.
    pub pixels: Option<Vec<u8>>,
}

/// Tells the client how its capture went.
pub type Done = Box<dyn FnOnce(&mut NovaState, Result<Captured, Failure>)>;

/// A capture waiting for a frame.
pub struct Request {
    pub source: Source,
    /// Draw the pointer too (where the monitor shows one).
    pub cursor: bool,
    /// The pointer as a screenshot keeps it — where it was when the
    /// shortcut was pressed — drawn instead of where it is now.
    pub pointer: Option<Pointed>,
    /// Complete only with a frame in which the source changed since the
    /// session's previous one (`copy_with_damage`, a session's later frames).
    pub wait_damage: bool,
    pub session: Option<SessionId>,
    /// The size the client was told to allocate; `None` takes the source
    /// as it is.
    pub size: Option<Size<i32, Physical>>,
    pub target: Target,
    /// The protocol object the capture belongs to: when it goes, so does
    /// the capture ([`Capture::cancel`]).
    pub owner: Option<ObjectId>,
    pub done: Done,
}

/// Buffers a capture writes into besides shm: the renderer's GPU (none for
/// the software renderer) and the formats it draws into.
pub struct DmabufTarget {
    pub device: Option<u64>,
    pub formats: FormatSet,
}

/// Captures waiting for a frame, and those the GPU is still copying.
#[derive(Default)]
pub struct Capture {
    pending: Vec<Pending>,
    inflight: Vec<Inflight>,
    sessions: HashMap<SessionId, Session>,
    next_session: SessionId,
    /// Outputs whose next frame serves what waits for a change, even if
    /// none comes ([`Capture::kick`]).
    kicked: Vec<OutputId>,
    /// Set by a backend that renders on a GPU, or by the software one that
    /// was asked to take dmabufs (`backend::headless::gpu`).
    dmabuf: Option<DmabufTarget>,
}

struct Pending {
    req: Request,
    /// Its source cannot be drawn now (a built-in window on another
    /// desktop): it is tried again with the next frame drawn, but does not
    /// ask for one.
    parked: bool,
}

impl Pending {
    /// It waits for a frame of `output`: one of it, or a window's (the
    /// first output to draw serves it); a parked one waits for none.
    fn waits_on(&self, output: OutputId) -> bool {
        let here = match self.req.source {
            Source::Output { output: o, .. } => o == output,
            Source::Window(_) | Source::Framed { .. } => true,
        };
        here && !self.parked
    }

    /// It needs `output`'s pixels drawn: a capture of that screen, or a
    /// framed shot (its frame shows the screen's glass); a window's draws
    /// its own surfaces and needs only a frame to be served with.
    fn rasters(&self, output: OutputId) -> bool {
        !matches!(self.req.source, Source::Window(_)) && self.waits_on(output)
    }
}

/// A capture drawn and being read back.
struct Inflight {
    req: Request,
    /// The read-back pixels and their byte order; none for a dmabuf.
    mapping: Option<(GlesMapping, Order)>,
    damage: Vec<Rectangle<i32, Physical>>,
    size: Size<i32, Physical>,
    time: Duration,
    /// The GPU is done: set when the fence's fd turns readable.
    ready: Rc<Cell<bool>>,
    drawn: Instant,
    /// Main-thread time spent drawing it.
    cost: Duration,
}

#[derive(Default)]
struct Session {
    /// Damage since the session's previous frame, for frames of this size and scale.
    tracker: Option<(Size<i32, Physical>, f64, OutputDamageTracker)>,
    /// Reused for each frame that is read back.
    offscreen: Option<GlesTexture>,
    /// The window it shows, from its first frame asked for on.
    window: Option<WindowId>,
}

/// What a backend drew on an output: the frame's elements, front to back.
pub struct Frame<'a> {
    pub output: OutputId,
    pub scene: &'a [NovaElement],
    /// The pointer, kept apart: only captures that ask for it draw it.
    pub cursor: &'a [NovaElement],
    pub clear: [f32; 4],
}

impl Capture {
    /// A capture waits for the next frame of `output`: the backend should
    /// draw one even if nothing on it changed. A window's capture is due
    /// on every output (the first to draw serves it).
    pub fn due_on(&self, output: OutputId) -> bool {
        self.pending.iter().any(|p| p.waits_on(output) && (!p.req.wait_damage || self.kicked.contains(&output)))
    }

    /// A capture wants the pixels of `output`'s next frame drawn — one
    /// that waits for a change too (a recording): a backend that draws
    /// only on request ([`crate::backend::headless`], remote) draws it
    /// then. A window's capture asks for none (T14b).
    pub fn asks_on(&self, output: OutputId) -> bool {
        self.pending.iter().any(|p| p.rasters(output))
    }

    /// The captures of `output` that wait for a change look at the screen
    /// as it is once, with the next frame (the last one's elements when
    /// nothing changed): a change drawn while none waited is seen too
    /// (a recording that was holding back to its frame rate).
    pub fn kick(&mut self, output: OutputId) {
        if !self.kicked.contains(&output) {
            self.kicked.push(output);
        }
    }

    /// Drop the captures of `session` that wait for a frame. One the GPU
    /// is copying still finishes.
    pub fn withdraw(&mut self, session: SessionId) {
        self.pending.retain(|p| p.req.session != Some(session));
    }

    /// A capture of `session` waits for a frame.
    pub fn waiting(&self, session: SessionId) -> bool {
        self.pending.iter().any(|p| p.req.session == Some(session))
    }

    /// `output` was kicked and no frame of it has been served since.
    pub fn kicked(&self, output: OutputId) -> bool {
        self.kicked.contains(&output)
    }

    pub fn new_session(&mut self) -> SessionId {
        self.next_session += 1;
        self.sessions.insert(self.next_session, Session::default());
        self.next_session
    }

    pub fn end_session(&mut self, id: SessionId) {
        self.sessions.remove(&id);
    }

    /// A capture of `req` is queued: its session, if it has one, is of the
    /// window it shows from now on ([`Self::watches`]).
    fn queue(&mut self, req: Request) {
        if let (Some(session), Source::Window(w) | Source::Framed { window: w, .. }) = (req.session.and_then(|s| self.sessions.get_mut(&s)), req.source) {
            session.window = Some(w);
        }
        self.pending.push(Pending { req, parked: false });
    }

    /// Somebody looks at `window` itself: a cast or a recording of it
    /// (between its frames too), or a shot of it that waits for a frame.
    /// Covered by another window, it is still seen — there — and goes on
    /// drawing ([`crate::handlers::presentation`]).
    pub fn watches(&self, window: WindowId) -> bool {
        let of = |source: &Source| matches!(*source, Source::Window(w) | Source::Framed { window: w, .. } if w == window);
        self.sessions.values().any(|s| s.window == Some(window)) || self.pending.iter().any(|p| of(&p.req.source))
    }

    /// Drop the captures of a protocol object that is gone. One the GPU is
    /// copying finishes into nothing.
    pub fn cancel(&mut self, owner: &ObjectId) {
        self.pending.retain(|p| p.req.owner.as_ref() != Some(owner));
        for f in &mut self.inflight {
            if f.req.owner.as_ref() == Some(owner) {
                f.req.done = Box::new(|_, _| {});
            }
        }
    }

    /// The renderer was made anew after a GPU reset: the sessions' buffers
    /// and damage were the old one's, and what it was reading back is lost.
    /// Those captures fail with what to tell their clients (they may try again).
    pub(crate) fn let_go_gpu(&mut self) -> Vec<Done> {
        for s in self.sessions.values_mut() {
            (s.offscreen, s.tracker) = (None, None);
        }
        std::mem::take(&mut self.inflight).into_iter().map(|f| f.req.done).collect()
    }

    pub fn set_dmabuf(&mut self, device: Option<u64>, formats: FormatSet) {
        self.dmabuf = Some(DmabufTarget { device, formats });
    }

    /// The dmabuf formats a capture can draw into, with their modifiers.
    /// The render node captures into dmabufs on, if a GPU backend set one.
    pub fn dmabuf_device(&self) -> Option<u64> {
        self.dmabuf.as_ref().and_then(|t| t.device)
    }

    pub fn dmabuf_formats(&self) -> Vec<(Fourcc, Vec<u64>)> {
        let Some(target) = &self.dmabuf else { return Vec::new() };
        DMABUF_FORMATS
            .iter()
            .map(|&code| (code, target.formats.iter().filter(|f| f.code == code).map(|f| u64::from(f.modifier)).collect::<Vec<_>>()))
            .filter(|(_, modifiers)| !modifiers.is_empty())
            .collect()
    }

    /// `buffer` as the target of a capture `size` big: a shm buffer of
    /// that size in one of [`SHM_FORMATS`], or such a dmabuf in a format
    /// the renderer draws into. The error says what is wrong with it.
    pub fn target(&self, buffer: &WlBuffer, size: Size<i32, Physical>) -> Result<Target, &'static str> {
        if let Ok((len, data)) = shm::with_buffer_contents(buffer, |_, len, data| (len, data)) {
            if !SHM_FORMATS.contains(&data.format) {
                return Err("unsupported shm format");
            }
            if (data.width, data.height) != (size.w, size.h) {
                return Err("buffer size does not match the frame");
            }
            let need = data.stride as usize * (size.h as usize - 1) + size.w as usize * 4;
            if data.stride < size.w * 4 || data.offset as usize + need > len {
                return Err("buffer stride too small");
            }
            return Ok(Target::Shm(buffer.clone()));
        }
        let dmabuf = get_dmabuf(buffer).map_err(|_| "neither a shm buffer nor a dmabuf")?;
        let renderable = self.dmabuf.as_ref().is_some_and(|t| t.formats.iter().any(|f| f.code == dmabuf.format().code));
        if !renderable || !DMABUF_FORMATS.contains(&dmabuf.format().code) {
            return Err("unsupported dmabuf format");
        }
        if (dmabuf.width() as i32, dmabuf.height() as i32) != (size.w, size.h) {
            return Err("buffer size does not match the frame");
        }
        Ok(Target::Dmabuf(dmabuf.clone()))
    }
}

/// The window behind an ext-foreign-toplevel-list handle, for capturing
/// it: `refresh_toplevels` puts each window's id into its handle's user
/// data.
pub fn toplevel_window(handle: &ExtForeignToplevelHandleV1) -> Option<WindowId> {
    ForeignToplevelHandle::from_resource(handle)?.user_data().get::<WindowId>().copied()
}

/// How a source is drawn right now.
enum Plan {
    /// An output's elements, moved so that `region` starts at the
    /// buffer's origin.
    Output(OutputId, Rectangle<i32, Physical>),
    /// A window's surfaces at the scale of its output, with its geometry
    /// at the buffer's origin.
    Window(Window, f64, Size<i32, Physical>, Point<i32, Physical>),
    /// A window with its frame, at the scale of its output.
    /// Boxed: a window's frame and all it shows is far bigger than the rest.
    Framed(Box<Framed>, f64, Size<i32, Physical>),
    /// Not now (a built-in window on another desktop, a window that has
    /// shown nothing yet); this is the size it would have.
    Hidden(Size<i32, Physical>),
}

/// How a window is captured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WindowShot {
    /// From the surfaces its app draws, wherever it is.
    Surfaces,
    /// A built-in window, from the part of its output it covers.
    Screen,
    /// Not now: tried again with the next frame drawn.
    Later,
    /// Not while the session is locked: nothing but the lock screen may
    /// be captured, and a window is not on it.
    Refused,
}

/// `surfaces`: an app's window (else a built-in one); `content`: it has
/// drawn something; `shown`: it is on the active desktop.
fn window_shot(locked: bool, surfaces: bool, content: bool, shown: bool) -> WindowShot {
    match (locked, surfaces) {
        (true, _) => WindowShot::Refused,
        (false, true) if content => WindowShot::Surfaces,
        (false, false) if shown => WindowShot::Screen,
        _ => WindowShot::Later,
    }
}

impl NovaState {
    /// Queue a capture; the frame that serves it comes from the backend.
    pub fn capture(&mut self, req: Request) {
        self.capture.queue(req);
    }

    /// The size in physical pixels a capture of `source` has now.
    pub fn capture_size(&self, source: &Source) -> Result<Size<i32, Physical>, Failure> {
        Ok(match self.capture_plan(source)? {
            Plan::Output(_, r) => r.size,
            Plan::Window(_, _, size, _) | Plan::Framed(_, _, size) | Plan::Hidden(size) => size,
        })
    }

    /// Whether `source` can be drawn now: not a built-in window on another
    /// desktop nor a window that has shown nothing yet.
    pub fn capture_shown(&self, source: &Source) -> Result<bool, Failure> {
        Ok(!matches!(self.capture_plan(source)?, Plan::Hidden(_)))
    }

    /// An output's physical size and scale: the screen as the user sees
    /// it, a turned panel's pixels turned upright (#1629).
    pub fn capture_output(&self, output: OutputId) -> Result<(Size<i32, Physical>, f64), Failure> {
        let head = self.wm.head(output).ok_or(Failure::Stopped)?;
        let mode = head.output.current_mode().ok_or(Failure::Stopped)?;
        Ok((head.output.current_transform().transform_size(mode.size), head.output.current_scale().fractional_scale()))
    }

    /// An output went away: what waits for its frames fails (sessions
    /// of it stop); what the GPU is copying finishes.
    pub fn capture_output_gone(&mut self, output: OutputId) {
        let (gone, kept) = std::mem::take(&mut self.capture.pending)
            .into_iter()
            .partition(|p| matches!(p.req.source, Source::Output { output: o, .. } if o == output));
        self.capture.pending = kept;
        for Pending { req, .. } in gone {
            (req.done)(self, Err(Failure::Stopped));
        }
    }

    /// The output is drawn from the frame's own elements, which while the
    /// session is locked are the lock screen's alone
    /// ([`crate::render::scene_elements`]); a window is not captured then.
    fn capture_plan(&self, source: &Source) -> Result<Plan, Failure> {
        let id = match *source {
            Source::Output { output, region } => {
                let (size, _) = self.capture_output(output)?;
                let whole = Rectangle::from_size(size);
                return match region {
                    None => Ok(Plan::Output(output, whole)),
                    Some(r) => r.intersection(whole).map(|r| Plan::Output(output, r)).ok_or(Failure::Stopped),
                };
            }
            Source::Window(id) => id,
            Source::Framed { window, shadow } if self.wm.window(window).is_some() => {
                if self.lock.hides_desktop() {
                    return Err(Failure::Stopped);
                }
                let output = self.wm.desktop().window(window).ok_or(Failure::Stopped)?.output;
                let scale = self.wm.output_scale(output);
                return Ok(match framed(self, window, shadow) {
                    Some(f) if f.physical(scale).w > 0 && f.physical(scale).h > 0 => {
                        let size = f.physical(scale);
                        Plan::Framed(Box::new(f), scale, size)
                    }
                    _ => Plan::Hidden(Size::from((1, 1))),
                });
            }
            Source::Framed { window, .. } => window,
        };
        let locked = self.lock.hides_desktop();
        let d = self.wm.desktop();
        let output = d.window(id).ok_or(Failure::Stopped)?.output;
        if let Some(w) = self.wm.window(id) {
            let scale = self.wm.output_scale(output);
            let geo = w.geometry();
            let size: Size<i32, Physical> = geo.size.to_f64().to_physical(scale).to_i32_round();
            return match window_shot(locked, true, size.w > 0 && size.h > 0, true) {
                WindowShot::Refused => Err(Failure::Stopped),
                WindowShot::Surfaces => {
                    let loc: Point<i32, Physical> = geo.loc.to_f64().to_physical(scale).to_i32_round();
                    Ok(Plan::Window(w.clone(), scale, size, Point::from((-loc.x, -loc.y))))
                }
                _ => Ok(Plan::Hidden(Size::from((size.w.max(1), size.h.max(1))))),
            };
        }
        // A built-in window: the part of its output it covers.
        let (size, scale) = self.capture_output(output)?;
        let (window, frame) = d.window(id).zip(d.frame(id)).ok_or(Failure::Stopped)?;
        let s = self.wm.screen(output);
        let local = ((frame.x - s.x) as f64, (frame.y - s.y) as f64, frame.w as f64, frame.h as f64);
        let region = physical_region(local, scale, size).ok_or(Failure::Stopped)?;
        let shown = d.output(output).is_some_and(|o| o.active_workspace() == window.workspace);
        match window_shot(locked, false, true, shown) {
            WindowShot::Refused => Err(Failure::Stopped),
            WindowShot::Screen => Ok(Plan::Output(output, region)),
            _ => Ok(Plan::Hidden(region.size)),
        }
    }
}

/// Draw the captures waiting for this frame of `frame.output`. Called by
/// the backend right after it drew a frame — or, when nothing changed but
/// a capture is [`Capture::due_on`], with the elements of the last one.
/// `chrome` draws a window's frame for [`Source::Framed`].
pub fn serve(renderer: &mut GlesRenderer, state: &mut NovaState, frame: &Frame<'_>, chrome: &mut Chrome) {
    finish(renderer, state);
    state.capture.kicked.retain(|&o| o != frame.output);
    if state.capture.pending.is_empty() {
        return;
    }
    let time: Duration = state.protocols.now();
    for Pending { req, parked } in std::mem::take(&mut state.capture.pending) {
        let plan = match state.capture_plan(&req.source) {
            Ok(plan) => plan,
            Err(why) => {
                (req.done)(state, Err(why));
                continue;
            }
        };
        let (size, scale) = match &plan {
            // Another output's: it waits for that output's frame.
            Plan::Output(output, _) if *output != frame.output => {
                state.capture.pending.push(Pending { req, parked });
                continue;
            }
            Plan::Output(output, r) => match state.capture_output(*output) {
                Ok((_, scale)) => (r.size, scale),
                Err(why) => {
                    (req.done)(state, Err(why));
                    continue;
                }
            },
            Plan::Window(_, scale, size, _) | Plan::Framed(_, scale, size) => (*size, *scale),
            Plan::Hidden(_) => {
                state.capture.pending.push(Pending { req, parked: true });
                continue;
            }
        };
        if req.size.is_some_and(|s| s != size) {
            (req.done)(state, Err(Failure::Constraints));
            continue;
        }
        let started = Instant::now();
        let drawn = match plan {
            Plan::Output(output, region) => {
                let kept = pointer::kept(renderer, chrome, state, &req, output, scale);
                let live = pointer::live(&req, state);
                let offset = Point::from((-region.loc.x, -region.loc.y));
                let elements: Vec<_> = kept.iter().chain(frame.cursor.iter().filter(|_| live)).chain(frame.scene).map(|e| RelocateRenderElement::from_element(e, offset, Relocate::Relative)).collect();
                draw(renderer, &mut state.capture, req, &elements, size, scale, frame.clear)
            }
            Plan::Window(window, _, _, loc) => {
                let elements: Vec<WaylandSurfaceRenderElement<GlesRenderer>> = window.render_elements(renderer, loc, Scale::from(scale), 1.0);
                draw(renderer, &mut state.capture, req, &elements, size, scale, [0.0; 4])
            }
            Plan::Framed(f, scale, _) => {
                let mut elements = pointer::on_framed(renderer, chrome, state, &req, &f, scale);
                elements.extend(framed_elements(renderer, chrome, state, &f, scale));
                draw(renderer, &mut state.capture, req, &elements, size, scale, [0.0; 4])
            }
            Plan::Hidden(_) => unreachable!("parked above"),
        };
        match drawn {
            Drawn::Waiting(req) => state.capture.pending.push(Pending { req, parked: false }),
            Drawn::Failed(req) => (req.done)(state, Err(Failure::Unknown)),
            Drawn::Copying { req, mapping, damage, fence } => {
                let flight = Inflight { req, mapping, damage, size, time, ready: Rc::new(Cell::new(false)), drawn: Instant::now(), cost: started.elapsed() };
                launch(state, flight, fence);
            }
        }
    }
    // Copies without a fence to wait for are done right away.
    finish(renderer, state);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_window_is_captured_while_the_session_is_locked() {
        for surfaces in [true, false] {
            for content in [true, false] {
                for shown in [true, false] {
                    assert_eq!(window_shot(true, surfaces, content, shown), WindowShot::Refused);
                }
            }
        }
    }

    #[test]
    fn windows_come_from_their_surfaces_or_from_the_screen() {
        // An app's window, also on another desktop, once it drew something.
        assert_eq!(window_shot(false, true, true, false), WindowShot::Surfaces);
        assert_eq!(window_shot(false, true, false, true), WindowShot::Later);
        // A built-in window has no surfaces: only while it is on screen.
        assert_eq!(window_shot(false, false, true, true), WindowShot::Screen);
        assert_eq!(window_shot(false, false, true, false), WindowShot::Later);
    }

    #[test]
    fn captures_ask_for_a_frame_unless_they_wait_for_a_change() {
        let mut capture = Capture::default();
        assert!(!capture.due_on(OutputId(0)));
        let request = |wait_damage, owner: Option<ObjectId>| Request {
            source: Source::Output { output: OutputId(0), region: None },
            cursor: false,
            pointer: None,
            wait_damage,
            session: None,
            size: None,
            target: Target::Memory,
            owner,
            done: Box::new(|_, _| {}),
        };
        capture.pending.push(Pending { req: request(true, None), parked: false });
        assert!(!capture.due_on(OutputId(0)), "copy_with_damage waits for a frame that comes anyway");
        capture.pending.push(Pending { req: request(false, None), parked: true });
        assert!(!capture.due_on(OutputId(0)), "a parked capture does not keep frames coming");
        capture.pending.push(Pending { req: request(false, None), parked: false });
        assert!(capture.due_on(OutputId(0)));
        assert!(!capture.due_on(OutputId(1)), "another output's frame does not serve it");
        capture.pending.retain(|p| p.req.wait_damage);
        assert!(!capture.due_on(OutputId(0)));
        capture.kick(OutputId(0));
        assert!(capture.due_on(OutputId(0)), "a kick serves what waits for a change once");
        assert!(!capture.due_on(OutputId(1)));
        capture.pending.push(Pending { req: Request { session: Some(9), ..request(true, None) }, parked: false });
        assert!(capture.waiting(9) && capture.kicked(OutputId(0)));
        capture.withdraw(9);
        assert!(!capture.waiting(9));
        assert_eq!(capture.pending.len(), 1, "the session's capture is withdrawn, the other stays");
        let (a, b) =(capture.new_session(), capture.new_session());
        assert_ne!(a, b);
        capture.end_session(a);
        assert!(!capture.sessions.contains_key(&a) && capture.sessions.contains_key(&b));
    }

    /// Where frames are drawn only on request (remote, T14), every capture
    /// of an output's screen waiting for it asks for its pixels: a screenshot or an
    /// agent's `ui_*`, and a recording that waits for a change too — else
    /// it would never see one. A parked one or another output's does not.
    #[test]
    fn captures_ask_for_pixels_where_frames_are_drawn_on_request() {
        let request = |source, wait_damage| Request {
            source,
            cursor: false,
            pointer: None,
            wait_damage,
            session: None,
            size: None,
            target: Target::Memory,
            owner: None,
            done: Box::new(|_, _| {}),
        };
        let on = |o| Source::Output { output: OutputId(o), region: None };
        let mut capture = Capture::default();
        assert!(!capture.asks_on(OutputId(0)), "nothing waits: no raster");
        capture.pending.push(Pending { req: request(on(0), false), parked: false });
        assert!(capture.asks_on(OutputId(0)), "a screenshot or ui_* of this screen");
        assert!(!capture.asks_on(OutputId(1)), "another screen's");
        capture.pending.clear();
        capture.pending.push(Pending { req: request(on(0), true), parked: false });
        assert!(capture.asks_on(OutputId(0)), "a recording waits for a change, and sees it only in a drawn frame");
        assert!(!capture.due_on(OutputId(0)), "while it asks for no frame of its own");
        capture.pending.clear();
        capture.pending.push(Pending { req: request(on(0), false), parked: true });
        assert!(!capture.asks_on(OutputId(0)), "parked: its source cannot be drawn now");
        capture.pending.clear();
        capture.pending.push(Pending { req: request(Source::Window(WindowId(7)), false), parked: false });
        assert!(!capture.asks_on(OutputId(0)) && !capture.asks_on(OutputId(1)), "a window's draws itself: no monitor is rastered for it");
        assert!(capture.due_on(OutputId(0)) && capture.due_on(OutputId(1)), "yet a frame comes on whichever screen draws first");
    }

    impl Capture {
        /// Queue a capture of `source` without a [`NovaState`], as
        /// [`NovaState::capture`] does, for the backends' tests (T14b);
        /// `wait_damage`: a recording's later frames; `parked`: its source
        /// cannot be drawn now.
        pub(crate) fn queue_for_test(&mut self, source: Source, wait_damage: bool, parked: bool) {
            let req = Request { source, cursor: false, pointer: None, wait_damage, session: None, size: None, target: Target::Memory, owner: None, done: Box::new(|_, _| {}) };
            self.pending.push(Pending { req, parked });
        }
    }

    /// T14b. A window's capture draws the window's own surfaces into its
    /// own buffer ([`Plan::Window`]): it needs a frame to be served with,
    /// on whichever screen draws first, but not the monitor's pixels — so
    /// in remote recording or showing one window does not raster the
    /// desktop.
    #[test]
    fn a_window_capture_asks_for_a_frame_not_for_the_monitors_pixels() {
        for wait_damage in [false, true] {
            let mut capture = Capture::default();
            capture.queue_for_test(Source::Window(WindowId(7)), wait_damage, false);
            for o in [0, 1] {
                assert!(!capture.asks_on(OutputId(o)), "wait_damage {wait_damage}: a window's capture draws itself, monitor {o} is not rastered for it");
            }
            if !wait_damage {
                assert!(capture.due_on(OutputId(0)) && capture.due_on(OutputId(1)), "still served: a frame comes on whichever screen draws first");
            }
        }
        // A recording of a window that waits for a change is served by the
        // frame its window draws; a kick serves it once all the same.
        let mut capture = Capture::default();
        capture.queue_for_test(Source::Window(WindowId(7)), true, false);
        capture.kick(OutputId(1));
        assert!(capture.due_on(OutputId(1)) && !capture.asks_on(OutputId(1)), "kicked: a frame, still no raster");
        // Parked (a built-in window on another desktop): tried with every
        // frame drawn, asks for neither.
        let mut capture = Capture::default();
        capture.queue_for_test(Source::Window(WindowId(7)), false, true);
        for o in [0, 1] {
            assert!(!capture.due_on(OutputId(o)) && !capture.asks_on(OutputId(o)), "parked: no frame, no raster on {o}");
        }
        assert_eq!(capture.pending.len(), 1, "parked stays queued, to be tried with the next frame");
    }

    #[test]
    fn a_window_is_watched_for_as_long_as_its_cast_lasts() {
        // #938: covered by another window, a window being cast heard no
        // frame callbacks, stopped drawing, and the cast froze.
        let mut capture = Capture::default();
        let req = |source, session| Request { source, cursor: false, pointer: None, wait_damage: true, session, size: None, target: Target::Memory, owner: None, done: Box::new(|_, _| {}) };
        assert!(!capture.watches(WindowId(7)));
        let cast = capture.new_session();
        capture.queue(req(Source::Window(WindowId(7)), Some(cast)));
        assert!(capture.watches(WindowId(7)) && !capture.watches(WindowId(8)));
        // Its frame was served: between frames the window is still cast.
        capture.pending.clear();
        assert!(capture.watches(WindowId(7)), "the next frame is asked for in a moment");
        capture.end_session(cast);
        assert!(!capture.watches(WindowId(7)), "the cast ended");
        // A shot of a window watches it only until it is taken; a screen's, never.
        capture.queue(req(Source::Framed { window: WindowId(8), shadow: true }, None));
        capture.queue(req(Source::Output { output: OutputId(0), region: None }, None));
        assert!(capture.watches(WindowId(8)));
        capture.pending.clear();
        assert!(!capture.watches(WindowId(8)));
    }

    /// T14b. A capture of a monitor's screen — whole, or a part of it — is
    /// drawn from that monitor's scene, glass included: only it rasters
    /// that monitor, and no other.
    #[test]
    fn only_a_capture_of_this_screen_rasters_this_monitor() {
        let region = Some(Rectangle::new(Point::from((10, 20)), Size::from((300, 200))));
        for region in [None, region] {
            for wait_damage in [false, true] {
                let mut capture = Capture::default();
                capture.queue_for_test(Source::Output { output: OutputId(0), region }, wait_damage, false);
                assert!(capture.asks_on(OutputId(0)), "region {region:?}, wait_damage {wait_damage}: this screen's pixels");
                assert!(!capture.asks_on(OutputId(1)), "region {region:?}, wait_damage {wait_damage}: another monitor's capture does not raster this one");
            }
        }
        // A window's and another screen's waiting together: each monitor
        // asks only for what is of its own screen.
        let mut capture = Capture::default();
        capture.queue_for_test(Source::Window(WindowId(7)), false, false);
        capture.queue_for_test(Source::Output { output: OutputId(1), region: None }, true, false);
        assert!(!capture.asks_on(OutputId(0)), "monitor 0: only a window's capture is of it, which draws itself");
        assert!(capture.asks_on(OutputId(1)), "monitor 1: its screen is recorded");
        assert!(capture.due_on(OutputId(0)), "the window's capture still gets a frame on monitor 0");
    }
}
