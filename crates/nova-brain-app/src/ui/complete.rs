// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The draft's `/` and `@` list over the composer, as Claude Code's
//!: a card at the composer's
//! left as wide as its words, a command by its name (the `/` is typed
//! already) with what it does in the secondary ink, or a file with its
//! folder, or a chat or project with its folder and «чат»/«проект» at its
//! right; the chosen row lit, ↑ ↓ moving it. A press on a row takes it.
//! The `/` list goes by groups, each under its caption — the window's
//! commands («Помощник»), the skills, the plugins', Claude Code's own — a
//! skill with where it comes from at its right («проект», «мои», a plugin's
//! name); a long list shows [`ROWS`] rows at a time around the chosen one.

use crate::words::ui as w;
use super::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::complete::{mention::Target, offered::Group, Pick, Popup};
use nova_paint::{Icon, PlateStyle};

const ROW: f32 = 32.0;
const PAD: f32 = 6.0;
const RADIUS: f32 = 12.0;
/// The words of a row, in from its edge; past a file's glyph.
const IN: f32 = 10.0;
const GLYPH: f32 = 22.0;
/// Between a name and what it does.
const SPLIT: f32 = 10.0;
/// The narrowest the list goes, as Claude Code's…
const LEAST: f32 = 300.0;
/// …and the widest: a skill's long description is cut.
const MOST: f32 = 600.0;
/// The most rows shown at once.
const ROWS: usize = 12;
/// The caption over the CLI's skills.
const CAPTION: f32 = 28.0;
/// Room kept for a row's tag at its right.
const TAG_GAP: f32 = 12.0;

/// The list `p` over the composer: at `x`, between `top` and `bottom`, no
/// wider than `w`; a low window shows fewer rows, never past its top.
pub(super) fn popup(b: &mut B, p: &Popup, x: f32, (top, bottom): (f32, f32), w: f32, m: &mut dyn Measure) {
    let (ls, ds) = (b.ts(14.0, 400, b.text1()), b.ts(13.0, 400, b.text2()));
    let ts = b.ts(12.0, 400, b.text2());
    let lead = if p.commands { IN } else { IN + GLYPH };
    let tag_w = p.items.iter().map(|i| if i.tag.is_empty() { 0.0 } else { TAG_GAP + m.text_width(&i.tag, &ts) }).fold(0.0, f32::max);
    let natural = p.items.iter().map(|i| m.text_width(name(p, &i.label), &ls) + if i.detail.is_empty() { 0.0 } else { SPLIT + m.text_width(&i.detail, &ds) }).fold(0.0, f32::max);
    let w = (natural + tag_w + lead + IN + 2.0 * PAD).clamp(LEAST, w.clamp(LEAST, MOST));
    // Each group opens with its caption, once there is more than one.
    let groups = p.items.first().map(|f| p.items.iter().any(|i| i.group != f.group)).unwrap_or(false);
    let opens = |i: usize| p.commands && groups && (i == 0 || p.items[i - 1].group != p.items[i].group);
    // The list's height with `fit` rows at most, the chosen one in: its rows and the captions among them.
    let height = |fit: usize| {
        let first = p.selected.saturating_sub(fit - 1);
        let captions = (first..p.items.len()).take(fit).filter(|&i| opens(i)).count();
        2.0 * PAD + p.items.len().clamp(1, fit) as f32 * ROW + captions as f32 * CAPTION
    };
    // The rows shown: all of a short list, else as many as fit (ROWS at most) with the chosen one in;
    // the room keeps one caption, and a row less for each caption more that would stand past the top (#2518).
    let mut fit = (((bottom - top - 2.0 * PAD - CAPTION) / ROW).floor() as usize).clamp(3, ROWS);
    while fit > 3 && height(fit) > bottom - top {
        fit -= 1;
    }
    let first = p.selected.saturating_sub(fit - 1);
    let shown: Vec<_> = p.items.iter().enumerate().skip(first).take(fit).collect();
    let h = height(fit);
    let r = RectF::new(x, bottom - h, w, h);
    // Solid, as the chips' menus: the transcript must not show through the words.
    let fill = b.p.solid_window.with_alpha(1.0);
    b.drops("complete", r, RADIUS, &[(1.0, 0.0, 0.0, b.p.edge), (14.0, 32.0, -10.0, b.p.shadow)]);
    b.plate("complete", r, PlateStyle { rim: b.p.rim, ring: b.p.hair_soft, ..PlateStyle::fill(RADIUS, fill, fill) });
    b.hit(r, BrainAction::Menu);
    let mut y = r.y + PAD;
    if p.items.is_empty() {
        b.line(r.x + PAD + IN, y, ROW, w::finding_files(), ds);
    }
    for (i, item) in shown {
        if opens(i) {
            if i > 0 {
                let c = b.p.hair_soft;
                b.plate("complete-rule", RectF::new(r.x + PAD + IN, y + 6.0, r.w - 2.0 * (PAD + IN), 1.0), PlateStyle::fill(0.0, c, c));
            }
            let cs = b.ts(12.0, 500, b.text2());
            b.line(r.x + PAD + IN, y + 6.0, CAPTION - 6.0, caption(item.group), cs);
            y += CAPTION;
        }
        let row = RectF::new(r.x + PAD, y, r.w - 2.0 * PAD, ROW);
        if i == p.selected {
            let tint = b.p.hover;
            b.plate("complete-on", row, PlateStyle::fill(8.0, tint, tint));
        }
        if !p.commands {
            let icon = match &item.pick {
                Pick::Mention(Target::Chat(_), _) => Icon::Spark,
                Pick::Mention(Target::Project(_), _) => Icon::Briefcase,
                _ if item.label.ends_with('/') => Icon::Folder,
                _ => Icon::File,
            };
            b.icon(RectF::new(row.x + IN, row.y + (ROW - 14.0) / 2.0, 14.0, 14.0), icon, b.text2());
        }
        let mut end = row.x + row.w - IN;
        if !item.tag.is_empty() {
            let tw = m.text_width(&item.tag, &ts);
            b.line(end - tw, row.y, ROW, item.tag.as_str(), ts);
            end -= tw + TAG_GAP;
        }
        let label = name(p, &item.label);
        let lw = m.text_width(label, &ls).min(row.w * 0.6);
        b.line(row.x + lead, row.y, ROW, m.ellipsize(label, lw + 1.0, &ls), ls);
        let dx = row.x + lead + lw + SPLIT;
        if !item.detail.is_empty() && end - dx > 30.0 {
            b.line(dx, row.y, ROW, m.ellipsize(&item.detail, end - dx, &ds), ds);
        }
        b.hit(row, BrainAction::Take(i));
        y += ROW;
    }
}

