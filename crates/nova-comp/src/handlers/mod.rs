// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Wayland protocol handlers. Each file implements one protocol family and
//! forwards anything that affects window management to the domain.
//!
//! Besides the core (compositor, shm, xdg-shell, seat, output, data-device,
//! linux-dmabuf with explicit sync (linux-drm-syncobj, `syncobj`), text-input), NovaOS offers the protocols ordinary apps
//! expect from GNOME, KDE or niri: viewporter and fractional-scale (crisp
//! text at 1.5×), primary selection (middle-click paste), xdg-activation,
//! cursor-shape, presentation-time, pointer constraints and relative pointer,
//! idle-inhibit and ext-idle-notify, single-pixel buffers, xdg-foreign,
//! xdg-dialog (the modal hint of a dialog kept over its window),
//! keyboard-shortcuts-inhibit, content-type and the system bell. NovaOS's
//! own apps may take the title strip of its frame (nova-frame-v1, `frame`)
//! and, shown remotely, send their windows as scenes (nova-remote-scene-v1,
//! `remote_scene`, announced by the remote backend only).
//!
//! Other programs can be part of the desktop: panels, docks, launchers and
//! wallpapers (wlr-layer-shell), screen lockers (ext-session-lock), and
//! taskbars and window switchers (ext-foreign-toplevel-list and
//! wlr-foreign-toplevel-management). Screenshots and screen sharing go
//! through wlr-screencopy and ext-image-copy-capture (the drawing is
//! `capture`'s). X11 apps come through Xwayland and its window manager
//! (`xwayland`).
//!
//! Sandboxed apps (Flatpak) connect through wp-security-context-v1; they
//! see none of the globals above that reach past their own windows
//! (`privilege` decides).

mod buffer_ready;
mod compositor;
mod content_type;
mod cursor_shape;
mod data_device;
mod decoration;
mod dmabuf;
mod syncobj;
mod foreign_toplevel;
mod frame;
mod fractional_scale;
mod idle;
mod image_capture;
mod layer_shell;
mod pointer_constraints;
pub mod presentation;
mod primary_selection;
mod privilege;
mod relative_pointer;
pub(crate) mod remote_scene;
mod security_context;
mod session_lock;
mod shortcuts_inhibit;
mod single_pixel_buffer;
mod system_bell;
mod screencopy;
mod viewporter;
mod xdg_activation;
mod xdg_dialog;
mod xdg_foreign;
pub(crate) mod xdg_session;
mod xdg_shell;
mod xwayland;

pub use privilege::Sandbox;
pub use shortcuts_inhibit::{survives_inhibit, PassthroughKeys};

use crate::{state::NovaState, keyboard::text_input::TextInputState};
use smithay::{
    backend::allocator::dmabuf::Dmabuf,
    delegate_output, delegate_seat,
    desktop::PopupManager,
    input::{pointer::CursorImageStatus, Seat, SeatHandler, SeatState},
    reexports::{
        calloop::LoopHandle,
        wayland_server::{backend::GlobalId, protocol::wl_surface::WlSurface, DisplayHandle, Resource},
    },
    utils::{Clock, Monotonic},
    wayland::{
        compositor::CompositorState,
        content_type::ContentTypeState,
        cursor_shape::CursorShapeManagerState,
        dmabuf::DmabufState,
        fractional_scale::FractionalScaleManagerState,
        idle_inhibit::IdleInhibitManagerState,
        idle_notify::IdleNotifierState,
        keyboard_shortcuts_inhibit::KeyboardShortcutsInhibitState,
        output::{OutputHandler, OutputManagerState},
        pointer_constraints::PointerConstraintsState,
        presentation::PresentationState,
        relative_pointer::RelativePointerManagerState,
        security_context::SecurityContextState,
        session_lock::SessionLockManagerState,
        selection::{
            data_device::{set_data_device_focus, DataDeviceState},
            primary_selection::{set_primary_focus, PrimarySelectionState},
            SelectionHandler, SelectionSource, SelectionTarget,
        },
        shell::{
            wlr_layer::WlrLayerShellState,
            xdg::{decoration::XdgDecorationState, dialog::XdgDialogState, XdgShellState},
        },
        shm::ShmState,
        single_pixel_buffer::SinglePixelBufferState,
        viewporter::ViewporterState,
        xdg_activation::XdgActivationState,
        xdg_foreign::XdgForeignState,
        xdg_system_bell::XdgSystemBellState,
        xwayland_shell::XWaylandShellState,
    },
};
use std::{collections::HashSet, time::Instant};

