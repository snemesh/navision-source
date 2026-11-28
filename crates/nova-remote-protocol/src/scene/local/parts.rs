// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The parts of the shell a client draws itself through one path, each
//! with a model of its own (a new part is a new [`Part`], a [`Model`] of
//! its own in a file beside this one, and a flag in [`super::Draws`]):
//! the frame says where each part's prims go among its pieces
//! ([`Slot`]) and brings a part's model only when it changed. The dock and
//! the dragged window came first and keep their own fields
//! ([`super::Dock`], [`super::Moving`]).

use super::menus::MenusModel;
use super::bar::BarModel;
use super::hud::HudModel;
use super::notice::NoticeModel;
use super::lock::LockModel;
use super::orb::OrbModel;
use super::password::PasswordModel;
use super::command::CommandModel;
use super::control::ControlModel;
use super::shot::ShotModel;
use super::toast::ToastModel;
use super::windows::WindowsModel;
use crate::scene::BitmapRef;
use serde::{Deserialize, Serialize};

/// A part of the shell the client draws itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Part {
    /// The toast over the dock ([`ToastModel`]).
    Toast,
    /// The menus and popovers ([`MenusModel`]).
    Menus,
    /// The top bar ([`BarModel`]).
    Bar,
    /// The indicator of a key that changed the system ([`HudModel`]).
    Hud,
    /// The windows ([`WindowsModel`]).
    Windows,
    /// The Помощник's banner at the top right ([`NoticeModel`]).
    Notice,
    /// The control centre ([`ControlModel`]).
    Control,
    /// The command bar ([`CommandModel`]).
    Command,
    /// The screenshot overlay ([`ShotModel`]).
    Shot,
    /// The Wi‑Fi password window ([`PasswordModel`]).
    Password,
    /// The dictation orb ([`OrbModel`]).
    Orb,
    /// The lock screen ([`LockModel`]).
    Lock,
}

/// Where a part's prims go in a frame: before the piece at `at` of the
/// frame's list (they are not in it), or at the end. A part with no slot
/// in a frame is not drawn on that screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot {
    pub part: Part,
    pub at: u32,
}

/// What a part shows, sent only when it changed; the client keeps the last.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Model {
    Toast(ToastModel),
    Menus(MenusModel),
    Bar(Box<BarModel>),
    Hud(HudModel),
    Windows(Box<WindowsModel>),
    Notice(NoticeModel),
    Control(Box<ControlModel>),
    Command(Box<CommandModel>),
    Shot(Box<ShotModel>),
    Password(PasswordModel),
    Lock(Box<LockModel>),
    Orb(Box<OrbModel>),
}

impl Model {
    /// The part this is the model of.
    pub fn part(&self) -> Part {
        match self {
            Model::Toast(_) => Part::Toast,
            Model::Menus(_) => Part::Menus,
            Model::Bar(_) => Part::Bar,
            Model::Hud(_) => Part::Hud,
            Model::Windows(_) => Part::Windows,
            Model::Notice(_) => Part::Notice,
            Model::Control(_) => Part::Control,
            Model::Command(_) => Part::Command,
            Model::Shot(_) => Part::Shot,
            Model::Password(_) => Part::Password,
            Model::Lock(_) => Part::Lock,
            Model::Orb(_) => Part::Orb,
        }
    }

    /// The pictures it shows, in order, for the server to name by their
    /// hashes (`None` until it does): icons the client fetches as blobs.
    pub fn pictures_mut(&mut self) -> Vec<&mut Option<BitmapRef>> {
        match self {
            Model::Toast(_) | Model::Hud(_) | Model::Windows(_) | Model::Notice(_) => Vec::new(),
            Model::Menus(menus) => menus.pictures_mut(),
            Model::Bar(bar) => bar.pictures_mut(),
            Model::Control(_) | Model::Shot(_) | Model::Password(_) | Model::Lock(_) | Model::Orb(_) => Vec::new(),
            Model::Command(bar) => bar.pictures_mut(),
        }
    }
}
