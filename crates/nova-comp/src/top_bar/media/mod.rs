// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Music in the top bar: the session's players from the `nova-mediad`
//! service ([`nova_media`]), the one the bar shows ([`Choice`]), their
//! covers as bitmaps, and what the capsule's and the popover's buttons do.
//! The service starts with the desktop while Settings → Стол и Док has
//! the music on and stops when it is turned off; it comes back after a
//! crash ([`RESTARTS`] a minute at most). Its lines wake the loop; nothing
//! here polls or touches D-Bus. The one timer is the popover's clock
//! ([`NovaState::media_tick`]): it ticks once a second of the track, only
//! while the popover is open and the track plays. The control socket is
//! [`ipc`]; which window is a player's, [`window`]; the media keys are `crate::keyboard::system_keys`'.

mod ipc;
mod window;

use crate::frame::clock::Redraw;
use crate::state::NovaState;
use nova_media::{position_after, Act, Choice, Event, Link, Pixels, Player, Program};
use nova_paint::Bitmap;
use nova_shell_ui::{MusicAction, MusicView, PopKind, SliderKey};
use smithay::reexports::calloop::{
    generic::Generic,
    timer::{TimeoutAction, Timer},
    Interest, LoopHandle, Mode, PostAction, RegistrationToken,
};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

/// Crashes in [`nova_child::CRASH_WINDOW`] (a minute) after which the service is given up for the session.
const RESTARTS: usize = 3;
/// How long after a crash it is started again.
const RESTART_AFTER: Duration = Duration::from_secs(1);
/// The covers' logical sizes: the popover's and the capsule's.
const COVER: f32 = 300.0;
const THUMB: f32 = 20.0;

/// A player's cover, ready to draw.
#[derive(Default)]
struct Covers {
    large: Option<Bitmap>,
    small: Option<Bitmap>,
}

pub struct Media {
    link: Link,
    choice: Choice,
    covers: HashMap<u64, Covers>,
    /// When the service was lost lately.
    crashes: nova_child::Restarts,
    /// Where the pointer holds the track, 0 to 1; sought once let go.
    scrub: Option<f32>,
    /// The player's volume the pointer set last, before the player says it.
    volume: Option<(u64, f32)>,
    /// The popover's clock.
    tick: Option<RegistrationToken>,
    /// «Открыть» awaits the window of a raised tab.
    follow: Option<window::Follow>,
}

impl Media {
    /// What the service last told of player `id`.
    pub fn player(&self, id: u64) -> Option<&Player> {
        self.link.player(id)
    }

    /// Asks player `id` to do `act`; false when it could not be sent (the
    /// service is not running, or its pipe failed).
    pub fn act(&self, id: u64, act: Act) -> bool {
        self.link.act(id, act)
    }

    pub fn new(handle: LoopHandle<'static, NovaState>) -> Self {
        let watch = move |w: nova_media::Watch| {
            let generation = w.generation;
            let source = Generic::new(w.lines, Interest::READ, Mode::Level);
            handle
                .insert_source(source, move |_, pipe, state| {
                    let keep = state.media.link.readable(generation, pipe);
                    state.media_events();
                    Ok(if keep { PostAction::Continue } else { PostAction::Remove })
                })
                .map_err(|e| tracing::warn!(error = %e.error, "media: cannot watch nova-mediad"))
                .is_ok()
        };
        Self {
            link: Link::new(Program::find("nova-mediad"), watch),
            choice: Choice::default(),
            covers: HashMap::new(),
            crashes: nova_child::Restarts::new(RESTARTS, nova_child::CRASH_WINDOW),
            scrub: None,
            volume: None,
            tick: None,
            follow: None,
        }
    }

    /// The player the bar shows.
    pub fn shown(&self) -> Option<&Player> {
        self.choice.shown(self.link.players())
    }

    /// Where `p` is now, µs.
    fn position(&self, p: &Player, now: Instant) -> i64 {
        let elapsed = self.link.told(p.id).map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f64());
        position_after(p, elapsed)
    }

}

