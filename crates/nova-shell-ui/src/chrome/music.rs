// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The music playing, in the top bar: a glass capsule after the left pill
//! with the cover, the track and play/pause ([`pill`]), and under it the
//! popover ([`body`]): the cover large, the track, where it is (a slider
//! to seek), previous, play/pause and next, the player's volume, the other
//! players to switch to, and its window. What is shown comes from
//! `nova-mediad` through [`MusicView`]; what can be done on the popover
//! ([`items`]) is one list for the pointer and the keyboard.

use super::control::focus_ring;
use super::pop::{group_h, pp, row, Row};
use super::top_bar::{line, Line};
use super::*;
use nova_media::{Player, Rating};
use nova_paint::{slider, Slider};

/// The capsule as the kit's `.pill`: its content 12 px in from either end
/// (as the left pill's), the items 10 apart; the cover 20 px (the size of
/// the agents' icon in the right pill), 👍 👎 (when the player takes
/// ratings) and ⏯ 16 px icons as the left pill's. What takes clicks is a
/// `.pill button`: 24 high, 6 px beside what it holds.
mod cap {
    pub const PAD: f32 = 12.0;
    pub const GAP: f32 = 10.0;
    pub const THUMB: f32 = 20.0;
    pub const ICON: f32 = 16.0;
    /// The text's most, and its least before it is left out.
    pub const TEXT: f32 = 230.0;
    pub const MIN_TEXT: f32 = 48.0;
}

/// The popover's buttons: play/pause on the accent, the skips glass.
mod mp {
    pub const PLAY: f32 = 52.0;
    pub const SKIP: f32 = 44.0;
    /// Between the play button and the skips.
    pub const SKIP_GAP: f32 = 22.0;
}

/// What the music capsule and its popover show.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MusicView<'a> {
    /// The player shown ([`nova_media::Choice`]).
    pub player: &'a Player,
    /// All of the session's: those with a track are offered on the popover.
    pub players: &'a [Player],
    /// Where the track is now (or where the pointer holds it), µs.
    pub position: i64,
    /// The player's volume as shown (the pointer's while it holds it), 0 to 1.
    pub volume: Option<f32>,
    /// Its cover for the popover and for the bar, rounded already.
    pub cover: Option<&'a Bitmap>,
    pub thumb: Option<&'a Bitmap>,
    /// Its window can be brought forward.
    pub open: bool,
}

/// What a click on the music does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MusicAction {
    /// Play or pause, whichever applies.
    Toggle,
    Previous,
    Next,
    /// The player's window forward.
    Open,
    /// Show this player in the bar from now on.
    Pick(u64),
    /// 👍 and 👎 of a player that takes ratings: on the rating given, they take it back.
    Like,
    Dislike,
}

/// `1:05`, `1:02:03`.
pub fn clock(us: i64) -> String {
    let s = (us.max(0) + 500_000) / 1_000_000;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// The players offered to switch to: those with a track, when there are two or more.
fn others<'a>(v: &MusicView<'a>) -> Vec<&'a Player> {
    let shown: Vec<&Player> = v.players.iter().filter(|p| p.has_track()).collect();
    if shown.len() > 1 { shown } else { Vec::new() }
}

/// The three buttons, as (action, icon, size, can).
fn controls(p: &Player) -> [(MusicAction, Icon, f32, bool); 3] {
    let toggle = if p.playing() { Icon::MediaPause } else { Icon::MediaPlay };
    [
        (MusicAction::Previous, Icon::MediaPrev, mp::SKIP, p.can.previous),
        (MusicAction::Toggle, toggle, mp::PLAY, p.can_toggle()),
        (MusicAction::Next, Icon::MediaNext, mp::SKIP, p.can.next),
    ]
}

