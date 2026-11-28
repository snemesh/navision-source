// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A catalog's skill looked at before it is installed: where it comes
//! from, «В проект» and «Мне», its package — every file, the scripts
//! first and marked (somebody else's code Claude may run) — and its
//! `SKILL.md` drawn as the chat draws an answer (`ui::md`), its
//! frontmatter shown as it is. One scrolled column; laid out once per
//! text, width and look.

use super::{act, SkillAction};
use crate::ui::kit::Area;
use crate::ui::md;
use crate::ui::B;
use crate::words::kit::skills as w;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::kit::skills::catalog::Preview;
use nova_brain::kit::skills::Place;
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, Icon, Tint};
use std::cell::RefCell;
use std::sync::Arc;

/// The most of a `SKILL.md` drawn. A skill is a few pages of instructions
/// (Anthropic's guide: under 500 lines); its layout is made on the
/// window's thread, so a file of megabytes would stall the window for
/// nothing — what is past this is said to be there, not drawn.
const MOST_SHOWN: usize = 64 << 10;
/// A file's row in the package list.
const FILE_ROW: f32 = 20.0;

thread_local! {
    /// The last layout: (its key, the rows).
    static LAID: RefCell<Option<(u64, Arc<md::Laid>)>> = const { RefCell::new(None) };
}

/// The preview from `y` to the area's bottom.
pub(super) fn body(b: &mut B, app: &mut BrainApp, a: Area, y: f32, m: &mut dyn Measure) {
    let Some(p) = app.projects.kit.skills.preview.clone() else { return };
    let busy = app.projects.kit.skills.busy.is_some();
    let back = Button::new(w::back(), Size::S).icon(Icon::ChevLeft);
    let bw = b.button("kp-skill-back", a.x, y, back, act(SkillAction::Back), m);
    let mine = Button::new(w::to_mine(), Size::S).disabled(busy);
    let project = Button::new(w::to_project(), Size::S).tint(Tint::Accent(b.theme.accent.chosen[1])).disabled(busy);
    let (mw, pw) = (mine.width(m), project.width(m));
    let right = a.x + a.w;
    b.button("kp-skill-get-mine", right - mw, y, mine, act(SkillAction::Get(Place::Mine)), m);
    b.button("kp-skill-get-project", right - mw - 8.0 - pw, y, project, act(SkillAction::Get(Place::Project)), m);
    let room = (a.w - bw - mw - pw - 36.0).max(40.0);
    let ns = b.ts(16.0, 600, b.text1());
    let name = m.ellipsize(&p.entry.name, room, &ns);
    let nx = a.x + bw + 12.0;
    let nw = m.text_width(&name, &ns);
    b.line(nx, y, Size::S.height(), name, ns);
    let ts = b.ts(11.5, 400, b.p.text_tertiary);
    if room - nw > 40.0 {
        b.line(nx + nw + 8.0, y + 1.0, Size::S.height(), m.ellipsize(&p.entry.catalog, room - nw - 8.0, &ts), ts);
    }
    let mut y = y + Size::S.height() + 8.0;
    let ls = b.ts(12.5, 400, b.text2());
    b.line(a.x + 2.0, y, 18.0, m.ellipsize(&super::rows::under(&p.entry), a.w - 4.0, &ls), ls);
    y += 20.0;
    let scripts = p.files.iter().filter(|f| f.script).count();
    let (said, color) = if scripts > 0 { (w::scripts_note(scripts), b.theme.accent.warning) } else { (w::no_scripts().to_string(), b.text2()) };
    let ws = b.ts(12.5, 500, color);
    for r in nova_paint::wrap::ranges(&said, a.w - 4.0, &ws, m) {
        b.line(a.x + 2.0, y, 18.0, said[r].trim(), ws);
        y += 18.0;
    }
    y += 10.0;
    column(b, app, &p, a, y, m);
}

