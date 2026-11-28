// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Music on the control socket: the session's players, and what an agent
//! does to one — the capsule's buttons, with the same result on screen.

use crate::state::NovaState;
use nova_ipc::{MediaAct, MediaInfo, Message, Request};
use nova_media::Act;
use std::time::Instant;

/// What the service is told for `act` on `p`; `None`: the compositor
/// does it itself (the window, the bar's choice).
fn tell(act: MediaAct) -> Option<Act> {
    Some(match act {
        MediaAct::PlayPause => Act::PlayPause,
        MediaAct::Play => Act::Play,
        MediaAct::Pause => Act::Pause,
        MediaAct::Stop => Act::Stop,
        MediaAct::Next => Act::Next,
        MediaAct::Previous => Act::Previous,
        MediaAct::Seek { seconds } => Act::Seek { offset: (seconds * 1e6) as i64 },
        MediaAct::SetPosition { seconds } => Act::SetPosition { position: (seconds.max(0.0) * 1e6) as i64 },
        MediaAct::Volume { percent } => Act::Volume { volume: f64::from(percent.min(100)) / 100.0 },
        MediaAct::Like => Act::Like,
        MediaAct::Dislike => Act::Dislike,
        MediaAct::Open | MediaAct::Pick => return None,
    })
}

/// Why `act` cannot be done to `p`, if it cannot.
fn refused(p: &nova_media::Player, act: MediaAct) -> Option<&'static str> {
    let can = p.can;
    let ok = match act {
        MediaAct::PlayPause => can.play || can.pause,
        MediaAct::Play => can.play,
        MediaAct::Pause => can.pause,
        MediaAct::Stop | MediaAct::Open | MediaAct::Pick => true,
        MediaAct::Next => can.next,
        MediaAct::Previous => can.previous,
        MediaAct::Seek { .. } | MediaAct::SetPosition { .. } => can.seek,
        MediaAct::Volume { .. } => can.volume,
        MediaAct::Like | MediaAct::Dislike => p.rating.is_some(),
    };
    (!ok).then_some("плеер этого не умеет")
}

impl NovaState {
    /// [`Request::Media`], [`Request::MediaAction`] and [`Request::SetMusicBar`].
    pub(crate) fn ipc_media(&mut self, req: Request) -> Message {
        let error = |message: String| Message::Error { message };
        let (player, act) = match req {
            Request::Media => return Message::Media { players: self.media_infos(), on: self.settings.music_bar() },
            Request::SetMusicBar { on } => {
                if on != self.settings.music_bar() {
                    self.toggle_setting(nova_shell_ui::SettingKey::MusicBar);
                }
                return Message::Ok;
            }
            Request::MediaAction { player, action } => (player, action),
            _ => return error("not a media request".into()),
        };
        if !self.settings.music_bar() {
            return error("управление музыкой выключено (Настройки → Стол и Док)".into());
        }
        let found = match player {
            Some(id) => self.media.link.player(id),
            None => self.media.shown(),
        };
        let Some(p) = found.cloned() else {
            return error(match player {
                Some(id) => format!("нет плеера {id}"),
                None => "музыка не играет: ни один плеер не показан в панели".into(),
            });
        };
        if let Some(why) = refused(&p, act) {
            return error(format!("{}: {why}", if p.name.is_empty() { &p.bus } else { &p.name }));
        }
        match tell(act) {
            Some(act) => {
                self.media.link.act(p.id, act);
            }
            None if act == MediaAct::Open => self.music_open(Some(p.id)),
            None => self.music_action(nova_shell_ui::MusicAction::Pick(p.id)),
        }
        Message::Ok
    }

    fn media_infos(&self) -> Vec<MediaInfo> {
        let shown = self.media.shown().map(|p| p.id);
        let now = Instant::now();
        self.media
            .link
            .players()
            .iter()
            .map(|p| {
                let elapsed = self.media.link.told(p.id).map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f64());
                let player = nova_media::Player { position: nova_media::position_after(p, elapsed), ..p.clone() };
                MediaInfo { player, shown: shown == Some(p.id) }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_media::{Can, Player};

    #[test]
    fn acts_are_told_in_the_services_units() {
        assert_eq!(tell(MediaAct::Seek { seconds: -10.0 }), Some(Act::Seek { offset: -10_000_000 }));
        assert_eq!(tell(MediaAct::SetPosition { seconds: -3.0 }), Some(Act::SetPosition { position: 0 }));
        assert_eq!(tell(MediaAct::Volume { percent: 150 }), Some(Act::Volume { volume: 1.0 }));
        assert_eq!(tell(MediaAct::Open), None);
    }

    #[test]
    fn what_the_player_cannot_do_is_refused() {
        let p = Player { can: Can { play: true, ..Default::default() }, ..Default::default() };
        assert_eq!(refused(&p, MediaAct::Play), None);
        assert_eq!(refused(&p, MediaAct::PlayPause), None);
        assert!(refused(&p, MediaAct::Next).is_some());
        assert!(refused(&p, MediaAct::SetPosition { seconds: 1.0 }).is_some());
        assert!(refused(&p, MediaAct::Like).is_some(), "no ratings: no 👍");
        assert_eq!(refused(&Player { rating: Some(nova_media::Rating::Indifferent), ..p.clone() }, MediaAct::Dislike), None);
        assert_eq!(refused(&p, MediaAct::Open), None);
    }
}