/// What can be done on the popover, in the keyboard's order: the buttons,
/// the players, the window.
pub(super) fn items(v: &MusicView) -> Vec<Action> {
    let mut items: Vec<Action> = controls(v.player).into_iter().filter(|c| c.3).map(|c| Action::Music(c.0)).collect();
    items.extend(others(v).iter().take(pp::ROWS).filter(|p| p.id != v.player.id).map(|p| Action::Music(MusicAction::Pick(p.id))));
    if v.open {
        items.push(Action::Music(MusicAction::Open));
    }
    items
}

fn volume_shown(v: &MusicView) -> Option<f32> {
    v.volume.filter(|_| v.player.can.volume)
}

/// How tall the popover is: the kit's `.pop` — its blocks 8 apart.
pub(super) fn height(v: &MusicView) -> f32 {
    let inner = pp::W - 2.0 * pp::PAD;
    let mut h = 2.0 * pp::PAD + inner + pp::GAP + pp::HEAD;
    if v.player.length > 0 {
        h += pp::GAP + pp::SLP;
    }
    h += pp::GAP + mp::PLAY;
    if volume_shown(v).is_some() {
        h += pp::GAP + pp::SLP;
    }
    let n = others(v).len().min(pp::ROWS);
    if n > 0 {
        h += pp::GAP + group_h(true, n);
    }
    if v.open {
        h += pp::GAP + pp::ROW;
    }
    h
}

/// A cover at `r`, rounded by the service; without one, a note on the accent.
fn cover(c: &mut Ctx, id: &str, r: RectF, bitmap: Option<&Bitmap>, radius: f32, note: f32) {
    match bitmap {
        Some(b) => {
            c.shadows(&format!("{id}-shadow"), r, radius, &c.tile_drops());
            c.prims.push(Prim::Bitmap { rect: r, bitmap: b.clone(), src: None });
        }
        None => {
            let accent = c.accent();
            c.raised(id, r, c.gradient(radius, accent), &c.tile_drops());
            c.icon(RectF::new(r.x + (r.w - note) / 2.0, r.y + (r.h - note) / 2.0, note, note), Icon::Music, c.on_accent());
        }
    }
}

/// A `.slp` capsule at `y`: what `inside` draws in it between its 16 px ends.
fn capsule(c: &mut Ctx, id: &str, x: f32, y: f32, w: f32) -> RectF {
    let r = RectF::new(x, y, w, pp::SLP);
    c.raised(id, r, c.chip(pp::SLP / 2.0), &c.tile_drops());
    r
}

/// A slider on `track` in capsule `cap` at `value`, and its hit as `key`;
/// without a key it is faint and takes no clicks.
fn slide(c: &mut Ctx, id: &str, key: Option<SliderKey>, track: RectF, value: f32, cap: RectF, m: &mut dyn Measure) {
    let s = Slider { value: value.clamp(0.0, 1.0), accent: c.accent(), tip: None, disabled: key.is_none() };
    let ground = c.ground(false);
    let (track_c, knob) = (c.pal().track, c.input.theme.chrome.knob);
    c.prims.extend(s.prims(id, track, &ground, track_c, knob, m));
    if let Some(key) = key {
        let reach = RectF::new(track.x - slider::KNOB / 2.0, cap.y, track.w + slider::KNOB, cap.h);
        c.hits.push(Hit { rect: reach, action: Action::Slide(key, track) });
    }
}

