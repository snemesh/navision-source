// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A chat's menu, as Claude Code's session menu: the header's name and ⌄,
//! or a right click on the chat's row in the sidebar, open it at the
//! pointer — «Переименовать», «Открыть папку», «Скопировать название»,
//! «Скопировать путь»,
//! «Открыть рядом» (a second window, the two side by side), the
//! folder in each editor of the machine found («Открыть в VS Code»),
//! «Подзадача (ревизия)» (a subtask that only reads), «Проверить и закрыть»
//! (the service looks whether the chat's work is over and archives it, or
//! hands what is missing to one subtask),
//! «Отложить» (its menu of times, `snooze`) and, after a line, «Убрать в
//! архив» (what closing a chat is) and «Удалить навсегда…» (`erase`).
//! «Переименовать» turns the header's name into
//! a field ([`nova_brain::rename`]): Enter keeps it, Esc leaves the old one.

use crate::words::side as w;
use super::field::{field_of, FieldKey, FieldSpots, Shown};
use super::snooze::SnoozeAct;
use super::{BrainAction, B};
use nova_brain::words::snooze as snooze_words;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::project::Popup;
use nova_brain::{BrainApp, Role};
use nova_paint::Icon;

/// What a press does with a chat's menu and name.
#[derive(Debug, Clone, PartialEq)]
pub enum ChatAct {
    /// Open the menu of chat `id` (the header's name and ⌄).
    Menu(u64),
    Rename(u64),
    /// Its folder in Files.
    Folder(u64),
    CopyPath(u64),
    /// Its name, as the sidebar and the header show it.
    CopyTitle(u64),
    /// In a second window beside this one ([`nova_brain::beside`]).
    Beside(u64),
    /// A subtask that only reads: a review of the chat's work.
    Review(u64),
    /// «Проверить и закрыть»: the service looks itself whether the chat's
    /// work is merged, installed and checked live and archives it, or one
    /// subtask finishes what is missing ([`nova_brain::tidy`]).
    CloseCheck(u64),
    Close(u64),
    /// Its folder in editor `i` of those found ([`nova_brain::changes::files::Ide`]).
    Ide(u64, usize),
    /// A file, by its full path, in NovaOS's editor.
    Edit(String),
    /// The name's field: the caret goes there.
    Field,
}

/// The name's field in the header.
const FIELD: f32 = 32.0;

/// The open chat menu, kept inside `body`.
pub(super) fn chat_menu(b: &mut B, app: &BrainApp, body: RectF, m: &mut dyn Measure) {
    // Under «Отложить»'s times opened from it, it stays: their parent (#881).
    let (id, at, times) = match app.projects.popup {
        Some(Popup::Chat { id, at }) => (id, at, false),
        Some(Popup::Snooze { id, menu: Some(at), .. }) => (id, at, true),
        _ => return,
    };
    let Some(s) = app.sessions.iter().find(|s| s.id == id) else { return };
    let mut items = Vec::new();
    if s.role != Role::Dispatcher {
        items.push((Icon::Edit, w::rename(), BrainAction::Chat(ChatAct::Rename(id))));
    }
    // A host's folder opens in no program of this computer.
    let here = nova_brain::remote::of(&s.cwd).is_none();
    if here {
        items.push((Icon::Folder, w::open_folder(), BrainAction::Chat(ChatAct::Folder(id))));
    }
    items.push((Icon::Copy, w::copy_title(), BrainAction::Chat(ChatAct::CopyTitle(id))));
    items.push((Icon::Copy, w::copy_path(), BrainAction::Chat(ChatAct::CopyPath(id))));
    items.push((Icon::Columns, w::open_beside(), BrainAction::Chat(ChatAct::Beside(id))));
    let ides: Vec<String> = app.changes.files.ides().iter().filter(|_| here).map(|ide| crate::words::ui::open_in(ide.name)).collect();
    for (i, label) in ides.iter().enumerate().take(3) {
        items.push((Icon::Code, label.as_str(), BrainAction::Chat(ChatAct::Ide(id, i))));
    }
    // A review is a subtask: a chat on this computer may start one, the dispatcher starts tasks.
    if s.role == Role::Chat && here {
        items.push((Icon::Search, nova_brain::words::tidy::menu_review(), BrainAction::Chat(ChatAct::Review(id))));
        items.push((Icon::Check, nova_brain::words::tidy::menu_close_check(), BrainAction::Chat(ChatAct::CloseCheck(id))));
    }
    // «Отложить…» (or, put away, «Вернуть сейчас»): not the dispatcher, always there.
    if s.role != Role::Dispatcher {
        items.push(match s.snoozed {
            Some(_) => (Icon::Clock, snooze_words::unsnooze(), BrainAction::Snooze(SnoozeAct::Back(id))),
            None => (Icon::Clock, snooze_words::snooze(), BrainAction::Snooze(SnoozeAct::Menu(id))),
        });
    }
    let own = items.len();
    let open = times.then(|| items.iter().position(|i| i.2 == BrainAction::Snooze(SnoozeAct::Menu(id)))).flatten();
    items.push((Icon::Close, crate::words::access::archive_chat(), BrainAction::Chat(ChatAct::Close(id))));
    if s.role != Role::Dispatcher {
        items.push((Icon::Trash, nova_brain::words::erase::delete_forever(), BrainAction::Erase(super::erase::EraseAct::Ask(id))));
    }
    super::project::pop_menu_as(b, body, at, items, own, super::project::Pop { sub: false, open, ..super::project::Pop::default() }, m);
}

/// The name being typed in the header, in `x`..`x + w` of the row `r`:
/// true when it was drawn in place of the name.
pub(super) fn name_field(b: &mut B, app: &BrainApp, x: f32, w: f32, r: RectF, m: &mut dyn Measure) -> bool {
    let Some(renaming) = app.renaming() else { return false };
    let (draft, action) = (&renaming.draft, BrainAction::Chat(ChatAct::Field));
    let shown = Shown { key: FieldKey::Name, action, draft, shown: draft.text().to_string(), hint: w::name_hint() };
    let field = RectF::new(x - 8.0, r.y + (r.h - FIELD) / 2.0, w.min(420.0), FIELD);
    field_of(b, &mut FieldSpots::default(), shown, field, true, m);
    true
}
