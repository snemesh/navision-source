// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Toolkit for NovaOS's own apps: Files (`nova-files`) and Помощник (`nova-brain`).
//!
//! An app is a Wayland client of its own: a crash or a stuck operation
//! takes down the app, never the desktop. It draws its window as a list
//! of [`Prim`]s, the data the compositor's chrome is made of, through the
//! same renderer (`nova_render::Canvas` on Smithay's GLES renderer over
//! EGL), so a window body looks the same in the app as it did inside the
//! compositor. The compositor draws the frame and title bar around it
//! (server-side decorations); an app whose toolbar is its title bar, as
//! Finder's is, takes the title strip instead ([`Config::strip`]).
//!
//! The toolkit owns everything Wayland: the window and its scale
//! (fractional or integer), keyboard (the compositor's layout and repeat),
//! pointer, scroll and click counts, text input for dictation (VoX), the
//! clipboard (copy of text and files, paste of text, pictures and files), drops of files
//! and pictures onto the window, files dragged out of it to other apps
//! ([`drag`]), the window's controls for screen readers and agents
//! ([`access`], built only while one listens), the user's settings file, activation, launching other apps and one instance per
//! desktop. It draws only when something changed, and then only the
//! damaged part: an idle window costs no CPU. What moves by itself (a
//! glass button pressed, [`press`]; a segment's plate sliding to a new
//! choice, [`slide`]) is drawn in step with the compositor's frame
//! callbacks, and only while it moves. Blocking work goes to a thread that
//! lives only while it has some ([`worker`]). When the compositor restarts
//! or crashes, the process and the app's state stay: the window waits for
//! the new compositor on the same socket and opens again at its size
//! ([`App::reconnects`] opts out).
//!
//! ```ignore
//! nova_app::run(Config { app_id: "nova-files", .. }, args, |waker, args| MyApp::new(waker, args))
//! ```

pub mod access;
mod client;
pub mod comp_line;
pub mod drag;
mod gl;
mod gl_start;
pub mod input;
pub mod instance;
pub mod jobs;
pub mod keys;
pub mod look;
pub mod press;
/// For the programs' tests only: behind the `prints` feature, which their
/// dev-dependency on nova-app turns on.
#[cfg(feature = "prints")]
pub mod prints;
pub mod scroll;
pub mod slide;
mod transfer;
pub mod worker;
pub mod zoom;

pub use drag::{DragFiles, DragOut};
pub use smithay_client_toolkit::seat::pointer::CursorIcon;
pub use input::{edit_key, Key, KeyEvent, Mods, DOUBLE_CLICK_MS};
pub use nova_anim::RectF;
pub use nova_paint::{Bitmap, Measure, Prim};
pub use nova_theme::{Mode, Theme};
pub use scroll::{reach, within, ScrollSource, Scroller};
pub use transfer::{PasteKind, Pasted};

use std::{ffi::OsString, path::PathBuf, time::Instant};

/// Wakes the app's event loop from any thread; the app's
/// [`App::wake`] runs next. Its jobs are counted by it ([`jobs`]).
pub use nova_jobs::Waker;

/// How the app's window starts.
#[derive(Debug, Clone)]
pub struct Config {
    /// The xdg app id: the compositor's title bar and dock know the app by it.
    pub app_id: &'static str,
    /// One window per desktop: a second launch hands its arguments to the
    /// running instance ([`App::remote`]) and that window comes forward.
    pub single_instance: bool,
    /// Smallest window body, logical px.
    pub min_size: (u32, u32),
    /// Body size when the compositor leaves the choice to the app.
    pub default_size: (u32, u32),
    /// Ask for the window maximized from the start.
    pub maximized: bool,
    /// A dialog of one size: the body is always `default_size`, and the
    /// compositor hears it cannot be resized (its smallest and largest
    /// size are the same), so it opens the window at that size, centred.
    pub fixed: bool,
    /// Open the window as a dialog of another app's window, which that app
    /// exported with xdg-foreign v2 (the handle without `wayland:`): the
    /// compositor keeps it over that window, and the app draws all of its
    /// window itself, without the compositor's frame and title bar. When
    /// that window goes away, so does this one.
    pub parent: Option<String>,
    /// Take the title strip of the compositor's frame, this many logical
    /// px high, for a toolbar that is the title bar: the body runs under
    /// it, the compositor keeps the frame's glass, its controls (where
    /// [`Look::strip`] says) and the resize band, and a press where the
    /// app draws nothing ([`App::moves_window`]) moves the window.
    /// Ignored for another app's dialog ([`Self::parent`]).
    pub strip: Option<u32>,
}

