// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Звук sheet's programs, under its outputs: each playback stream of
//! another program on a `.row-l` line of its own — its icon, its name, its
//! own volume on a slider (`wpctl`'s scale, as the output's) and a speaker
//! that mutes it, as the mixers of GNOME, KDE and pavucontrol list them.
//! While NovaOS's voice lowers a stream it says «Приглушено голосом» (it
//! comes back by itself); a stream suspiciously quiet otherwise gets
//! «Вернуть 100%» (#1353: a volume stuck after lowering showed nowhere).
//! The sheet is no taller than the panel: the outputs and the streams share
//! its rows; when they do not all fit, those that need a look show.

use super::sheets::sh;
use super::*;
use nova_paint::{slider, Slider};
use nova_system::{PlayStream, Sound};

/// The rows a sheet has room for under its head (`sheet_rect`'s height
/// with the panel's at most): the outputs and the streams share them.
const ROOM: usize = 5;
/// At least this many streams show when there are, as long as there are rows.
const STREAMS_MIN: usize = 2;
/// «Программы» over the streams.
pub(super) const CAPTION: f32 = 28.0;
/// The name's column; the slider takes the rest of the row.
const NAME_W: f32 = 112.0;
/// The speaker that mutes, and «Вернуть 100%».
const MUTE: f32 = 26.0;
const BACK_H: f32 = 24.0;
const BACK: &str = "Вернуть 100%";

/// How the outputs and the streams share the sheet: `outputs` rows of
/// outputs (one at least: the line that says there are none), then the
/// streams that show, and how many more there are.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Share<'a> {
    pub outputs: usize,
    pub streams: Vec<&'a PlayStream>,
    pub hidden: usize,
}

/// The `n` streams that show: those that need a look (quiet suspiciously,
/// lowered by the voice) are taken first, but they stand in PipeWire's
/// order, so a row does not jump from under the pointer once it is fixed.
fn pick(sound: &Sound, n: usize) -> Vec<&PlayStream> {
    let mut picked: Vec<(usize, &PlayStream)> = sound.streams.iter().enumerate().collect();
    picked.sort_by_key(|(_, s)| !(s.too_quiet() || s.ducked));
    picked.truncate(n);
    picked.sort_by_key(|(i, _)| *i);
    picked.into_iter().map(|(_, s)| s).collect()
}

/// How `outputs` rows of outputs and the streams of `sound` share the rows.
pub(super) fn share(outputs: usize, sound: Option<&Sound>) -> Share<'_> {
    let all = sound.map_or(0, |s| s.streams.len());
    let shown = all.min(STREAMS_MIN.max(ROOM.saturating_sub(outputs)));
    Share { outputs: outputs.min(ROOM - shown), hidden: all - shown, streams: sound.map(|s| pick(s, shown)).unwrap_or_default() }
}

impl Share<'_> {
    /// The height the streams take under the outputs.
    pub fn height(&self) -> f32 {
        if self.streams.is_empty() { 0.0 } else { CAPTION + self.streams.len() as f32 * sh::ROW }
    }

    /// What can be done on each stream, in the keyboard's order: «Вернуть
    /// 100%» where it shows, then its speaker. The sliders are the pointer's.
    pub fn items(&self) -> Vec<Action> {
        self.streams.iter().flat_map(|s| back(s).into_iter().chain([mute(s)])).collect()
    }
}

fn back(s: &PlayStream) -> Option<Action> {
    s.too_quiet().then_some(Action::System(SystemChange::StreamVolume { id: s.id, volume: 100 }))
}

fn mute(s: &PlayStream) -> Action {
    Action::System(SystemChange::StreamMuted { id: s.id, muted: !s.muted })
}

/// The line under a stream's name, if any.
pub(in crate::chrome) fn note(s: &PlayStream) -> Option<&'static str> {
    match () {
        _ if s.muted => Some("Без звука"),
        _ if s.ducked => Some("Приглушено голосом"),
        _ if s.too_quiet() => Some("Очень тихо"),
        _ => None,
    }
}

