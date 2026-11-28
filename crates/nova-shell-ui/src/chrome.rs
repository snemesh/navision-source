// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the shell is told ([`ShellInput`]), what it lays out ([`Scene`]) and
//! [`build`], which lays the parts out in stacking order: windows, top bar,
//! dock, panels, the Vox orb. Each part is a module of its own.

use nova_anim::RectF;
use nova_core::WindowId;
use nova_paint::{BackdropStyle, Bitmap, Icon, PlateStyle, SlideAt, TextStyle, OrbPhase, OrbView};
use nova_theme::{AppColors, Color, Mode, Palette, ShellMetrics, Theme};

pub mod access;
mod action;
mod agents_pop;
mod app_menu;
mod appear;
mod away;
mod buttons;
mod alone;
mod command_bar;
mod control;
mod ctx;
mod dock;
mod dev_badge;
mod rec_badge;
mod field;
mod glass;
mod hover;
mod keycap;
pub mod launcher;
mod layout_picker;
mod lock_screen;
mod music;
mod orb;
mod own_apps;
mod network;
mod password;
mod hud;
mod pop;
mod pop_input;
mod popup;
mod power;
mod scrolled;
pub mod settings;
pub mod shot;
mod spark;
mod stuck_keys;
mod launch_card;
mod notice;
mod tab_drop;
mod tabs;
#[cfg(test)]
mod testkit;
mod toast;
mod bar_lit;
pub use bar_lit::BarLit;
mod top_bar;
mod pins;
mod tray;
mod tray_menu;
mod views;
mod window;
mod window_menu;

use nova_apps::{app_name, base_app_id, is_terminal, DockEntry};
use away::lerp;
pub use away::Away;
pub use field::{FieldLaid, FieldTop};
pub use spark::Spark;
pub use tab_drop::TabDrop;
pub use tabs::{tab_bar, tab_bar_showing, TabBar, TabInfo};
use command_bar::command_bar;
pub use alone::{build_command_bar, build_control};
pub use command_bar::{bar_rect as command_bar_rect, cmd, row_rect as command_row_rect, AnswerPhase, AskFocus, AskOption, AskView, AnswerStep, AnswerView, CommandBarView, CommandFace, CommandLive, CommandMotion, CommandPose, CommandRow, NovaAction, PLACEHOLDER as COMMAND_PLACEHOLDER};
use control::{control_centre, device_icon};
pub use control::{panel_rect as control_rect, sheet_items, sheet_rect, targets as control_targets, ControlLive, ControlMotion, Arrow, ControlRing, ControlSheet, ControlTile, FocusMode, SheetView, ControlView, Layout as ControlLayout, GameView, RoundButton, SystemChange, supply, Supply};
use own_apps::own_face;
use ctx::{Ctx, Drop};
use dock::{dock, dock_apps, picture};
pub use dock::{dock_action, magnify_peak, Lens, MAGNIFY_SIZE};
use glass::{SWITCH_H, SWITCH_W, TILE_RIM};
use nova_paint::button::Size;
use nova_paint::Tint;
pub use hover::{highlights, lit_by_action, pressable, Pressed};
use keycap::{kbd, kbd_in, kbd_width};
#[cfg(test)]
use launcher::apps_panel;
use launcher::letter_fill;
pub use launcher::{build_launcher, launcher_rect, AppsAction, LauncherApp, LauncherView, Wave as AppsWave};
pub use scrolled::{shift as shift_prim, ScrollAsk, ScrollPart, Scrolled, Scrolls};
use popup::Popup;
use orb::voice_orb;
use password::password_dialog;
use pop::pop;
pub use appear::{build_leaving, build_menu, Appear, Leaving, MenuDrawn, MenuKind};
pub use agents_pop::{AgentsAction, AgentsPop, AgentsService};
pub use music::{clock as music_clock, MusicAction, MusicView};
pub use pop::{pop_items, pop_rect, PopItem, PopKind, PopView};
pub use password::{build_password, PasswordFor, PasswordView};
pub use lock_screen::{build_lock, LockAction, LockButton, LockLook, LockUser, LockView};
use power::power_menu;
use settings::settings_body;
use toast::toast;
use launch_card::launch_card;
pub use launch_card::{LaunchAction, LaunchState, LaunchView, W as LAUNCH_W};
use notice::notice;
pub use notice::{NoticeAction, NoticeHead, NoticeView, W as NOTICE_W};
pub use field::{FieldId, FieldView};
use hud::hud;
pub use hud::{hud_top, HudView};
pub use settings::{section as settings_section, section_of, speech, DictAction, DictView, FullAccess, RoleView, SectionId, SectionModel, SettingsAction, SettingsView, SpeechAction, SpeechView, TermChoice, TerminalView, BAR_MODES, DOCK_MODES, SECTIONS, TERM_CURSORS, TERM_SIZES, TERM_SPACINGS, VOICE_HOLD_STEPS, VOICE_PAUSE_STEPS, WIFI_LISTS};
use top_bar::top_bar;
use window_menu::window_menu;
pub use window_menu::{WindowMenuItem, WindowMenuView};
use tray_menu::tray_menu;
pub use pins::{PinDrop, PinView};
pub use tray::{TrayIcon, TRAY_ICON};
pub use tray_menu::TrayMenuView;
use window::{window, window_drops};
pub use window::{controls_width, shadow_reach, windows_alone};
pub use action::{Action, Edge, PowerAction, SettingKey, SliderKey};
pub use settings::RolePick;
pub use views::{AgentsView, AppLook, PowerView};

/// Height of the server-side title bar.
pub const TITLEBAR_H: f32 = 44.0;
/// Frame opacity while the renderer has no backdrop blur.
pub(crate) const FRAME_ALPHA_NO_BLUR: f32 = 1.0;

/// Something to draw, back to front, and where other programs' layer
/// surfaces go: plain data shared with the renderer (`nova-paint`), which
/// NovaOS apps draw their windows with too.
pub use nova_paint::{LayerSlot, Prim};


/// A place that takes a click: what clicking inside `rect` does.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    /// Where it is, in logical output pixels.
    pub rect: RectF,
    /// What a click there does.
    pub action: Action,
}

/// One frame of the shell as data: what to draw and where it takes clicks,
/// for the compositor, a Remote Navision client and tests alike.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Scene {
    /// What to draw, bottom first.
    pub prims: Vec<Prim>,
    /// Topmost first, [`Action::Layers`] marks included.
    pub hits: Vec<Hit>,
    /// Which segment of each segmented control with one choice is chosen,
    /// by the control's id: what its plate slides to ([`ShellInput::slides`]).
    pub slides: Vec<(String, usize)>,
    /// What places with no words drawn in them are called (a dock icon's
    /// tooltip), for screen readers and agents ([`access`]).
    pub names: Vec<(RectF, String)>,
    /// Whether each switch is on, by its place, for screen readers and
    /// agents ([`access::checked`]).
    pub checks: Vec<(RectF, bool)>,
    /// The parts of an app's window that scroll, as the layout left them
    /// ([`build_settings`], [`build_launcher`]); none for the shell's own.
    pub scrolled: Vec<Scrolled>,
    /// Where the pointer magnifies the dock: the dock and its grown icons,
    /// down to the bottom of the zone; none without a dock taking clicks.
    pub dock: Option<RectF>,
    /// Where the menus open in it were drawn ([`appear`]).
    pub menus: Vec<MenuDrawn>,
    /// Where the dock and each window are in `prims`.
    pub parts: Parts,
    /// The text fields as laid out: an app's drag, ↑ ↓ and wheel over a
    /// field read where its lines are ([`FieldLaid`]).
    pub fields: Vec<FieldLaid>,
}