/// A surface on the desktop's bottom layer (wlr-layer-shell) in place of a
/// window: over the wallpaper and under every window, the whole output
/// from its top-left corner, without the compositor's frame. Desktop
/// widgets are one. What of it takes the pointer: [`App::input_region`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layer {
    /// What the compositor knows the surface by (wlr-layer-shell's namespace).
    pub namespace: &'static str,
}

/// A window's own font families ([`App::fonts`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Fonts<'a> {
    /// What the window reads at length: [`nova_paint::TextStyle::read`]
    /// `n` is the n-th of these, from 1.
    pub read: &'a [&'a str],
    /// Code and terminals.
    pub mono: Option<&'a str>,
}

/// The title strip the compositor gave the app ([`Config::strip`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Strip {
    /// Its height, logical px from the body's top.
    pub height: f32,
    /// How much of its right end the compositor's —, □ and × controls take.
    pub controls: f32,
}

impl Config {
    /// The smallest and largest body sizes to tell the compositor; no
    /// largest one unless the window is [`Self::fixed`].
    pub fn size_limits(&self) -> ((u32, u32), Option<(u32, u32)>) {
        if self.fixed {
            (self.default_size, Some(self.default_size))
        } else {
            (self.min_size, None)
        }
    }

    /// The body size for a configure that asked for `asked` (a side of
    /// `None`: the app's choice). A fixed window keeps its own.
    pub fn body_size(&self, asked: (Option<u32>, Option<u32>)) -> (u32, u32) {
        let (dw, dh) = self.default_size;
        if self.fixed {
            return (dw.max(1), dh.max(1));
        }
        (asked.0.unwrap_or(dw).max(1), asked.1.unwrap_or(dh).max(1))
    }
}

/// What the window looks like this frame.
pub struct Look<'a> {
    /// The window body, logical px (the compositor's title bar is not part
    /// of it, unless the app took its strip).
    pub size: (f32, f32),
    pub theme: &'a Theme,
    pub mode: Mode,
    /// The window has keyboard focus.
    pub focused: bool,
    /// Pixels per logical px (fractional scales included): an app that
    /// makes its own pixels ([`nova_paint::Bitmap`]) makes this many.
    pub scale: f64,
    /// The time of this frame: what moves is drawn where it is now.
    pub now: Instant,
    /// Things may move (Settings' switch); off, presses jump and plates
    /// dissolve.
    pub motion: bool,
    /// The title strip of the compositor's frame is the app's to draw
    /// ([`Config::strip`]); `None` when it was not asked for or not given.
    pub strip: Option<Strip>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
    Other(u32),
}

impl Button {
    pub fn from_code(code: u32) -> Self {
        match code {
            0x110 => Button::Left,
            0x111 => Button::Right,
            0x112 => Button::Middle,
            other => Button::Other(other),
        }
    }
}

