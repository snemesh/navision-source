// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Файлы»: the chat's folder, as Claude Code's file pane — a tree whose
//! folders open in place (▸ ▾), a file opens to its text in the pane with
//! its lines numbered, «‹» goes back to the tree. Over it, the folder opens
//! in an editor of the machine («Открыть в VS Code») or in Files; the file
//! shown, in NovaOS's editor. What it shows is the model's
//! ([`nova_brain::changes::files`]): drawing it asks for what is missing,
//! so nothing is read while it is closed.

use crate::ui::chat_menu::ChatAct;
use crate::words::ui as w;
use super::{BrainAction, Pane, Part, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::changes::files::{Row, Text};
use nova_brain::layout::PaneId;
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, Icon};

pub(super) struct Files;

pub(crate) const ID: PaneId = PaneId("files");

/// A row of the tree, and how far each level is set in.
const ROW: f32 = 26.0;
const STEP: f32 = 14.0;
/// A line of a file's text, and where its numbers go.
const LINE: f32 = 18.0;
const GUTTER: f32 = 44.0;
/// The buttons' bar over the tree, and the file's head over its text.
const BAR: f32 = 44.0;
const TOP: f32 = 4.0;
const BOTTOM: f32 = 16.0;

impl Pane for Files {
    fn id(&self) -> PaneId {
        ID
    }
    fn title(&self) -> &'static str {
        w::files()
    }
    fn label(&self, app: &BrainApp) -> String {
        let name = app.changes.files.root().and_then(|r| r.file_name()).map(|n| n.to_string_lossy().into_owned());
        name.map_or_else(|| self.title().to_string(), |n| format!("{} · {n}", self.title()))
    }
    fn icon(&self) -> Icon {
        Icon::Folder
    }
    fn offset<'a>(&self, app: &'a mut BrainApp) -> Option<&'a mut f32> {
        Some(&mut app.changes.files.scroll)
    }
    fn name(&self, _app: &BrainApp, what: &str) -> String {
        match what.split_once(':') {
            Some(("dir" | "file", path)) => path.to_string(),
            _ if what == "back" => w::files_back().into(),
            _ => format!("{}: {what}", self.title()),
        }
    }
    fn act(&self, app: &mut BrainApp, what: &str) {
        match what.split_once(':') {
            Some(("dir", path)) => {
                app.changes.files.toggle(path);
                app.want_files();
            }
            Some(("file", path)) => app.choose_file(Some(path)),
            _ if what == "back" => app.choose_file(None),
            _ => {}
        }
    }
    fn draw(&self, b: &mut B, app: &mut BrainApp, r: RectF, m: &mut dyn Measure) {
        app.want_files();
        b.hit(r, BrainAction::Pane(ID, String::new()));
        let Some(id) = app.current else { return quiet(b, r, w::files_no_chat(), m) };
        let files = &app.changes.files;
        if let (Some(path), Some(root)) = (files.chosen.clone(), files.root().map(|p| p.to_path_buf())) {
            head(b, &path, &root.join(&path).to_string_lossy(), r, m);
            let body = RectF::new(r.x, r.y + BAR, r.w, r.h - BAR);
            return text(b, app, body, m);
        }
        bar(b, app, id, r, m);
        let body = RectF::new(r.x, r.y + BAR, r.w, r.h - BAR);
        let files = &app.changes.files;
        if let Some(why) = files.failed() {
            return quiet(b, body, &w::files_failed(why), m);
        }
        if files.reading() {
            return quiet(b, body, w::files_reading(), m);
        }
        let rows = files.rows();
        if rows.is_empty() {
            return quiet(b, body, w::files_empty(), m);
        }
        let total = TOP + rows.len() as f32 * ROW + BOTTOM;
        let scroll = app.changes.files.scroll.clamp(0.0, (total - body.h).max(0.0));
        app.changes.files.scroll = scroll;
        b.clip(Some(body));
        let from = b.out.len();
        // What the window's viewer may scroll into sight is drawn too.
        let reach = nova_app::reach(body);
        let mut y = body.y + TOP - scroll;
        for row in &rows {
            if y + ROW > reach.y && y < reach.y + reach.h {
                tree_row(b, row, RectF::new(body.x + 8.0, y, body.w - 16.0, ROW), m);
            }
            y += ROW;
        }
        b.scrolled(Part::Pane(ID), from, body, (total - body.h).max(0.0));
        b.clip(None);
    }
}

/// The buttons over the tree: the folder in each editor found, and in Files.
fn bar(b: &mut B, app: &BrainApp, id: u64, r: RectF, m: &mut dyn Measure) {
    // A host's folder opens in no program of this computer.
    if app.sessions.iter().find(|s| s.id == id).is_some_and(|s| nova_brain::remote::of(&s.cwd).is_some()) {
        return;
    }
    let y = r.y + (BAR - Size::S.height()) / 2.0;
    let mut x = r.x + 16.0;
    for (i, ide) in app.changes.files.ides().iter().enumerate().take(2) {
        let label = w::open_in(ide.name);
        let button = Button::new(&label, Size::S).icon(Icon::Code);
        if x + button.width(m) > r.x + r.w - 16.0 {
            break;
        }
        x += b.button(&format!("files-ide-{i}"), x, y, button, BrainAction::Chat(ChatAct::Ide(id, i)), m) + 8.0;
    }
    let files = Button::new(crate::words::side::open_folder(), Size::S).icon(Icon::Folder);
    if x + files.width(m) <= r.x + r.w - 16.0 {
        b.button("files-folder", x, y, files, BrainAction::Chat(ChatAct::Folder(id)), m);
    }
}