fn bitmap(px: &Option<Pixels>) -> Option<Bitmap> {
    px.as_ref().map(|p| Bitmap::new(p.size, p.size, p.rgba.clone()))
}

impl NovaState {
    /// Starts the music with the desktop, when Settings has it on.
    pub fn media_start(&mut self) {
        if !self.settings.music_bar() {
            return;
        }
        self.media_rescale();
        if self.media.link.start() {
            tracing::info!(pid = self.media.link.pid(), "media: started nova-mediad");
        }
    }

    /// Settings → Стол и Док turned the music on or off.
    pub fn media_setting(&mut self) {
        if self.settings.music_bar() {
            self.media_start();
        } else {
            if self.shell.pop().is_some_and(|p| p.kind() == PopKind::Music) {
                self.close_pop();
            }
            self.media.link.stop();
            self.media_events();
        }
        self.frame.redraw(Redraw::Media);
    }

    /// The monitors' scales changed: covers are asked for at the largest.
    pub fn media_rescale(&mut self) {
        let scale = self.wm.heads().iter().map(|h| h.output.current_scale().fractional_scale()).fold(1.0, f64::max) as f32;
        self.media.link.configure((COVER * scale).ceil() as u32, (THUMB * scale).ceil() as u32);
    }

    /// Takes in what the link says: redraws, closes a popover with nothing to show.
    pub fn media_events(&mut self) {
        let events: Vec<Event> = self.media.link.events().collect();
        for event in events {
            match event {
                Event::Changed => {
                    let media = &mut self.media;
                    media.choice.update(media.link.players());
                    let players = media.link.players();
                    media.covers.retain(|id, _| players.iter().any(|p| p.id == *id));
                    if media.volume.is_some_and(|(id, v)| media.link.player(id).and_then(|p| p.volume).is_some_and(|now| (now as f32 - v).abs() < 0.005)) {
                        media.volume = None;
                    }
                    if self.media.shown().is_none() && self.shell.pop().is_some_and(|p| p.kind() == PopKind::Music) {
                        self.close_pop();
                    }
                    self.frame.redraw(Redraw::Media);
                }
                Event::Art { id } => {
                    let art = self.media.link.art(id);
                    let covers = Covers { large: art.and_then(|a| bitmap(&a.large)), small: art.and_then(|a| bitmap(&a.small)) };
                    self.media.covers.insert(id, covers);
                    self.frame.redraw(Redraw::Media);
                }
                Event::Failed { id, error } => tracing::info!(id, error, "media: a player refused"),
                Event::Lost => self.media_lost(),
            }
        }
        self.media_tick();
    }

    fn media_lost(&mut self) {
        self.media.covers.clear();
        if !self.media.crashes.crashed(Instant::now()) {
            tracing::warn!("media: nova-mediad keeps crashing, giving up until NovaOS restarts");
            return;
        }
        let timer = self.loop_handle.insert_source(Timer::from_duration(RESTART_AFTER), |_, _, state| {
            state.media_start();
            TimeoutAction::Drop
        });
        if let Err(err) = timer {
            tracing::warn!(error = %err.error, "media: cannot time nova-mediad's restart");
        }
    }