/// Input and other things that happen to the window. Positions are
/// logical px from the body's top left; while a button is held they may
/// lie outside the window.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// `mods`: the keyboard's modifiers (Shift keeps a line straight).
    Motion { pos: (f32, f32), mods: Mods },
    /// `clicks` counts quick presses at one spot: 2 is a double click.
    /// `mods` are the keyboard's modifiers at the time.
    Press { pos: (f32, f32), button: Button, clicks: u32, mods: Mods },
    Release { pos: (f32, f32), button: Button, mods: Mods },
    /// Wheel or touchpad, logical px; positive `dy` scrolls down. `mods`:
    /// Ctrl with the wheel zooms. `source` says how a [`Scroller`] follows
    /// it, `time` is the compositor's (ms) and `stop` comes, with nothing
    /// moved, as the fingers lift.
    Scroll { pos: (f32, f32), dx: f32, dy: f32, mods: Mods, source: ScrollSource, time: u32, stop: bool },
    /// The pointer left the window.
    Leave,
    Key(KeyEvent),
    /// Text from the input method (dictation) for the focused field.
    Text(String),
    /// Text the input method is composing for the field; empty: none.
    Preedit(String),
    /// Keyboard focus came or went.
    Focus(bool),
    /// A [`Cx::launch`] could not start; the reason in words.
    LaunchFailed(String),
    /// Text from the clipboard, asked for with [`Cx::paste`]; nothing
    /// comes when the clipboard holds no text.
    Paste(String),
}

/// A drag the app accepts ([`App::accepts_drop`]) over the window, for a
/// drop highlight. Positions are logical px from the body's top left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DragOver {
    /// The drag came in; `kind` is what a drop would bring.
    Enter { pos: (f32, f32), kind: PasteKind },
    Motion { pos: (f32, f32) },
    /// It went away, or was dropped ([`App::dropped`] follows once the
    /// data is read).
    Leave,
}

/// What a text field is for, as text-input's content purpose says it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TextPurpose {
    #[default]
    Normal,
    Terminal,
}