/// Where parts of a scene are in its `prims`: a Remote Navision client
/// draws the dock itself ([`build_dock`]) and moves a dragged window's
/// frame with its own pointer, without waiting for the server
/// (`docs/REMOTE.md`); the Settings app turns its pages ([`Parts::page`]).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Parts {
    /// The dock, while it is drawn.
    pub dock: Option<std::ops::Range<usize>>,
    /// Each window drawn, bottom first: its frame, shadow and content.
    pub windows: Vec<(WindowId, std::ops::Range<usize>)>,
    /// The focused, live window's frame in the same output coordinates as its hit regions.
    pub focused_frame: Option<(WindowId, RectF)>,
    /// The control centre and the command bar, or where they would go
    /// (an empty range) while they are not drawn ([`build_control`],
    /// [`build_command_bar`]).
    pub control: std::ops::Range<usize>,
    /// The command bar, as [`Parts::control`] has the control centre.
    pub command: std::ops::Range<usize>,
    /// Where the menus that closed go as they fade ([`build_leaving`]),
    /// under the open ones; none in a scene without menus.
    pub leaving: Option<usize>,
    /// The toast over the dock, while it shows.
    pub toast: Option<std::ops::Range<usize>>,
    /// The top bar, while it is drawn.
    pub bar: Option<std::ops::Range<usize>>,
    /// What lit it ([`BarLit::of`]).
    pub bar_lit: BarLit,
    /// The indicator of a key that changed the system, while it shows.
    pub hud: Option<std::ops::Range<usize>>,
    /// The Помощник's banner, while it shows.
    pub notice: Option<std::ops::Range<usize>>,
    /// The Wi‑Fi password window, while it is up ([`build_password`]).
    pub password: Option<std::ops::Range<usize>>,
    /// The dictation orb and its caption, while it shows ([`build_orb`]).
    pub orb: Option<std::ops::Range<usize>>,
    /// The Settings section's title and page ([`build_settings`]): the app
    /// fades the page it leaves out and the next one in.
    pub page: Option<std::ops::Range<usize>>,
}

impl Scene {
    /// The part `part` as laid out, if this scene has it.
    pub fn scroll(&self, part: ScrollPart) -> Option<&Scrolled> {
        self.scrolled.iter().find(|s| s.part == part)
    }

    /// The shell action under a point, ignoring other programs' layers.
    pub fn hit_test(&self, x: f32, y: f32) -> Option<&Action> {
        self.top_hit(x, y).map(|h| &h.action)
    }

    /// The shell hit under a point, as [`Self::hit_test`], with its place.
    pub fn top_hit(&self, x: f32, y: f32) -> Option<&Hit> {
        self.hits
            .iter()
            .filter(|h| h.rect.contains((x, y)))
            .find(|h| !matches!(h.action, Action::Layers(_)))
            .filter(|h| !matches!(h.action, Action::Client(_)))
    }

    /// Every hit under a point, topmost first: the compositor walks them
    /// to find what the pointer is over, layer surfaces included.
    pub fn hits_at(&self, x: f32, y: f32) -> impl Iterator<Item = &Action> {
        self.hits_under(x, y).map(|h| &h.action)
    }

    /// The same, with each hit's place.
    pub fn hits_under(&self, x: f32, y: f32) -> impl Iterator<Item = &Hit> {
        self.hits.iter().filter(move |h| h.rect.contains((x, y)))
    }
}

/// A window as the shell draws its frame, shadow and title bar.
#[derive(Debug, Clone, PartialEq)]
pub struct WinInfo {
    /// The compositor's id of the window.
    pub id: WindowId,
    /// Where it is, title bar included, in logical output pixels.
    pub frame: RectF,
    /// What its title bar says.
    pub title: String,
    /// Its Wayland app id (X11: its class): which app it is.
    pub app_id: String,
    /// It has the keyboard: its frame is lit.
    pub focused: bool,
    /// It fills the free area: its frame has no band to resize it by.
    pub maximized: bool,
    /// Covers the whole output; while focused, the bars too.
    pub fullscreen: bool,
    /// NovaOS draws the frame: title bar, plate, controls and resize band.
    /// Off for windows that decorate themselves and for fullscreen ones:
    /// their content fills the frame.
    pub decorated: bool,
    /// The client took the title strip of NovaOS's frame (nova-frame-v1):
    /// its content runs under the strip, this many logical px high, and
    /// draws the window's name and toolbar there; NovaOS keeps the plate,
    /// the controls and the resize band.
    pub strip: Option<f32>,
    /// What is under the window shows through its body (an app that draws
    /// its window as glass): NovaOS frosts all of its frame, as «Размытие»
    /// says, not only the title bar.
    pub clear: bool,
    /// A NovaOS shadow under the window. Clients that draw their own
    /// shadow get none.
    pub shadow: bool,
    /// Where a window without NovaOS's frame takes the pointer: its frame
    /// and the margin of its own shadow it is resized from. NovaOS's
    /// chrome under it gets no clicks there.
    pub input: RectF,
    /// A dialog over another window: its content is rounded like NovaOS's
    /// frames and its shadow is the shell's.
    pub dialog: bool,
    /// How opaque it is drawn, 0 to 1: a window or a dialog fading in.
    pub alpha: f32,
    /// The scrim of a modal dialog over it, 0 to 1. Over NovaOS's frame the
    /// shell draws it; a client's own frame is darkened where it is drawn.
    pub shade: f32,
    /// How large it is drawn about the middle of its place, 1 at rest:
    /// `frame` is already that size, what the app shows is scaled with it.
    pub scale: f32,
    /// How lit it is as the focused window, 0 to 1: the frame's density,
    /// depth and accent outline follow focus in 150 ms.
    pub lit: f32,
    /// Only a picture of a window that closed, fading out where it was:
    /// the compositor draws it in the content's slot; no frame, no hits.
    pub picture: bool,
    /// A light runs round its outline: an agent works in it (the
    /// Помощник while one of its agents is busy). See [`Spark`].
    pub spark: Option<Spark>,
    /// Its tabs in order, the window itself among them, when it has more
    /// than one ([`nova_core::Desktop::tabs`]): its title bar shows them
    /// instead of its title. Empty for a window without tabs.
    pub tabs: Vec<TabInfo>,
    /// A new tab coming into its tab bar ([`TabDrop`]).
    pub tab_drop: Option<TabDrop>,
}

