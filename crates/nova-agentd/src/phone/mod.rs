// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Explicit isolated test door; authentication and delivery receipts live at agentd.
pub(crate) mod authority;
mod control;
mod held;
pub(crate) mod store;
mod ledger;
#[cfg(test)]
pub(crate) mod d1_fixture;
// The production owner: compiled for its tests and with the feature `phone-owner`, which links it into the daemon.
#[cfg(any(test, feature = "phone-owner"))]
mod owner;

/// Phone access of the production owner, if the user switched it on (`owner::start`).
#[cfg(feature = "phone-owner")]
pub(crate) fn start_owner(hub: Sender<Msg>, journals: PathBuf) { owner::start::start(hub, journals) }

/// Phone access brought to what the user's file names now (`owner::start::access`), for Настройки → Телефон: waits
/// for the person's answer about the owner's keys, so a client's thread calls it, never the actor.
#[cfg(feature = "phone-owner")]
pub(crate) fn access(hub: &Sender<Msg>, journals: &std::path::Path) -> nova_agent::phone_access::Access {
    owner::start::access(hub.clone(), journals.to_owned())
}

/// A build without the owner has no phone access to bring up.
#[cfg(not(feature = "phone-owner"))]
pub(crate) fn access(_: &Sender<Msg>, _: &std::path::Path) -> nova_agent::phone_access::Access {
    nova_agent::phone_access::Access::Failed { why: "this build of nova-agentd has no phone owner".into() }
}

/// `nova-agentd phone-pair|phone-devices|phone-revoke …` (`owner::cli`).
#[cfg(feature = "phone-owner")]
pub(crate) fn command(name: &str, args: &[String]) -> std::process::ExitCode { owner::cli::run(name, args) }
// What the owner serves for profile 1 (reads, cursors, Watch), shared by the production owner and the test owner.
#[cfg(any(test, feature = "phone-owner"))]
pub(crate) mod serve;
#[cfg(test)]
pub(crate) use ledger::{admitted, Receipt};
mod session;
mod projection;

use crate::{actor::Msg, server::Client};
use nova_agent::wire::{Message, Request};
use nova_phone::ErrorCode;
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::{Arc, Mutex, mpsc::{self, Sender}}};

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Device {
    pub device_id: String,
    pub capability: String,
    pub projects: Vec<String>,
    #[serde(default)]
    pub revoked: bool,
    #[serde(default)]
    pub allow_say: bool,
}

pub struct Config {
    pub socket: PathBuf,
    pub registry: PathBuf,
    pub initialize: bool,
    pub recover: bool,
    pub checkpoint: Option<PathBuf>,
}

pub struct Door {
    registry: PathBuf,
    state: PathBuf,
    hub: Sender<Msg>,
    deliveries: Mutex<()>,
    authority: Arc<authority::Authority>,
}

impl Door {
    fn device(&self, id: &str, capability: &str) -> Result<Device, ErrorCode> {
        let bytes = std::fs::read(&self.registry).map_err(|_| ErrorCode::Unauthorized)?;
        let devices: Vec<Device> = serde_json::from_slice(&bytes).map_err(|_| ErrorCode::Unauthorized)?;
        let imported = devices.into_iter().find(|d| d.device_id == id && d.capability == capability && !d.revoked)
            .ok_or(ErrorCode::Unauthorized)?;
        self.authority.current(imported).map_err(|_| ErrorCode::Unauthorized)
    }

    fn ask(&self, client: &Client, project: &str, req: Request) -> Result<Message, ErrorCode> {
        let (reply, rx) = mpsc::channel();
        self.hub.send(Msg::Phone { client: client.clone(), project: project.into(), req, reply, permit: client.phone.clone().ok_or(ErrorCode::Unauthorized)? })
            .map_err(|_| ErrorCode::Unavailable)?;
        match rx.recv().map_err(|_| ErrorCode::Unavailable)? {
            Message::Error { .. } => Err(ErrorCode::Forbidden),
            answer => Ok(answer),
        }
    }
}

pub fn serve(config: Config, hub: Sender<Msg>, state: PathBuf) -> Result<(), String> {
    let store = Arc::new(store::Store::open_mode(state.join("phone-authority"), config.initialize, config.checkpoint, config.recover)
        .map_err(|e| format!("isolated phone authority store: {e}"))?);
    let authority = Arc::new(authority::Authority::with_store(store).map_err(|e| e.to_string())?);
    let listener = crate::doors::Doors::bind(&config.socket)?;
    let door = Arc::new(Door { registry: config.registry, state, hub, deliveries: Mutex::new(()), authority });
    control::serve(config.socket.with_extension("control"), door.clone())?;
    std::thread::Builder::new().name("nova-agentd-test-phone".into()).spawn(move || {
        for stream in listener.incoming().flatten() {
            let door = door.clone();
            let _ = std::thread::Builder::new().name("nova-agentd-phone-client".into())
                .spawn(move || session::serve(stream, door));
        }
    }).map(drop).map_err(|e| e.to_string())
}