/// What an app does when asked by the toolkit.
pub trait App {
    /// The window title (shown by the compositor after the app's name).
    fn title(&self) -> String;
    /// Lay out the window body for this frame.
    fn draw(&mut self, look: &Look<'_>, m: &mut dyn Measure, out: &mut Vec<Prim>);
    fn event(&mut self, cx: &mut Cx, event: Event);
    /// The cursor over the app's content, in logical coordinates.
    fn cursor(&self, _pos: (f32, f32)) -> CursorIcon {
        CursorIcon::Default
    }
    /// The [`Waker`] was called: background work has answers.
    fn wake(&mut self, cx: &mut Cx) {
        cx.redraw();
    }
    /// When the window must be redrawn without any input (a message goes away).
    fn redraw_at(&self) -> Option<Instant> {
        None
    }
    /// What the last frame drew moves on by itself (a pressed button's
    /// spring): the next frame comes as soon as the compositor is ready
    /// for it, and none once everything is still.
    fn animating(&self) -> bool {
        false
    }
    /// Whether a press at `pos` on the title strip the app took
    /// ([`Look::strip`]) moves the window: the app draws nothing there.
    /// A double click there maximizes it.
    fn moves_window(&self, pos: (f32, f32)) -> bool {
        let _ = pos;
        false
    }
    /// Where the surface takes the pointer, logical px; `None`: all of it.
    /// A [`Layer`] surface gives only what it draws, so a click elsewhere
    /// reaches the desktop under it.
    fn input_region(&self) -> Option<Vec<RectF>> {
        None
    }
    /// A [`Layer`] surface goes over the windows (wlr-layer-shell's top
    /// layer) while this says so, back under them after: widgets being
    /// arranged show over what covers the desktop.
    fn raised(&self) -> bool {
        false
    }
    /// The window has no frame of the compositor's (xdg-decoration's
    /// client side, asked for at its opening): no title bar, no controls.
    /// «Мониторинг», which fills a desktop of its own, is one.
    fn frameless(&self) -> bool {
        false
    }
    /// ⌘+, ⌘− and ⌘0 make all the window larger or smaller, as a
    /// browser's zoom ([`zoom`]); the app then lays out a body of the
    /// window's size divided by the zoom and never hears these keys.
    fn zooms(&self) -> bool {
        false
    }
    /// The window's own font families: its reading ones
    /// ([`nova_paint::TextStyle::read`]) and the monospace one; none keeps
    /// the theme's. Read before each frame is laid out.
    fn fonts(&self) -> Fonts<'_> {
        Fonts::default()
    }
    /// A text field has focus: where it is, for the input method.
    fn text_field(&self) -> Option<RectF> {
        None
    }
    /// What the focused text field is for (text-input's content purpose).
    /// A terminal says so: the compositor then sends ⌘ keys to it as to a
    /// terminal window (⌘C as Ctrl+Shift+C), and Ctrl+C stays an interrupt.
    fn text_purpose(&self) -> TextPurpose {
        TextPurpose::Normal
    }
    /// Work that must finish before the process may exit once the window
    /// is closed (a copy). The window goes away at once; the process stays
    /// until this is false.
    fn busy(&self) -> bool {
        false
    }
    /// Another launch of the app, with its arguments (single instance).
    fn remote(&mut self, cx: &mut Cx, args: Vec<String>) {
        let _ = (cx, args);
    }
    /// The compositor asks to close the window (its close button): whether
    /// it may close now. An app holding unsaved work says no, asks the
    /// user, and closes with [`Cx::close`] once they answered.
    fn may_close(&mut self, cx: &mut Cx) -> bool {
        let _ = cx;
        true
    }
    /// The window is being closed (its close button, or [`Cx::close`]):
    /// last work starts here, and [`Self::busy`] keeps the process until
    /// it is done.
    fn closing(&mut self, cx: &mut Cx) {
        let _ = cx;
    }
    /// The compositor's settings file ([`look::settings_path`]) changed:
    /// Settings saved a choice. The theme is the toolkit's own business;
    /// an app reads what else it follows.
    fn settings_changed(&mut self, cx: &mut Cx) {
        let _ = cx;
    }
    /// What [`Cx::paste_any`] found on the clipboard. By default text goes
    /// on as [`Event::Paste`] and pictures and files are left alone.
    fn pasted(&mut self, cx: &mut Cx, pasted: Pasted) {
        if let Pasted::Text(text) = pasted {
            self.event(cx, Event::Paste(text));
        }
    }
    /// Whether a drag bringing `kind` may be dropped on the window. No by
    /// default: the drag then never reaches the app.
    fn accepts_drop(&self, kind: PasteKind) -> bool {
        let _ = kind;
        false
    }
    /// An accepted drag moves over the window.
    fn drag_over(&mut self, cx: &mut Cx, over: DragOver) {
        let _ = (cx, over);
    }
    /// What was dropped at `pos`, once read. By default it is taken as a
    /// paste ([`Self::pasted`]).
    fn dropped(&mut self, cx: &mut Cx, pos: (f32, f32), what: Pasted) {
        let _ = pos;
        self.pasted(cx, what);
    }
    /// What became of a drag started with [`Cx::start_drag`].
    fn drag_out(&mut self, cx: &mut Cx, out: DragOut) {
        let _ = (cx, out);
    }
    /// The window's controls for screen readers and agents ([`access`]),
    /// asked for after a frame and only while an assistive client listens;
    /// `drawn` is that frame. None by default: the window is then a node
    /// with its title and nothing in it.
    fn access(&self, drawn: &[Prim]) -> Vec<access::Node> {
        let _ = drawn;
        Vec::new()
    }
    /// An assistive client acts on `node` of the last tree: whether the app
    /// did it itself. If not, a click or a focus is a left click at the
    /// node's centre and a context menu a right one, as a person would.
    fn access_act(&mut self, cx: &mut Cx, node: &access::Node, act: &access::Act) -> bool {
        let _ = (cx, node, act);
        false
    }

    /// Whether the window comes back when the compositor restarts: the
    /// process keeps its state, waits for the new compositor on the same
    /// socket and opens the window again. Yes by default; an app that must
    /// not outlive the desktop it was shown on says no, and then finishes
    /// its work in progress and exits as the desktop goes.
    fn reconnects(&self) -> bool {
        true
    }
}

/// What an app asks of the toolkit while handling something. Tests of an
/// app make one with [`Cx::default`] and read back what it asked.
#[derive(Debug, Default)]
pub struct Cx {
    redraw: bool,
    requests: Vec<Request>,
}

