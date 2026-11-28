// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which player the bar shows when there are several (YouTube Music, a
//! video in the browser): the one the user picked in the popover while it
//! is there, else the one that started playing last, else the one that
//! played last, else none — a player that has played nothing stays out of
//! the bar. A player that starts playing takes the bar from a picked one,
//! as in GNOME and macOS.

use crate::player::Player;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Choice {
    /// Picked in the popover.
    picked: Option<u64>,
    /// Ids by when they last started playing, the latest last.
    started: Vec<u64>,
    /// Who played at the last look, to see who starts.
    playing: Vec<u64>,
}

impl Choice {
    /// The players changed: notes who started playing.
    pub fn update(&mut self, players: &[Player]) {
        let now: Vec<u64> = players.iter().filter(|p| p.playing()).map(|p| p.id).collect();
        for id in now.iter().filter(|id| !self.playing.contains(id)) {
            self.started.retain(|s| s != id);
            self.started.push(*id);
            if self.picked.is_some_and(|p| p != *id) {
                self.picked = None;
            }
        }
        self.started.retain(|id| players.iter().any(|p| p.id == *id));
        if self.picked.is_some_and(|id| !players.iter().any(|p| p.id == id)) {
            self.picked = None;
        }
        self.playing = now;
    }

    pub fn pick(&mut self, id: u64) {
        self.picked = Some(id);
    }

    /// The player the bar shows, if any.
    pub fn shown<'a>(&self, players: &'a [Player]) -> Option<&'a Player> {
        let by_id = |id: u64| players.iter().find(|p| p.id == id);
        if let Some(p) = self.picked.and_then(by_id) {
            return Some(p);
        }
        let latest = |playing: bool| self.started.iter().rev().filter_map(|id| by_id(*id)).find(|p| p.playing() == playing && p.has_track());
        latest(true)
            .or_else(|| players.iter().find(|p| p.playing()))
            .or_else(|| latest(false))
            .or_else(|| players.iter().find(|p| p.has_track()))
    }
}

/// Where a track is `elapsed` seconds after its position was read: on as
/// it plays at its rate, held at its end; in microseconds.
pub fn position_after(player: &Player, elapsed: f64) -> i64 {
    let mut at = player.position as f64;
    if player.playing() {
        at += elapsed.max(0.0) * player.rate * 1e6;
    }
    let at = at.max(0.0) as i64;
    if player.length > 0 { at.min(player.length) } else { at }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::Status;

    fn player(id: u64, status: Status, title: &str) -> Player {
        Player { id, status, title: title.into(), ..Default::default() }
    }

    #[test]
    fn the_last_to_start_playing_is_shown() {
        let mut c = Choice::default();
        let mut players = vec![player(1, Status::Playing, "Numb"), player(2, Status::Stopped, "")];
        c.update(&players);
        assert_eq!(c.shown(&players).map(|p| p.id), Some(1));
        players[1] = player(2, Status::Playing, "Видео");
        c.update(&players);
        assert_eq!(c.shown(&players).map(|p| p.id), Some(2), "the newcomer takes the bar");
        players[1].status = Status::Paused;
        c.update(&players);
        assert_eq!(c.shown(&players).map(|p| p.id), Some(1), "the one still playing comes back");
        players[0].status = Status::Paused;
        c.update(&players);
        assert_eq!(c.shown(&players).map(|p| p.id), Some(2), "all paused: the one that started last");
        players.remove(1);
        c.update(&players);
        assert_eq!(c.shown(&players).map(|p| p.id), Some(1));
    }

    #[test]
    fn a_picked_player_stays_until_another_starts() {
        let mut c = Choice::default();
        let mut players = vec![player(1, Status::Playing, "Numb"), player(2, Status::Paused, "Видео")];
        c.update(&players);
        c.pick(2);
        assert_eq!(c.shown(&players).map(|p| p.id), Some(2));
        players[0].status = Status::Paused;
        c.update(&players);
        players[0].status = Status::Playing;
        c.update(&players);
        assert_eq!(c.shown(&players).map(|p| p.id), Some(1), "playing again takes it back");
        c.pick(2);
        players[1].status = Status::Playing;
        c.update(&players);
        assert_eq!(c.shown(&players).map(|p| p.id), Some(2), "the picked one starting keeps it");
        players.remove(1);
        c.update(&players);
        assert_eq!(c.shown(&players).map(|p| p.id), Some(1), "a picked player that left lets go");
    }

    #[test]
    fn players_with_nothing_to_show_stay_out() {
        let c = Choice::default();
        assert!(c.shown(&[player(1, Status::Stopped, "")]).is_none());
        assert_eq!(c.shown(&[player(1, Status::Stopped, ""), player(2, Status::Paused, "Numb")]).map(|p| p.id), Some(2));
        assert!(c.shown(&[]).is_none());
    }

    #[test]
    fn the_position_moves_on_only_while_playing() {
        let mut p = Player { position: 10_000_000, length: 12_000_000, rate: 1.0, status: Status::Playing, ..Default::default() };
        assert_eq!(position_after(&p, 1.5), 11_500_000);
        assert_eq!(position_after(&p, 60.0), 12_000_000, "held at the end");
        p.rate = 2.0;
        assert_eq!(position_after(&p, 0.5), 11_000_000);
        p.status = Status::Paused;
        assert_eq!(position_after(&p, 5.0), 10_000_000);
        p.length = 0;
        p.status = Status::Playing;
        p.rate = 1.0;
        assert_eq!(position_after(&p, 100.0), 110_000_000, "a stream has no end");
    }
}
