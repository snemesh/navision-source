// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The frame statistics turned on and off from the socket
//! ([`nova_ipc::Request::Profile`]): `NOVA_PROFILE` is set at login, so a
//! live monitor's pace is measured by asking.

use super::{Answer, Asker, Handler};
use crate::{frame::profile::FrameStats, state::NovaState};
use nova_ipc::{Message, Request};

/// What the switch needs of the compositor.
pub(crate) trait FrameStatsSwitch {
    /// Turn the statistics on or off (`Some`), or leave them: whether they
    /// are on now, and the last line logged. `whole`: on in one period,
    /// which turning them off ends and logs.
    fn frame_stats(&mut self, on: Option<bool>, whole: bool) -> (bool, Option<String>);
    /// The look's level the frames chose ([`crate::frame::quality`]).
    fn quality(&self) -> &'static str;
}

pub(crate) struct Profile;

impl<S: FrameStatsSwitch> Handler<S> for Profile {
    fn name(&self) -> &'static str {
        "profile"
    }

    fn takes(&self, req: &Request) -> bool {
        matches!(req, Request::Profile { .. })
    }

    fn handle(&self, state: &mut S, _: Asker, req: Request) -> Answer {
        match req {
            Request::Profile { on, whole } => {
                let (on, last) = state.frame_stats(on, whole);
                Answer::Now(Message::Profile { on, last, quality: Some(state.quality().to_string()) })
            }
            _ => Answer::error("not a request about frame statistics"),
        }
    }
}

impl FrameStatsSwitch for NovaState {
    fn frame_stats(&mut self, on: Option<bool>, whole: bool) -> (bool, Option<String>) {
        match on {
            // Turned on again it keeps counting the period under way.
            Some(true) if self.frame.profile().is_none() => {
                self.frame.set_profile(Some(if whole { FrameStats::start_whole() } else { FrameStats::start() }));
            }
            Some(false) => {
                if let Some(report) = self.frame.set_profile(None).and_then(|stats| stats.finish(std::time::Instant::now())) {
                    tracing::info!("frame stats {report}");
                    self.frame.set_profile_last(format!("frame stats {report}"));
                }
            }
            _ => {}
        }
        (self.frame.profile().is_some(), self.frame.profile_last().map(str::to_owned))
    }

    fn quality(&self) -> &'static str {
        self.frame.quality().level().name()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Door;

    #[derive(Default)]
    struct Fake(bool, Vec<Option<bool>>);

    impl FrameStatsSwitch for Fake {
        fn frame_stats(&mut self, on: Option<bool>, _whole: bool) -> (bool, Option<String>) {
            self.1.push(on);
            self.0 = on.unwrap_or(self.0);
            (self.0, self.0.then(|| "frame stats …".to_string()))
        }

        fn quality(&self) -> &'static str {
            "full"
        }
    }

    #[test]
    fn it_switches_and_tells() {
        let asker = Asker { id: 1, door: Door::Agent };
        let mut fake = Fake::default();
        assert_eq!(Profile.handle(&mut fake, asker, Request::Profile { on: None, whole: false }), Answer::Now(Message::Profile { on: false, last: None, quality: Some("full".into()) }));
        assert_eq!(Profile.handle(&mut fake, asker, Request::Profile { on: Some(true), whole: false }), Answer::Now(Message::Profile { on: true, last: Some("frame stats …".into()), quality: Some("full".into()) }));
        assert_eq!(fake.1, [None, Some(true)]);
    }
}