/// The streams from `y`: «Программы», then a row each, at `alpha` as far as
/// the sheet `clip` reaches them. Returns the rects of [`Share::items`].
pub(super) fn draw(
    c: &mut Ctx,
    (x, y, w): (f32, f32, f32),
    share: &Share,
    sliding: Option<SliderKey>,
    (alpha, clip): (f32, RectF),
    m: &mut dyn Measure,
) -> Vec<(RectF, f32)> {
    if share.streams.is_empty() {
        return Vec::new();
    }
    let head = RectF::new(x, y, w, CAPTION);
    c.prims.push(Prim::Opacity(alpha * motion::coverage(head, clip)));
    let st = c.ts(12.0, 600, c.text2());
    let base = y + CAPTION - 8.0 - 12.0 * 1.3;
    c.text((x + 10.0, base), "Программы", st);
    if share.hidden > 0 {
        let more = format!("ещё {}", share.hidden);
        let st = c.ts(12.0, 400, c.text2());
        let tw = m.text_width(&more, &st);
        c.text((x + w - 10.0 - tw, base), more, st);
    }
    let mut items = Vec::new();
    for (i, s) in share.streams.iter().enumerate() {
        let r = RectF::new(x, y + CAPTION + i as f32 * sh::ROW, w, sh::ROW);
        c.prims.push(Prim::Opacity(alpha * motion::coverage(r, clip)));
        items.extend(row(c, r, s, sliding == Some(SliderKey::Stream(s.id)), m));
    }
    items
}