/// Everything one frame of the shell is laid out from: a snapshot the
/// compositor (or a Remote Navision client) fills, so that [`build`] and the
/// `build_*` of each part are pure. Each part reads only its own fields; the
/// parts that come and go have a view of their own (`Option<…View>`).
pub struct ShellInput<'a> {
    /// The output's size in logical pixels.
    pub output: (f32, f32),
    /// The part of the output other programs' panels leave free (their
    /// wlr-layer-shell exclusive zones): NovaOS's top bar, dock and Vox orb
    /// are laid out inside it. Panels centered on the screen stay there.
    pub zone: RectF,
    /// The design tokens: palette, radii, fonts, shell metrics.
    pub theme: &'a Theme,
    /// Light or dark, as the theme follows the clock or the user chose.
    pub mode: Mode,
    /// How many desktops there are: the top bar's dots, the desktops of the window menu.
    pub workspaces: usize,
    /// The desktop on screen, from 0.
    pub active_workspace: usize,
    /// The desktops a window has of its own («Мониторинг») and its app id:
    /// the top bar names them by the app instead of a number.
    pub own_desks: &'a [(usize, &'a str)],
    /// Игровой режим: the control centre's button, the top bar's gamepad.
    pub game: GameView,
    /// Bottom to top.
    pub windows: &'a [WinInfo],
    /// Draw the dock: one output has it (the primary one), every output
    /// has a top bar of its own.
    pub dock: bool,
    /// The dock on its way down out of sight or back (Settings → Док и
    /// панель): `way` 1 is its own height and 32 px below its place.
    pub dock_away: Away,
    /// The dock's icons growing under the pointer (Settings → Стол и Док →
    /// «Увеличение»), or [`Lens::OFF`].
    pub dock_lens: Lens,
    /// The top bar drawing in to its clock and power button (the minimal
    /// bar), or back out.
    pub bar_away: Away,
    /// Dock apps started on the desktop shown that have no window yet: their
    /// dock entry and seconds since the click. Their icons bounce and get
    /// the running dot right away.
    pub starting: &'a [(DockEntry, f32)],
    /// The windows on the other desktops (other workspaces and outputs)
    /// and their app ids: their dock icons get a pale dot, those of
    /// `windows` a bright one.
    pub elsewhere: &'a [(WindowId, &'a str)],
    /// The minimized windows of the desktop shown, with their app ids: their
    /// apps' dots are bright, as for windows on screen.
    pub minimized: &'a [(WindowId, &'a str)],
    /// Names and icons from the .desktop files of running apps the dock
    /// has no place for ([`nova_apps::dock_claims`] says which).
    pub looks: &'a [AppLook],
    /// A short message over the dock, and how far it has slid in (0 to 1).
    pub toast: Option<(&'a str, f32)>,
    /// The card of a program that starts with no window yet ([`fn@launch_card`]),
    /// over the dock.
    pub launch: Option<LaunchView<'a>>,
    /// A banner of the Помощник at the top right ([`fn@notice`]), on the
    /// output where the user works.
    pub notice: Option<NoticeView<'a>>,
    /// The indicator of a volume, brightness or media key, on the output
    /// where the user works.
    pub hud: Option<HudView<'a>>,
    /// The modifiers sticky keys hold, on the output where the user works:
    /// each one's symbol and whether it is locked ([`stuck_keys`]).
    pub stuck_keys: &'a [(&'a str, bool)],
    /// The top bar's time, as the compositor formats it (`top_bar::clock::now`).
    pub clock: &'a str,
    /// The top bar's date beside the time.
    pub date: &'a str,
    /// The keyboard layout's short name in the top bar.
    pub layout: &'a str,
    /// The top bar's agent indicator ([`AgentsView`]).
    pub agents: AgentsView,
    /// The renderer draws again what is under the shell's glass
    /// ([`Prim::Backdrop`]) and blurs it: window frames, menus and panels
    /// are frosted glass over it, the bars, the dock and the screenshot
    /// panel Liquid Glass bent at its edge. Without blur glass stays
    /// nearly opaque, tinted by the wallpaper, so text of lower windows
    /// never shows through.
    pub blur: bool,
    /// The Settings app's page ([`build_settings`]); [`build`] draws it only in tests.
    pub settings: Option<&'a SettingsView<'a>>,
    /// The Settings app's search, history and the setting it lit; none in
    /// the panel ([`settings::SettingsNav`]).
    pub settings_nav: Option<&'a settings::SettingsNav<'a>>,
    /// The first line each text field shows, by the field's id, as the app
    /// that keeps it asks ([`FieldTop`]); a field not named shows its caret.
    pub field_tops: &'a [(String, FieldTop)],
    /// "Reduce transparency": glass surfaces become nearly opaque.
    pub solid: bool,
    /// The dictation orb: where it is and what it is doing ([`OrbView`]).
    pub voice_orb: OrbView,
    /// What the orb says under it in the phases with no words of their own
    /// (an error, a hint); empty for none.
    pub voice_caption: &'a str,
    /// The keyboard is a Mac's: shortcuts are named «⌘K», else «Ctrl+K»
    /// (`nova_words::keys`).
    pub mac_keys: bool,
    /// The "Программы" window, when open.
    pub apps: Option<LauncherView<'a>>,
    /// The power menu of the top bar, when open.
    pub power: Option<PowerView<'a>>,
    /// The window menu under the app's name in the top bar, when open.
    pub window_menu: Option<WindowMenuView<'a>>,
    /// A popover under the top bar's left pill, when open.
    pub pop: Option<PopView<'a>>,
    /// Programs in the tray the bar shows, in the order they came.
    pub tray: &'a [TrayIcon],
    /// Pinned windows, in the bar's order ([`pins`]).
    pub pins: &'a [PinView],
    /// A window dragged up into the bar: the pins' pill offers a slot.
    pub pin_drop: PinDrop,
    /// The music playing: its capsule after the left pill. `None` when
    /// nothing plays or Settings → Стол и Док turned it off.
    pub music: Option<MusicView<'a>>,
    /// A tray icon's menu, when open on this output.
    pub tray_menu: Option<TrayMenuView<'a>>,
    /// How the open menus are drawn on their way in; one not here is at rest.
    pub menus: &'a [(MenuKind, Appear)],
    /// Menus that closed, fading out on this output.
    pub leaving: &'a [Leaving],
    /// The control centre, when open.
    pub control: Option<ControlView<'a>>,
    /// A Wi‑Fi network waits for its password.
    pub password: Option<PasswordView<'a>>,
    /// The command bar, when open.
    pub command_bar: Option<CommandBarView<'a>>,
    /// The hit the pointer rests on, when it is one that [`highlights`].
    pub hover: Option<&'a Hit>,
    /// Where the pointer is on this output: the light of a glass button
    /// under it comes from there.
    pub pointer: (f32, f32),
    /// Glass buttons held down or springing back ([`pressable`]).
    pub pressed: &'a [Pressed],
    /// Where segment plates are ([`nova_paint::Slides`]), by their
    /// controls' ids: on their way to a new choice, or over the last one;
    /// a control not here has its plate over its choice.
    pub slides: &'a [(String, SlideAt)],
    /// A build from the working folder, not the installed release: the
    /// top bar wears a «dev» badge ([`dev_badge`]). The compositor reads it
    /// once from its environment at start.
    pub dev_build: bool,
    /// A screen recording the user started runs this many seconds: the
    /// top bar shows it with a stop button ([`rec_badge`]).
    pub recording: Option<u64>,
    /// Фокус is on («Не беспокоить» or another mode): its glyph stands
    /// before the clock in the top bar, as the control centre's tile wears it.
    pub focus: Option<FocusMode>,
    /// What lights the top bar, said outright by one that draws the bar
    /// without the menus over it ([`BarLit`]); `None`: what is open here.
    pub bar_lit: Option<BarLit>,
}

impl<'a> ShellInput<'a> {
    /// An output with nothing of the shell on it: what overlays drawn over
    /// the frame (the screenshot picker) lay themselves out with.
    pub fn bare(output: (f32, f32), zone: RectF, theme: &'a Theme, mode: Mode, solid: bool) -> Self {
        ShellInput {
            output,
            zone,
            theme,
            mode,
            workspaces: 0,
            active_workspace: 0,
            own_desks: &[],
            game: GameView::default(),
            windows: &[],
            dock: false,
            dock_away: Away::HOME,
            dock_lens: Lens::OFF,
            bar_away: Away::HOME,
            starting: &[],
            elsewhere: &[],
            minimized: &[],
            looks: &[],
            toast: None,
            launch: None,
            notice: None,
            hud: None,
            stuck_keys: &[],
            clock: "",
            date: "",
            layout: "",
            agents: AgentsView::default(),
            blur: false,
            settings: None,
            settings_nav: None,
            field_tops: &[],
            solid,
            voice_orb: OrbView::default(),
            voice_caption: "",
            mac_keys: false,
            apps: None,
            power: None,
            window_menu: None,
            pop: None,
            tray: &[],
            pins: &[],
            pin_drop: PinDrop::None,
            music: None,
            tray_menu: None,
            menus: &[],
            leaving: &[],
            control: None,
            password: None,
            command_bar: None,
            hover: None,
            pointer: (0.0, 0.0),
            pressed: &[],
            slides: &[],
            dev_build: false,
            focus: None,
            recording: None,
            bar_lit: None,
        }
    }
}

/// Text width measurement: the text rasterizer implements it in
/// `nova-render`, which this crate does not depend on.
pub use nova_paint::Measure;

/// The Settings window's body for the Settings app: [`ShellInput::settings`]
/// laid out in a window of `size` from its top left — the sidebar, the
/// section's header (its text up to `head_end`, where the frame's controls
/// begin) and its page. The window's glass, shadow and controls are the
/// compositor's frame.
pub fn build_settings(input: &ShellInput<'_>, size: (f32, f32), head_end: f32, scrolls: Scrolls, m: &mut dyn Measure) -> Scene {
    let mut c = Ctx::new(input);
    let (scrolled, page) = match input.settings {
        Some(view) => {
            let (scrolled, page) = settings_body(&mut c, view, RectF::new(0.0, 0.0, size.0, size.1), head_end, scrolls, m);
            (scrolled, Some(page))
        }
        None => (Vec::new(), None),
    };
    let parts = Parts { page, ..Parts::default() };
    Scene { scrolled, ..c.finish(parts) }
}

