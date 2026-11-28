// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The provider's voices as a grid of tiles: a round ▶ to hear a voice
//! (■ while it plays), its name and a line about it (gender, the language
//! it sounds native in, a note); the chosen one ringed and ticked. As many
//! columns and rows as the window holds; the rest on further pages. Over
//! the grid, filters (when the voices say their gender), how many there
//! are, a fresh list and the pages; without a key, why there are none.

use super::*;
use crate::chrome::hover::is_hit;

/// A voice to pick.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct VoiceTile<'a> {
    pub name: &'a str,
    pub line: &'a str,
    pub chosen: bool,
    pub playing: bool,
}

/// The voices tab.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct VoicesPanel<'a> {
    /// All of them, in order (the page shows its share).
    pub tiles: &'a [VoiceTile<'a>],
    /// Filters over the list (empty: none), and the one on.
    pub filters: &'a [&'a str],
    pub filter: usize,
    /// The page asked for (held in range here).
    pub page: usize,
    /// How many and in what order («24 голоса · родные первыми»).
    pub summary: &'a str,
    /// Why there are none, and a button to fix it («Добавить ключ»).
    pub empty: &'a str,
    pub fix: &'a str,
    /// The list is coming; it can be asked for again.
    pub busy: bool,
    pub refresh: bool,
}

/// Geometry of the grid.
mod geo {
    pub const TILE_H: f32 = 54.0;
    pub const MIN_W: f32 = 196.0;
    pub const GAP: f32 = 10.0;
    pub const HEAD: f32 = 32.0;
    pub const HEAD_GAP: f32 = 12.0;
    pub const PLAY: f32 = 30.0;
    pub const R: f32 = 12.0;
}

/// How the grid fits `area`: columns, rows, and so a page.
pub fn grid(area: RectF) -> (usize, usize) {
    let cols = (((area.w + geo::GAP) / (geo::MIN_W + geo::GAP)).floor() as usize).clamp(1, 4);
    let rows = (((area.h - geo::HEAD - geo::HEAD_GAP + geo::GAP) / (geo::TILE_H + geo::GAP)).floor().max(1.0)) as usize;
    (cols, rows)
}

pub(super) fn panel(c: &mut Ctx, p: &VoicesPanel, area: RectF, m: &mut dyn Measure) {
    let (cols, rows) = grid(area);
    let per = cols * rows;
    let pages = p.tiles.len().div_ceil(per).max(1);
    let page = p.page.min(pages - 1);
    head(c, p, area, page, pages, m);
    let top = area.y + geo::HEAD + geo::HEAD_GAP;
    let w = ((area.w - (cols as f32 - 1.0) * geo::GAP) / cols as f32).floor();
    if p.tiles.is_empty() && p.busy {
        // The list is coming: the grid's places, faint.
        for k in 0..per {
            let r = RectF::new(area.x + (k % cols) as f32 * (w + geo::GAP), top + (k / cols) as f32 * (geo::TILE_H + geo::GAP), w, geo::TILE_H);
            let fill = c.pal().track.with_alpha(c.pal().track.a * 0.6);
            c.plate(format!("set-speech-voice-wait-{k}"), r, PlateStyle::fill(geo::R, fill, fill));
        }
        return;
    }
    if p.tiles.is_empty() {
        empty(c, p, RectF::new(area.x, top, area.w, area.h - geo::HEAD - geo::HEAD_GAP), m);
        return;
    }
    for (k, (i, t)) in p.tiles.iter().enumerate().skip(page * per).take(per).enumerate() {
        let (col, row) = (k % cols, k / cols);
        let r = RectF::new(area.x + col as f32 * (w + geo::GAP), top + row as f32 * (geo::TILE_H + geo::GAP), w, geo::TILE_H);
        tile(c, i, t, r, m);
    }
}

