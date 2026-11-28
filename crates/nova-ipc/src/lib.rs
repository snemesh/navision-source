// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The control protocol of the NovaOS compositor: the seam through which
//! `nova-ctl`, scripts and System Brain's agents see and manage windows.
//!
//! JSON lines over a Unix socket ([`socket_path`]). A client writes one
//! [`Request`] per line; every request gets exactly one reply line, in
//! order: a [`Message`] other than [`Message::Event`]. After
//! [`Request::Subscribe`] the compositor also pushes [`Message::Event`]
//! lines whenever windows or workspaces change, in between the replies.
//!
//! Workspaces are numbered from 1, as on the top bar and in
//! `NOVA_WORKSPACE`. Every monitor (output) has workspaces of its own;
//! requests about workspaces act on the active output, the one the user
//! works on. Frames are the windows' outer frames (title bar included) in
//! logical pixels of the space all outputs share ([`OutputInfo::x`]).
//!
//! ```text
//! → {"op":"version"}
//! ← {"kind":"version","protocol":1,"compositor":"0.1.0"}
//! → {"op":"windows"}
//! ← {"kind":"windows","windows":[{"id":1,"title":"~","app_id":"foot","workspace":1,
//!     "frame":{"x":560.0,"y":208.0,"w":800.0,"h":600.0},"focused":true,"maximized":false,"builtin":false}]}
//! → {"op":"move_to_workspace","id":1,"workspace":2}
//! ← {"kind":"ok"}
//! → {"op":"focus","id":9}
//! ← {"kind":"error","message":"no window 9"}
//! → {"op":"set_shortcut","action":"terminal","chords":["Super+Enter"]}
//! ← {"kind":"ok"}
//! → {"op":"set_system","change":{"volume":40}}
//! ← {"kind":"ok"}
//! → {"op":"screenshot","window":1}
//! ← {"kind":"screenshot","width":2276,"height":1094,"png":"iVBORw0KGgo…"}
//! ```
//!
//! Within one [`PROTOCOL`] version requests, events and fields may be
//! added: clients ignore fields and events they do not know
//! ([`Event::Unknown`]), the compositor answers an unknown request with an
//! error. An incompatible change bumps the version.

mod client;
mod desk;
mod event;
mod hands;
mod info;
mod line;
mod listen;
mod look;
mod media;
mod path;
mod record;
mod reply;
mod request;
mod restart;
mod stand;
mod starting;
mod tray;
mod voice;
mod wait;

pub use client::{Client, Error, GestureOutcome, ProfileState};
pub use desk::{agent_desk_socket, agent_desk_wayland, DeskAction, DeskInfo};
pub use starting::{wait_ready, wait_starting, NotReady, START_PATIENCE};
pub use stand::{stand_app_id, stand_name, stand_socket, stand_title, stand_wayland};
pub use event::Event;
pub use hands::{Button, Gesture, KeyStep, Pace, Point, Size, DEFAULT_QUIET_MS, DEFAULT_SETTLE_TIMEOUT_MS};
pub use info::{AppInfo, RemovalInfo, CommandAnswerInfo, CommandRowInfo, Frame, ModeInfo, OutputInfo, ShortcutInfo, ShortcutTable, WindowInfo, WorkspaceInfo};
pub use line::{to_line, MAX_LINE};
pub use listen::{private_dirs, Listener};
pub use look::{Bar, Dock, Theme};
pub use media::{find_player, MediaAct, MediaCan, MediaInfo, MediaPlayer, MediaRating, MediaStatus};
pub use path::{agent_dir, agent_dir_for, agent_dir_in, socket_in, socket_path, socket_path_for, AGENT_CONTROL, AGENT_WAYLAND, DESKTOP_WAYLAND, REMOTE_WAYLAND};
pub use record::{RecordVideo, Recorded, RecordedVideo, DEFAULT_RECORD_FPS, DEFAULT_RECORD_SIZE};
pub use reply::{Message, Screenshot, ShellHit};
pub use request::{CommandKey, ControlKey, PickMode, Request, ShotKind};
pub use restart::{RestartAct, RestartInfo};
pub use tray::{describe_menu, find_line, find_tray, TrayAct, TrayInfo, TrayMenu, TrayMenuItem, TrayStatus, TrayToggle};
pub use voice::{ListenMode, ListenState, SpeechEnd, SpeechPriority, SpeechStatus, VoiceInfo};

/// Settings as data: sections, their models and their controls' actions.
pub use nova_settings::{AccountsAction, SectionId, SectionModel, SettingKey, SettingsAction, SliderKey};

/// The system state and its changes, as `nova-sysd` reports and makes them.
pub use nova_system::{BluetoothSet, Change as SystemChange, FocusMode, HeadsetSet, MicSide, NoiseMode, Origin, Package, SystemState};

/// Version of this protocol, reported by [`Request::Version`].
pub const PROTOCOL: u32 = 1;