/// Lay out the whole shell for one frame.
pub fn build(input: &ShellInput<'_>, m: &mut dyn Measure) -> Scene {
    let mut c = Ctx::new(input);
    let mut dock_zone = None;
    let mut parts = Parts::default();
    c.layers(LayerSlot::Below);
    match fullscreen(input) {
        // A focused fullscreen window hides the bars, the top layer and
        // everything under it.
        Some(i) => {
            c.layers(LayerSlot::Top);
            windows(&mut c, &input.windows[i..], &mut parts, m);
        }
        None => {
            windows(&mut c, input.windows, &mut parts, m);
            let from = c.prims.len();
            top_bar(&mut c, m);
            parts.bar = Some(from..c.prims.len());
            parts.bar_lit = BarLit::of(input);
            if input.dock && !input.dock_away.gone() {
                let from = c.prims.len();
                dock_zone = dock(&mut c, m);
                parts.dock = Some(from..c.prims.len());
            }
            c.layers(LayerSlot::Top);
        }
    }
    // Tests draw a Settings page in a window on the screen: the app's body
    // in the panel's old place.
    #[cfg(test)]
    if let Some(view) = input.settings {
        settings::test_window(&mut c, view, m);
    }
    // Tests draw «Программы» in a window on the screen: the app's body in
    // the panel's old place.
    #[cfg(test)]
    if let Some(apps) = input.apps {
        apps_panel(&mut c, &apps, m);
    }
    let mut menus = Vec::new();
    parts.leaving = Some(c.prims.len());
    c.leaving();
    if let Some(view) = &input.power {
        c.menu(MenuKind::Power, &mut menus, |c| power_menu(c, view, m));
    }
    if let Some(view) = &input.window_menu {
        c.menu(MenuKind::Window, &mut menus, |c| window_menu(c, view, m));
    }
    if let Some(view) = &input.pop {
        c.menu(MenuKind::Pop, &mut menus, |c| pop(c, view, m));
    }
    let from = c.prims.len();
    if let Some(view) = &input.control {
        control_centre(&mut c, view, m);
    }
    parts.control = from..c.prims.len();
    let from = c.prims.len();
    if let Some(view) = &input.command_bar {
        command_bar(&mut c, view, m);
    }
    parts.command = from..c.prims.len();
    if let Some(view) = &input.tray_menu {
        c.menu(MenuKind::Tray, &mut menus, |c| tray_menu(c, view, m));
    }
    if let Some(view) = &input.password {
        let from = c.prims.len();
        password_dialog(&mut c, view, m);
        parts.password = Some(from..c.prims.len());
    }
    if let Some(view) = &input.launch {
        launch_card(&mut c, view, m);
    }
    if let Some((text, shown)) = input.toast {
        let from = c.prims.len();
        toast(&mut c, text, shown, m);
        parts.toast = Some(from..c.prims.len());
    }
    if let Some(view) = &input.hud {
        let from = c.prims.len();
        hud(&mut c, view, m);
        parts.hud = Some(from..c.prims.len());
    }
    stuck_keys::stuck_keys(&mut c, input.stuck_keys, m);
    if let Some(view) = &input.notice {
        let from = c.prims.len();
        notice(&mut c, view, input.hud.as_ref().map(|h| h.shown), m);
        parts.notice = Some(from..c.prims.len());
    }
    let from = c.prims.len();
    voice_orb(&mut c, m);
    parts.orb = (c.prims.len() > from).then_some(from..c.prims.len());
    c.layers(LayerSlot::Overlay);
    Scene { dock: dock_zone, menus, ..c.finish(parts) }
}

/// The dock alone, as [`build`] lays it out in the scene of `input`
/// ([`Parts::dock`]): what a Remote Navision client draws itself, so that
/// it grows under the pointer and lights up at once, with no round trip to
/// the server. Empty while the dock is away.
pub fn build_dock(input: &ShellInput<'_>, m: &mut dyn Measure) -> Scene {
    let mut c = Ctx::new(input);
    let mut dock_zone = None;
    if input.dock && !input.dock_away.gone() {
        dock_zone = dock(&mut c, m);
    }
    let parts = Parts { dock: Some(0..c.prims.len()), ..Parts::default() };
    Scene { dock: dock_zone, ..c.finish(parts) }
}

/// The top bar alone, as [`build`] lays it out in the scene of `input`
/// ([`Parts::bar`]): what a Remote Navision client draws itself, so that
/// it lights up under the pointer at once. What the menus over it light
/// comes in [`ShellInput::bar_lit`].
pub fn build_bar(input: &ShellInput<'_>, m: &mut dyn Measure) -> Scene {
    let mut c = Ctx::new(input);
    top_bar(&mut c, m);
    let parts = Parts { bar: Some(0..c.prims.len()), ..Parts::default() };
    c.finish(parts)
}

/// The toast alone, as [`build`] lays it out in the scene of `input`
/// ([`Parts::toast`]): what a Remote Navision client draws itself, so that
/// it slides in on its own clock. Empty with no toast.
pub fn build_toast(input: &ShellInput<'_>, m: &mut dyn Measure) -> Scene {
    let mut c = Ctx::new(input);
    if let Some((text, shown)) = input.toast {
        toast(&mut c, text, shown, m);
    }
    let parts = Parts { toast: Some(0..c.prims.len()), ..Parts::default() };
    c.finish(parts)
}

/// The dictation orb and its caption alone, as [`build`] lays them out in
/// the scene of `input` ([`Parts::orb`]): what a Remote Navision client
/// draws itself, so that the orb moves on its own clock. Empty while hidden.
pub fn build_orb(input: &ShellInput<'_>, m: &mut dyn Measure) -> Scene {
    let mut c = Ctx::new(input);
    voice_orb(&mut c, m);
    let parts = Parts { orb: Some(0..c.prims.len()), ..Parts::default() };
    c.finish(parts)
}

/// The indicator of a key alone, as [`build`] lays it out in the scene of
/// `input` ([`Parts::hud`]): what a Remote Navision client draws itself, so
/// that it comes in, runs its bar and fades on its own clock. Empty with
/// none.
pub fn build_hud(input: &ShellInput<'_>, m: &mut dyn Measure) -> Scene {
    let mut c = Ctx::new(input);
    if let Some(view) = &input.hud {
        hud(&mut c, view, m);
    }
    let parts = Parts { hud: Some(0..c.prims.len()), ..Parts::default() };
    c.finish(parts)
}

/// The Помощник's banner alone, as [`build`] lays it out in the scene of
/// `input` ([`Parts::notice`]) under an indicator of a key that shows `hud`
/// far in: what a Remote Navision client draws itself, so that it slides
/// in on its own clock. Empty with none.
pub fn build_notice(input: &ShellInput<'_>, hud: Option<f32>, m: &mut dyn Measure) -> Scene {
    let mut c = Ctx::new(input);
    if let Some(view) = &input.notice {
        notice(&mut c, view, hud, m);
    }
    let parts = Parts { notice: Some(0..c.prims.len()), ..Parts::default() };
    c.finish(parts)
}

/// The windows alone, as [`build`] lays them out in the scene of `input`
/// ([`Parts::windows`], their prims one after another): what a Remote
/// Navision client draws itself, so that a window comes, goes and lights
/// up on its own clock and its title bar's buttons light up under the
/// pointer at once.
pub fn build_windows(input: &ShellInput<'_>, m: &mut dyn Measure) -> Scene {
    let mut c = Ctx::new(input);
    let mut parts = Parts::default();
    windows(&mut c, &input.windows[fullscreen(input).unwrap_or(0)..], &mut parts, m);
    c.finish(parts)
}

/// The focused fullscreen window, which hides what is under it.
fn fullscreen(input: &ShellInput<'_>) -> Option<usize> {
    input.windows.iter().position(|w| w.fullscreen && w.focused)
}

