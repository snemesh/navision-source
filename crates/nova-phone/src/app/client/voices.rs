// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The computer's voices from the phone (docs/phone/b2-voices.md): what its talk speaks with now and what else its
//! provider has, for the person to choose the voice of what the phone speaks itself.
use super::*;

/// The owner's answer: the voice in force, the provider's voices in its order, and whether these are all of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Voices { pub spoken: Spoken, pub voices: Vec<VoiceRow>, pub complete: bool }

/// Asks for the computer's voices on one fresh connection: `Ok(Ok(voices))`, or the owner's typed refusal
/// (`Unsupported`: the computer's voice is not one the phone can speak with; `Unavailable`: its provider gave no list
/// now, asking again may). An owner of before ends the connection before its challenge: a transport error.
pub fn voices(device: &Device, signer: &dyn Signer, fresh: &mut dyn Fresh, conn: &mut dyn Connection)
    -> Done<std::result::Result<Voices, crate::ErrorCode>> {
    match call(device, signer, fresh, conn, &Intent::Voices)?.document.payload {
        Payload::Result { body: ResultBody::Voices { spoken, voices, complete }, .. } => Ok(Ok(Voices { spoken, voices, complete })),
        Payload::Result { body: ResultBody::Error(code), .. } => Ok(Err(code)),
        _ => Err(Error::Rejected("not an answer to the voices")),
    }
}
