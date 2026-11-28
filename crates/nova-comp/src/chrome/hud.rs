// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The glass indicator of a key that changed the system — the volume, the
//! brightness, the player — under the right pill, as macOS shows it: what
//! a key changed and what the indicator says of it; how it comes in, stays
//! and fades is [`nova_shell_live::Hud`]. Frames are due only while it
//! moves; the start of its fade is one deadline. A media key that went to
//! the top bar's player shows that player ([`music_look`]), one that went
//! to `nova-sysd` shows its.

use crate::frame::clock::Redraw;
use crate::{frame::clock::Motion, state::NovaState};
use nova_media::Player;
use nova_paint::Icon;
use nova_system::{Playback, SystemState};
use std::time::Instant;

/// What a key changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudKind {
    Volume,
    Brightness,
    /// A media key `nova-sysd` did.
    Media(Playback),
    /// A media key the top bar's player `id` got (`nova-mediad`'s);
    /// `playing`: what a play or pause key asked of it, shown before the
    /// player tells it.
    Music { key: Playback, id: u64, playing: Option<bool> },
    /// «Не беспокоить» switched on (`true`) or off.
    Focus(bool),
}

/// What the indicator says: its icon, a line, a second line, the value at
/// the right end, and the bar (0 to 1) unless it has none.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub icon: Icon,
    pub label: String,
    pub detail: String,
    pub value: String,
    pub level: Option<f32>,
    /// The bar shows faint: the sound is off, the level stays.
    pub faint: bool,
}

/// The speaker as loud as `volume`.
fn speaker(volume: u8, muted: bool) -> Icon {
    match volume {
        _ if muted => Icon::VolumeOff,
        0 => Icon::VolumeNone,
        1..=33 => Icon::VolumeLow,
        _ => Icon::Volume,
    }
}

/// What the indicator of `kind` says of `state`; `soft`: the brightness
/// NovaOS dims the frame to when no monitor answers DDC/CI. `None` while
/// the value is not known yet.
pub fn look(kind: HudKind, state: &SystemState, soft: Option<u8>) -> Option<Look> {
    let level = |v: u8| Some(f32::from(v.min(100)) / 100.0);
    match kind {
        HudKind::Volume => {
            let s = state.sound.ready()?;
            let label = if s.output.is_empty() { "Звук".to_owned() } else { s.output.clone() };
            let value = if s.muted { "Выкл.".to_owned() } else { s.volume.to_string() };
            Some(Look { icon: speaker(s.volume, s.muted), label, detail: String::new(), value, level: level(s.volume), faint: s.muted })
        }
        HudKind::Brightness => {
            let (percent, label) = match (state.brightness.ready(), soft) {
                (Some(b), _) if !b.displays.is_empty() => (b.percent, b.displays.join(", ")),
                (Some(b), _) => (b.percent, "Яркость".to_owned()),
                (None, Some(soft)) => (soft, "Яркость".to_owned()),
                (None, None) => return None,
            };
            let icon = if percent < 50 { Icon::SunDim } else { Icon::Sun };
            Some(Look { icon, label, detail: String::new(), value: percent.to_string(), level: level(percent), faint: false })
        }
        HudKind::Focus(on) => {
            let value = if on { "Вкл." } else { "Выкл." };
            Some(Look { icon: Icon::Moon, label: "Не беспокоить".into(), detail: String::new(), value: value.into(), level: None, faint: !on })
        }
        HudKind::Media(key) => {
            let m = state.media.ready().cloned().unwrap_or_default();
            if state.media == nova_system::Part::Unknown {
                return None;
            }
            Some(track(key, m.any().then_some((&m.player, &m.title, &m.artist)), m.playing))
        }
        // The top bar's player: [`music_look`].
        HudKind::Music { .. } => None,
    }
}

/// What the indicator of a media key `key` that went to the top bar's
/// player `p` says: its track, playing as asked (`playing`) or as it tells.
pub fn music_look(key: Playback, p: Option<&Player>, playing: Option<bool>) -> Look {
    let playing = playing.unwrap_or_else(|| p.is_some_and(Player::playing));
    track(key, p.map(|p| (&p.name, &p.title, &p.artist)), playing)
}

