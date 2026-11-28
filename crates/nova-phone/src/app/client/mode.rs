// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Dispatcher's permission mode from the phone: read it, then switch it from exactly what was read, with one
//! click as on the desktop (docs/phone/b2-manage.md).
use super::*;

/// The mode of one Dispatcher as a verified `Mode` answer states it: it exists only from [`mode()`](mode()), never built by the
/// caller, so a switch names the `from` the owner said and offers only what its CLI offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Current { target: Target, mode: Mode, offered: Vec<Mode> }

impl Current {
    pub fn target(&self) -> &Target { &self.target }
    /// The mode in force.
    pub fn mode(&self) -> Mode { self.mode }
    /// The modes the session's CLI offers, in the desktop menu's order.
    pub fn offered(&self) -> &[Mode] { &self.offered }
}

/// Reads the mode of the Dispatcher `target` on one fresh connection: `Ok(Ok(current))`, or the owner's typed refusal
/// (`Forbidden`: not a Dispatcher of that project; `Unsupported`: an owner that serves no modes).
pub fn mode(device: &Device, signer: &dyn Signer, fresh: &mut dyn Fresh, conn: &mut dyn Connection, target: &Target)
    -> Done<std::result::Result<Current, crate::ErrorCode>> {
    match call(device, signer, fresh, conn, &Intent::Mode { target: target.clone() })?.document.payload {
        Payload::Result { body: ResultBody::Mode { target, mode, offered }, .. } => Ok(Ok(Current { target, mode, offered })),
        Payload::Result { body: ResultBody::Error(code), .. } => Ok(Err(code)),
        _ => Err(Error::Rejected("not an answer to a mode read")),
    }
}

/// Switches the Dispatcher of `current` to `to` on one fresh connection.
///
/// The request key signs the intent and the proof, as for any other action: the phone asks the person nothing the
/// desktop's one click does not. `Conflict`: the mode changed since it was read (read again). A transport failure
/// after the proof leaves the outcome unknown: call again with the SAME `message`, never a new one.
pub fn set_mode(device: &Device, signer: &dyn Signer, fresh: &mut dyn Fresh, conn: &mut dyn Connection, current: &Current, to: Mode,
    message: [u8; 16]) -> Done<Decided> {
    if to == current.mode || !current.offered.contains(&to) { return Err(Error::Rejected("this session does not offer that switch")); }
    let intent = Intent::SetMode { target: current.target.clone(), from: current.mode, to, message };
    match answered(device, signer, fresh, conn, &intent, None)?.document.payload {
        Payload::Receipt { outcome, .. } => Ok(Decided::Receipt(outcome)),
        Payload::Result { body: ResultBody::Error(code), .. } => Ok(Decided::Owner(code)),
        _ => Err(Error::Rejected("not an answer to a mode switch")),
    }
}