    /// What the capsule and the popover show; `None` when nothing does.
    pub fn music_view(&self) -> Option<MusicView<'_>> {
        if !self.settings.music_bar() {
            return None;
        }
        let media = &self.media;
        let p = media.shown()?;
        let position = match media.scrub {
            Some(at) if p.length > 0 => (at as f64 * p.length as f64) as i64,
            _ => media.position(p, Instant::now()),
        };
        let volume = match media.volume {
            Some((id, v)) if id == p.id => Some(v),
            _ => p.volume.map(|v| v as f32),
        };
        let covers = media.covers.get(&p.id);
        Some(MusicView {
            player: p,
            players: media.link.players(),
            position,
            volume,
            cover: covers.and_then(|c| c.large.as_ref()),
            thumb: covers.and_then(|c| c.small.as_ref()),
            open: p.can.raise || self.player_window(p).is_some(),
        })
    }

    /// Asks the player the bar shows (or `id`) to do `act`; false when there is none.
    pub fn media_act(&mut self, id: Option<u64>, act: Act) -> bool {
        let Some(id) = id.or_else(|| self.media.shown().map(|p| p.id)) else { return false };
        self.media.link.act(id, act)
    }

    /// A button of the capsule or the popover.
    pub fn music_action(&mut self, action: MusicAction) {
        match action {
            MusicAction::Toggle => {
                self.media_act(None, Act::PlayPause);
            }
            MusicAction::Previous => {
                self.media_act(None, Act::Previous);
            }
            MusicAction::Next => {
                self.media_act(None, Act::Next);
            }
            MusicAction::Open => self.music_open(None),
            MusicAction::Like => {
                self.media_act(None, Act::Like);
            }
            MusicAction::Dislike => {
                self.media_act(None, Act::Dislike);
            }
            MusicAction::Pick(id) => {
                self.media.choice.pick(id);
                self.frame.redraw(Redraw::Media);
                self.media_tick();
            }
        }
    }

    /// A slider of the popover moved to `value` of its range.
    pub fn music_slide(&mut self, key: SliderKey, value: f32) {
        let value = value.clamp(0.0, 1.0);
        let Some(p) = self.media.shown() else { return };
        let id = p.id;
        match key {
            SliderKey::MusicPosition => self.media.scrub = Some(value),
            SliderKey::MusicVolume => {
                // A step of 1 % at most per call: dragging sends a call per step, not per motion.
                let now = self.media.volume.filter(|(v, _)| *v == id).map(|(_, v)| v).or(p.volume.map(|v| v as f32));
                if now.is_some_and(|n| (n - value).abs() < 0.01) {
                    return;
                }
                self.media.volume = Some((id, value));
                self.media.link.act(id, Act::Volume { volume: value as f64 });
            }
            _ => return,
        }
        self.frame.redraw(Redraw::Media);
    }

    /// The pointer let go of a slider: the track goes where it was left.
    pub fn music_slide_end(&mut self, key: SliderKey) {
        if key != SliderKey::MusicPosition {
            return;
        }
        let (Some(at), Some(p)) = (self.media.scrub.take(), self.media.shown()) else { return };
        let (id, position) = (p.id, (at as f64 * p.length as f64) as i64);
        self.media.link.act(id, Act::SetPosition { position });
        self.frame.redraw(Redraw::Media);
    }

    /// The popover's clock: while it is open and the track plays, a redraw
    /// when the next second of the track begins; else nothing.
    pub fn media_tick(&mut self) {
        let open = self.shell.pop().is_some_and(|p| p.kind() == PopKind::Music) && self.settings.music_bar();
        let next = self.media.shown().filter(|p| open && p.playing() && p.length > 0).map(|p| {
            let at = self.media.position(p, Instant::now()) as f64 / 1e6;
            let left = (1.0 - at.fract()) / p.rate.max(0.1);
            Duration::from_secs_f64(left.max(0.05))
        });
        match (next, self.media.tick.is_some()) {
            (Some(after), false) => {
                let timer = self.loop_handle.insert_source(Timer::from_duration(after), |_, _, state| {
                    state.media.tick = None;
                    state.frame.redraw(Redraw::Media);
                    state.media_tick();
                    TimeoutAction::Drop
                });
                match timer {
                    Ok(token) => self.media.tick = Some(token),
                    Err(err) => tracing::warn!(error = %err.error, "media: cannot time the popover's clock"),
                }
            }
            (None, true) => {
                if let Some(token) = self.media.tick.take() {
                    self.loop_handle.remove(token);
                }
            }
            _ => {}
        }
    }
}
