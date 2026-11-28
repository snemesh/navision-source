// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Телефон: phone access to this computer for the «Navision Connect» app — whether it is on and where it listens,
//! a pairing code for chosen projects, the paired phones. The page is the Settings window's own (as Диспетчер's): the
//! window asks the root authority `nova-phone-authd` and writes the access file on its worker; the compositor only
//! names the section. Facts here, words and tone in `nova-shell-ui`.
use serde::{Deserialize, Serialize};

/// Whether phone access is on (`~/.config/nova/phone.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Access {
    #[default]
    Checking,
    Off,
    /// On, at these addresses (`IP:port`).
    On(Vec<String>),
}

/// The root authority on the system bus.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Service {
    #[default]
    Checking,
    Ready,
    /// Not installed or not running: nothing can be paired or listed. The page offers to install it
    /// ([`PhoneAction::Install`], and «Доступ с телефона» switched on does the same).
    Missing,
    /// `scripts/install-phone` of the installed release runs through `nova-sudo`: the password window asks the
    /// person, then the page reads the service again.
    Installing,
    /// It answered with an error: what it said.
    Trouble(String),
}

/// A project of NovaOS that a phone may be granted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pick {
    pub id: String,
    pub name: String,
    pub chosen: bool,
}

/// The pairing code on the page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Code {
    #[default]
    None,
    /// The authority is making the offer.
    Asking,
    /// The QR to scan: `size`×`size` modules, row by row (dark is `true`), and how long it still holds.
    Shown { size: u32, modules: Vec<bool>, left: u32, of: u32 },
    /// The offer was not made: why, in the user's words.
    Failed(String),
}

/// A paired phone as the registry has it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Phone {
    /// The device id in hex: what «Отозвать» names.
    pub device: String,
    /// Its granted projects, by name where NovaOS knows it.
    pub projects: Vec<String>,
    pub say: bool,
    pub decide: bool,
}

impl Phone {
    /// The device id as a person tells phones apart: its first eight hex digits in pairs.
    pub fn short(&self) -> String {
        let head: String = self.device.chars().take(8).collect();
        head.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join(" ")
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneModel {
    #[serde(default)]
    pub access: Access,
    #[serde(default)]
    pub service: Service,
    /// The projects to choose from; `None` while they are read.
    #[serde(default)]
    pub projects: Option<Vec<Pick>>,
    /// Why the projects could not be read.
    #[serde(default)]
    pub projects_note: Option<String>,
    /// «Может писать»: the phone may send messages (say).
    #[serde(default)]
    pub say: bool,
    /// «Может отвечать на вопросы»: the phone may answer the agents' questions and permissions (decide). Off unless
    /// the person turns it on; given only if the phone brings a decision key and the person allows it in the
    /// protected window.
    #[serde(default)]
    pub decide: bool,
    #[serde(default)]
    pub code: Code,
    #[serde(default)]
    pub phones: Vec<Phone>,
    /// The phone «Отозвать» asks about, by its place in `phones`.
    #[serde(default)]
    pub confirm: Option<usize>,
    /// What the last change came to (access written, a phone revoked, a failure), once.
    #[serde(default)]
    pub note: Option<String>,
}

impl PhoneModel {
    /// The projects chosen for the code.
    pub fn chosen(&self) -> Vec<String> {
        self.projects.iter().flatten().filter(|p| p.chosen).map(|p| p.id.clone()).collect()
    }

    /// «Подключить телефон» can make a code: the service answers, access is on and a project is chosen.
    pub fn can_connect(&self) -> bool {
        self.service == Service::Ready && matches!(self.access, Access::On(_)) && !self.chosen().is_empty() && self.code != Code::Asking
    }
}

/// What the page's controls do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PhoneAction {
    /// «Доступ с телефона» on or off. On while the service is [`Service::Missing`] installs it first.
    Access(bool),
    /// «Установить» under «Служба телефона не установлена»: the service installed from the release, with the
    /// owner's password in NovaOS's window (access already on, or a retry).
    Install,
    /// A project chosen or not, by its place.
    Project(usize),
    /// «Может писать».
    Say,
    /// «Может отвечать на вопросы».
    Decide,
    /// «Подключить телефон»: a new code.
    Connect,
    /// The code put away.
    CloseCode,
    /// «Отозвать» of the phone at this place: asks first.
    Revoke(usize),
    /// The answer to that question.
    RevokeYes,
    RevokeNo,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_needs_the_service_access_and_a_project() {
        let picks = vec![Pick { id: "a".into(), name: "A".into(), chosen: true }, Pick { id: "b".into(), name: "B".into(), chosen: false }];
        let ready = PhoneModel { access: Access::On(vec!["192.0.2.36:47811".into()]), service: Service::Ready, projects: Some(picks), ..Default::default() };
        assert_eq!(ready.chosen(), ["a"]);
        assert!(ready.can_connect());
        assert!(!PhoneModel { service: Service::Missing, ..ready.clone() }.can_connect(), "no service: no code");
        assert!(!PhoneModel { access: Access::Off, ..ready.clone() }.can_connect(), "access off: the phone could not reach it");
        assert!(!PhoneModel { projects: Some(Vec::new()), ..ready.clone() }.can_connect(), "nothing to grant");
        assert!(!PhoneModel { code: Code::Asking, ..ready }.can_connect(), "one offer at a time");
    }

    #[test]
    fn a_phone_is_told_by_the_head_of_its_id_and_an_older_model_reads() {
        assert_eq!(Phone { device: "a1b2c3d4e5f6".into(), ..Default::default() }.short(), "a1b2 c3d4");
        let old: PhoneModel = serde_json::from_str("{}").unwrap();
        assert_eq!(old, PhoneModel::default());
    }
}
