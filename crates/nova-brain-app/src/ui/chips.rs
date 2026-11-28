// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The composer's chips, in a row under it as Claude Code's
//!: the chat's folder (its
//! menu: a new chat's recent folders, an open chat's folder in Files and
//! where it can move, «Нет папки» when it went — a host's chat's shows it in
//! Files), «Рабочее дерево» ([`tree_chip`]), a new chat's «Повторять»
//! (its menu, `menu::repeat`), the permission mode by its name
//! (opens the menu of modes; a shield's glyph where its words do not fit), and at the right the model with its effort in
//! the secondary ink after a chip's glyph, «Opus 5.5 Высокое» (opens the model menu, the effort a
//! flyout of it), «Кто делает» — the agent: the CLI on its subscription,
//! «Claude», after a terminal's glyph, or an own agent after a
//! server's (`menu::who`) — then the account's limit (`limit`). The agent
//! and the model are told apart by their words and glyphs (#846). A chip whose menu is
//! open stands on a soft pill. The chips are quiet words on the window, as
//! Claude Code's.

use crate::words::ui as w;
use super::{context, limit, menu, BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::markdown::Link;
use nova_brain::models::Chip;
use nova_brain::BrainApp;
use nova_paint::{Icon, PlateStyle};

/// The row's height, as the mockup's `.chip`.
pub(super) const H: f32 = 26.0;
/// Between two chips.
pub(super) const GAP: f32 = 2.0;
/// The widest a chip's words go; longer ones are shortened.
const MOST: f32 = 220.0;
/// The words of a chip: after a 14 px glyph, 9 px in, and 6 px of room.
const ICON_X: f32 = 9.0;
const ICON: f32 = 14.0;
const TEXT_X: f32 = ICON_X + ICON + 6.0;
const END: f32 = 9.0;
/// Between the model's words and its effort's.
const SPACE: f32 = 5.0;
/// The fewest px of words a chip shows; with less room it is its glyph
/// alone, and its tooltip says what it would ([`Chips::compact`]).
const WORDS_MIN: f32 = 56.0;
/// The model's glyph: a chip, not the agent's terminal (#846).
const MODEL_ICON: Icon = Icon::Cpu;
/// The permission mode's glyph, in a window too narrow for its words.
const MODE_ICON: Icon = Icon::Shield;
/// A chip of its glyph alone.
const COMPACT: f32 = ICON_X + ICON + ICON_X;

/// Where the chips went: the model's, the mode's and the folder's (their
/// menus open over them), the limit's (its tooltip stands over it).
pub(super) struct Chips {
    pub model: RectF,
    pub mode: RectF,
    pub folder: RectF,
    /// A new chat's «Повторять».
    pub repeat: RectF,
    /// «Кто делает».
    pub who: RectF,
    pub limit: Option<RectF>,
    /// How full the context is (its menu opens over it).
    pub context: RectF,
    /// The chips shown as their glyph alone, a narrow window's: where,
    /// what they do and the words their tooltip says.
    pub compact: Vec<(RectF, BrainAction, String)>,
}

/// Whether a chip that wants `natural` px and is given `w` (its words
/// starting `lead` px in) is drawn as its glyph alone: squeezed, its words
/// would have less than [`WORDS_MIN`].
fn compact(w: f32, natural: f32, lead: f32) -> bool {
    w < natural && w - lead - END < WORDS_MIN
}

/// The chips in the row `r`. The mode and the limit keep their words: the
/// folder and the model are shortened first.
pub(super) fn chips(b: &mut B, app: &BrainApp, r: RectF, m: &mut dyn Measure) -> Chips {
    // The cloud's: one chip, the rest is claude.ai's.
    if app.current.is_none() && (app.cloud().next || app.cloud().open.is_some()) {
        let w = super::cloud::chip(b, app, r.x, r.y, H, m);
        let none = RectF::default();
        return Chips { model: none, mode: none, folder: RectF::new(r.x, r.y, w, H), repeat: none, who: none, limit: None, context: none, compact: Vec::new() };
    }
    let folder = app.folder();
    let folder_action = match app.current {
        Some(_) if nova_brain::remote::of(folder).is_some() => BrainAction::OpenLink(Link::Path { path: folder.to_string(), line: None }),
        _ => BrainAction::ChipMenu(Chip::Folder),
    };
    let (x, y) = (r.x, r.y);
    let st = label_style(b);
    let mode = app.chosen_autonomy();
    let mode_w = m.text_width(menu::mode_label(mode), &st) + 2.0 * END;
    let told = limit::current(app);
    let filled = app.context();
    let limit_w = told.map_or(0.0, |t| limit::width(b, t, m) + GAP) + filled.as_ref().map_or(0.0, |c| context::width(b, c, m) + GAP);
    // What the folder and the model share: each its own width while both
    // fit, else the model keeps at least half.
    let (model_words, effort_words) = menu::chip_words(app);
    let gone = app.folder_gone().is_some();
    let folder_label = if gone { crate::words::folder::folder_gone_chip().to_string() } else { short_folder(folder) };
    // A folder on another computer: a server, not a folder of this one.
    let folder_icon = match (gone, nova_brain::remote::of(folder).is_some()) {
        (true, _) => Icon::Alert,
        (false, true) => Icon::Server,
        (false, false) => Icon::Folder,
    };
    let natural = |label: &str, m: &mut dyn Measure| (m.text_width(label, &st) + TEXT_X + END).min(MOST + TEXT_X + END);
    let model_natural = m.text_width(&model_words, &st) + effort_words.as_ref().map_or(0.0, |e| SPACE + m.text_width(e, &st)) + TEXT_X + END;
    let tree = tree_chip(app);
    let tree_w = tree.as_ref().map_or(0.0, |(label, ..)| natural(label, m) + GAP);
    let repeat = repeat_chip(app);
    let repeat_w = repeat.as_ref().map_or(0.0, |label| natural(label, m) + GAP);
    // A narrow window: «Повторять» is its glyph, the folder and the model keep their room.
    let repeat_glyph = repeat.is_some() && r.w - mode_w - limit_w - tree_w - repeat_w < 2.0 * (WORDS_MIN + TEXT_X + END);
    let repeat_w = if repeat_glyph { COMPACT + GAP } else { repeat_w };
    let who_label = app.who_label();
    let who_icon = if app.who_now().1.is_some() { Icon::Server } else { Icon::Terminal };
    let who_full = natural(&who_label, m) + GAP;
    // Its words while the folder and the model keep room for some of theirs.
    let who_glyph = r.w - mode_w - limit_w - tree_w - repeat_w - who_full < 2.0 * (WORDS_MIN + TEXT_X + END);
    let who_w = if who_glyph { COMPACT + GAP } else { who_full };
    // Narrower still: «Рабочее дерево» is its glyph too, so the folder and the model keep theirs.
    let tree_glyph = tree.is_some() && r.w - mode_w - limit_w - tree_w - repeat_w - who_w < 2.0 * (COMPACT + GAP);
    let tree_w = if tree_glyph { COMPACT + GAP } else { tree_w };
    // Narrowest: with the folder and the model glyphs too, the mode's words do
    // not fit — it is its glyph, rather than a stump like «Авт…» (#2155).
    let mode_glyph = r.w - mode_w - limit_w - tree_w - repeat_w - who_w - 2.0 * (COMPACT + GAP) < 0.0;
    let mode_w = if mode_glyph { COMPACT } else { mode_w };
    let room = (r.w - mode_w - limit_w - tree_w - repeat_w - who_w - 2.0 * GAP).max(0.0);
    let (fw, mw) = (natural(&folder_label, m), model_natural.min(MOST + TEXT_X + END));
    let model_w = mw.min((room - fw).max(room / 2.0));
    let folder_w = fw.min(room - model_w);
    // A chip squeezed past its words is its glyph; what it leaves, the other takes.
    let (folder_w, model_w) = match (compact(folder_w, fw, TEXT_X), compact(model_w, mw, TEXT_X)) {
        (true, false) => (COMPACT, mw.min(room - COMPACT)),
        (false, true) => (fw.min(room - COMPACT), COMPACT),
        // Both squeezed: the model is its glyph (its tooltip and name say it),
        // the folder keeps what words it can.
        (true, true) if room - COMPACT - TEXT_X - END >= WORDS_MIN => (fw.min(room - COMPACT), COMPACT),
        (true, true) => (COMPACT, COMPACT),
        (false, false) => (folder_w, model_w),
    };
    let open = |chip: Chip| app.menu.open && app.menu.chip == chip;
    let mut placed = Chips { model: RectF::default(), mode: RectF::default(), folder: RectF::default(), repeat: RectF::default(), who: RectF::default(), limit: None, context: RectF::default(), compact: Vec::new() };
    let fw = if folder_w == COMPACT {
        placed.compact.push((RectF::new(x, y, COMPACT, H), folder_action.clone(), folder.to_string()));
        glyph_chip(b, x, y, folder_icon, folder_action)
    } else {
        if open(Chip::Folder) {
            pill(b, RectF::new(x, y, natural(&folder_label, m).min(folder_w), H));
        }
        let mut st = label_style(b);
        if gone {
            st.color = b.theme.accent.danger;
        }
        chip_in(b, x, y, folder_w, folder_icon, &folder_label, folder_action, st, m)
    };
    placed.folder = RectF::new(x, y, fw, H);
    let mut at = x + fw + GAP;
    if let Some((label, on, action)) = tree {
        let mut st = label_style(b);
        if on {
            // On: the accent's soft tint, its ring and words.
            let accent = b.theme.accent.nova;
            let tint = accent.with_alpha(if b.dark { 0.14 } else { 0.10 });
            b.plate("chip-tree", RectF::new(at, y, tree_w - GAP, H), PlateStyle { ring: accent.with_alpha(0.30), ..PlateStyle::fill(H / 2.0, tint, tint) });
            st.color = accent;
        }
        if tree_glyph {
            placed.compact.push((RectF::new(at, y, COMPACT, H), action.clone(), label));
            b.icon(RectF::new(at + ICON_X, y + (H - ICON) / 2.0, ICON, ICON), Icon::Worktree, st.color);
            b.hit(RectF::new(at, y, COMPACT, H), action);
        } else {
            chip_in(b, at, y, tree_w - GAP, Icon::Worktree, &label, action, st, m);
        }
        at += tree_w;
    }
    if let Some(label) = repeat.clone().filter(|_| repeat_glyph) {
        let action = BrainAction::ChipMenu(Chip::Repeat);
        placed.compact.push((RectF::new(at, y, COMPACT, H), action.clone(), label));
        glyph_chip(b, at, y, Icon::Restart, action);
        placed.repeat = RectF::new(at, y, COMPACT, H);
        at += repeat_w;
    } else if let Some(label) = repeat {
        let mut st = label_style(b);
        let r = RectF::new(at, y, repeat_w - GAP, H);
        if app.repeat.new.is_some() {
            // Chosen: the accent's soft tint, as «Рабочее дерево» on.
            let accent = b.theme.accent.nova;
            let tint = accent.with_alpha(if b.dark { 0.14 } else { 0.10 });
            b.plate("chip-repeat", r, PlateStyle { ring: accent.with_alpha(0.30), ..PlateStyle::fill(H / 2.0, tint, tint) });
            st.color = accent;
        } else if open(Chip::Repeat) {
            pill(b, r);
        }
        chip_in(b, at, y, r.w, Icon::Restart, &label, BrainAction::ChipMenu(Chip::Repeat), st, m);
        placed.repeat = r;
        at += repeat_w;
    }
    // Up to the chips at the right (the limit, «Кто делает», the model): its words are
    // shortened rather than drawn under them (#814).
    let mode_end = r.x + r.w - limit_w - who_w - model_w - GAP;
    let words = menu::mode_label(mode);
    let mode_action = BrainAction::ChipMenu(Chip::Mode);
    // Half a pixel of slack: the room was summed from the same widths (#2155).
    if mode_glyph || mode_end - at + 0.5 < mode_w {
        let mode_r = RectF::new(at, y, COMPACT, H);
        if open(Chip::Mode) {
            pill(b, mode_r);
        }
        placed.compact.push((mode_r, mode_action.clone(), words.to_string()));
        glyph_chip(b, at, y, MODE_ICON, mode_action);
        placed.mode = mode_r;
    } else {
        let mode_r = RectF::new(at, y, mode_w, H);
        if open(Chip::Mode) {
            pill(b, mode_r);
        }
        b.line(at + END, y, H, words, st);
        b.hit(mode_r, mode_action);
        placed.mode = mode_r;
    }
    let mut right = r.x + r.w;
    if let Some(t) = told {
        let at = limit::chip(b, t, right, y, H, open(Chip::Limit), m);
        placed.limit = Some(at);
        right = at.x - GAP;
    }
    if let Some(c) = &filled {
        let at = context::chip(b, c, right, y, H, open(Chip::Context), m);
        placed.context = at;
        right = at.x - GAP;
    }
    let wx = right - (who_w - GAP);
    let who_action = BrainAction::ChipMenu(Chip::Who);
    placed.who = if who_glyph {
        placed.compact.push((RectF::new(wx, y, COMPACT, H), who_action.clone(), w::who_does(&who_label)));
        RectF::new(wx, y, glyph_chip(b, wx, y, who_icon, who_action), H)
    } else {
        let r = RectF::new(wx, y, who_w - GAP, H);
        if open(Chip::Who) {
            pill(b, r);
        }
        // Signed out: in the danger colour, as the note over the composer.
        let mut st = label_style(b);
        if app.signed_out().is_some() {
            st.color = b.theme.accent.danger;
        }
        // Half a pixel of slack: its room is its own width, and rounding must not cut a letter.
        let w = chip_in(b, wx, y, r.w + 0.5, who_icon, &who_label, who_action, st, m);
        RectF::new(wx, y, w, H)
    };
    right = wx - GAP;
    let mx = right - model_w;
    placed.model = if model_w == COMPACT {
        let words = effort_words.as_ref().map_or_else(|| model_words.clone(), |e| format!("{model_words} · {e}"));
        placed.compact.push((RectF::new(mx, y, COMPACT, H), BrainAction::ModelMenu, words));
        RectF::new(mx, y, glyph_chip(b, mx, y, MODEL_ICON, BrainAction::ModelMenu), H)
    } else {
        model_chip(b, RectF::new(mx, y, model_w, H), &model_words, effort_words.as_deref(), open(Chip::Model), m)
    };
    placed
}

/// The model chip in `r`: a chip's glyph, the model in the primary ink, its effort after
/// it in the secondary, as Claude Code's «Opus 5.5 High»; the effort is
/// left out when the model's words would have too little room (a short
/// name, «Opus», needs no more than its own width).
fn model_chip(b: &mut B, r: RectF, model: &str, effort: Option<&str>, open: bool, m: &mut dyn Measure) -> RectF {
    let st = label_style(b);
    let strong = nova_paint::TextStyle { color: b.text1(), ..st };
    let room = r.w - TEXT_X - END;
    let ew = effort.map_or(0.0, |e| m.text_width(e, &st) + SPACE);
    // Half a pixel of slack: the room was summed from the same widths, and
    // rounding must not cut «Opus» to «Op…».
    let least = WORDS_MIN.min(m.text_width(model, &strong));
    let effort = effort.filter(|_| room - ew + 0.5 >= least);
    let used = if effort.is_some() { ew } else { 0.0 };
    let model = m.ellipsize(model, (room - used + 0.5).max(10.0), &strong);
    let mw = m.text_width(&model, &strong);
    let w = (mw + used + TEXT_X + END).min(r.w);
    let at = RectF::new(r.x + r.w - w, r.y, w, H);
    if open {
        pill(b, at);
    }
    b.icon(RectF::new(at.x + ICON_X, r.y + (H - ICON) / 2.0, ICON, ICON), MODEL_ICON, st.color);
    b.line(at.x + TEXT_X, r.y, H, model, strong);
    if let Some(e) = effort {
        b.line(at.x + TEXT_X + mw + SPACE, r.y, H, e, st);
    }
    b.hit(at, BrainAction::ModelMenu);
    at
}

/// The soft pill of a chip whose menu is open, as Claude Code's.
fn pill(b: &mut B, r: RectF) {
    let c = b.p.hover;
    b.plate("chip-open", r, PlateStyle::fill(8.0, c, c));
}

/// A chip of its glyph alone; returns its width.
fn glyph_chip(b: &mut B, x: f32, y: f32, icon: Icon, action: BrainAction) -> f32 {
    let c = label_style(b).color;
    b.icon(RectF::new(x + ICON_X, y + (H - ICON) / 2.0, ICON, ICON), icon, c);
    b.hit(RectF::new(x, y, COMPACT, H), action);
    COMPACT
}

/// One chip `w` wide at most: a glyph and words in style `st` (the glyph
/// takes the words' colour); returns its width.
#[allow(clippy::too_many_arguments)] // a drawing step: the frame being built, where, what it shows, its style and the measure
fn chip_in(b: &mut B, x: f32, y: f32, w: f32, icon: Icon, label: &str, action: BrainAction, st: nova_paint::TextStyle, m: &mut dyn Measure) -> f32 {
    if w < TEXT_X + END {
        return 0.0;
    }
    let text = m.ellipsize(label, (w - TEXT_X - END).max(10.0), &st);
    let w = (m.text_width(&text, &st) + TEXT_X + END).min(w);
    let r = RectF::new(x, y, w, H);
    b.icon(RectF::new(x + ICON_X, y + (H - ICON) / 2.0, ICON, ICON), icon, st.color);
    b.line(x + TEXT_X, y, H, text, st);
    b.hit(r, action);
    w
}

/// «Рабочее дерево»: on a new chat a switch — on, it runs in a git worktree
/// of its own, so parallel chats in one repository do not touch each
/// other's files; on a chat in one, its branch, which opens its folder.
/// `None`: a chat in its folder as it is.
fn tree_chip(app: &BrainApp) -> Option<(String, bool, BrainAction)> {
    // A worktree is made on this computer: not for a host's folder.
    if nova_brain::remote::of(app.folder()).is_some() {
        return None;
    }
    match (app.current, app.shown_tree()) {
        (None, _) => Some((w::worktree().into(), app.pasts.isolate, BrainAction::History(super::sidebar::history::HistoryAction::Isolate))),
        (Some(_), Some(tree)) => Some((tree.branch(), false, BrainAction::OpenLink(Link::Path { path: tree.path.to_string_lossy().into_owned(), line: None }))),
        (Some(_), None) => None,
    }
}

/// A new chat's «Повторять», or how often it will: none for an open chat.
fn repeat_chip(app: &BrainApp) -> Option<String> {
    app.current.is_none().then(|| app.repeat.new.map_or_else(|| crate::words::repeat::repeat().to_string(), |e| e.said()))
}

/// The chips' words: the secondary text, as Claude Code's (4.5 : 1 on the window).
fn label_style(b: &B) -> nova_paint::TextStyle {
    b.ts(13.0, 400, b.text2())
}

/// The folder as its last two parts from home: `~/projects/NovaOS`; home
/// itself in words, a lone `~` says nothing to most. A host's folder is
/// its name after the host: `build-node:NovaOS`, the menu says the rest.
fn short_folder(path: &str) -> String {
    if let Some(r) = nova_brain::remote::of(path) {
        return format!("{}:{}", r.host, r.path.trim_end_matches('/').rsplit('/').next().filter(|n| !n.is_empty()).unwrap_or("/"));
    }
    let short = nova_paths::xdg::tilde(path);
    if short.trim_end_matches('/') == "~" {
        return w::home_folder().into();
    }
    let parts: Vec<&str> = short.trim_end_matches('/').split('/').collect();
    match parts.len() {
        0..=3 => short,
        n => format!("…/{}", parts[n - 2..].join("/")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_deep_folder_shows_its_last_two_parts() {
        assert_eq!(short_folder("/srv/data/projects/NovaOS/crates"), "…/NovaOS/crates");
        assert_eq!(short_folder("/srv/data"), "/srv/data");
        assert_eq!(short_folder("ssh://bs/~/projects/NovaOS"), "bs:NovaOS");
        assert_eq!(short_folder("ssh://bs/~"), "bs:~");
        assert_eq!(short_folder("ssh://bs/"), "bs:/");
        if let Some(home) = std::env::var_os("HOME") {
            assert_eq!(short_folder(&home.to_string_lossy()), w::home_folder());
        }
    }
}