/// A group's caption.
fn caption(group: Option<Group>) -> &'static str {
    use nova_brain::words::composer::skills as s;
    match group {
        Some(Group::Window) | None => s::group_window(),
        Some(Group::Skills) => s::group_skills(),
        Some(Group::Plugins) => s::group_plugins(),
        Some(Group::Cli) => s::cli(),
    }
}

/// A row's name: a command without its `/`, typed already; a file as it is.
fn name<'a>(p: &Popup, label: &'a str) -> &'a str {
    if p.commands {
        label.strip_prefix('/').unwrap_or(label)
    } else {
        label
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_brain::complete::Item;
    use nova_paint::{Prim, TextStyle};

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    /// The list's card, drawn between `top` and `bottom`.
    fn card(items: Vec<Item>, (top, bottom): (f32, f32)) -> RectF {
        let theme = nova_theme::Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        let (mut out, mut hits) = (Vec::new(), Vec::new());
        let mut b = B {
            out: &mut out, hits: &mut hits, p: theme.palette(nova_theme::Mode::Light), theme: &theme, dark: false, ids: nova_paint::Ids::new("b"),
            pressed: &[], thumbs: None, rich: None, hover: None, menu_hover: None, pulse: 0.0, clip: None, scrolled: Vec::new(), said: Vec::new(),
            read: Default::default(),
        };
        let p = Popup { items, selected: 0, loading: false, commands: true };
        popup(&mut b, &p, 0.0, (top, bottom), 500.0, &mut Mono);
        out.iter().find_map(|p| match p { Prim::Plate { id, rect, .. } if id.contains("complete") => Some(*rect), _ => None }).expect("the card")
    }

    fn item(g: Group, n: usize) -> Item {
        Item { label: format!("/c{n}"), detail: String::new(), pick: Pick::Skill(format!("c{n}")), tag: String::new(), group: Some(g) }
    }

    /// A low window shows fewer rows, never past its top: a `/` list of four
    /// groups, its rows fitted to the room with one caption's height, drew
    /// three more captions over it (#2518).
    #[test]
    fn a_slash_list_with_groups_stays_under_its_top() {
        let items = vec![item(Group::Window, 0), item(Group::Skills, 1), item(Group::Plugins, 2), item(Group::Cli, 3), item(Group::Cli, 4)];
        let r = card(items, (100.0, 300.0));
        assert!(r.y >= 100.0, "the list stands past its top: y {} < 100 (h {})", r.y, r.h);
    }

    /// A list that fits keeps all its rows, as before.
    #[test]
    fn a_list_that_fits_shows_all_its_rows() {
        let items = vec![item(Group::Window, 0), item(Group::Skills, 1), item(Group::Skills, 2)];
        let r = card(items, (0.0, 300.0));
        assert_eq!(r.h, 2.0 * PAD + 3.0 * ROW + 2.0 * CAPTION);
        assert_eq!(r.y, 300.0 - r.h);
    }
}