/// The capsule from `x`, short of `limit`; its rect (empty when there is
/// no room or nothing plays).
pub(super) fn pill(c: &mut Ctx, m: &mut dyn Measure, x: f32, limit: f32) -> RectF {
    let Some(v) = c.input.music else { return RectF::default() };
    let p = v.player;
    let Line { y, h, mid } = line(c);
    let title_style = c.ts(12.0, 600, c.text_color());
    let artist_style = c.ts(12.0, 400, c.text2());
    // The buttons after the track: 👍 👎 for a player that takes ratings, then ⏯.
    let toggle_icon = if p.playing() { Icon::MediaPause } else { Icon::MediaPlay };
    let mut buttons: Vec<(MusicAction, Icon, Color, bool)> = Vec::new();
    if let Some(rating) = p.rating {
        let lit = c.tick();
        let (up, down) = (rating == Rating::Like, rating == Rating::Dislike);
        buttons.push((MusicAction::Like, if up { Icon::ThumbUpOn } else { Icon::ThumbUp }, if up { lit } else { c.text_color() }, true));
        buttons.push((MusicAction::Dislike, if down { Icon::ThumbDownOn } else { Icon::ThumbDown }, if down { lit } else { c.text_color() }, true));
    }
    let ink = if p.can_toggle() { c.text_color() } else { c.text_color().with_alpha(0.35) };
    buttons.push((MusicAction::Toggle, toggle_icon, ink, p.can_toggle()));
    let tail = buttons.len() as f32 * (cap::GAP + cap::ICON);
    // The cover and the buttons with the ends: all there is without text.
    let bare = cap::PAD + cap::THUMB + tail + cap::PAD;
    if limit - x < bare {
        return RectF::default();
    }
    let room = (limit - x - bare - cap::GAP).min(cap::TEXT);
    // The title first; the artist gets what is left.
    let (mut title, mut artist) = (String::new(), String::new());
    let mut text_w = 0.0;
    if room >= cap::MIN_TEXT {
        title = m.ellipsize(p.heading(), room, &title_style);
        text_w = m.text_width(&title, &title_style);
        let left = room - text_w - 6.0;
        if !p.artist.is_empty() && left >= 40.0 {
            artist = m.ellipsize(&p.artist, left, &artist_style);
            text_w += 6.0 + m.text_width(&artist, &artist_style);
        }
    }
    let thumb = RectF::new(x + cap::PAD, mid - cap::THUMB / 2.0, cap::THUMB, cap::THUMB);
    let tx = thumb.x + cap::THUMB + cap::GAP;
    // Where the cover-and-track button ends, and ⏯ starts.
    let held_end = if title.is_empty() { thumb.x + cap::THUMB } else { tx + text_w };
    let r = RectF::new(x, y, held_end + tail + cap::PAD - x, h);
    c.glass_pane("bar-music", r, h / 2.0, &c.glass_drops());
    if BarLit::of(c.input).pop == Some(PopKind::Music) {
        // `.pill.lit`: the pill the popover grew from, ringed 1.5 px in the accent at 55 %.
        let lit = RectF::new(r.x - 1.5, r.y - 1.5, r.w + 3.0, r.h + 3.0);
        let ring = c.accent()[1].with_alpha(0.55);
        c.plate("bar-music-lit", lit, PlateStyle { ring, ring_w: 1.5, ..PlateStyle::fill(lit.h / 2.0, Color::TRANSPARENT, Color::TRANSPARENT) });
    }
    // Each takes half the gaps beside it (the last, the pill's end), as the left pill's icons do.
    let open = Hit { rect: RectF::new(r.x, y, held_end + cap::GAP / 2.0 - r.x, h), action: Action::OpenPop(PopKind::Music) };
    if c.hovered(open.rect, &open.action) {
        c.hover_plate("bar-music-hover", RectF::new(thumb.x - 6.0, mid - 12.0, held_end - thumb.x + 12.0, 24.0));
    }
    let mut hits = vec![open];
    let mut icons = Vec::new();
    for (i, (action, icon, ink, can)) in buttons.into_iter().enumerate() {
        let ix = held_end + cap::GAP + i as f32 * (cap::GAP + cap::ICON);
        let from = ix - cap::GAP / 2.0;
        let to = if i as f32 * (cap::GAP + cap::ICON) + cap::GAP + cap::ICON >= tail { r.x + r.w } else { ix + cap::ICON + cap::GAP / 2.0 };
        let hit = Hit { rect: RectF::new(from, y, to - from, h), action: Action::Music(action) };
        if can && c.hovered(hit.rect, &hit.action) {
            c.hover_plate(format!("bar-music-button-{i}-hover"), RectF::new(ix - 6.0, mid - 12.0, cap::ICON + 12.0, 24.0));
        }
        icons.push((RectF::new(ix, mid - cap::ICON / 2.0, cap::ICON, cap::ICON), icon, ink));
        if can {
            hits.push(hit);
        }
    }
    cover(c, "bar-music-cover", thumb, v.thumb, cap::THUMB * nova_media::player::SMALL_ROUND, 12.0);
    if !title.is_empty() {
        let ty = mid - 12.0 * 1.3 / 2.0;
        let title_w = m.text_width(&title, &title_style);
        c.text((tx, ty), title, title_style);
        if !artist.is_empty() {
            c.text((tx + title_w + 6.0, ty), artist, artist_style);
        }
    }
    for (rect, icon, ink) in icons {
        c.icon(rect, icon, ink);
    }
    c.hits.extend(hits);
    r
}

