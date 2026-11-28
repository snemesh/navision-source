// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The voice: speech, its voices and status, who hears dictation, and listening
//! (`crate::voice::service`). A list of voices may come later.

use super::{Answer, Asker, Handler};
use crate::state::NovaState;
use nova_ipc::{Message, Request};

/// What the voice's requests need of the compositor.
pub(crate) trait Speech {
    /// The reply, `None` when it comes later, or why not.
    fn voice_request(&mut self, asker: Asker, req: Request) -> Result<Option<Message>, String>;
}

pub(crate) struct Voice;

impl<S: Speech> Handler<S> for Voice {
    fn name(&self) -> &'static str {
        "voice"
    }

    fn takes(&self, req: &Request) -> bool {
        use Request as R;
        matches!(req, R::Speak { .. } | R::StopSpeech { .. } | R::HoldSpeech { .. } | R::Voices | R::SpeechStatus | R::SetVoiceInput { .. } | R::Listen { .. })
    }

    fn handle(&self, state: &mut S, asker: Asker, req: Request) -> Answer {
        state.voice_request(asker, req).map_or_else(Answer::error, Answer::now_or_later)
    }
}

impl Speech for NovaState {
    fn voice_request(&mut self, asker: Asker, req: Request) -> Result<Option<Message>, String> {
        self.ipc_voice(asker.id, req)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Door;

    struct Fake;

    impl Speech for Fake {
        fn voice_request(&mut self, _: Asker, req: Request) -> Result<Option<Message>, String> {
            match req {
                Request::Voices => Ok(None),
                Request::SpeechStatus => Err("no voice".into()),
                _ => Ok(Some(Message::Ok)),
            }
        }
    }

    #[test]
    fn a_list_of_voices_may_come_later() {
        let asker = Asker { id: 1, door: Door::Own };
        assert_eq!(Voice.handle(&mut Fake, asker, Request::Voices), Answer::Later);
        assert_eq!(Voice.handle(&mut Fake, asker, Request::SpeechStatus), Answer::error("no voice"));
        assert_eq!(Voice.handle(&mut Fake, asker, Request::StopSpeech { utterance: None }), Answer::Now(Message::Ok));
    }
}