/// The scrolled column: the files, then the `SKILL.md`.
fn column(b: &mut B, app: &mut BrainApp, p: &Preview, a: Area, top: f32, m: &mut dyn Measure) {
    let view = RectF::new(a.main.x, top, a.main.w, (a.bottom - top).max(0.0));
    let laid = laid(b, app, p, a.w - 32.0, m);
    let files_h = 26.0 + p.files.len() as f32 * FILE_ROW + 14.0;
    let text_h: f32 = laid.rows.iter().map(|(h, _)| *h).sum::<f32>() + 32.0;
    let scroll = app.projects.kit.scroll.clamp(0.0, (files_h + text_h - view.h).max(0.0));
    app.projects.kit.scroll = scroll;
    b.clip(Some(view));
    let mut y = top - scroll;
    let hs = b.ts(13.0, 600, b.text1());
    b.line(a.x + 2.0, y, 22.0, format!("{} · {}", w::files_tab(), w::FILES.count(p.files.len())), hs);
    y += 26.0;
    for f in &p.files {
        if y + FILE_ROW >= view.y && y <= view.y + view.h {
            file_row(b, f, RectF::new(a.x, y, a.w, FILE_ROW), m);
        }
        y += FILE_ROW;
    }
    y += 14.0;
    let plate = RectF::new(a.x, y, a.w, text_h);
    b.frost("kp-skill-md", plate, 14.0);
    let (x0, mut ry) = (a.x + 16.0, y + 16.0);
    let mut spans = Vec::new();
    for (i, (h, _)) in laid.rows.iter().enumerate() {
        if ry + h >= view.y && ry <= view.y + view.h {
            spans.push((i, ry, *h));
        }
        ry += h;
    }
    // The backdrops (a code block's plate, a quote's bar) under the rows, as the transcript draws them.
    md::backs(b, &laid, &spans, x0, a.w - 32.0);
    for &(i, ry, h) in &spans {
        // A row's plates are named by its place in the document, as the transcript's are.
        let was = b.ids.item(Some(i as u64));
        md::draw(b, &laid.rows[i].1, RectF::new(x0, ry, a.w - 32.0, h), view, None, m);
        b.ids.item(was);
    }
    b.clip(None);
}

/// A file of the package: its path, size and, for a script, the mark.
fn file_row(b: &mut B, f: &nova_brain::kit::skills::stage::File, r: RectF, m: &mut dyn Measure) {
    let warn = b.theme.accent.warning;
    let ps = b.mono(12.0, if f.script { warn } else { b.text2() });
    let size = nova_words::size(f.size);
    let ss = b.ts(11.5, 400, b.p.text_tertiary);
    let sw = m.text_width(&size, &ss);
    let mut right = r.x + r.w - 4.0 - sw;
    b.line(right, r.y, r.h, size, ss);
    if f.script {
        let ts = b.ts(11.5, 600, warn);
        let tw = m.text_width(w::script(), &ts);
        right -= tw + 12.0;
        b.line(right, r.y, r.h, w::script(), ts);
    }
    b.icon(RectF::new(r.x + 4.0, r.y + 3.0, 14.0, 14.0), if f.script { Icon::Alert } else { Icon::File }, if f.script { warn } else { b.p.text_tertiary });
    b.line(r.x + 24.0, r.y, r.h, m.ellipsize(&f.path, (right - r.x - 36.0).max(20.0), &ps), ps);
}

/// The `SKILL.md` as markdown: its frontmatter as a block of YAML, cut
/// to [`MOST_SHOWN`].
pub(super) fn markdown(text: &str) -> String {
    let (shown, cut) = shown(text);
    let text = shown.to_string();
    let mut out = match text.strip_prefix("---\n").and_then(|rest| rest.split_once("\n---")) {
        Some((front, body)) => format!("```yaml\n{front}\n```\n{}", body.trim_start_matches('-')),
        None => text,
    };
    if cut {
        out.push_str("\n\n…");
    }
    out
}

/// What of `text` is drawn: its first [`MOST_SHOWN`] bytes; and whether it was cut.
fn shown(text: &str) -> (&str, bool) {
    let text = text.trim_start_matches('\u{feff}');
    if text.len() <= MOST_SHOWN {
        return (text, false);
    }
    let mut at = MOST_SHOWN;
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    (&text[..at], true)
}

/// The preview's layout, `width` wide: kept while its text, width and look stay.
fn laid(b: &mut B, app: &BrainApp, p: &Preview, width: f32, m: &mut dyn Measure) -> Arc<md::Laid> {
    let styles = md::Styles::of(b);
    // Keyed by what is drawn, not the whole file: hashed on every frame.
    let key = nova_paint::Ids::key(&(shown(&p.text), p.text.len(), width.to_bits(), styles.key(), b.dark));
    if let Some(l) = LAID.with(|c| c.borrow().as_ref().filter(|(k, _)| *k == key).map(|(_, l)| l.clone())) {
        return l;
    }
    let env = md::Env { styles, expanded: &app.expanded, cwd: "", scale: b.scale() };
    // Its own rows' keys: a session no chat has.
    let laid = Arc::new(md::lay(&nova_brain::markdown::parse(&markdown(&p.text)), (u64::MAX - 1, 0), width, &env, None, m));
    LAID.with(|c| *c.borrow_mut() = Some((key, laid.clone())));
    laid
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_frontmatter_shows_as_yaml_and_a_huge_file_is_cut() {
        let md = super::markdown("---\nname: pdf\nallowed-tools: Bash\n---\n# PDF\n\nText");
        assert_eq!(md, "```yaml\nname: pdf\nallowed-tools: Bash\n```\n\n# PDF\n\nText");
        let huge = "я".repeat(super::MOST_SHOWN);
        assert!(super::markdown(&huge).len() <= super::MOST_SHOWN + 5 && super::markdown(&huge).ends_with('…'));
    }
}