/// A media key's indicator: the player's name, title and artist, or nothing playing.
fn track(key: Playback, what: Option<(&String, &String, &String)>, playing: bool) -> Look {
    let icon = match key {
        Playback::Next => Icon::Next,
        Playback::Previous => Icon::Previous,
        _ if playing => Icon::Play,
        _ => Icon::Pause,
    };
    let Some((player, title, artist)) = what else {
        return Look { icon, label: "Ничего не играет".into(), detail: "Включите музыку или видео".into(), value: String::new(), level: None, faint: false };
    };
    let label = if title.is_empty() { player.clone() } else { title.clone() };
    let detail = match (artist.is_empty(), title.is_empty()) {
        (false, _) => format!("{artist} · {player}"),
        (true, false) => player.clone(),
        (true, true) => String::new(),
    };
    let value = if playing { String::new() } else { "Пауза".into() };
    Look { icon, label, detail, value, level: None, faint: false }
}

/// The indicator as it moves, with what a key changed here.
pub type Hud = nova_shell_live::Hud<HudKind>;

impl NovaState {
    /// A key changed `kind`: the indicator shows it, once it is known.
    pub fn hud(&mut self, kind: HudKind) {
        let now = Instant::now();
        match self.shell.hud_mut().as_mut() {
            Some(hud) => hud.poke(kind, now),
            None => *self.shell.hud_mut() = Some(Hud::new(kind, now, self.settings.motion())),
        }
        self.hud_tick(now);
        self.frame.redraw(Redraw::Hud);
    }

    /// What it says now, how far in it is and where its bar stands.
    pub fn hud_view(&self, _now: Instant) -> Option<(Look, f32, Option<f32>)> {
        let hud = self.shell.hud().as_ref()?;
        let shown = hud.shown();
        if shown <= 0.0 {
            return None;
        }
        let look = self.hud_look(hud.kind())?;
        let bar = look.level.map(|_| hud.bar());
        Some((look, shown, bar))
    }

    fn hud_look(&self, kind: HudKind) -> Option<Look> {
        if let HudKind::Music { key, id, playing } = kind {
            return Some(music_look(key, self.media.player(id), playing));
        }
        let state = self.system.state();
        // The first brightness key waits for DDC/CI to answer or not.
        let soft = (state.brightness == nova_system::Part::Missing).then_some(self.settings.soft_brightness());
        look(kind, state, soft)
    }

    /// After dispatch: it comes in once its value is known, follows it,
    /// and goes; a frame per vblank only while it moves.
    pub fn hud_tick(&mut self, now: Instant) {
        let Some(kind) = self.shell.hud().as_ref().map(|h| h.kind()) else {
            self.frame.animate(Motion::Hud, false);
            return;
        };
        let look = self.hud_look(kind);
        let Some(hud) = self.shell.hud_mut().as_mut() else { return };
        if let Some(look) = &look {
            hud.known(look.level, now);
        }
        hud.step(now);
        if hud.gone() || hud.stale(now) {
            *self.shell.hud_mut() = None;
            self.frame.redraw(Redraw::Hud);
            self.frame.animate(Motion::Hud, false);
            return;
        }
        let moving = hud.moving();
        let at = self.active_where();
        self.frame.animate_on(Motion::Hud, at, moving);
    }