/// Test-imports a client's GPU buffer: true when the renderer took it.
pub type DmabufImport = Box<dyn FnMut(&Dmabuf) -> bool>;

/// State of every Wayland protocol the compositor offers, kept together so
/// that adding one does not touch the rest of [`NovaState`]. Smithay's
/// handler traits hand out references into it; the seat itself is
/// [`NovaState::seat`].
pub struct Protocols {
    compositor: CompositorState,
    xdg_shell: XdgShellState,
    shm: ShmState,
    seat_state: SeatState<NovaState>,
    data_device: DataDeviceState,
    /// text-input-v3: the shell acts as the input method.
    text_input: TextInputState,
    dmabuf: DmabufState,
    /// linux-drm-syncobj (explicit sync): only on a GPU whose kernel driver
    /// waits on syncobjs through an eventfd ([`NovaState::init_syncobj`]).
    syncobj: Option<smithay::wayland::drm_syncobj::DrmSyncobjState>,
    /// Test-imports a client's GPU buffer into the backend's renderer; set
    /// by backends that advertise linux-dmabuf ([`NovaState::init_dmabuf`]).
    dmabuf_import: Option<DmabufImport>,
    popups: PopupManager,
    primary_selection: PrimarySelectionState,
    activation: XdgActivationState,
    /// The clock presentation times are given in (`CLOCK_MONOTONIC`, as DRM's vblank stamps).
    clock: Clock<Monotonic>,
    idle_notifier: IdleNotifierState<NovaState>,
    /// Surfaces holding an idle inhibitor; only visible ones count.
    idle_inhibitors: HashSet<WlSurface>,
    /// The last input idle-notify was told about.
    idle_reported: Instant,
    xdg_foreign: XdgForeignState,
    shortcuts_inhibit: KeyboardShortcutsInhibitState,
    /// Keys that went straight to a client inhibiting shortcuts.
    passthrough: PassthroughKeys,
    /// Pairs Xwayland's surfaces with X11 windows; only Xwayland sees it.
    xwayland_shell: XWaylandShellState,
    layer_shell: WlrLayerShellState,
    session_lock: SessionLockManagerState,
    /// The window lists of taskbars (ext and wlr foreign toplevels).
    toplevels: foreign_toplevel::Toplevels,

    // Globals whose handlers need no state of their own: each value only
    // holds its global's id, the handle that would withdraw it. They are
    // kept for as long as the compositor runs and never read.
    _xdg_decoration: XdgDecorationState,
    _xdg_dialog: XdgDialogState,
    _output_manager: OutputManagerState,
    _viewporter: ViewporterState,
    _fractional_scale: FractionalScaleManagerState,
    _cursor_shape: CursorShapeManagerState,
    _presentation: PresentationState,
    _pointer_constraints: PointerConstraintsState,
    _relative_pointer: RelativePointerManagerState,
    _idle_inhibit: IdleInhibitManagerState,
    _single_pixel_buffer: SinglePixelBufferState,
    _content_type: ContentTypeState,
    _system_bell: XdgSystemBellState,
    _screencopy: GlobalId,
    /// nova-frame-v1's managers, told the look's level.
    frames: frame::Frames,
    _xdg_session: [GlobalId; 2],
    _image_capture: [GlobalId; 3],
    _security_context: SecurityContextState,
}

impl Protocols {
    /// The text fields of clients (text-input-v3), which the shell types into.
    pub fn text_input(&self) -> &TextInputState {
        &self.text_input
    }

    pub fn text_input_mut(&mut self) -> &mut TextInputState {
        &mut self.text_input
    }

    /// Now on the clock presentation times are given in.
    pub fn now(&self) -> std::time::Duration {
        self.clock.now().into()
    }

    /// nova-frame-v1's managers ([`frame::Frames`]).
    pub fn frames_mut(&mut self) -> &mut frame::Frames {
        &mut self.frames
    }

    /// The owning toplevel or panel, including a popup and its subsurfaces.
    pub(crate) fn surface_root(&self, surface: &WlSurface) -> WlSurface {
        let root = root_surface(surface);
        self.popups.find_popup(&root)
            .and_then(|p| smithay::desktop::find_popup_root_surface(&p).ok())
            .map_or(root, |parent| root_surface(&parent))
    }