/// Something an app asked for besides a redraw.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    Launch(Vec<OsString>),
    Copy(String),
    CopyFiles { paths: Vec<PathBuf>, cut: bool },
    Paste,
    PasteAny,
    Drag(DragFiles),
    Maximize,
    Close,
}

impl Cx {
    /// The requests so far, in order.
    pub fn requests(&self) -> &[Request] {
        &self.requests
    }

    /// Whether a redraw was asked for.
    pub fn redraws(&self) -> bool {
        self.redraw
    }

    /// Draw the window again.
    pub fn redraw(&mut self) {
        self.redraw = true;
    }

    /// Start a program the way the dock does (its own scope, process group
    /// and an activation token from the input that asked for it).
    pub fn launch(&mut self, argv: Vec<OsString>) {
        self.requests.push(Request::Launch(argv));
    }

    /// Put text on the clipboard.
    pub fn copy(&mut self, text: String) {
        self.requests.push(Request::Copy(text));
    }

    /// Put files (absolute paths) on the clipboard, as file managers do:
    /// other programs paste them as files (`x-special/gnome-copied-files`,
    /// `text/uri-list`) or as text, the paths one a line. `cut`: whoever
    /// pastes them is asked to move them, not copy.
    pub fn copy_files(&mut self, paths: Vec<PathBuf>, cut: bool) {
        self.requests.push(Request::CopyFiles { paths, cut });
    }

    /// Read the clipboard: its text comes back as [`Event::Paste`].
    pub fn paste(&mut self) {
        self.requests.push(Request::Paste);
    }

    /// Read the clipboard, taking the best of what it holds: a picture,
    /// else files, else text. It comes back through [`App::pasted`].
    pub fn paste_any(&mut self) {
        self.requests.push(Request::PasteAny);
    }

    /// Drag files out of the window, from the press of the left button
    /// still held: other apps under the pointer are offered them, and
    /// [`App::drag_out`] tells what became of it. Asked for after the
    /// button went up, nothing happens.
    pub fn start_drag(&mut self, drag: DragFiles) {
        self.requests.push(Request::Drag(drag));
    }

    pub fn maximize(&mut self) {
        self.requests.push(Request::Maximize);
    }

    /// Close the window, as its close button does ([`App::closing`] runs).
    pub fn close(&mut self) {
        self.requests.push(Request::Close);
    }
}

/// Run the app until its window is closed (and [`App::busy`] is over).
/// `make` builds the app once it is certain this process shows the window.
/// Returns the process exit code.
pub fn run(config: Config, args: Vec<String>, make: impl FnOnce(Waker, &[String]) -> Box<dyn App>) -> i32 {
    client::run(config, None, args, make)
}

/// [`run`] the app on a surface of the desktop ([`Layer`]) in place of a
/// window; of `config`, the app id, one instance or not, and the size
/// until the compositor gives one count.
pub fn run_layer(config: Config, layer: Layer, args: Vec<String>, make: impl FnOnce(Waker, &[String]) -> Box<dyn App>) -> i32 {
    client::run(config, Some(layer), args, make)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(fixed: bool) -> Config {
        Config { app_id: "t", single_instance: false, min_size: (300, 200), default_size: (460, 280), maximized: false, fixed, parent: None, strip: None }
    }

    #[test]
    fn a_fixed_window_keeps_its_size() {
        let c = config(true);
        assert_eq!(c.size_limits(), ((460, 280), Some((460, 280))));
        assert_eq!(c.body_size((Some(1500), Some(900))), (460, 280), "the compositor's first guess is ignored");
    }

    #[test]
    fn other_windows_take_the_size_they_are_given() {
        let c = config(false);
        assert_eq!(c.size_limits(), ((300, 200), None));
        assert_eq!(c.body_size((Some(1500), None)), (1500, 280));
        assert_eq!(c.body_size((Some(0), Some(0))), (1, 1));
    }
}