/// One stream's row; the rects of what it does, in [`Share::items`]' order.
fn row(c: &mut Ctx, r: RectF, s: &PlayStream, sliding: bool, m: &mut dyn Measure) -> Vec<(RectF, f32)> {
    let accent = c.accent();
    let icon_c = if c.dark() { accent[0] } else { accent[1] };
    let cy = r.y + r.h / 2.0;
    let id = s.id;
    // The program's own icon, else the `.ri` disc with a note in the accent.
    let ri = RectF::new(r.x + 10.0, cy - sh::RI / 2.0, sh::RI, sh::RI);
    match c.input.looks.iter().find(|l| !s.icon.is_empty() && l.app_id == s.icon).and_then(|l| l.icon.clone()) {
        Some(bitmap) => c.prims.push(Prim::Bitmap { rect: ri, bitmap, src: None }),
        None => {
            c.plate(format!("cc-stream-{id}-ri"), ri, PlateStyle::fill(sh::RI / 2.0, accent[1].with_alpha(0.12), accent[1].with_alpha(0.12)));
            c.icon(RectF::new(ri.x + 5.5, ri.y + 5.5, 15.0, 15.0), Icon::Music, icon_c);
        }
    }
    let tx = ri.x + sh::RI + 10.0;
    let name_st = c.ts(14.0, 500, c.text_color());
    let name = m.ellipsize(&s.name, NAME_W, &name_st);
    match note(s) {
        Some(line) => {
            c.text((tx, cy - 14.0 * 1.3 + 1.0), name, name_st);
            let ink = if s.ducked && !s.muted { icon_c } else { c.text2() };
            let st = c.ts(11.0, if s.ducked { 500 } else { 400 }, ink);
            let line = m.ellipsize(line, NAME_W + 8.0, &st);
            c.text((tx, cy + 1.0), line, st);
        }
        None => c.text((tx, cy - 14.0 * 1.3 / 2.0), name, name_st),
    }
    let mut items = Vec::new();
    // The speaker at the right, «Вернуть 100%» before it.
    let speaker = RectF::new(r.x + r.w - 10.0 - MUTE, cy - MUTE / 2.0, MUTE, MUTE);
    let mut end = speaker.x - 10.0;
    if let Some(action) = back(s) {
        let st = c.ts(12.0, 600, icon_c);
        let bw = m.text_width(BACK, &st) + 20.0;
        let b = RectF::new(end - bw, cy - BACK_H / 2.0, bw, BACK_H);
        let k = if c.hovered(b, &action) { 0.22 } else { 0.12 };
        c.plate(format!("cc-stream-{id}-back"), b, PlateStyle::fill(BACK_H / 2.0, accent[1].with_alpha(k), accent[1].with_alpha(k)));
        c.text((b.x + 10.0, cy - 12.0 * 1.3 / 2.0), BACK, st);
        c.hits.push(Hit { rect: b, action });
        c.names.push((b, format!("{BACK}: {}", s.name)));
        items.push((b, BACK_H / 2.0));
        end = b.x - 12.0;
    }
    // The slider between the name and the buttons.
    let from = tx + NAME_W + 8.0 + slider::KNOB / 2.0;
    let track = RectF::new(from, cy - slider::HEIGHT / 2.0, (end - slider::KNOB / 2.0 - from).max(0.0), slider::HEIGHT);
    let v = s.volume.min(100);
    let shown = format!("{v}%");
    let tip = sliding.then_some(shown.as_str());
    let knob = c.input.theme.chrome.knob;
    let (ground, track_c) = (c.ground(false), c.pal().track);
    // Muted, it shows faint and still moves (moving it unmutes).
    let bar = Slider { value: f32::from(v) / 100.0, accent, tip, disabled: s.muted };
    c.prims.extend(bar.prims(&format!("cc-stream-{id}-slider"), track, &ground, track_c, knob, m));
    let reach = RectF::new(track.x - slider::KNOB / 2.0, track.y, track.w + slider::KNOB, track.h);
    c.hits.push(Hit { rect: reach, action: Action::Slide(SliderKey::Stream(id), track) });
    c.names.push((reach, format!("Громкость: {}", s.name)));
    let action = mute(s);
    if c.hovered(speaker, &action) {
        c.hover_plate(format!("cc-stream-{id}-mute-hover"), speaker);
    }
    let glyph = if s.muted { Icon::VolumeOff } else { Icon::Volume };
    c.icon(RectF::new(speaker.x + 5.5, speaker.y + 5.5, 15.0, 15.0), glyph, c.text2());
    c.hits.push(Hit { rect: speaker, action });
    c.names.push((speaker, format!("{}: {}", if s.muted { "Включить звук" } else { "Выключить звук" }, s.name)));
    items.push((speaker, MUTE / 2.0));
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(id: u32, volume: u8, ducked: bool) -> PlayStream {
        PlayStream { id, serial: u64::from(id), name: format!("p{id}"), volume, ducked, ..Default::default() }
    }

    fn ids(share: &Share) -> Vec<u32> {
        share.streams.iter().map(|s| s.id).collect()
    }

    #[test]
    fn the_outputs_and_the_streams_share_the_rows() {
        let sound = Sound { streams: vec![stream(1, 80, false), stream(2, 80, false)], ..Default::default() };
        let s = share(3, Some(&sound));
        assert_eq!((s.outputs, ids(&s), s.hidden), (3, vec![1, 2], 0), "the fake laptop: all fits");
        assert_eq!(s.height(), CAPTION + 2.0 * sh::ROW);
        let many = Sound { streams: (1..=6).map(|i| stream(i, 80, false)).collect(), ..Default::default() };
        let s = share(1, Some(&many));
        assert_eq!((s.outputs, s.streams.len(), s.hidden), (1, 4, 2), "one output leaves four rows");
        let s = share(5, Some(&many));
        assert_eq!((s.outputs, s.streams.len(), s.hidden), (3, 2, 4), "two streams always show, the outputs give way");
        let quiet = Sound::default();
        let none = share(4, Some(&quiet));
        assert_eq!((none.outputs, none.streams.len(), none.height()), (4, 0, 0.0), "no programs: the sheet as before");
        assert_eq!(share(7, None).outputs, ROOM);
    }

    #[test]
    fn those_that_need_a_look_show_in_their_place() {
        let sound = Sound { streams: vec![stream(1, 80, false), stream(2, 80, false), stream(4, 20, false), stream(3, 45, true)], ..Default::default() };
        let s = share(3, Some(&sound));
        assert_eq!((ids(&s), s.hidden), (vec![4, 3], 2), "the stuck and the lowered one show, in PipeWire's order");
        let fixed = Sound { streams: vec![stream(4, 100, false), stream(3, 45, true)], ..Default::default() };
        assert_eq!(ids(&share(3, Some(&fixed))), vec![4, 3], "brought back, it keeps its row");
    }

    #[test]
    fn a_stuck_stream_offers_to_come_back_a_lowered_one_does_not() {
        let sound = Sound { streams: vec![stream(4, 20, false), stream(3, 45, true)], ..Default::default() };
        let s = share(1, Some(&sound));
        assert_eq!(s.items(), [
            Action::System(SystemChange::StreamVolume { id: 4, volume: 100 }),
            Action::System(SystemChange::StreamMuted { id: 4, muted: true }),
            Action::System(SystemChange::StreamMuted { id: 3, muted: true }),
        ]);
        assert_eq!(note(&sound.streams[0]), Some("Очень тихо"));
        assert_eq!(note(&sound.streams[1]), Some("Приглушено голосом"));
        assert_eq!(note(&PlayStream { muted: true, ..stream(5, 20, false) }), Some("Без звука"));
        assert_eq!(note(&stream(6, 80, false)), None);
    }
}
