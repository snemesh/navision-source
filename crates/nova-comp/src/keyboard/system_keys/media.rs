// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which player a media key (⏮ ⏯ ⏭) drives: the one the top bar's music
//! capsule shows while the music is on ([`crate::top_bar::media`]), so the keys and
//! the capsule never disagree; else `nova-sysd`'s own choice. The glass
//! indicator shows the player the key went to.

use crate::{chrome::hud::HudKind, state::NovaState};
use nova_media::Act;
use nova_system::{Change, Playback};

/// Where a media key goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    /// The capsule's player, by its `nova-mediad` id.
    Capsule(u64),
    /// `nova-sysd`, which picks a player itself.
    System,
}

/// The capsule's player while the music is on and shows one, else `nova-sysd`.
fn route(music_bar: bool, shown: Option<u64>) -> Route {
    match shown {
        Some(id) if music_bar => Route::Capsule(id),
        _ => Route::System,
    }
}

/// The key as `nova-mediad` asks it of a player.
fn act(playback: Playback) -> Act {
    match playback {
        Playback::PlayPause => Act::PlayPause,
        Playback::Play => Act::Play,
        Playback::Pause => Act::Pause,
        Playback::Stop => Act::Stop,
        Playback::Next => Act::Next,
        Playback::Previous => Act::Previous,
    }
}

/// Whether the player plays once it obeys `playback`, playing now or not;
/// `None`: a skip, which leaves it as it is.
fn after(playback: Playback, playing: bool) -> Option<bool> {
    match playback {
        Playback::PlayPause => Some(!playing),
        Playback::Play => Some(true),
        Playback::Pause | Playback::Stop => Some(false),
        Playback::Next | Playback::Previous => None,
    }
}

impl NovaState {
    /// A media key went down.
    pub(super) fn media_key(&mut self, playback: Playback) {
        let shown = self.media.shown().map(|p| (p.id, p.playing()));
        if let Route::Capsule(id) = route(self.settings.music_bar(), shown.map(|(id, _)| id)) {
            if self.media.act(id, act(playback)) {
                // A quick second ⏯ before the player tells the first: from what the first asked.
                let asked = match self.shell.hud().as_ref().map(|h| h.kind()) {
                    Some(HudKind::Music { id: was, playing: Some(p), .. }) if was == id => Some(p),
                    _ => None,
                };
                let playing = asked.or(shown.map(|(_, p)| p)).unwrap_or(false);
                self.hud(HudKind::Music { key: playback, id, playing: after(playback, playing) });
                return;
            }
        }
        self.system_set(Change::Media(playback));
        self.hud(HudKind::Media(playback));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_follow_the_capsule_while_the_music_is_on() {
        assert_eq!(route(true, Some(7)), Route::Capsule(7));
        assert_eq!(route(true, None), Route::System, "no player in the bar: nova-sysd's choice");
        assert_eq!(route(false, Some(7)), Route::System, "the music is off");
        assert_eq!(route(false, None), Route::System);
    }

    #[test]
    fn each_key_is_its_mpris_act() {
        assert_eq!(act(Playback::PlayPause), Act::PlayPause);
        assert_eq!(act(Playback::Next), Act::Next);
        assert_eq!(act(Playback::Previous), Act::Previous);
        assert_eq!(act(Playback::Stop), Act::Stop);
    }

    #[test]
    fn play_and_pause_say_what_comes_skips_do_not() {
        assert_eq!(after(Playback::PlayPause, true), Some(false));
        assert_eq!(after(Playback::PlayPause, false), Some(true));
        assert_eq!(after(Playback::Play, true), Some(true));
        assert_eq!(after(Playback::Stop, true), Some(false));
        assert_eq!(after(Playback::Next, true), None);
    }
}