/// The file's head over its text: «‹», its path, «В редакторе».
fn head(b: &mut B, path: &str, full: &str, r: RectF, m: &mut dyn Measure) {
    let y = r.y + (BAR - Size::S.height()) / 2.0;
    let back = b.button("files-back", r.x + 12.0, y, Button::new("", Size::S).icon(Icon::ChevLeft), BrainAction::Pane(ID, "back".into()), m);
    // A host's file opens in no editor of this computer.
    let ew = match nova_brain::remote::of(full) {
        Some(_) => -10.0,
        None => {
            let edit = Button::new(w::files_edit(), Size::S).icon(Icon::Edit);
            let ew = edit.width(m);
            b.button("files-edit", r.x + r.w - 16.0 - ew, y, edit, BrainAction::Chat(ChatAct::Edit(full.to_string())), m);
            ew
        }
    };
    let x = r.x + 12.0 + back + 10.0;
    let st = b.ts(13.0, 500, b.text1());
    b.line(x, r.y, BAR, m.ellipsize(path, r.x + r.w - 16.0 - ew - 10.0 - x, &st), st);
}

/// The chosen file's lines, numbered, or why there are none.
fn text(b: &mut B, app: &mut BrainApp, r: RectF, m: &mut dyn Measure) {
    let (lines, cut) = match app.changes.files.text() {
        None => return quiet(b, r, w::files_reading(), m),
        Some(Text::Binary) => return quiet(b, r, w::files_binary(), m),
        Some(Text::Unreadable(why)) => return quiet(b, r, &w::files_failed(why), m),
        Some(Text::Lines { lines, cut }) => (lines.clone(), *cut),
    };
    let total = TOP + (lines.len() + usize::from(cut)) as f32 * LINE + BOTTOM;
    let scroll = app.changes.files.scroll.clamp(0.0, (total - r.h).max(0.0));
    app.changes.files.scroll = scroll;
    b.clip(Some(r));
    let from = b.out.len();
    let card = RectF::new(r.x + 12.0, r.y + TOP - scroll, r.w - 24.0, total - TOP - BOTTOM + 8.0);
    b.frost("files-text", card, 10.0);
    let (num, st) = (b.mono(11.5, b.text2().with_alpha(0.7)), b.mono(12.0, b.text1()));
    // What the window's viewer may scroll into sight is drawn too.
    let reach = nova_app::reach(r);
    let (above, below) = (r.y - reach.y, reach.y + reach.h - r.y - r.h);
    let first = ((scroll - above - TOP) / LINE).floor().max(0.0) as usize;
    let last = (((scroll + r.h + below) / LINE).ceil() as usize + 1).min(lines.len());
    for (i, line) in lines.iter().enumerate().take(last).skip(first) {
        let y = card.y + 4.0 + i as f32 * LINE;
        let n = (i + 1).to_string();
        b.line(card.x + GUTTER - 10.0 - m.text_width(&n, &num), y, LINE, n, num);
        b.line(card.x + GUTTER, y, LINE, m.ellipsize(line, card.w - GUTTER - 10.0, &st), st);
    }
    if cut {
        let y = card.y + 4.0 + lines.len() as f32 * LINE;
        let q = b.ts(12.0, 400, b.text2());
        b.line(card.x + GUTTER, y, LINE, w::files_cut(lines.len()), q);
    }
    b.scrolled(Part::Pane(ID), from, r, (total - r.h).max(0.0));
    b.clip(None);
}

/// A row of the tree: set in by its depth, ▸ or ▾ for a folder.
fn tree_row(b: &mut B, row: &Row, r: RectF, m: &mut dyn Measure) {
    let what = if row.dir { format!("dir:{}", row.path) } else { format!("file:{}", row.path) };
    crate::ui::sidebar::lit(b, "files-lit", r);
    b.hit(r, BrainAction::Pane(ID, what));
    let x = r.x + 6.0 + row.depth as f32 * STEP;
    let c = b.text2();
    if row.dir {
        b.icon(RectF::new(x, r.y + (r.h - 10.0) / 2.0, 10.0, 10.0), if row.open { Icon::ChevronDown } else { Icon::ChevronRight }, c);
    }
    let icon = if row.dir { Icon::Folder } else { Icon::File };
    b.icon(RectF::new(x + 14.0, r.y + (r.h - 14.0) / 2.0, 14.0, 14.0), icon, if row.dir { b.theme.accent.nova } else { c });
    let st = b.ts(13.0, 400, b.text1());
    b.line(x + 34.0, r.y, r.h, m.ellipsize(&row.name, r.x + r.w - x - 40.0, &st), st);
}

fn quiet(b: &mut B, r: RectF, text: &str, m: &mut dyn Measure) {
    let st = b.ts(13.0, 400, b.text2());
    let line = m.ellipsize(text, r.w - 32.0, &st);
    let w = m.text_width(&line, &st);
    b.line(r.x + (r.w - w) / 2.0, r.y + r.h * 0.3, 20.0, line, st);
}