/// Each window of `list`, and where its prims went.
fn windows(c: &mut Ctx, list: &[WinInfo], parts: &mut Parts, m: &mut dyn Measure) {
    for w in list {
        let from = c.prims.len();
        window(c, w, m);
        parts.windows.push((w.id, from..c.prims.len()));
        if w.focused && !w.picture && w.alpha == 1.0 && w.scale == 1.0 {
            parts.focused_frame = Some((w.id, w.frame));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testkit::*;
    use super::*;

    #[test]
    fn orb_is_visible_only_during_dictation_and_does_not_take_focus() {
        let t = theme();
        let mut inp = input(&t, &[]);
        let idle = build(&inp, &mut Mono);
        assert!(!idle.prims.iter().any(|p| matches!(p, Prim::Orb { .. })));
        for output in [(1920.0,1080.0),(640.0,360.0),(320.0,240.0)] {
            inp.output = output;
            inp.zone = RectF::new(0.0, 0.0, output.0, output.1);
            for phase in [OrbPhase::Connecting,OrbPhase::Recording,OrbPhase::Processing,OrbPhase::Success,OrbPhase::Error] {
                inp.voice_orb = OrbView { phase,opacity:1.0,..Default::default() };
                inp.voice_caption = "Микрофон недоступен";
                let scene = build(&inp, &mut Mono);
                let rect = scene.prims.iter().find_map(|p| match p { Prim::Orb { rect,.. } => Some(*rect), _ => None }).unwrap();
                assert!(rect.x >= 0.0 && rect.y >= 0.0 && rect.x+rect.w <= output.0 && rect.y+rect.h <= output.1);
                for p in &scene.prims {
                    if let Prim::Plate { id,rect,.. } = p {
                        if id == "vox-caption" { assert!(rect.y+rect.h <= output.1-t.shell.dock_bottom-t.shell.dock_height); }
                    }
                }
                let visible = inp.voice_orb;
                inp.voice_orb = OrbView::default();
                assert_eq!(scene.hits, build(&inp, &mut Mono).hits);
                inp.voice_orb = visible;
            }
        }
    }

    #[test]
    fn close_button_wins_over_title_bar_and_resize() {
        let t = theme();
        let ws = [win(1, true)];
        let s = build(&input(&t, &ws), &mut Mono);
        // Close button centre: right edge - 10 - 14.
        assert_eq!(s.hit_test(300.0 + 800.0 - 24.0, 200.0 + 22.0), Some(&Action::Close(WindowId(1))));
        assert_eq!(s.hit_test(500.0, 210.0), Some(&Action::Grab(WindowId(1))));
        assert_eq!(s.hit_test(20.0, 25.0), Some(&Action::OpenPop(PopKind::Agents)));
        assert_eq!(s.hit_test(1100.0, 450.0), Some(&Action::Resize(WindowId(1), Edge::Right)));
        assert_eq!(s.hit_test(1102.0, 702.0), Some(&Action::Resize(WindowId(1), Edge::BottomRight)));
        assert_eq!(s.hit_test(600.0, 450.0), None, "content area belongs to the client");
    }

    #[test]
    fn upper_window_shadows_lower_window_hits() {
        let t = theme();
        let mut top = win(2, true);
        top.frame = RectF::new(400.0, 250.0, 800.0, 500.0);
        let ws = [win(1, false), top];
        let s = build(&input(&t, &ws), &mut Mono);
        assert_eq!(s.hit_test(450.0, 260.0), Some(&Action::Grab(WindowId(2))));
    }

    #[test]
    fn upper_window_content_covers_lower_window_chrome() {
        let t = theme();
        let mut top = win(2, true);
        top.frame = RectF::new(200.0, 100.0, 1200.0, 800.0);
        let ws = [win(1, false), top];
        let s = build(&input(&t, &ws), &mut Mono);
        // The lower title bar lies under the upper window's content.
        assert_eq!(s.hit_test(500.0, 210.0), None, "the press goes to the upper client");
    }

    #[test]
    fn client_side_decorated_window_has_no_chrome_of_ours() {
        let t = theme();
        let mut w = win(1, true);
        w.decorated = false;
        w.shadow = false;
        let ws = [win(2, false), w.clone()];
        let s = build(&input(&t, &ws), &mut Mono);
        // Neither plate, controls nor title text: only its content.
        assert!(!s.prims.iter().any(|p| matches!(p, Prim::Plate { id, .. } if id.starts_with("w1-"))));
        assert!(!s.prims.iter().any(|p| matches!(p, Prim::Shadow { id, .. } if id.starts_with("w1-"))));
        assert!(s.prims.contains(&Prim::Content { window: WindowId(1) }));
        assert!(!s.hits.iter().any(|h| matches!(h.action, Action::Grab(WindowId(1)) | Action::Resize(WindowId(1), _) | Action::Close(WindowId(1)))));
        // Its header bar is its own, even over the lower window's title bar.
        assert_eq!(s.hit_test(500.0, 210.0), None);
        // Without a shadow of its own, it gets ours, square like its frame.
        w.shadow = true;
        let s = build(&input(&t, &[w]), &mut Mono);
        assert!(s.prims.iter().any(|p| matches!(p, Prim::Shadow { id, style, .. } if id.starts_with("w1-") && style.radius == 0.0)));
    }

    #[test]
    fn focused_fullscreen_window_covers_bars_and_windows_below() {
        let t = theme();
        let mut fs = win(2, true);
        fs.frame = RectF::new(0.0, 0.0, 1920.0, 1080.0);
        fs.fullscreen = true;
        fs.decorated = false;
        fs.shadow = false;
        let ws = [win(1, false), fs.clone()];
        let s = build(&input(&t, &ws), &mut Mono);
        assert!(!s.prims.iter().any(|p| matches!(p, Prim::Plate { id, .. } if id == "dock" || id.starts_with("bar-") || id.starts_with("w1-"))));
        assert!(!s.prims.contains(&Prim::Content { window: WindowId(1) }));
        let content = s.prims.iter().rposition(|p| matches!(p, Prim::Content { .. }));
        assert_eq!(content.map(|i| &s.prims[i]), Some(&Prim::Content { window: WindowId(2) }));
        let top = s.prims.iter().position(|p| *p == Prim::Layers(LayerSlot::Top)).unwrap();
        assert!(top < content.unwrap(), "the window covers the top layer");
        assert_eq!(s.prims.last(), Some(&Prim::Layers(LayerSlot::Overlay)), "but not the overlay");
        assert_eq!(s.hit_test(20.0, 25.0), None, "the top bar is covered");
        assert_eq!(s.hit_test(960.0, 1060.0), None, "and the dock");
        // Unfocused, it stays in the stack under the bars.
        fs.focused = false;
        let ws = [fs, win(1, true)];
        let s = build(&input(&t, &ws), &mut Mono);
        assert_eq!(s.hit_test(20.0, 25.0), Some(&Action::OpenPop(PopKind::Agents)));
    }

    #[test]
    fn maximized_windows_have_no_resize_band() {
        let t = theme();
        let mut w = win(1, true);
        w.maximized = true;
        let ws = [w];
        let s = build(&input(&t, &ws), &mut Mono);
        assert!(!s.hits.iter().any(|h| matches!(h.action, Action::Resize(..))));
    }

    #[test]
    fn apps_window_launches_apps_and_closes_on_outside_click() {
        let t = theme();
        let apps: Vec<LauncherApp> = ["Google Chrome", "Telegram", "Claude"]
            .iter()
            .enumerate()
            .map(|(i, n)| LauncherApp { name: (*n).into(), icon: (i == 0).then(|| Bitmap::new(1, 1, vec![0; 4])), ..Default::default() })
            .collect();
        let s = build(&input(&t, &[]), &mut Mono);
        assert_eq!(s.hits.iter().filter(|h| h.action == Action::OpenApps).count(), 1, "dock opens it");
        let mut inp = input(&t, &[]);
        inp.apps = Some(LauncherView::new(&apps));
        let s = build(&inp, &mut Mono);
        assert_eq!(s.hit_test(5.0, 500.0), Some(&Action::CloseApps));
        for i in 0..apps.len() {
            let cell = s.hits.iter().find(|h| h.action == Action::LaunchApp(i)).expect("app cell").rect;
            assert_eq!(s.hit_test(cell.x + cell.w / 2.0, cell.y + cell.h / 2.0), Some(&Action::LaunchApp(i)));
        }
        assert_eq!(s.prims.iter().filter(|p| matches!(p, Prim::Bitmap { .. })).count(), 1, "own icon, others get letter tiles");
    }

    #[test]
    fn power_menu_asks_before_leaving_and_fits_the_screen() {
        let t = theme();
        let s = build(&input(&t, &[]), &mut Mono);
        let button = s.hits.iter().find(|h| h.action == Action::OpenPower).expect("power button").rect;
        assert!(button.x + button.w <= 1920.0 && button.y < 50.0, "at the right end of the top bar");
        assert!(!s.hits.iter().any(|h| matches!(h.action, Action::PickPower(_))), "closed by default");

        let mut inp = input(&t, &[]);
        let view = |can_restart, confirm, error| PowerView { name: "developer developer", account: "user@build-node", can_restart, confirm, error, ..Default::default() };
        inp.power = Some(view(true, None, ""));
        let s = build(&inp, &mut Mono);
        let picks: Vec<_> = s.hits.iter().filter_map(|h| match h.action { Action::PickPower(a) => Some(a), _ => None }).collect();
        assert_eq!(picks.len(), 5);
        for a in [PowerAction::RestartShell, PowerAction::RestartWhenIdle, PowerAction::ExitToConsole, PowerAction::Reboot, PowerAction::PowerOff] {
            assert!(picks.contains(&a), "{a:?}");
        }
        assert!(!s.hits.iter().any(|h| h.action == Action::ConfirmPower), "nothing happens without confirmation");
        assert_eq!(s.hit_test(5.0, 500.0), Some(&Action::ClosePower), "click outside closes");
        assert_eq!(s.hit_test(button.x + button.w / 2.0, button.y + button.h / 2.0), Some(&Action::ClosePower), "the button closes it again");
        let menu = s.prims.iter().find_map(|p| match p { Prim::Plate { id, rect, .. } if id == "power" => Some(*rect), _ => None }).unwrap();
        for h in s.hits.iter().filter(|h| matches!(h.action, Action::PickPower(_))) {
            let r = h.rect;
            assert!(r.x >= menu.x && r.y >= menu.y && r.x + r.w <= menu.x + menu.w && r.y + r.h <= menu.y + menu.h, "rows inside the menu");
            assert_eq!(s.hit_test(r.x + r.w / 2.0, r.y + r.h / 2.0), Some(&h.action));
        }

        inp.power = Some(view(false, None, ""));
        let s = build(&inp, &mut Mono);
        assert!(!s.hits.iter().any(|h| h.action == Action::PickPower(PowerAction::RestartShell)), "restart needs nova-session");

        inp.power = Some(view(true, Some(PowerAction::PowerOff), "Access denied"));
        for output in [(1920.0, 1080.0), (640.0, 480.0)] {
            inp.output = output;
            inp.zone = RectF::new(0.0, 0.0, output.0, output.1);
            let s = build(&inp, &mut Mono);
            assert!(!s.hits.iter().any(|h| matches!(h.action, Action::PickPower(_))));
            let ok = s.hits.iter().find(|h| h.action == Action::ConfirmPower).expect("confirm button").rect;
            let menu = s.prims.iter().find_map(|p| match p { Prim::Plate { id, rect, .. } if id == "power" => Some(*rect), _ => None }).unwrap();
            assert!(menu.x >= 0.0 && menu.x + menu.w <= output.0 && menu.y + menu.h <= output.1);
            assert!(ok.y + ok.h <= menu.y + menu.h);
            let texts: Vec<&str> = s.prims.iter().filter_map(|p| match p { Prim::Text { text, .. } => Some(text.as_str()), _ => None }).collect();
            assert!(texts.contains(&"Выключить компьютер?") && texts.contains(&"Отмена") && texts.contains(&"Access denied"));
            let cancel = s.hits.iter().filter(|h| h.action == Action::ClosePower).find(|h| h.rect.w < 200.0).expect("cancel button").rect;
            assert!(cancel.x < ok.x, "cancel first, the action last");
        }
    }

    #[test]
    fn workspace_pills_switch_desks() {
        let t = theme();
        let s = build(&input(&t, &[]), &mut Mono);
        let n = s.hits.iter().filter(|h| matches!(h.action, Action::SwitchWorkspace(_))).count();
        assert_eq!(n, 3);
    }

    #[test]
    fn settings_panel_matches_prototype_geometry_and_catches_clicks() {
        use settings::*;
        let t = theme();
        let strings = |l: &[&str]| -> Vec<String> { l.iter().map(|s| s.to_string()).collect() };
        let role = RoleModel { models: strings(&["По умолчанию", "Opus", "Sonnet"]), model: 1, efforts: strings(&["По умолчанию", "Низкое"]), effort: 0 };
        let mut inp = input(&t, &[]);
        // The sections drawn from their models, as the compositor hands them.
        let view = |section| -> &'static SettingsView<'static> {
            let model: SectionModel = match SectionId::at(section) {
                SectionId::Screenshots => ShotsModel { folders: strings(&["Снимки экрана", "Рабочий стол", "Загрузки"]), folder: 1, path: "~/Рабочий стол".into(), copy: true, ..Default::default() }.into(),
                SectionId::Keyboard => KeyboardModel {
                    layouts: vec![("English".to_owned(), "EN".to_owned()), ("Русский".to_owned(), "RU".to_owned())],
                    active_layout: 1,
                    switches: strings(&["Alt + Shift", "Ctrl + Пробел", "Super + Пробел"]),
                    langs: vec![("English".into(), true), ("Русский".into(), true), ("Українська".into(), false)],
                    mac_layout: true,
                    auto_layout: true,
                    double_shift: true,
                    ..Default::default()
                }
                .into(),
                SectionId::Assistant => AssistantModel {
                    assistants: vec![("Claude".into(), "max · me@example.com".into(), true), ("Codex".into(), "Вход не выполнен".into(), false)],
                    roles: vec![role.clone(), role.clone(), role.clone()],
                    autonomy: 1,
                    ..Default::default()
                }
                .into(),
                _ => return Box::leak(Box::new(SECTIONS[section].sample())),
            };
            let model: &'static SectionModel = Box::leak(Box::new(model));
            Box::leak(Box::new(SettingsView::from(model)))
        };
        let act = |a: Action| a;
        // Screenshots: the folder and the switches.
        inp.settings = Some(view(section::SCREENSHOTS));
        let s = build(&inp, &mut Mono);
        assert!(s.hits.iter().any(|h| h.action == act(ShotAction::Folder(2).into())));
        assert!(s.hits.iter().any(|h| h.action == Action::Toggle(SettingKey::ShotCursor)));
        assert!(s.prims.iter().any(|p| matches!(p, Prim::Text { text, .. } if text == "~/Рабочий стол")));
        inp.settings = Some(view(section::APPEARANCE));
        let s = build(&inp, &mut Mono);
        // Window: left 24vw, top 96, 52vw × 64vh at 1920×1080, which holds
        // all of Клавиатура and the sidebar with its System Brain row (and Телефон, so 750, not 64vh).
        let win = s.prims.iter().find_map(|p| match p { Prim::Plate { id, rect, .. } if id == "settings" => Some(*rect), _ => None }).unwrap();
        assert_eq!((win.x, win.y, win.w, win.h), (461.0, 96.0, 998.0, 750.0));
        assert_eq!(s.hit_test(5.0, 500.0), Some(&Action::Settings(SettingsAction::Close)), "click outside closes");
        assert!(s.hits.iter().any(|h| h.action == act(AppearanceAction::Theme(2).into())));
        assert!(s.hits.iter().any(|h| h.action == act(AppearanceAction::Accent(5).into())));
        inp.settings = Some(view(section::WALLPAPER));
        let s = build(&inp, &mut Mono);
        assert!(s.hits.iter().any(|h| h.action == act(WallpaperAction::Pick(3).into())));
        assert!(s.hits.iter().any(|h| h.action == Action::Toggle(SettingKey::Dust)));
        inp.settings = Some(view(section::DOCK));
        let s = build(&inp, &mut Mono);
        assert!(s.hits.iter().any(|h| h.action == Action::Toggle(SettingKey::MusicBar)));
        inp.settings = Some(view(section::KEYBOARD));
        let s = build(&inp, &mut Mono);
        for a in [KeyboardAction::Layout(0), KeyboardAction::Switch(2), KeyboardAction::Lang(2)] {
            assert!(s.hits.iter().any(|h| h.action == a.into()), "{a:?}");
        }
        assert!(s.hits.iter().any(|h| h.action == Action::Toggle(SettingKey::MacLayout)));
        let (_, win) = plate(&s, "settings");
        for key in [SettingKey::AutoLayout, SettingKey::DoubleShift, SettingKey::MacLayout, SettingKey::IsoSwap] {
            let hit = s.hits.iter().find(|h| h.action == Action::Toggle(key)).unwrap_or_else(|| panic!("{key:?}"));
            assert!(hit.rect.y + hit.rect.h <= win.y + win.h - 18.0, "{key:?} inside the window: {:?} {:?}", hit.rect, win);
        }
        inp.settings = Some(view(section::ASSISTANT));
        let s = build(&inp, &mut Mono);
        for a in [AssistantAction::Subscription(1), AssistantAction::RoleMenu(0, RolePick::Model), AssistantAction::RoleMenu(1, RolePick::Effort), AssistantAction::RoleMenu(2, RolePick::Model), AssistantAction::Autonomy(1)] {
            assert!(s.hits.iter().any(|h| h.action == a.into()), "{a:?}");
        }
    }

    /// Settings open on Голосовой ввод with the given dictation values.
    fn voice_view(trigger: &'static str, capturing: bool, hold_ms: u32, pause_s: u32) -> &'static SettingsView<'static> {
        let model: SectionModel = settings::VoiceModel { enabled: true, configured: true, trigger_label: trigger.into(), capturing, hands_free: true, hold_ms, pause_s, ..Default::default() }.into();
        let model: &'static SectionModel = Box::leak(Box::new(model));
        Box::leak(Box::new(SettingsView::from(model)))
    }

    fn voice(a: settings::VoiceAction) -> Action {
        a.into()
    }

    fn texts(s: &Scene) -> Vec<String> {
        s.prims.iter().filter_map(|p| match p { Prim::Text { text, .. } => Some(text.clone()), _ => None }).collect()
    }

    fn settings_window(s: &Scene) -> RectF {
        s.prims.iter().find_map(|p| match p { Prim::Plate { id, rect, .. } if id == "settings" => Some(*rect), _ => None }).expect("settings plate")
    }

    /// Index of the highlighted segment: `segmented` draws the selected button
    /// as a plate with exactly the rect of its hit.
    fn selected_segment(s: &Scene, action: impl Fn(usize) -> Action, n: usize) -> usize {
        let on: Vec<usize> = (0..n)
            .filter(|&i| {
                let hit = s.hits.iter().find(|h| h.action == action(i)).unwrap_or_else(|| panic!("no hit for {:?}", action(i)));
                s.prims.iter().any(|p| matches!(p, Prim::Plate { rect, .. } if *rect == hit.rect))
            })
            .collect();
        assert_eq!(on.len(), 1, "exactly one highlighted segment, got {on:?}");
        on[0]
    }

    #[test]
    fn voice_section_has_dictation_hits() {
        use crate::{VOICE_HOLD_STEPS, VOICE_PAUSE_STEPS};
        assert_eq!(VOICE_HOLD_STEPS, [120, 160, 200, 250, 300, 400]);
        assert_eq!(VOICE_PAUSE_STEPS, [3, 4, 5, 7, 10]);
        let t = theme();
        let mut inp = input(&t, &[]);
        inp.settings = Some(voice_view("Правый ⌘", false, 120, 5));
        let s = build(&inp, &mut Mono);
        let win = settings_window(&s);
        let mut wanted = vec![voice(settings::VoiceAction::CaptureTrigger), Action::Toggle(SettingKey::VoiceHandsFree)];
        wanted.extend((0..6).map(|i| voice(settings::VoiceAction::Hold(i))));
        wanted.extend((0..5).map(|i| voice(settings::VoiceAction::Pause(i))));
        for action in &wanted {
            let hits: Vec<_> = s.hits.iter().filter(|h| h.action == *action).collect();
            assert_eq!(hits.len(), 1, "one hit for {action:?}");
            let r = hits[0].rect;
            assert!(r.w > 0.0 && r.h > 0.0, "{action:?} has an area");
            assert!(
                r.x >= win.x && r.y >= win.y && r.x + r.w <= win.x + win.w && r.y + r.h <= win.y + win.h,
                "{action:?} at {r:?} is outside the panel {win:?}"
            );
            assert_eq!(s.hit_test(r.x + r.w / 2.0, r.y + r.h / 2.0), Some(action), "{action:?} is not covered by another hit");
        }
        assert!(!s.hits.iter().any(|h| h.action == voice(settings::VoiceAction::Hold(6))), "six hold steps only");
        assert!(!s.hits.iter().any(|h| h.action == voice(settings::VoiceAction::Pause(5))), "five pause steps only");
        // The orb's existing Vox switch is still there.
        assert!(s.hits.iter().any(|h| h.action == Action::Toggle(SettingKey::VoiceEnabled)));
    }

    #[test]
    fn voice_capture_shows_prompt() {
        let t = theme();
        let mut inp = input(&t, &[]);
        inp.settings = Some(voice_view("F13", true, 120, 5));
        let s = build(&inp, &mut Mono);
        assert!(texts(&s).iter().any(|t| t.contains("Нажмите клавишу")), "capture prompt shown: {:?}", texts(&s));
        assert!(s.hits.iter().any(|h| h.action == voice(settings::VoiceAction::CaptureTrigger)));

        inp.settings = Some(voice_view("F13", false, 120, 5));
        let s = build(&inp, &mut Mono);
        let all = texts(&s);
        assert!(!all.iter().any(|t| t.contains("Нажмите клавишу")), "no prompt outside capture: {all:?}");
        assert!(all.iter().any(|t| t.contains("F13") && !t.contains("удерживайте")), "key caption shown: {all:?}");
    }

    #[test]
    fn voice_hint_names_trigger_key() {
        let t = theme();
        let mut inp = input(&t, &[]);
        inp.output = (1920.0, 1600.0);
        inp.settings = Some(voice_view("F13", false, 120, 5));
        let all = texts(&build(&inp, &mut Mono));
        assert!(
            all.iter().any(|t| t.starts_with("F13:") && t.contains("удерживайте")),
            "hint names the key: {all:?}"
        );
        assert!(!all.iter().any(|t| t.contains("Правый ⌘ — начать")), "old fixed hint is gone: {all:?}");
        assert!(all.iter().any(|t| t.starts_with("Текст печатается в поле")), "new delivery line: {all:?}");
        assert!(!all.iter().any(|t| t.contains("Текст вставляется через буфер обмена")), "old clipboard line is gone: {all:?}");

        inp.settings = Some(voice_view("Ctrl + D", false, 120, 5));
        let all = texts(&build(&inp, &mut Mono));
        assert!(all.iter().any(|t| t.starts_with("Ctrl + D:")), "hint follows the key: {all:?}");
    }

    #[test]
    fn off_step_value_selects_nearest() {
        let t = theme();
        let mut inp = input(&t, &[]);
        let hold = |inp: &mut ShellInput, ms: u32| {
            inp.settings = Some(voice_view("F13", false, ms, 5));
            selected_segment(&build(inp, &mut Mono), |i| voice(settings::VoiceAction::Hold(i)), 6)
        };
        assert_eq!(hold(&mut inp, 120), 0);
        assert_eq!(hold(&mut inp, 250), 3, "exact step");
        assert_eq!(hold(&mut inp, 130), 0, "130 ms → 120");
        assert_eq!(hold(&mut inp, 140), 0, "tie between 120 and 160 → smaller");
        assert_eq!(hold(&mut inp, 150), 1, "150 ms → 160");
        assert_eq!(hold(&mut inp, 225), 2, "tie between 200 and 250 → smaller");
        assert_eq!(hold(&mut inp, 1000), 5, "1000 ms → 400");
        assert_eq!(hold(&mut inp, 0), 0, "below the first step → first");
        let pause = |inp: &mut ShellInput, s: u32| {
            inp.settings = Some(voice_view("F13", false, 120, s));
            selected_segment(&build(inp, &mut Mono), |i| voice(settings::VoiceAction::Pause(i)), 5)
        };
        assert_eq!(pause(&mut inp, 5), 2);
        assert_eq!(pause(&mut inp, 6), 2, "tie between 5 and 7 → smaller");
        assert_eq!(pause(&mut inp, 9), 4, "9 s → 10");
        assert_eq!(pause(&mut inp, 1), 0, "1 s → 3");
        assert_eq!(pause(&mut inp, 60), 4, "60 s → 10");
    }

    #[test]
    fn long_titles_are_ellipsized() {
        let style = TextStyle { size: 10.0, weight: 400, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
        let out = Mono.ellipsize(&"x".repeat(100), 55.0, &style);
        assert!(out.ends_with('…'));
        assert!(Mono.text_width(&out, &style) <= 55.0);
    }

    fn plate(s: &Scene, name: &str) -> (usize, RectF) {
        s.prims.iter().enumerate().find_map(|(i, p)| match p {
            Prim::Plate { id, rect, .. } if id == name => Some((i, *rect)),
            _ => None,
        }).unwrap_or_else(|| panic!("no plate {name}"))
    }

    fn slot(s: &Scene, slot: LayerSlot) -> usize {
        s.prims.iter().position(|p| *p == Prim::Layers(slot)).unwrap_or_else(|| panic!("no slot {slot:?}"))
    }

    #[test]
    fn layer_slots_sit_between_wallpaper_windows_bars_and_panels() {
        let t = theme();
        let ws = [win(1, true)];
        let mut inp = input(&t, &ws);
        inp.power = Some(PowerView { name: "владелец", account: "user@nova", can_restart: true, ..Default::default() });
        let s = build(&inp, &mut Mono);
        let window = s.prims.iter().position(|p| *p == Prim::Content { window: WindowId(1) }).unwrap();
        let (dock, _) = plate(&s, "dock");
        let (bar, _) = plate(&s, "bar-left");
        let (power, _) = plate(&s, "power");
        assert_eq!(slot(&s, LayerSlot::Below), 0, "background and bottom go right over the wallpaper");
        assert!(slot(&s, LayerSlot::Below) < window);
        assert!(window < bar && bar < slot(&s, LayerSlot::Top) && dock < slot(&s, LayerSlot::Top), "top is over windows and NovaOS's bars");
        assert!(slot(&s, LayerSlot::Top) < power, "NovaOS's panels stay over the top layer");
        assert_eq!(s.prims.last(), Some(&Prim::Layers(LayerSlot::Overlay)), "overlay is over everything");

        // The pointer meets them in the same order, topmost first.
        let order: Vec<&Action> = s.hits_at(5.0, 1000.0).collect();
        assert_eq!(order.first(), Some(&&Action::Layers(LayerSlot::Overlay)));
        let at = |a: &Action| order.iter().position(|x| *x == a).unwrap();
        assert!(at(&Action::ClosePower) < at(&Action::Layers(LayerSlot::Top)), "a click outside the menu still closes it");
        assert!(!order.contains(&&Action::Layers(LayerSlot::Below)), "what is under the windows is found after them");
        assert_eq!(s.hit_test(5.0, 1000.0), Some(&Action::ClosePower), "shell hits look through the marks");
    }

    #[test]
    fn exclusive_zones_push_the_bars_inwards() {
        let t = theme();
        let full = build(&input(&t, &[]), &mut Mono);
        let mut inp = input(&t, &[]);
        // A 30 px panel at the top and a 40 px one on the left.
        inp.zone = RectF::new(40.0, 30.0, 1880.0, 1050.0);
        let s = build(&inp, &mut Mono);
        let (_, left) = plate(&s, "bar-left");
        let (_, left0) = plate(&full, "bar-left");
        assert_eq!((left.x, left.y), (left0.x + 40.0, left0.y + 30.0));
        let (_, right) = plate(&s, "bar-right");
        let (_, right0) = plate(&full, "bar-right");
        assert_eq!(right.x + right.w, right0.x + right0.w, "the right edge stays");
        let (_, dock) = plate(&s, "dock");
        let (_, dock0) = plate(&full, "dock");
        assert_eq!(dock.y, dock0.y, "the bottom edge is free");
        assert!((dock.x + dock.w / 2.0 - (40.0 + 1880.0 / 2.0)).abs() < 0.5, "centered in the zone");
        assert_eq!(s.hit_test(left.x + 5.0, left.y + 5.0), Some(&Action::OpenPop(PopKind::Agents)));
        assert_eq!(s.hit_test(left0.x + 5.0, left0.y + 5.0), None, "the panel's place is not NovaOS's");
    }
    /// The scene with the pointer on the hit of `action` (the first, topmost one).
    fn hovering(input: &ShellInput, pick: impl Fn(&Hit) -> bool) -> (Hit, Scene) {
        let hit = build(input, &mut Mono).hits.into_iter().find(|h| pick(h)).expect("a hit to hover");
        let scene = build(&ShellInput { hover: Some(&hit), ..clone_input(input) }, &mut Mono);
        (hit, scene)
    }

    fn clone_input<'a>(i: &ShellInput<'a>) -> ShellInput<'a> {
        ShellInput { settings: None, power: None, password: None, ..*i }
    }

    fn hover_plate_of<'s>(scene: &'s Scene, id: &str) -> Option<&'s RectF> {
        scene.prims.iter().find_map(|p| match p {
            Prim::Plate { id: i, rect, .. } if i == id => Some(rect),
            _ => None,
        })
    }

    /// Whether the plate `id` is lit as glass under the pointer.
    fn lit_up(scene: &Scene, id: &str) -> bool {
        scene.prims.iter().any(|p| matches!(p, Prim::Plate { id: i, style, .. } if i == id && style.spot.a > 0.0))
    }

    #[test]
    fn a_hovered_window_control_lights_up_and_the_other_stays() {
        let t = theme();
        let windows = [win(1, true)];
        let inp = input(&t, &windows);
        assert!(!lit_up(&build(&inp, &mut Mono), "w1-close"));
        let (_, scene) = hovering(&inp, |h| h.action == Action::Close(WindowId(1)));
        assert!(lit_up(&scene, "w1-close") && !lit_up(&scene, "w1-max"));
        // The glyph goes from secondary to the title's colour, as the kit's
        // `.wbtn:hover` (the test window is a terminal: its own colours).
        let text = t.terminal.title;
        assert!(scene.prims.iter().any(|p| matches!(p, Prim::Icon { icon: Icon::Close, color, .. } if *color == text)));
        assert!(scene.prims.iter().any(|p| matches!(p, Prim::Icon { icon: Icon::Max, color, .. } if *color != text)));
        assert_eq!(scene.hits, build(&inp, &mut Mono).hits, "hovering moves no hit");
        let (_, scene) = hovering(&inp, |h| h.action == Action::ToggleMaximize(WindowId(1)));
        assert!(lit_up(&scene, "w1-max") && !lit_up(&scene, "w1-close"));
    }

    #[test]
    fn a_hovered_button_lights_only_itself() {
        let t = theme();
        let inp = input(&t, &[]);
        let dock = |h: &Hit| h.action == Action::Settings(SettingsAction::Open) && h.rect.y > 500.0;
        let (_, scene) = hovering(&inp, dock);
        assert!(hover_plate_of(&scene, "bar-wifi-hover").is_none() && hover_plate_of(&scene, "bar-sound-hover").is_none(), "the top bar stays as it is");
        assert!(hover_plate_of(&scene, "dock-tip").is_some());
        let (_, scene) = hovering(&inp, |h| h.action == Action::OpenPop(PopKind::Sound));
        assert!(hover_plate_of(&scene, "bar-sound-hover").is_some() && hover_plate_of(&scene, "bar-wifi-hover").is_none() && hover_plate_of(&scene, "dock-tip").is_none());
    }

    #[test]
    fn a_hovered_dock_icon_grows_and_rises_but_takes_clicks_where_it_was() {
        let t = theme();
        let inp = input(&t, &[]);
        let before = *hover_plate_of(&build(&inp, &mut Mono), "dock-Файлы").unwrap();
        let (hit, scene) = hovering(&inp, |h| h.action == Action::OpenFiles);
        let after = *hover_plate_of(&scene, "dock-Файлы").unwrap();
        assert_eq!(hit.rect, before);
        assert_eq!(after.w, (before.w * 1.12).round());
        assert!(after.y < before.y - 6.0 && (after.x + after.w / 2.0 - (before.x + before.w / 2.0)).abs() < 0.01);
        let tip = *hover_plate_of(&scene, "dock-tip").unwrap();
        assert!(tip.y + tip.h <= after.y, "the name sits over the icon");
        assert_eq!(scene.hits, build(&inp, &mut Mono).hits);
    }

    #[test]
    fn bar_buttons_get_the_hover_capsule() {
        let t = theme();
        let inp = input(&t, &[]);
        for (action, id) in [(Action::NextLayout, "bar-layout-hover"), (Action::OpenPower, "bar-power-hover"), (Action::SwitchWorkspace(1), "desk-1-hover")] {
            let (_, scene) = hovering(&inp, |h| h.action == action);
            let r = hover_plate_of(&scene, id).unwrap_or_else(|| panic!("{id}"));
            assert!(r.h <= 24.0);
        }
        // The active desktop is blue already.
        let (_, scene) = hovering(&inp, |h| h.action == Action::SwitchWorkspace(0));
        assert!(hover_plate_of(&scene, "desk-0-hover").is_none());
    }

    #[test]
    fn only_buttons_that_change_under_the_pointer_ask_for_a_frame() {
        assert!(highlights(&Action::Close(WindowId(1))) && highlights(&Action::OpenFiles) && highlights(&Action::SwitchWorkspace(2)));
        assert!(!highlights(&Action::Grab(WindowId(1))) && !highlights(&Action::Resize(WindowId(1), Edge::Left)) && !highlights(&Action::Noop));
    }

    #[test]
    fn the_top_hit_comes_with_its_place() {
        let t = theme();
        let windows = [win(1, true)];
        let s = build(&input(&t, &windows), &mut Mono);
        let hit = s.top_hit(300.0 + 800.0 - 24.0, 200.0 + 22.0).unwrap();
        assert_eq!(hit.action, Action::Close(WindowId(1)));
        assert!(hit.rect.w == 28.0 && hit.rect.h == 28.0);
        assert!(s.top_hit(700.0, 500.0).is_none(), "the window's own area is the client's");
    }
}