    /// Drops the popups whose surfaces are gone.
    pub fn cleanup_popups(&mut self) {
        self.popups.cleanup();
    }

    /// Keys that went straight to a client inhibiting shortcuts are
    /// forgotten (the lock takes the keyboard).
    pub fn forget_passthrough(&mut self) {
        self.passthrough = Default::default();
    }

    /// Another seat, beside the main one (X11's keyboard focus).
    pub fn new_seat(&mut self, name: &str) -> Seat<NovaState> {
        self.seat_state.new_seat(name)
    }

    /// Announce the globals, after the seat's (made with `seat_state`).
    /// Clients see them in this order.
    pub fn new(dh: &DisplayHandle, loop_handle: LoopHandle<'static, NovaState>, seat_state: SeatState<NovaState>) -> Self {
        let clock = Clock::<Monotonic>::new();
        Self {
            compositor: CompositorState::new::<NovaState>(dh),
            xdg_shell: XdgShellState::new::<NovaState>(dh),
            _xdg_decoration: XdgDecorationState::new::<NovaState>(dh),
            _xdg_dialog: XdgDialogState::new::<NovaState>(dh),
            shm: ShmState::new::<NovaState>(dh, vec![]),
            _output_manager: OutputManagerState::new_with_xdg_output::<NovaState>(dh),
            data_device: DataDeviceState::new::<NovaState>(dh),
            text_input: TextInputState::new(dh),
            dmabuf: DmabufState::new(),
            syncobj: None,
            dmabuf_import: None,
            _viewporter: ViewporterState::new::<NovaState>(dh),
            _fractional_scale: FractionalScaleManagerState::new::<NovaState>(dh),
            primary_selection: PrimarySelectionState::new::<NovaState>(dh),
            activation: XdgActivationState::new::<NovaState>(dh),
            _cursor_shape: CursorShapeManagerState::new::<NovaState>(dh),
            _presentation: PresentationState::new::<NovaState>(dh, clock.id() as u32),
            clock,
            _pointer_constraints: PointerConstraintsState::new::<NovaState>(dh),
            _relative_pointer: RelativePointerManagerState::new::<NovaState>(dh),
            _idle_inhibit: IdleInhibitManagerState::new::<NovaState>(dh),
            idle_notifier: IdleNotifierState::new(dh, loop_handle),
            idle_inhibitors: HashSet::new(),
            idle_reported: Instant::now(),
            _single_pixel_buffer: SinglePixelBufferState::new::<NovaState>(dh),
            xdg_foreign: XdgForeignState::new::<NovaState>(dh),
            shortcuts_inhibit: KeyboardShortcutsInhibitState::new::<NovaState>(dh),
            passthrough: PassthroughKeys::default(),
            _content_type: ContentTypeState::new::<NovaState>(dh),
            _system_bell: XdgSystemBellState::new::<NovaState>(dh),
            xwayland_shell: XWaylandShellState::new::<NovaState>(dh),
            layer_shell: WlrLayerShellState::new_with_filter::<NovaState, _>(dh, privilege::privileged),
            session_lock: SessionLockManagerState::new::<NovaState, _>(dh, privilege::privileged),
            toplevels: foreign_toplevel::Toplevels::new(dh),
            _screencopy: screencopy::global(dh),
            frames: frame::global(dh),
            _xdg_session: xdg_session::globals(dh),
            _image_capture: image_capture::globals(dh),
            _security_context: security_context::global(dh),
            popups: PopupManager::default(),
            seat_state,
        }
    }
}

impl SeatHandler for NovaState {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Self> {
        &mut self.protocols.seat_state
    }

    fn cursor_image(&mut self, _seat: &Seat<Self>, image: CursorImageStatus) {
        tracing::debug!(target: "nova::cursor", image = ?image, "a client set its cursor");
        self.input.set_cursor_status(image);
        if self.input.show_cursor() {
            self.frame.move_cursor();
        }
    }

    fn focus_changed(&mut self, seat: &Seat<Self>, focused: Option<&WlSurface>) {
        self.invalidate_voice_focus(focused);
        self.protocols.text_input.focus_changed(focused);
        let client = focused.and_then(|s| self.dh.get_client(s.id()).ok());
        set_data_device_focus(&self.dh, seat, client.clone());
        set_primary_focus(&self.dh, seat, client);
        if focused.and_then(|s| self.wm.window_id(s)).is_some_and(|id| self.wm.app_id(id) == "nova-settings") {
            crate::settings_page::accounts::settings_focused(self);
        }
    }
}
delegate_seat!(NovaState);