/// Filters or the summary at the left; a fresh list and the pages at the right.
fn head(c: &mut Ctx, p: &VoicesPanel, area: RectF, page: usize, pages: usize, m: &mut dyn Measure) {
    let cy = area.y + geo::HEAD / 2.0;
    let mut right = area.x + area.w;
    if pages > 1 {
        let d = 28.0;
        let next = RectF::new(right - d, cy - d / 2.0, d, d);
        let shown = format!("{} / {}", page + 1, pages);
        let st = c.ts(13.0, 500, c.text2());
        let sw = m.text_width(&shown, &st);
        let prev = RectF::new(next.x - 10.0 - sw - 10.0 - d, next.y, d, d);
        nav(c, "set-speech-prev", prev, Icon::ChevLeft, (page > 0).then(|| Action::from(SpeechAction::Page(page - 1))));
        c.text((prev.x + d + 10.0, cy - 13.0 * 1.3 / 2.0), shown, st);
        nav(c, "set-speech-next", next, Icon::ChevRight, (page + 1 < pages).then(|| Action::from(SpeechAction::Page(page + 1))));
        right = prev.x - 12.0;
    }
    if p.refresh {
        let d = 28.0;
        let r = RectF::new(right - d, cy - d / 2.0, d, d);
        nav(c, "set-speech-refresh", r, Icon::Restore, (!p.busy).then_some(Action::from(SpeechAction::Refresh)));
        right = r.x - 12.0;
    }
    let mut x = area.x;
    if !p.filters.is_empty() {
        let items = one_of(p.filters, p.filter);
        let input = c.input;
        let hovered = |b: RectF, i: usize| input.hover.is_some_and(|h| is_hit(h, b, &Action::from(SpeechAction::Filter(i))));
        let rects = c.segments("set-speech-filter", x, cy, right - x, &items, Tint::Clear, false, &hovered, m);
        if let Some(last) = rects.last() {
            x = last.x + last.w + 14.0;
        }
        for (i, b) in rects.into_iter().enumerate() {
            c.hits.push(Hit { rect: b, action: Action::from(SpeechAction::Filter(i)) });
        }
    }
    let summary = if p.busy { "Загружаю голоса…" } else { p.summary };
    let st = c.ts(12.5, 400, c.text2());
    if right - x > 40.0 {
        c.text((x, cy - 12.5 * 1.3 / 2.0), m.ellipsize(summary, right - x, &st), st);
    }
}

/// A small round button of the head; without an action it is dimmed and does nothing.
fn nav(c: &mut Ctx, id: &str, r: RectF, icon: Icon, action: Option<Action>) {
    let hovered = action.as_ref().is_some_and(|a| c.hovered(r, a));
    c.glass_round(id.to_string(), r, false, hovered, nova_paint::Press::default());
    let color = if action.is_some() { c.text_color() } else { c.text2().with_alpha(0.45) };
    c.icon(RectF::new(r.x + 7.0, r.y + 7.0, r.w - 14.0, r.h - 14.0), icon, color);
    if let Some(action) = action {
        c.hits.push(Hit { rect: r, action });
    }
}

fn tile(c: &mut Ctx, i: usize, t: &VoiceTile, r: RectF, m: &mut dyn Measure) {
    let id = format!("set-speech-voice-{i}");
    let choose = Action::from(SpeechAction::Voice(i));
    let pal = c.pal().clone();
    if t.chosen {
        c.shadows(&format!("{id}-ring"), r, geo::R, &[(0.0, 0.0, 2.0, pal.ring_gap), (0.0, 0.0, 4.0, c.accent()[1])]);
    }
    let fill = if t.chosen {
        c.accent()[1].with_alpha(if c.dark() { 0.22 } else { 0.08 })
    } else if c.hovered(r, &choose) {
        pal.line
    } else {
        c.group_fill()
    };
    let base = c.group_fill();
    c.plate(id.clone(), r, PlateStyle { ring: pal.hair_soft, ..PlateStyle::fill(geo::R, base, base) });
    if fill != base {
        c.plate(format!("{id}-tint"), r, PlateStyle::fill(geo::R, fill, fill));
    }
    c.hits.push(Hit { rect: r, action: choose });
    let play = RectF::new(r.x + 12.0, r.y + (r.h - geo::PLAY) / 2.0, geo::PLAY, geo::PLAY);
    round(c, &format!("{id}-play"), play, if t.playing { Icon::Stop } else { Icon::Play }, t.playing, Action::from(SpeechAction::Play(i)));
    let tx = play.x + geo::PLAY + 12.0;
    let tw = r.x + r.w - 12.0 - tx - if t.chosen { 22.0 } else { 0.0 };
    let ns = c.ts(14.0, 600, c.text_color());
    let ls = c.ts(12.0, 400, c.text2());
    if t.line.is_empty() {
        c.text((tx, r.y + (r.h - 14.0 * 1.3) / 2.0), m.ellipsize(t.name, tw, &ns), ns);
    } else {
        c.text((tx, r.y + 9.0), m.ellipsize(t.name, tw, &ns), ns);
        c.text((tx, r.y + 29.0), m.ellipsize(t.line, tw, &ls), ls);
    }
    if t.chosen {
        let tick = c.accent()[1];
        c.icon(RectF::new(r.x + r.w - 12.0 - 16.0, r.y + (r.h - 16.0) / 2.0, 16.0, 16.0), Icon::Check, tick);
    }
}

