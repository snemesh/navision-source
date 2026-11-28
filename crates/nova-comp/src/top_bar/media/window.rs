// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which window is a player's: «Открыть» of the popover brings it
//! forward. A browser has many windows and one player for them all, so
//! its windows are told apart by their titles: the one playing shows the
//! track (a tab's title is its window's). When none does, the music is
//! in a tab behind: the player is asked to raise it, and the window whose
//! title then turns to the track is brought forward ([`Follow`]).

use crate::state::NovaState;
use nova_core::WindowId;
use nova_media::{Act, Player};
use std::time::{Duration, Instant};

/// How long after «Открыть» a window that turns to the track is brought forward.
const FOLLOW: Duration = Duration::from_secs(3);

/// A player asked to raise its tab, and until when its window is awaited.
#[derive(Clone, Copy)]
pub struct Follow {
    player: u64,
    until: Instant,
}

/// Whether a window of `app_id` is the player `p`'s: its .desktop name or
/// its name, as the window's app id is or holds it (`firefox`,
/// `com.github.th_ch.youtube_music`).
pub fn claims(app_id: &str, p: &Player) -> bool {
    let app = app_id.to_lowercase();
    if app.is_empty() {
        return false;
    }
    [&p.desktop, &p.name].iter().map(|s| s.to_lowercase().replace(' ', "-")).filter(|s| s.len() >= 3).any(|s| app == s || app.ends_with(&format!(".{s}")) || app.contains(&s) || s.ends_with(&app))
}

/// How well a window's title tells it plays `p`: 2 it has the track, 1
/// the artist only, 0 neither.
fn shows(title: &str, p: &Player) -> u8 {
    let title = title.to_lowercase();
    let has = |s: &str| s.chars().count() >= 2 && title.contains(&s.to_lowercase());
    if has(&p.title) {
        2
    } else if p.artist.split(", ").any(has) {
        1
    } else {
        0
    }
}

/// The window of `p` among `windows` (id, app id, title): the one whose
/// title shows the track, else the newest; with whether its title showed it.
pub fn pick<'a>(windows: impl Iterator<Item = (WindowId, &'a str, &'a str)>, p: &Player) -> Option<(WindowId, bool)> {
    windows.filter(|(_, app, _)| claims(app, p)).map(|(id, _, title)| (shows(title, p), id)).max().map(|(score, id)| (id, score > 0))
}

impl NovaState {
    /// The window of player `p` and whether its title shows the track.
    pub(super) fn player_window(&self, p: &Player) -> Option<(WindowId, bool)> {
        let d = self.wm.desktop();
        pick(d.all_windows().filter_map(|id| d.window(id).map(|w| (id, w.app_id.as_str(), w.title.as_str()))), p)
    }

    /// The window of the shown player (or `id`) comes forward: NovaOS
    /// focuses it, switching the desktop to it, else the player is asked
    /// to raise itself.
    pub fn music_open(&mut self, id: Option<u64>) {
        let player = match id {
            Some(id) => self.media.link.player(id),
            None => self.media.shown(),
        };
        let Some(p) = player.cloned() else { return };
        self.close_pop();
        let found = self.player_window(&p);
        if let Some((window, _)) = found {
            self.media_focus(window);
        }
        if found.is_none_or(|(_, sure)| !sure) && p.can.raise {
            // A tab behind: the player shows it, the window follows its title.
            self.media.follow = Some(Follow { player: p.id, until: Instant::now() + FOLLOW });
            self.media.link.act(p.id, Act::Raise);
        }
    }

    /// Window `id` comes forward, on its monitor and desktop.
    fn media_focus(&mut self, id: WindowId) {
        self.activate_window(id);
    }

    /// Window `id`'s title changed: if it now shows the track of the
    /// player «Открыть» asked to raise, it comes forward.
    pub fn media_title(&mut self, id: WindowId) {
        let Some(f) = self.media.follow else { return };
        if Instant::now() > f.until {
            self.media.follow = None;
            return;
        }
        let Some(p) = self.media.link.player(f.player) else { return };
        let Some(w) = self.wm.desktop().window(id) else { return };
        if claims(&w.app_id, p) && shows(&w.title, p) > 0 {
            self.media.follow = None;
            self.media_focus(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_are_told_by_the_players_names() {
        let yt = Player { name: "YouTube Music".into(), desktop: "com.github.th_ch.youtube_music".into(), ..Default::default() };
        assert!(claims("com.github.th_ch.youtube_music", &yt));
        assert!(claims("YouTube-Music", &yt), "by its name too");
        let ff = Player { name: "Firefox".into(), desktop: "firefox".into(), ..Default::default() };
        assert!(claims("firefox", &ff) && claims("org.mozilla.firefox", &ff));
        assert!(!claims("foot", &ff) && !claims("", &ff));
        let chrome = Player { name: "Chromium".into(), desktop: "chromium".into(), ..Default::default() };
        assert!(claims("chromium-browser", &chrome));
        assert!(!claims("org.telegram.desktop", &yt));
    }

    fn chrome() -> Player {
        Player { name: "Chrome".into(), desktop: "google-chrome".into(), title: "Midnight Seasons".into(), artist: "Vivaldi Techno".into(), ..Default::default() }
    }

    #[test]
    fn the_browser_window_playing_is_picked_not_the_newest() {
        let p = chrome();
        let windows = [
            (WindowId(3), "google-chrome", "Midnight Seasons - YouTube - Google Chrome"),
            (WindowId(5), "foot", "Midnight Seasons"),
            (WindowId(7), "google-chrome", "New Tab - Google Chrome"),
        ];
        assert_eq!(pick(windows.into_iter(), &p), Some((WindowId(3), true)));
    }

    #[test]
    fn the_artist_tells_when_the_track_does_not() {
        let p = chrome();
        let windows = [(WindowId(3), "google-chrome", "Vivaldi Techno - YouTube"), (WindowId(7), "google-chrome", "New Tab")];
        assert_eq!(pick(windows.into_iter(), &p), Some((WindowId(3), true)));
    }

    #[test]
    fn with_no_title_to_go_by_the_newest_is_picked_unsure() {
        let p = chrome();
        let windows = [(WindowId(3), "google-chrome", "Gmail"), (WindowId(7), "google-chrome", "New Tab")];
        assert_eq!(pick(windows.into_iter(), &p), Some((WindowId(7), false)));
        assert_eq!(pick([(WindowId(5), "foot", "Midnight Seasons")].into_iter(), &p), None);
    }
}