/// What NovaOS itself puts on the clipboard.
#[derive(Debug)]
pub enum Clip {
    /// Dictated text; empty for the marker of a selection NovaOS offers on
    /// behalf of an X11 app (`Xwayland::proxy`).
    Text(String),
    /// A screenshot: the same bytes whatever image type is asked for.
    Png(Vec<u8>),
    /// A screenshot and words about it: the picture, the text, HTML with
    /// both, and the picture's file (`file://` URI) when it stays on disk,
    /// by the type asked for.
    Rich { png: Vec<u8>, text: String, html: String, uri: Option<String> },
}

impl Clip {
    /// The types this offers, best first.
    pub fn mime_types(&self) -> Vec<String> {
        let text = ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"];
        let list: Vec<&str> = match self {
            Clip::Text(_) => text.to_vec(),
            Clip::Png(_) => vec!["image/png"],
            Clip::Rich { uri, .. } => [&["image/png", "text/html"][..], &text, if uri.is_some() { &["text/uri-list"][..] } else { &[] }].concat(),
        };
        list.into_iter().map(String::from).collect()
    }

    /// The bytes for `mime`.
    pub fn bytes(&self, mime: &str) -> &[u8] {
        match self {
            Clip::Text(text) => text.as_bytes(),
            Clip::Png(png) => png,
            Clip::Rich { png, .. } if mime.starts_with("image/") => png,
            Clip::Rich { html, .. } if mime == "text/html" => html.as_bytes(),
            Clip::Rich { uri: Some(uri), .. } if mime == "text/uri-list" => uri.as_bytes(),
            Clip::Rich { text, .. } => text.as_bytes(),
        }
    }
}

/// What NovaOS put on the clipboard, in the type a paste asked for.
struct Offered {
    clip: std::sync::Arc<Clip>,
    mime: String,
}

impl AsRef<[u8]> for Offered {
    fn as_ref(&self) -> &[u8] {
        self.clip.bytes(&self.mime)
    }
}

impl Default for Clip {
    fn default() -> Self {
        Clip::Text(String::new())
    }
}

impl SelectionHandler for NovaState {
    /// What NovaOS put on the clipboard, or the marker of a selection it
    /// offers on behalf of an X11 app (`Xwayland::proxy`).
    type SelectionUserData = std::sync::Arc<Clip>;

    /// A Wayland app copied: X11 apps can paste it.
    fn new_selection(&mut self, ty: SelectionTarget, source: Option<SelectionSource>, _seat: Seat<Self>) {
        self.x11_offer_selection(ty, source.map(|s| s.mime_types()));
    }

    fn send_selection(&mut self, ty: SelectionTarget, mime: String,
        fd: std::os::fd::OwnedFd, _seat: Seat<Self>, clip: &Self::SelectionUserData) {
        if self.xwayland.is_proxy(clip) {
            self.x11_send_selection(ty, mime, fd);
            return;
        }
        let clip = Offered { clip: clip.clone(), mime };
        nova_outbox::send(fd, "clipboard", move || Ok(Box::new(clip) as nova_outbox::Bytes));
    }
}

impl OutputHandler for NovaState {}
delegate_output!(NovaState);

smithay::reexports::wayland_server::delegate_global_dispatch!(NovaState:
    [nova_frame_protocol::scene::server::nova_remote_scene_manager_v1::NovaRemoteSceneManagerV1: ()] => remote_scene::RemoteScenes);
smithay::reexports::wayland_server::delegate_dispatch!(NovaState:
    [nova_frame_protocol::scene::server::nova_remote_scene_manager_v1::NovaRemoteSceneManagerV1: ()] => remote_scene::RemoteScenes);
smithay::reexports::wayland_server::delegate_dispatch!(NovaState:
    [nova_frame_protocol::scene::server::nova_remote_scene_v1::NovaRemoteSceneV1: WlSurface] => remote_scene::RemoteScenes);

/// The surface a subsurface belongs to (popups are separate roots).
pub fn root_surface(surface: &WlSurface) -> WlSurface {
    let mut root = surface.clone();
    while let Some(parent) = smithay::wayland::compositor::get_parent(&root) {
        root = parent;
    }
    root
}