/// The popover's content in `r`, the keyboard's ring on item `ring`: the
/// kit's `.pop` — the cover, a `.phead` of the track, the position and the
/// volume in `.slp` capsules, the buttons, a `.pgroup` of players and a
/// `.prow` to the player's window, all 8 px apart.
pub(super) fn body(c: &mut Ctx, r: RectF, v: &MusicView, ring: Option<usize>, m: &mut dyn Measure) {
    let p = v.player;
    let (x, inner) = (r.x + pp::PAD, r.w - 2.0 * pp::PAD);
    let mut items: Vec<(Action, RectF, f32)> = Vec::new();
    let mut y = r.y + pp::PAD;

    // Concentric with the popover: its radius less its padding.
    let art = RectF::new(x, y, inner, inner);
    cover(c, "music-cover", art, v.cover, inner * nova_media::player::LARGE_ROUND, 72.0);
    if v.open {
        c.hits.push(Hit { rect: art, action: Action::Music(MusicAction::Open) });
    }
    y += inner + pp::GAP;

    // `.phead`: 4 px by 6 around the title (15/600) and the line under it (12).
    let (tx, tmax) = (x + 6.0, inner - 12.0);
    let top = y + 4.0;
    let bs = c.ts(15.0, 600, c.text_color());
    c.text((tx, top + 2.0 + (20.0 - 15.0 * 1.3) / 2.0), m.ellipsize(p.heading(), tmax, &bs), bs);
    let line2 = match (p.artist.is_empty(), p.album.is_empty()) {
        (false, false) => format!("{} · {}", p.artist, p.album),
        (false, true) => p.artist.clone(),
        (true, false) => p.album.clone(),
        (true, true) => p.name.clone(),
    };
    let ss = c.ts(12.0, 400, c.text2());
    c.text((tx, top + 22.0 + (16.0 - 12.0 * 1.3) / 2.0), m.ellipsize(&line2, tmax, &ss), ss);
    y += pp::HEAD;

    if p.length > 0 {
        y += pp::GAP;
        let cap = capsule(c, "music-position-cap", x, y, inner);
        let cy = cap.y + cap.h / 2.0;
        let ts = c.ts(12.0, 500, c.text2());
        // As wide as the longest time the track can show, so the track never jumps.
        let widest: String = format!("−{}", clock(p.length)).chars().map(|ch| if ch.is_ascii_digit() { '0' } else { ch }).collect();
        let tw = m.text_width(&widest, &ts);
        let (now, left) = (clock(v.position), format!("−{}", clock(p.length - v.position)));
        let left_w = m.text_width(&left, &ts);
        let ty = cy - 12.0 * 1.3 / 2.0;
        c.text((cap.x + 16.0, ty), now, ts);
        c.text((cap.x + cap.w - 16.0 - left_w, ty), left, ts);
        let track = RectF::new(cap.x + 16.0 + tw + 12.0, cy - slider::HEIGHT / 2.0, cap.w - 2.0 * (16.0 + tw + 12.0), slider::HEIGHT);
        let value = (v.position as f64 / p.length as f64) as f32;
        slide(c, "music-position", p.can.seek.then_some(SliderKey::MusicPosition), track, value, cap, m);
        y += pp::SLP;
    }

    y += pp::GAP;
    let cx = x + inner / 2.0;
    for (i, (action, icon, size, can)) in controls(p).into_iter().enumerate() {
        let left = match i {
            0 => cx - mp::PLAY / 2.0 - mp::SKIP_GAP - size,
            1 => cx - size / 2.0,
            _ => cx + mp::PLAY / 2.0 + mp::SKIP_GAP,
        };
        let b = RectF::new(left, y + (mp::PLAY - size) / 2.0, size, size);
        let action = Action::Music(action);
        let (hovered, press) = c.touch(b, &action);
        let glyph = if i == 1 { 22.0 } else { 20.0 };
        let ink = if i == 1 {
            let accent = c.accent();
            c.raised("music-play", b, c.gradient(size / 2.0, accent), &c.glow(c.input.theme.glow.button, accent[1]));
            c.on_accent()
        } else {
            c.glass_round(format!("music-skip-{i}"), b, false, hovered && can, press);
            c.text_color()
        };
        let ink = if can { ink } else { ink.with_alpha(0.35) };
        // The play triangle's weight sits left of its box: nudged to look centred.
        let nudge = if icon == Icon::MediaPlay { 1.5 } else { 0.0 };
        c.icon(RectF::new(b.x + (size - glyph) / 2.0 + nudge, b.y + (size - glyph) / 2.0, glyph, glyph), icon, ink);
        if can {
            c.hits.push(Hit { rect: b, action: action.clone() });
            items.push((action, b, size / 2.0));
        }
    }
    y += mp::PLAY;

    if let Some(volume) = volume_shown(v) {
        y += pp::GAP;
        let cap = capsule(c, "music-volume-cap", x, y, inner);
        let cy = cap.y + cap.h / 2.0;
        c.icon(RectF::new(cap.x + 16.0, cy - 8.0, 16.0, 16.0), if volume <= 0.0 { Icon::VolumeOff } else { Icon::Volume }, c.text2());
        let track = RectF::new(cap.x + 16.0 + 16.0 + 12.0, cy - slider::HEIGHT / 2.0, cap.w - 16.0 - 16.0 - 12.0 - 16.0, slider::HEIGHT);
        slide(c, "music-volume", Some(SliderKey::MusicVolume), track, volume, cap, m);
        y += pp::SLP;
    }

    let mut rows: Vec<(RectF, f32)> = Vec::new();
    let list = others(v);
    if !list.is_empty() {
        y += pp::GAP;
        let n = list.len().min(pp::ROWS);
        let g = RectF::new(x, y, inner, group_h(true, n));
        c.raised("music-players", g, c.tile(pp::GROUP_R), &c.tile_drops());
        let ls = c.ts(11.0, 400, c.text2());
        c.text((g.x + pp::GROUP_PAD + 10.0, g.y + pp::GROUP_PAD + 6.0), "Плееры", ls);
        let top = g.y + pp::GROUP_PAD + pp::LABEL;
        for (i, other) in list.into_iter().take(n).enumerate() {
            let rr = RectF::new(g.x + pp::GROUP_PAD, top + i as f32 * (pp::ROW + pp::ROW_GAP), g.w - 2.0 * pp::GROUP_PAD, pp::ROW);
            let current = other.id == p.id;
            let action = if current { Action::Noop } else { Action::Music(MusicAction::Pick(other.id)) };
            let name = if other.name.is_empty() { other.bus.rsplit('.').next().unwrap_or_default() } else { &other.name };
            let line = if other.playing() { format!("Играет · {}", other.heading()) } else { other.heading().to_string() };
            let item = Row { cur: current, ..Row::new(Icon::Music, name, line, action.clone()) };
            row(c, &format!("music-row-{i}"), rr, item, &mut rows, m);
            if !current {
                items.push((action, rr, pp::ROW_R));
            }
        }
        y += g.h;
    }

    // `.plink`: a row of its own, as Wi‑Fi's «Другие сети…».
    if v.open {
        y += pp::GAP;
        let rr = RectF::new(x, y, inner, pp::ROW);
        let name = if p.name.is_empty() { "плеер" } else { &p.name };
        let action = Action::Music(MusicAction::Open);
        row(c, "music-open", rr, Row::new(Icon::Max, format!("Открыть «{name}»"), "", action.clone()), &mut rows, m);
        items.push((action, rr, pp::ROW_R));
    }

    let order = self::items(v);
    if let Some((_, rect, radius)) = ring.and_then(|i| order.get(i)).and_then(|a| items.iter().find(|(b, ..)| b == a)) {
        focus_ring(c, *rect, *radius);
    }
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;
    use nova_media::{Can, Status};
    use nova_system::SystemState;

    fn player(id: u64, name: &str, title: &str, status: Status) -> Player {
        let can = Can { play: true, pause: true, next: true, previous: true, seek: true, raise: true, volume: true };
        Player { id, name: name.into(), title: title.into(), artist: "Linkin Park".into(), album: "Meteora".into(), status, length: 185_000_000, can, volume: Some(0.5), ..Default::default() }
    }

    fn view<'a>(shown: &'a Player, all: &'a [Player]) -> MusicView<'a> {
        MusicView { player: shown, players: all, position: 61_000_000, volume: shown.volume.map(|v| v as f32), cover: None, thumb: None, open: true }
    }

    fn scene(v: MusicView, pop: bool, ring: Option<usize>) -> Scene {
        let t = theme();
        let s = SystemState::default();
        let pop = pop.then(|| PopView { kind: PopKind::Music, system: &s, agents: AgentsPop::default(), music: Some(v), ring, sliding: false });
        build(&ShellInput { music: Some(v), pop, ..input(&t, &[]) }, &mut Mono)
    }

    #[test]
    fn the_capsule_sits_after_the_left_pill_and_plays_and_opens() {
        let p = [player(1, "YouTube Music", "Numb", Status::Playing)];
        let s = scene(view(&p[0], &p), false, None);
        let (left, cap) = (plate(&s, "bar-left").unwrap(), plate(&s, "bar-music").unwrap());
        assert_eq!(cap.x, left.x + left.w + 8.0, "right after the left pill");
        assert_eq!((cap.y, cap.h), (left.y, left.h), "on its line");
        assert!(cap.x + cap.w < plate(&s, "bar-center").unwrap().x, "short of the middle pill");
        assert!(texts(&s).contains(&"Numb") && texts(&s).contains(&"Linkin Park"));
        let cover = plate(&s, "bar-music-cover").unwrap();
        assert_eq!((cover.x - cap.x, cover.w), (12.0, 20.0), "the cover 12 px in, as the left pill's content");
        let toggle = s.prims.iter().find_map(|q| match q { Prim::Icon { icon: Icon::MediaPause, rect, .. } if rect.y < 60.0 => Some(*rect), _ => None }).unwrap();
        assert_eq!(cap.x + cap.w - (toggle.x + toggle.w), 12.0, "and ⏯ 12 px from its end");
        assert!(s.prims.iter().any(|p| matches!(p, Prim::Icon { icon: Icon::MediaPause, rect, .. } if rect.y < 60.0)), "playing: the pause button");
        assert_eq!(s.hit_test(cap.x + 14.0, cap.y + cap.h / 2.0), Some(&Action::OpenPop(PopKind::Music)));
        assert_eq!(s.hit_test(cap.x + cap.w - 12.0, cap.y + cap.h / 2.0), Some(&Action::Music(MusicAction::Toggle)));
        let t = theme();
        assert!(plate(&build(&input(&t, &[]), &mut Mono), "bar-music").is_none(), "nothing plays: no capsule");
        let away = build(&ShellInput { music: Some(view(&p[0], &p)), bar_away: Away::GONE, ..input(&t, &[]) }, &mut Mono);
        assert!(plate(&away, "bar-music").is_none(), "the minimal bar has none");
    }

    #[test]
    fn a_player_that_takes_ratings_gets_like_and_dislike_in_the_capsule() {
        let plain = [player(1, "Firefox", "Видео", Status::Playing)];
        let s = scene(view(&plain[0], &plain), false, None);
        assert!(!s.hits.iter().any(|h| matches!(h.action, Action::Music(MusicAction::Like | MusicAction::Dislike))), "a browser takes no ratings: no buttons");
        let rated = [Player { rating: Some(Rating::Like), ..player(1, "YouTube Music", "Numb", Status::Playing) }];
        let s2 = scene(view(&rated[0], &rated), false, None);
        let at = |icon: Icon| s2.prims.iter().find_map(|q| match q { Prim::Icon { icon: i, rect, color } if *i == icon && rect.y < 60.0 => Some((*rect, *color)), _ => None });
        let (up, up_ink) = at(Icon::ThumbUpOn).expect("👍 filled: the track is liked");
        let (down, _) = at(Icon::ThumbDown).expect("👎 a line");
        let (toggle, _) = at(Icon::MediaPause).unwrap();
        assert!(up.x < down.x && down.x < toggle.x, "after the track, before ⏯");
        assert_eq!((down.x - up.x, toggle.x - down.x), (26.0, 26.0), "16 px icons 10 apart, as the left pill's");
        assert_ne!(up_ink, theme().palette(Mode::Light).text, "a given rating wears the accent");
        assert_eq!(s2.hit_test(up.x + 8.0, up.y + 8.0), Some(&Action::Music(MusicAction::Like)));
        assert_eq!(s2.hit_test(down.x + 8.0, down.y + 8.0), Some(&Action::Music(MusicAction::Dislike)));
        let (wide, narrow) = (plate(&s2, "bar-music").unwrap(), plate(&s, "bar-music").unwrap());
        assert_eq!(wide.x + wide.w - (toggle.x + toggle.w), 12.0, "⏯ still 12 px from the end");
        assert!(wide.w > narrow.w);
    }

    #[test]
    fn a_long_title_is_cut_and_a_narrow_screen_keeps_only_the_button() {
        let mut p = player(1, "YouTube Music", &"Очень длинное название трека ".repeat(6), Status::Paused);
        let all = [p.clone()];
        let s = scene(view(&p, &all), false, None);
        let cap = plate(&s, "bar-music").unwrap();
        assert!(cap.w <= cap::TEXT + cap::PAD + cap::THUMB + cap::GAP + cap::GAP + cap::ICON + cap::PAD, "{}", cap.w);
        assert!(s.prims.iter().any(|q| matches!(q, Prim::Icon { icon: Icon::MediaPlay, rect, .. } if rect.y < 60.0)), "paused: play");
        let t = theme();
        let mut narrow = input(&t, &[]);
        narrow.output = (700.0, 600.0);
        narrow.zone = RectF::new(0.0, 0.0, 700.0, 600.0);
        p.title = "Numb".into();
        let all = [p.clone()];
        let s = build(&ShellInput { music: Some(view(&p, &all)), ..narrow }, &mut Mono);
        if let Some(cap) = plate(&s, "bar-music") {
            assert!(cap.x + cap.w <= plate(&s, "bar-center").unwrap().x, "it never runs under the middle pill");
        }
    }

    #[test]
    fn the_popover_shows_the_track_and_its_controls_under_the_capsule() {
        let p = [player(1, "YouTube Music", "Numb", Status::Playing)];
        let s = scene(view(&p[0], &p), true, None);
        let (pop, cap) = (plate(&s, "pop").unwrap(), plate(&s, "bar-music").unwrap());
        assert_eq!(pop.x, cap.x, "under the capsule");
        assert_eq!(pop.h, height(&view(&p[0], &p)));
        let texts = texts(&s);
        for want in ["Numb", "Linkin Park · Meteora", "1:01", "−2:04", "Открыть «YouTube Music»"] {
            assert!(texts.contains(&want), "{want} in {texts:?}");
        }
        assert!(!texts.contains(&"Плееры"), "one player: no list");
        let play = plate(&s, "music-play").unwrap();
        assert_eq!(s.hit_test(play.x + 26.0, play.y + 26.0), Some(&Action::Music(MusicAction::Toggle)));
        let skips: Vec<Action> = s.hits.iter().filter(|h| matches!(h.action, Action::Music(MusicAction::Previous | MusicAction::Next))).map(|h| h.action.clone()).collect();
        assert_eq!(skips.len(), 2);
        let seek = s.hits.iter().find(|h| matches!(h.action, Action::Slide(SliderKey::MusicPosition, _))).expect("seeking");
        assert!(seek.rect.y < play.y);
        assert!(s.hits.iter().any(|h| matches!(h.action, Action::Slide(SliderKey::MusicVolume, _))));
        let cover = plate(&s, "music-cover").expect("no cover: a note on the accent");
        assert_eq!(s.hit_test(cover.x + 50.0, cover.y + 50.0), Some(&Action::Music(MusicAction::Open)));
        assert_eq!(s.hit_test(1500.0, 800.0), Some(&Action::ClosePop), "a click outside closes it");
    }

    #[test]
    fn several_players_can_be_switched_and_what_cannot_be_done_takes_no_clicks() {
        let mut quiet = player(2, "Firefox", "Видео", Status::Paused);
        quiet.can = Can { play: true, ..Default::default() };
        quiet.length = 0;
        quiet.volume = None;
        let all = [player(1, "YouTube Music", "Numb", Status::Playing), quiet, player(3, "Chromium", "", Status::Stopped)];
        let v = MusicView { open: false, ..view(&all[1], &all) };
        let s = scene(v, true, None);
        let texts = texts(&s);
        assert!(texts.contains(&"Плееры") && texts.contains(&"Играет · Numb") && !texts.contains(&"Chromium"), "players with nothing to show are left out: {texts:?}");
        assert!(!s.hits.iter().any(|h| matches!(h.action, Action::Slide(..))), "a stream that cannot seek and a player without volume: no sliders");
        assert!(!s.hits.iter().any(|h| matches!(h.action, Action::Music(MusicAction::Next | MusicAction::Previous | MusicAction::Open))));
        assert_eq!(items(&v), [Action::Music(MusicAction::Toggle), Action::Music(MusicAction::Pick(1))], "the keyboard walks what can be done");
        assert!(plate(&scene(v, true, Some(1)), "cc-ring").is_some(), "the ring is on the row");
        assert_eq!(pop_items(&PopView { kind: PopKind::Music, system: &SystemState::default(), agents: AgentsPop::default(), music: Some(v), ring: None, sliding: false }).len(), 2);
    }

    #[test]
    fn with_nothing_playing_the_popover_is_not_drawn() {
        let t = theme();
        let s = SystemState::default();
        let pop = Some(PopView { kind: PopKind::Music, system: &s, agents: AgentsPop::default(), music: None, ring: None, sliding: false });
        let scene = build(&ShellInput { pop, ..input(&t, &[]) }, &mut Mono);
        assert!(plate(&scene, "pop").is_none() && !texts(&scene).contains(&"Помощник"));
    }

    #[test]
    fn times_read_as_clocks() {
        assert_eq!(clock(0), "0:00");
        assert_eq!(clock(61_400_000), "1:01");
        assert_eq!(clock(3_723_000_000), "1:02:03");
        assert_eq!(clock(-5), "0:00");
    }
}