/// No voices: why, and the button that fixes it.
fn empty(c: &mut Ctx, p: &VoicesPanel, r: RectF, m: &mut dyn Measure) {
    let h = r.h.min(170.0);
    let box_ = RectF::new(r.x, r.y, r.w, h);
    let fill = c.group_fill();
    c.plate("set-speech-empty", box_, PlateStyle { ring: c.pal().hair_soft, ..PlateStyle::fill(14.0, fill, fill) });
    let ic = RectF::new(box_.x + (box_.w - 40.0) / 2.0, box_.y + 24.0, 40.0, 40.0);
    c.squircle("set-speech-empty-ic", ic, Icon::Key, c.input.theme.accent.peach);
    let st = c.ts(13.5, 500, c.text_color());
    let line = m.ellipsize(p.empty, box_.w - 40.0, &st);
    let lw = m.text_width(&line, &st);
    c.text((box_.x + (box_.w - lw) / 2.0, ic.y + 52.0), line, st);
    if !p.fix.is_empty() {
        let bw = button_width(p.fix, Some(Icon::Key), m);
        button(c, "set-speech-empty-fix", box_.x + (box_.w - bw) / 2.0, ic.y + 80.0, p.fix, Some(Icon::Key), Tint::Accent(c.accent()[1]), Action::from(SpeechAction::GoKey), false, m);
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::super::testkit::*;
    use super::super::tests::*;
    use super::*;

    fn tiles(n: usize) -> &'static [VoiceTile<'static>] {
        let names: Vec<&'static str> = (0..n).map(|i| &*Box::leak(format!("Голос {i}").into_boxed_str())).collect();
        Box::leak(names.into_iter().enumerate().map(|(i, name)| VoiceTile { name, line: "Мужской · русский", chosen: i == 3, playing: i == 1 }).collect::<Vec<_>>().into_boxed_slice())
    }

    fn voices(p: VoicesPanel<'static>, output: (f32, f32)) -> Scene {
        scene_of(SpeechView { providers: providers(), tabs: TABS, panel: SpeechPanel::Voices(p), ..Default::default() }, output)
    }

    #[test]
    fn a_page_of_tiles_each_to_choose_and_to_hear_and_pages_for_the_rest() {
        let s = voices(VoicesPanel { tiles: tiles(40), filters: &["Все", "Женские", "Мужские"], page: 1, summary: "40 голосов", refresh: true, ..Default::default() }, (1920.0, 1080.0));
        let acts = actions(&s);
        let shown: Vec<usize> = acts.iter().filter_map(|a| if let SpeechAction::Voice(i) = a { Some(*i) } else { None }).collect();
        assert!(!shown.is_empty() && shown.iter().all(|i| *i >= shown.len()), "the second page: {shown:?}");
        for i in &shown {
            assert!(acts.contains(&SpeechAction::Play(*i)), "{i}: its ▶");
        }
        assert!(acts.contains(&SpeechAction::Page(0)) && acts.contains(&SpeechAction::Page(2)), "back and forth");
        assert!(acts.contains(&SpeechAction::Filter(2)) && acts.contains(&SpeechAction::Refresh));
        // The ▶ wins over the tile under it.
        let play = s.hits.iter().find(|h| h.action == Action::from(SpeechAction::Play(shown[0]))).unwrap().rect;
        assert_eq!(s.hit_test(play.x + play.w / 2.0, play.y + play.h / 2.0), Some(&Action::from(SpeechAction::Play(shown[0]))));
        let last = plate(&s, &format!("set-speech-voice-{}", shown.last().unwrap())).unwrap();
        assert!(last.y + last.h <= plate(&s, "set-speech-bar").unwrap().y - 10.0, "the grid stays over the bar");
    }

    #[test]
    fn the_chosen_voice_is_ringed_and_the_playing_one_shows_stop() {
        let s = voices(VoicesPanel { tiles: tiles(6), ..Default::default() }, (1920.0, 1080.0));
        assert!(s.prims.iter().any(|p| matches!(p, Prim::Shadow { id, .. } if id.starts_with("set-speech-voice-3-ring"))));
        assert!(s.prims.iter().any(|p| matches!(p, Prim::Icon { icon: Icon::Stop, .. })), "the one playing");
        assert!(!actions(&s).iter().any(|a| matches!(a, SpeechAction::Page(_))), "one page, no pager");
    }

    #[test]
    fn a_list_on_its_way_shows_the_grid_s_places() {
        let s = voices(VoicesPanel { busy: true, refresh: true, ..Default::default() }, (1920.0, 1080.0));
        assert!(plate(&s, "set-speech-voice-wait-0").is_some() && plate(&s, "set-speech-empty").is_none());
        assert!(texts(&s).contains(&"Загружаю голоса…"));
        assert!(!actions(&s).contains(&SpeechAction::Refresh), "no fresh list while one comes");
    }

    #[test]
    fn without_voices_the_page_says_why_and_offers_the_fix() {
        let s = voices(VoicesPanel { empty: "Нужен ключ xAI, чтобы показать голоса", fix: "Добавить ключ", ..Default::default() }, (1440.0, 900.0));
        assert!(texts(&s).contains(&"Нужен ключ xAI, чтобы показать голоса"));
        assert!(actions(&s).contains(&SpeechAction::GoKey));
        assert_eq!(grid(RectF::new(0.0, 0.0, 722.0, 300.0)).0, 3, "three columns in a wide window");
        assert_eq!(grid(RectF::new(0.0, 0.0, 420.0, 300.0)).0, 2);
    }
}