    /// When it starts to fade (or gives up waiting), waking the loop.
    pub fn hud_next(&self, now: Instant) -> Option<Instant> {
        self.shell.hud().as_ref().and_then(|h| h.next(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_system::{Brightness, Media, Part, Sound};

    #[test]
    fn what_it_says() {
        let mut state = SystemState::default();
        assert_eq!(look(HudKind::Volume, &state, None), None, "not known yet");
        state.sound = Part::Ready(Sound { volume: 65, output: "HyperX QuadCast".into(), ..Default::default() });
        let v = look(HudKind::Volume, &state, None).unwrap();
        assert_eq!((v.icon, v.label.as_str(), v.value.as_str(), v.level, v.faint), (Icon::Volume, "HyperX QuadCast", "65", Some(0.65), false));
        state.sound = Part::Ready(Sound { volume: 20, muted: true, ..Default::default() });
        let muted = look(HudKind::Volume, &state, None).unwrap();
        assert_eq!((muted.icon, muted.label.as_str(), muted.value.as_str(), muted.faint), (Icon::VolumeOff, "Звук", "Выкл.", true));
        assert_eq!(speaker(0, false), Icon::VolumeNone);
        assert_eq!(speaker(30, false), Icon::VolumeLow);
        state.sound = Part::Ready(Sound { volume: 130, ..Default::default() });
        assert_eq!(look(HudKind::Volume, &state, None).unwrap().level, Some(1.0), "a boost fills the bar");

        assert_eq!(look(HudKind::Brightness, &state, None), None);
        let soft = look(HudKind::Brightness, &state, Some(30)).unwrap();
        assert_eq!((soft.icon, soft.label.as_str(), soft.value.as_str()), (Icon::SunDim, "Яркость", "30"));
        state.brightness = Part::Ready(Brightness { percent: 80, displays: vec!["Odyssey G8".into()] });
        let ddc = look(HudKind::Brightness, &state, None).unwrap();
        assert_eq!((ddc.icon, ddc.label.as_str(), ddc.level), (Icon::Sun, "Odyssey G8", Some(0.8)));
    }

    #[test]
    fn what_it_says_of_the_player() {
        let mut state = SystemState::default();
        assert_eq!(look(HudKind::Media(Playback::PlayPause), &state, None), None, "not asked yet");
        state.media = Part::Ready(Media::default());
        let none = look(HudKind::Media(Playback::PlayPause), &state, None).unwrap();
        assert_eq!((none.label.as_str(), none.level), ("Ничего не играет", None));
        state.media = Part::Ready(Media { player: "Chrome".into(), title: "Inner Motion".into(), artist: "Tlhompho Matlebyane".into(), playing: true });
        let playing = look(HudKind::Media(Playback::PlayPause), &state, None).unwrap();
        assert_eq!((playing.icon, playing.label.as_str(), playing.detail.as_str(), playing.value.as_str()), (Icon::Play, "Inner Motion", "Tlhompho Matlebyane · Chrome", ""));
        assert_eq!(look(HudKind::Media(Playback::Next), &state, None).unwrap().icon, Icon::Next);
        state.media = Part::Ready(Media { player: "Chrome".into(), playing: false, ..Default::default() });
        let paused = look(HudKind::Media(Playback::PlayPause), &state, None).unwrap();
        assert_eq!((paused.icon, paused.label.as_str(), paused.detail.as_str(), paused.value.as_str()), (Icon::Pause, "Chrome", "", "Пауза"));
        let dnd = look(HudKind::Focus(true), &state, None).unwrap();
        assert_eq!(look(HudKind::Music { key: Playback::PlayPause, id: 1, playing: None }, &state, None), None, "the bar's player is music_look's");
        assert_eq!((dnd.icon, dnd.label.as_str(), dnd.value.as_str(), dnd.level), (Icon::Moon, "Не беспокоить", "Вкл.", None));
    }

    #[test]
    fn what_it_says_of_the_bar_s_player() {
        use nova_media::Status;
        let yt = Player { id: 3, name: "YouTube Music".into(), title: "Numb".into(), artist: "Linkin Park".into(), status: Status::Playing, ..Default::default() };
        let playing = music_look(Playback::PlayPause, Some(&yt), None);
        assert_eq!((playing.icon, playing.label.as_str(), playing.detail.as_str(), playing.value.as_str()), (Icon::Play, "Numb", "Linkin Park · YouTube Music", ""));
        let asked = music_look(Playback::PlayPause, Some(&yt), Some(false));
        assert_eq!((asked.icon, asked.value.as_str()), (Icon::Pause, "Пауза"), "paused as the key asked, before the player tells it");
        assert_eq!(music_look(Playback::Next, Some(&yt), None).icon, Icon::Next);
        let stream = Player { name: "Firefox".into(), status: Status::Paused, ..Default::default() };
        let paused = music_look(Playback::PlayPause, Some(&stream), None);
        assert_eq!((paused.icon, paused.label.as_str(), paused.detail.as_str(), paused.value.as_str()), (Icon::Pause, "Firefox", "", "Пауза"));
        assert_eq!(music_look(Playback::PlayPause, None, None).label, "Ничего не играет", "the player left");
    }
}
