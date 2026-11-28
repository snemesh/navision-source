// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The requests a client writes to the compositor, one per line.

use crate::{hands, record, RecordVideo, RestartAct};
use crate::{Bar, DeskAction, Dock, FocusMode, Frame, Gesture, KeyStep, ListenMode, MediaAct, Pace, SpeechPriority, SystemChange, Theme, TrayAct};
#[cfg(doc)]
use crate::{Event, Message, OutputInfo, WorkspaceInfo};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// → [`Message::Version`].
    Version,
    /// Every window on every workspace, bottom to top → [`Message::Windows`].
    Windows,
    /// → [`Message::Workspaces`].
    Workspaces,
    /// → [`Message::Outputs`].
    Outputs,
    /// Raise and focus a window, switching to its workspace first; a
    /// minimized one comes back from the dock.
    Focus { id: u64 },
    /// Ask a window to close, as its close button does: an app may ask to
    /// save first, and the window is gone with [`Event::WindowClosed`].
    Close { id: u64 },
    /// Move and resize a window to `frame`; it floats from then on. The
    /// frame is kept inside the work area ([`OutputInfo::work_area`]).
    SetFrame { id: u64, frame: Frame },
    ToggleMaximize { id: u64 },
    /// Off the screen into the dock; [`Request::Focus`] brings it back.
    Minimize { id: u64 },
    /// Cover the whole output, bars included, or come back from it.
    ToggleFullscreen { id: u64 },
    MoveToWorkspace { id: u64, workspace: usize },
    /// Show another workspace on the active output.
    SwitchWorkspace { workspace: usize },
    /// Tile the windows of the active workspace, or let them float again.
    ToggleTiling,
    /// Tile the active workspace with `layout` (`columns`, `master`,
    /// `centered`, `dwindle`, `spiral`, `grid`, `monocle`; see
    /// [`WorkspaceInfo::layout`]) and set the numbers its layout reads:
    /// `masters`, the windows in the master area, and `ratio`, the master
    /// area's share of the screen (0.1 to 0.9). What is left out stays; a
    /// number the layout does not read is refused.
    SetLayout {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layout: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        masters: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ratio: Option<f32>,
    },
    /// The window's tile goes into the master area of its tiled workspace;
    /// the master window swaps with the next one.
    SwapMaster { id: u64 },
    /// A window onto the workspace another output shows, at the same place
    /// in its work area as far as it fits.
    MoveToOutput { id: u64, output: String },
    /// Make an output the active one, as moving the pointer there does.
    FocusOutput { output: String },
    /// Test hook: plug in another virtual monitor of `mode` (`WxH` or
    /// `WxH@SCALE`, logical pixels) → [`Message::Outputs`]. Only the
    /// headless backend has virtual monitors; others refuse.
    AddOutput { mode: String },
    /// Test hook: unplug a virtual monitor; its windows go to another one.
    RemoveOutput { output: String },
    /// Change a monitor and keep it in settings.json, as Settings → Мониторы
    /// does: `mode` `WxH@HZ` (one of [`OutputInfo::modes`]), `preferred`
    /// (the monitor's own) or `auto` (its native size at the highest
    /// refresh); `scale` 0.5 to 4; `vrr` variable refresh — on: while a
    /// fullscreen window shows, off: never; `vrr_policy` names it instead,
    /// `never`, `fullscreen` or `always` (on the desktop too). What is left
    /// out stays. Refused when the monitor cannot run it.
    ConfigureOutput {
        output: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scale: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        vrr: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        vrr_policy: Option<String>,
        /// Which way the picture is turned: `normal`, `90`, `180`, `270`,
        /// `flipped`, `flipped-90`, `flipped-180` or `flipped-270`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        transform: Option<String>,
    },
    /// Test hook: move the pointer to `x`, `y` (logical pixels of the
    /// desktop) and, with `click`, press and release the left button there;
    /// `hold` presses it and keeps it down (`true`) or lets it go (`false`),
    /// for a drag in steps; `right`: the right button instead. Only the
    /// headless backend has a virtual pointer; others refuse.
    Pointer {
        x: f64,
        y: f64,
        #[serde(default)]
        click: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hold: Option<bool>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        right: bool,
    },
    /// Test hook: keys of a virtual keyboard, as a keyboard device sends
    /// them — so the dictation key, the layout switcher and the macOS
    /// translation see them, unlike an agent's — 20 ms apart. Only the
    /// headless backend has a virtual keyboard; others refuse.
    Keyboard { keys: Vec<KeyStep> },
    /// The agent's hands: move the pointer, click, drag, scroll, type or
    /// press keys the way a person does, through the paths real devices
    /// take, on any backend → [`Message::Gesture`] once it is done or the
    /// user took over (any real input stops it at once). `pace` and
    /// `profile` (`normal`, `fast`, `careful`, `elderly`, `instant`; it
    /// wins over `pace`) set how human it is; `seed` repeats a run move for
    /// move. The connection's later requests wait for the reply. One
    /// gesture at a time: another client's gesture meanwhile is refused.
    Gesture {
        gesture: Gesture,
        #[serde(default)]
        pace: Pace,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seed: Option<u64>,
    },
    /// Wait until the screen stops changing: [`Message::Settled`] once
    /// nothing was drawn anew for `quiet_ms` (counted from the request at
    /// the earliest), or with `settled: false` after `timeout_ms`. `own`:
    /// only the compositor's own changes count (its motions, its scene),
    /// not clients' frames: a counted check waits for a motion it set off
    /// while a probe window draws all the time (`check-hitch`, #1166).
    WaitSettled {
        #[serde(default = "hands::default_quiet_ms")]
        quiet_ms: u64,
        #[serde(default = "hands::default_settle_timeout_ms")]
        timeout_ms: u64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        own: bool,
        /// Only this window's frames count (its id, as `windows` gives it), and
        /// its answer to a configure: an agent waits for the page it acts on
        /// while a clock or a load graph elsewhere draws all the time.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<u64>,
        /// Only changes inside this part of the desktop (logical pixels)
        /// count: the windows' frames by what they redrew there, and their
        /// answers to a configure. The compositor's own changes count
        /// wherever they are.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        area: Option<crate::Frame>,
        /// A window's frame that redrew less than this many logical
        /// pixels² (inside `area`, if given) does not count: a clock, a
        /// blinking caret or a spinner then does not keep the wait going.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_px: Option<u32>,
    },
    /// Wait for the focused window's committed content and drawn input geometry
    /// before aiming a gesture at it → [`Message::WindowReady`].
    WaitWindowReady { id: u64, timeout_ms: u64 },
    /// Where the pointer is → [`Message::PointerPosition`].
    PointerPosition,
    /// What a press would do on NovaOS's own chrome now (its panels, the
    /// top bar, the dock), place by place → [`Message::ShellHits`]: checks
    /// and agents find the buttons of Settings this way.
    ShellHits,
    /// Start a program as the dock does, on the active workspace:
    /// `terminal`, `browser` and `claude` are NovaOS's own, anything else is
    /// a command line: the user's door splits it into words as a shell does
    /// (`'…'`, `"…"`, `\`), the agents' door runs it with `/bin/sh -c`.
    /// Words quoted as for a shell read back the same at both.
    Spawn { command: String },
    /// As in Settings: light, dark, or by the time of day.
    SetTheme { theme: Theme },
    /// As in Settings → Обои: a wallpaper of the design tokens by its id
    /// (`dawn`, `aurora`, `dusk`, `night`); an unknown one is refused with
    /// the ids there are.
    SetWallpaper { wallpaper: String },
    /// As in Settings → Внешний вид: an accent of the design tokens by its
    /// id (`indigo`, `violet`, `rose`, `orange`, `emerald`, `graphite`); an
    /// unknown one is refused with the ids there are.
    SetAccent { accent: String },
    /// As in Settings → Стол и Док: the dock always there, hidden until
    /// the pointer comes to the bottom edge, or off.
    SetDock { dock: Dock },
    /// As in Settings → Стол и Док: the top bar full, or only the clock
    /// and the power button.
    SetBar { bar: Bar },
    /// As the glass sliders of Settings → Внешний вид: «Прозрачность», 0 to
    /// 100 %, and «Размытие» in px; what is left out stays.
    SetGlass {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        transparency: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        blur: Option<f32>,
    },
    /// As in Settings → Клавиатура, the layout switcher: `auto` types a
    /// word typed in the wrong layout again in the right one as the space
    /// after it goes down; `double_shift` lets a double tap of the left
    /// Shift switch the word at the cursor or put a fix back. What is left
    /// out stays.
    SetAutoLayout {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        auto: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        double_shift: Option<bool>,
    },
    /// Open Помощник with a new chat in `cwd` and `question` typed in,
    /// for the user to finish or send (Files' «Спросить»).
    Ask {
        question: String,
        #[serde(default)]
        cwd: Option<String>,
    },
    /// Open Помощник at chat `session` with `question` typed into its
    /// composer, for the user to finish or send («Разметка»'s «Передать
    /// Помощнику» of a picture from that chat). An older compositor refuses
    /// it as a request it does not know.
    AskIn { session: u64, question: String },
    /// [`Message::Ok`], then [`Message::Event`]s on this connection from
    /// now on. A client that shuts its writing side is disconnected once
    /// it has its replies, subscribed or not.
    Subscribe,
    /// A PNG of what is on screen → [`Message::Screenshot`]: the whole
    /// output, a part of it or one window, in physical pixels. With `path`
    /// the compositor writes the file there (an absolute path); without
    /// it the PNG comes back in the reply, base64-encoded — the way agents
    /// look at the screen. The reply comes once the PNG is made, and the
    /// connection's later requests wait for it.
    Screenshot {
        /// One window: what its app draws, popups included, without
        /// NovaOS's frame, also on another desktop. A built-in window has
        /// no app behind it and is cut out of the screen, so it must be on
        /// the active desktop. Not together with `region`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<u64>,
        /// The window as NovaOS shows it: with its frame and the shadow it
        /// casts, on transparency, as ⇧⊞4 and Space take it. It must be on
        /// the active desktop. Only with `window`.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        frame: bool,
        /// A part of the screen in logical pixels, clipped to the output it
        /// is on (the one under its middle, unless `output` names one).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        region: Option<Frame>,
        /// The whole of this output ([`OutputInfo::name`]), or the region
        /// on it; without it the active output.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        /// Draw the pointer too, where the monitor shows one.
        #[serde(default)]
        cursor: bool,
        /// Scale the image down so its longer side is at most this many
        /// pixels: a 4K PNG is ~14 MB, far more than an agent needs to
        /// read the screen.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_size: Option<u32>,
        /// Also keep it the way the user's screenshots are kept: a PNG in
        /// their screenshots folder, named like theirs, its path in the
        /// reply (with the PNG, scaled to `max_size`).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        save: bool,
    },
    /// What a test monitor shows, read back from the display once it has
    /// composed its planes → [`Message::Screenshot`], the PNG written to
    /// `path` (absolute). A monitor with a writeback connector has it
    /// (vkms under `nova-comp --drm`), and a headless one: its frame as
    /// composed, after the next one is drawn (`--screenshot` on request,
    /// NovaOS runs on). [`Request::Screenshot`] draws the scene again;
    /// this shows what the planes made of it — a window on an overlay
    /// plane over the Dock, a cursor under a window.
    Scanout {
        /// The output ([`OutputInfo::name`]); without it the active one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<String>,
        path: String,
    },
    /// Terminal session `session` (`nova-keeper`) types a program's
    /// output out letter by letter, or stopped: the compositor plays the
    /// system's typing (Settings → Звуки) meanwhile → [`Message::Ok`]. Said
    /// again about every second while it goes on; one not said again for
    /// a few seconds has stopped.
    TermTyping { session: u32, on: bool },
    /// Every shell shortcut, as in effect → [`Message::Shortcuts`].
    Shortcuts,
    /// Bind `action` to `chords` (`settings.json` spelling: `Super+Enter`,
    /// `Alt+Shift+#`, `Cmd+W @terminal`); none unbinds it. Saved to
    /// `settings.json`; refused for a fixed action, a bad chord or one
    /// another setting already has.
    SetShortcut {
        action: String,
        #[serde(default)]
        chords: Vec<String>,
        /// The macOS-mode table rather than the PC one.
        #[serde(default)]
        mac: bool,
    },
    /// Back to the default: one action, or the whole table without `action`.
    ResetShortcut {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<String>,
        #[serde(default)]
        mac: bool,
    },
    /// Installed graphical apps, those «Программы» hides left out →
    /// [`Message::Apps`].
    Apps,
    /// Every installed graphical app, hidden ones too, with its `.desktop`
    /// file and the package that installed it → [`Message::AppList`].
    AppList,
    /// Hide an app from «Программы», or show it again (`hidden: false`),
    /// as its icon's menu does; the choice is kept. `name` as
    /// [`Message::AppList`] lists it, or its `.desktop` file.
    HideApp { name: String, hidden: bool },
    /// Remove an installed app with its package manager (apt, snap,
    /// flatpak), as «Удалить программу» does → [`Message::Ok`] once the
    /// removal has started; NovaOS asks the user for the password where root
    /// is needed. [`Request::System`] shows its progress (`packages`), and the
    /// app is gone from [`Message::AppList`] when it is done. Refused when
    /// the app is no package's, or apt would take other packages along.
    RemoveApp { name: String },
    /// Start an installed app by its name as [`Message::Apps`] lists it
    /// (any case; else the first whose name contains it), or its `.desktop` file.
    Launch { name: String },
    /// «Программы» lists hidden programs too, or not → [`Message::Ok`];
    /// [`Message::AppList`] says which.
    ShowHiddenApps { on: bool },
    /// Show a folder in the Files window.
    OpenFolder { path: String },
    /// Take a screenshot the way the shortcuts do: the whole screen at once
    /// (⇧⊞3), or open the picker for an area or a window (⇧⊞4) or the
    /// panel (⇧⊞5). The file goes to the screenshots folder.
    Shot { kind: ShotKind },
    /// Let the user pick a monitor or a window to share, in NovaOS's own
    /// picker (the screen-sharing portal's chooser) → [`Message::Picked`],
    /// or an error when they cancel. The reply waits for the user.
    Pick,
    /// Put the PNG at `path` (absolute) on the clipboard, held by the
    /// compositor so the copy outlives the program that made it (the
    /// markup editor). With `text`, the clipboard has the picture, the
    /// text, HTML with both, and the file when it stays (`file`): an app
    /// takes what it can paste. The
    /// reply comes once it is there.
    CopyImage {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        /// The file at `path` stays (it is not a copy made only for this):
        /// with `text`, the clipboard also offers it as a file
        /// (`text/uri-list`), for apps that attach files.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        file: bool,
    },
    /// Text on the clipboard, held by the compositor (it stays when the
    /// program that asked is gone): what an agent read on the screen.
    CopyText { text: String },
    /// Ask the user to pick an area, a window or a screen with NovaOS's
    /// own picker (as ⇧⊞4 does), `hint` shown at the top: the capture is
    /// kept as the user's screenshots are (file, clipboard, thumbnail) →
    /// [`Message::Screenshot`] with its path and the PNG scaled to
    /// `max_size`, or an error when the user cancels. The reply waits for
    /// the user.
    PickShot {
        #[serde(default)]
        mode: PickMode,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hint: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_size: Option<u32>,
    },
    /// Open the PNG at `path` in «Разметка» (`nova-shot`) for the user;
    /// with `ai_arrows` ([x1, y1, x2, y2] in its pixels) the AI is asked
    /// about them at once.
    OpenShot {
        path: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        ai_arrows: Vec<[f32; 4]>,
    },
    /// The system as the control centre shows it — Wi‑Fi, Bluetooth, sound,
    /// brightness, batteries → [`Message::System`]. The compositor starts its
    /// `nova-sysd` service for it when it is not running, and stops it 10 s
    /// after the last request while the control centre is closed; the reply
    /// waits until every part has been read (a monitor's brightness over DDC
    /// takes longest, a few hundred ms).
    System,
    /// Make a change, as the control centre does: Wi‑Fi or Bluetooth on or
    /// off, the volume, mute, the monitors' brightness → [`Message::Ok`], or
    /// an error when the system refused it. The reply waits until it is made.
    SetSystem { change: SystemChange },
    /// The programs in the tray → [`Message::Tray`].
    Tray,
    /// Do something to tray icon `id` as the user would → [`Message::Ok`]
    /// ([`Message::TrayMenu`] for [`TrayAct::Menu`]).
    TrayAction { id: u64, action: TrayAct },
    /// The session's music players (MPRIS) → [`Message::Media`].
    Media,
    /// Do `action` to `player` (its id; without one, the player the top
    /// bar shows) as its buttons would → [`Message::Ok`], or an error when
    /// there is no such player or it refused.
    MediaAction {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        player: Option<u64>,
        action: MediaAct,
    },
    /// As in Settings → Стол и Док: the music capsule in the top bar on
    /// or off (off stops reading the players) → [`Message::Ok`].
    SetMusicBar { on: bool },
    /// The control centre: open or close it (`open`), or press one of its
    /// keys as the keyboard does (`key`) → [`Message::Ok`].
    Control {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        open: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<ControlKey>,
    },
    /// The command bar: open or close it (`open`), put `text` in its field
    /// (the rows follow once its search answers), press one of its keys
    /// (`key`) → [`Message::CommandBar`].
    CommandBar {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        open: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<CommandKey>,
    },
    /// Фокус on or off, as in the control centre: «Не беспокоить», or `mode`.
    SetFocus {
        on: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<FocusMode>,
    },
    /// The night mode on or off, as its button in the control centre.
    SetNight { on: bool },
    /// Record what an output shows (or a region of it) into the folder
    /// `path` (absolute; made if missing) → [`Message::Recording`]. A
    /// frame is taken only when the screen changed, at most `fps_max` a
    /// second, the pointer and the agent's halo drawn in, scaled so its
    /// longer side is at most `max_size`; the compositor writes the
    /// frames off its main thread. The recording ends with
    /// [`Request::StopRecording`], when its client disconnects (unless
    /// `detach`), or by itself at a limit: 2 GB, and for a detached one
    /// (no client to end it) also 20 min; one tied to a connected client
    /// runs as long as that client stays.
    Record {
        /// The whole of this output, or the region on it; without it the active output.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<String>,
        /// A part of the screen in logical pixels, as for a screenshot.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        region: Option<Frame>,
        #[serde(default = "record::default_record_fps")]
        fps_max: u32,
        #[serde(default = "record::default_record_size")]
        max_size: u32,
        path: String,
        /// Keep recording after this connection closes (`nova-ctl record
        /// start`): another one stops it by its id.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        detach: bool,
        /// Also a video, `video.mp4` in `path`, encoded on the GPU by
        /// `nova-recd`: every change of the screen, up to its own frame rate.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        video: Option<RecordVideo>,
    },
    /// End recording `id` (from any connection) → [`Message::Recorded`]
    /// once every frame is written. A recording that already stopped by
    /// itself answers with its summary.
    StopRecording { id: u64 },
    /// Read `text` aloud in the voice of Settings → Голос (or `voice`, an
    /// id of [`Request::Voices`]) → [`Message::Speech`] with its id at once;
    /// [`Event::SpeechStarted`], then [`Event::SpeechEnded`] or
    /// [`Event::SpeechFailed`] come to subscribers. With `more` the speech
    /// stays open: later `speak`s with `utterance` add their text to it (a
    /// streaming answer is heard from its first words), the last without
    /// `more`. `agent`: an agent speaks — refused unless Settings → Голос
    /// lets agents speak.
    Speak {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        voice: Option<String>,
        #[serde(default, skip_serializing_if = "SpeechPriority::is_normal")]
        priority: SpeechPriority,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        utterance: Option<u64>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        more: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        agent: bool,
    },
    /// Silence speech `utterance` (or drop it unread); without it, every
    /// speech → [`Message::Ok`].
    StopSpeech {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        utterance: Option<u64>,
    },
    /// Pause speech `utterance` (`paused`): it falls silent at once and keeps
    /// its sound, and what is queued after it waits; or let it go on from
    /// where it was heard (the pause before the word it was in) → [`Message::Ok`].
    /// A conversation's false interruption (a voice over the speech that
    /// said nothing) goes on this way, never said again from text.
    HoldSpeech { utterance: u64, paused: bool },
    /// The voices of the engine in use → [`Message::Voices`] (the first
    /// time it may take a few seconds: Soniox is asked).
    Voices,
    /// What the voice does now → [`Message::SpeechStatus`].
    SpeechStatus,
    /// As in Settings → Голосовой ввод → «Распознавание»: who hears
    /// dictation and the conversation — an engine id of
    /// `nova_voice::SttEngine` (`soniox`, `openai`) → [`Message::Ok`]; an
    /// unknown one is refused with the ids there are. The next recording
    /// hears with it; [`Request::SpeechStatus`] tells which one it is.
    SetVoiceInput { engine: String },
    /// Listen to the user (`on`) or stop → [`Message::Ok`]: the phrases come
    /// to this connection as [`Event::Heard`], its state as
    /// [`Event::Listening`]. One client at a time; the listening ends when
    /// its client disconnects. Dictation pauses it while the user dictates.
    Listen {
        on: bool,
        #[serde(default)]
        mode: ListenMode,
    },
    /// Show Settings, at `section` when given: a section's key (`appearance`,
    /// `wallpaper`, `dock`, `desktop`, `wifi`, `bluetooth`, `keyboard`,
    /// `shortcuts`, `assistant`, `voice`, `speech`, `screenshots`, `monitors`,
    /// `terminal` — [`crate::SectionId::key`]) → [`Message::Ok`].
    OpenSettings {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        section: Option<String>,
    },
    /// What Settings' section `section` (its key) shows → [`Message::SettingsModel`],
    /// what the Settings window draws. With `watch` the client is then told
    /// [`Event::SettingsChanged`] each time that model changes, subscribed
    /// or not, until it asks for another section or with `watch` off. A
    /// key being typed comes as stars.
    SettingsModel {
        section: String,
        #[serde(default)]
        watch: bool,
    },
    /// Do what a control of Settings does, as a click on it would → [`Message::Ok`].
    SettingsAction { action: crate::SettingsAction },
    /// One of NovaOS's own apps (Settings, «Программы») tells its places to
    /// press, in its window body's logical pixels, each time they change →
    /// [`Message::Ok`]: [`Request::ShellHits`] lists them over its window
    /// (the one of `app_id`), as it listed the panels' they replaced.
    AppHits { app_id: String, hits: Vec<crate::ShellHit> },
    /// «Стол агента» ([`crate::agent_desk_socket`]): open it
    /// (`width`×`height` logical, else 70% of the active monitor's work
    /// area), close it, or only ask → [`Message::AgentDesk`].
    AgentDesk {
        #[serde(default)]
        action: DeskAction,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<u32>,
    },
    /// An agent asks to work on this desktop itself — the user's windows,
    /// pointer and keyboard — instead of its own testing desktop, and says
    /// `why` → [`Message::Ok`] once the user allows it in NovaOS's own
    /// window, an error when they decline. Where nobody sits (a headless or
    /// nested NovaOS: a test world) it is allowed at once. An agent whose
    /// dispatcher lent it the desktop by the user's written consent
    /// (`nova-agentd`'s lease, which the compositor asks the service about
    /// by the asker's process) gets [`Message::UserDeskLent`] at once,
    /// without the window. `lent`: only by such a lease, never asking the
    /// user (the tools' check while they work under one) — an error without one.
    UserDesk {
        #[serde(default)]
        why: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        lent: bool,
    },
    /// Restart System Brain's service `nova-agentd` (it outlives NovaOS,
    /// so a new build of it needs this), as «Перезапустить» in the top
    /// bar's popover does, without its question → [`Message::Ok`] once the
    /// new service answers, or an error when its script fails or it does
    /// not answer within 30 s. One restart at a time: asked again
    /// meanwhile, the one under way answers.
    RestartAgents,
    /// Read the theme (the tokens file NovaOS started with) and the user's
    /// rules of «Программы» again and draw with them, without a restart →
    /// [`Message::Ok`] once they are in use, or an error that says what is
    /// wrong with them, the ones in use kept. What `scripts/apply-release`
    /// asks when a new release changed only these.
    Reload,
    /// Restart NovaOS as the power menu does, without its question:
    /// `now`, `when_idle` (by itself the moment no agent of nova-agentd
    /// works), `cancel` a pending one, or only `status` →
    /// [`Message::Restart`]. Refused unless NovaOS runs under
    /// `nova-session`, which starts it again.
    Restart {
        #[serde(default)]
        act: RestartAct,
    },
    /// Lock the session with NovaOS's own lock screen, as ⌃⌘Q does →
    /// [`Message::Ok`] (also when it is locked already), or an error when
    /// nothing could unlock it (no `nova-auth` next to the compositor).
    Lock,
    /// Turn the compositor's frame statistics (`NOVA_PROFILE`: a `frame
    /// stats` line in its log every 5 s while frames are drawn) on or off
    /// without a restart, or with `on` left out only ask →
    /// [`Message::Profile`]. The session's environment is set at login, so
    /// this is how a live monitor's pace is measured. Older compositors
    /// also took `async_cursor`, `early_callbacks` and `cost_model`; the
    /// choices are taken for good or dropped, and the fields are no longer read.
    Profile {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on: Option<bool>,
        /// With `on`: one period, however long, until `off`, which answers
        /// with its line (a counted check's steps, `check-hitch`). Older
        /// compositors log a line every 5 s all the same.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        whole: bool,
    },
}

/// A key of the control centre ([`Request::Control`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlKey {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Escape,
}

/// A key of the command bar ([`Request::CommandBar`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandKey {
    Up,
    Down,
    Enter,
    Escape,
    Tab,
    /// The buttons of a permission Nova waits for.
    Left,
    Right,
}

/// What [`Request::PickShot`] lets the user pick.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PickMode {
    /// An area dragged out (Space switches to a window).
    #[default]
    Area,
    Window,
    Screen,
}

/// What [`Request::Shot`] does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShotKind {
    Screen,
    Area,
    Panel,
    /// Pick an area whose text goes to the clipboard (⇧⊞2).
    Text,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::line::tests::round_trip;
    use crate::{to_line, Event, Message, Screenshot};

    #[test]
    fn requests_round_trip() {
        let frame = Frame { x: 1.0, y: 2.0, w: 3.0, h: 4.0 };
        for req in [
            Request::Version,
            Request::Windows,
            Request::Workspaces,
            Request::Outputs,
            Request::Focus { id: 1 },
            Request::Close { id: 2 },
            Request::SetFrame { id: 3, frame },
            Request::ToggleMaximize { id: 4 },
            Request::Minimize { id: 4 },
            Request::ToggleFullscreen { id: 4 },
            Request::MoveToWorkspace { id: 5, workspace: 2 },
            Request::SwitchWorkspace { workspace: 3 },
            Request::ToggleTiling,
            Request::SetLayout { layout: Some("master".into()), masters: Some(2), ratio: Some(0.6) },
            Request::SetLayout { layout: None, masters: None, ratio: Some(0.5) },
            Request::SwapMaster { id: 7 },
            Request::MoveToOutput { id: 5, output: "DP-1".into() },
            Request::FocusOutput { output: "DP-1".into() },
            Request::AddOutput { mode: "1280x1024@1".into() },
            Request::RemoveOutput { output: "NOVA-HEADLESS-2".into() },
            Request::ConfigureOutput { output: "HDMI-A-1".into(), mode: Some("2560x1440@144".into()), scale: Some(1.5), vrr: None, vrr_policy: None, transform: None },
            Request::ConfigureOutput { output: "eDP-1".into(), mode: None, scale: None, vrr: None, vrr_policy: None, transform: Some("270".into()) },
            Request::Pointer { x: 960.0, y: 1032.5, click: true, hold: None, right: false },
            Request::Pointer { x: 960.0, y: 1032.5, click: false, hold: Some(true), right: false },
            Request::Pointer { x: 960.0, y: 1032.5, click: true, hold: None, right: true },
            Request::Spawn { command: "foot -e htop".into() },
            Request::SetTheme { theme: Theme::System },
            Request::SetWallpaper { wallpaper: "aurora".into() },
            Request::SetAccent { accent: "rose".into() },
            Request::SetDock { dock: Dock::Auto },
            Request::SetBar { bar: Bar::Min },
            Request::SetGlass { transparency: Some(40.0), blur: None },
            Request::Subscribe,
            Request::Screenshot { window: None, frame: false, region: None, output: None, path: None, cursor: false, max_size: None, save: false },
            Request::Screenshot { window: Some(3), frame: true, region: None, output: None, path: Some("/tmp/a.png".into()), cursor: true, max_size: Some(1280), save: false },
            Request::Screenshot { window: None, frame: false, region: Some(frame), output: Some("DP-1".into()), path: None, cursor: false, max_size: None, save: true },
            Request::PickShot { mode: PickMode::Window, hint: Some("Выделите ошибку".into()), max_size: Some(1024) },
            Request::OpenShot { path: "/tmp/a.png".into(), ai_arrows: vec![[1.0, 2.0, 3.0, 4.0]] },
            Request::CopyImage { path: "/tmp/a.png".into(), text: Some("текст".into()), file: true },
            Request::CopyText { text: "Сохранить".into() },
            Request::Shortcuts,
            Request::AppList,
            Request::ShowHiddenApps { on: true },
            Request::HideApp { name: "XTerm".into(), hidden: false },
            Request::RemoveApp { name: "steam.desktop".into() },
            Request::SetShortcut { action: "close".into(), chords: vec!["Alt+F4".into(), "Cmd+W @terminal".into()], mac: true },
            Request::SetShortcut { action: "maximize".into(), chords: vec![], mac: false },
            Request::ResetShortcut { action: None, mac: false },
            Request::ResetShortcut { action: Some("desk".into()), mac: true },
            Request::System,
            Request::SetSystem { change: SystemChange::Volume(40) },
            Request::Control { open: Some(true), key: None },
            Request::Control { open: None, key: Some(ControlKey::Enter) },
            Request::CommandBar { open: Some(true), text: None, key: None },
            Request::CommandBar { open: None, text: Some("тер".into()), key: Some(CommandKey::Enter) },
            Request::SetFocus { on: true, mode: None },
            Request::SetFocus { on: true, mode: Some(FocusMode::Work) },
            Request::SetNight { on: false },
            Request::Tray,
            Request::TrayAction { id: 2, action: TrayAct::Scroll { delta: 1, horizontal: true } },
            Request::TrayAction { id: 2, action: TrayAct::Pick { item: 7 } },
            Request::Media,
            Request::SetMusicBar { on: false },
            Request::MediaAction { player: None, action: MediaAct::PlayPause },
            Request::MediaAction { player: Some(3), action: MediaAct::SetPosition { seconds: 61.5 } },
            Request::Speak { text: "Готово.".into(), voice: None, priority: SpeechPriority::Normal, utterance: None, more: false, agent: false },
            Request::Speak { text: " дальше".into(), voice: Some("Kirill".into()), priority: SpeechPriority::Conversation, utterance: Some(4), more: true, agent: true },
            Request::StopSpeech { utterance: None },
            Request::StopSpeech { utterance: Some(4) },
            Request::HoldSpeech { utterance: 4, paused: true },
            Request::HoldSpeech { utterance: 4, paused: false },
            Request::Voices,
            Request::SpeechStatus,
            Request::SetVoiceInput { engine: "openai".into() },
            Request::Listen { on: true, mode: ListenMode::Conversation },
            Request::RestartAgents,
            Request::Reload,
            Request::Restart { act: RestartAct::WhenIdle },
            Request::Lock,
            Request::Profile { on: Some(true), whole: false },
            Request::Profile { on: Some(true), whole: true },
            Request::Profile { on: None, whole: false },
            Request::OpenSettings { section: Some("speech".into()) },
            Request::OpenSettings { section: None },
            Request::SettingsModel { section: "wifi".into(), watch: true },
            Request::SettingsAction { action: crate::SettingsAction::Toggle(crate::SettingKey::Dust) },
            Request::AppHits { app_id: "nova-settings".into(), hits: vec![crate::ShellHit { x: 1.0, y: 2.0, w: 3.0, h: 4.0, action: "Settings(Section(9))".into(), role: "page tab".into(), label: "Голосовой ввод".into(), checked: Some(true) }] },
        ] {
            round_trip(req);
        }
    }

    /// Scripts write these by hand: the spelling is the protocol.
    #[test]
    fn wire_spelling() {
        let req: Request = serde_json::from_str(r#"{"op":"move_to_workspace","id":3,"workspace":2}"#).unwrap();
        assert_eq!(req, Request::MoveToWorkspace { id: 3, workspace: 2 });
        let req: Request = serde_json::from_str(r#" {"op":"set_theme","theme":"dark"} "#).unwrap();
        assert_eq!(req, Request::SetTheme { theme: Theme::Dark });
        let req: Request = serde_json::from_str(r#" {"op":"set_dock","dock":"auto"} "#).unwrap();
        assert_eq!(req, Request::SetDock { dock: Dock::Auto });
        let req: Request = serde_json::from_str(r#" {"op":"set_bar","bar":"min"} "#).unwrap();
        assert_eq!(req, Request::SetBar { bar: Bar::Min });
        let req: Request = serde_json::from_str(r#" {"op":"set_wallpaper","wallpaper":"dusk"} "#).unwrap();
        assert_eq!(req, Request::SetWallpaper { wallpaper: "dusk".into() });
        let req: Request = serde_json::from_str(r#" {"op":"set_glass","blur":12} "#).unwrap();
        assert_eq!(req, Request::SetGlass { transparency: None, blur: Some(12.0) }, "either slider alone");
        let req: Request = serde_json::from_str(r#"{"op":"ask","question":"Что здесь?"}"#).unwrap();
        assert_eq!(req, Request::Ask { question: "Что здесь?".into(), cwd: None }, "the folder is optional");
        let back: Request = serde_json::from_str(r#"{"op":"ask_in","session":7,"question":"Кнопка съехала"}"#).unwrap();
        assert_eq!(back, Request::AskIn { session: 7, question: "Кнопка съехала".into() }, "«Разметка» back to its chat");
        assert_eq!(to_line(&Message::Ok), b"{\"kind\":\"ok\"}\n");
        assert_eq!(
            String::from_utf8(to_line(&Message::Event { event: Event::WindowFocused { id: None } })).unwrap(),
            "{\"kind\":\"event\",\"event\":{\"type\":\"window_focused\",\"id\":null}}\n"
        );
        assert!(serde_json::from_str::<Request>(r#"{"op":"reboot"}"#).is_err(), "unknown requests are refused");
        // Gone with nova-askpass: an old one is told it is a bad request.
        assert!(serde_json::from_str::<Request>(r#"{"op":"ask_password","prompt":"Password:"}"#).is_err());
        let req: Request = serde_json::from_str(r#"{"op":"speak","text":"Привет"}"#).unwrap();
        assert_eq!(req, Request::Speak { text: "Привет".into(), voice: None, priority: SpeechPriority::Normal, utterance: None, more: false, agent: false });
        assert_eq!(to_line(&req), "{\"op\":\"speak\",\"text\":\"Привет\"}\n".as_bytes());
        let req: Request = serde_json::from_str(r#"{"op":"speak","text":"Ответ","priority":"conversation","more":true}"#).unwrap();
        assert!(matches!(req, Request::Speak { priority: SpeechPriority::Conversation, more: true, .. }));
        let req: Request = serde_json::from_str(r#"{"op":"stop_speech"}"#).unwrap();
        assert_eq!(req, Request::StopSpeech { utterance: None });
        let req: Request = serde_json::from_str(r#"{"op":"listen","on":false}"#).unwrap();
        assert_eq!(req, Request::Listen { on: false, mode: ListenMode::Conversation });
        let req: Request = serde_json::from_str(r#"{"op":"set_shortcut","action":"terminal","chords":["Super+Enter"]}"#).unwrap();
        assert_eq!(req, Request::SetShortcut { action: "terminal".into(), chords: vec!["Super+Enter".into()], mac: false });
        let req: Request = serde_json::from_str(r#"{"op":"reset_shortcut"}"#).unwrap();
        assert_eq!(req, Request::ResetShortcut { action: None, mac: false });
        let req: Request = serde_json::from_str(r#"{"op":"screenshot"}"#).unwrap();
        assert_eq!(req, Request::Screenshot { window: None, frame: false, region: None, output: None, path: None, cursor: false, max_size: None, save: false }, "everything but op may be left out");
        assert_eq!(serde_json::from_str::<Request>(r#"{"op":"restart_agents"}"#).unwrap(), Request::RestartAgents);
        assert_eq!(serde_json::from_str::<Request>(r#"{"op":"reload"}"#).unwrap(), Request::Reload);
        assert_eq!(serde_json::from_str::<Request>(r#"{"op":"profile"}"#).unwrap(), Request::Profile { on: None, whole: false }, "only asks");
        assert_eq!(serde_json::from_str::<Request>(r#"{"op":"profile","on":false}"#).unwrap(), Request::Profile { on: Some(false), whole: false });
        assert_eq!(serde_json::from_str::<Request>(r#"{"op":"profile","cost_model":true}"#).unwrap(), Request::Profile { on: None, whole: false }, "a dropped choice is not read");
        let req: Request = serde_json::from_str(r#"{"op":"pick_shot"}"#).unwrap();
        assert_eq!(req, Request::PickShot { mode: PickMode::Area, hint: None, max_size: None }, "an area unless asked otherwise");
        let req: Request = serde_json::from_str(r#"{"op":"screenshot","region":{"x":0,"y":0,"w":100,"h":50}}"#).unwrap();
        assert!(matches!(req, Request::Screenshot { region: Some(Frame { w: 100.0, .. }), .. }));
        let shot = Screenshot::inline(1, 1, b"png");
        assert_eq!(
            String::from_utf8(to_line(&Message::Screenshot(shot.clone()))).unwrap(),
            "{\"kind\":\"screenshot\",\"width\":1,\"height\":1,\"png\":\"cG5n\"}\n"
        );
        assert_eq!(shot.png_bytes().unwrap().unwrap(), b"png");
    }
}
