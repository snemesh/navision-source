// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The command bar (the kit's «Командная строка», docs/shell/command-bar.md): Super+Space
//! or the search button of the top bar's centre pill opens it under the
//! pill, and while it is open it has the keyboard ([`keys`]). What is typed
//! goes to a search worker ([`search`]) over everything the bar can find
//! ([`sources`]); Enter or a click runs the row chosen and closes the bar,
//! Esc or a click outside closes it. Rows chosen lately rank first among
//! equal matches. Once something is typed, the last row asks Nova about it
//! and the bar shows her answer ([`ask`]). It moves as the kit has it,
//! growing out of the centre pill and going back into it ([`motion`]).

mod answer;
mod ask;
mod keys;
mod motion;
mod nova;
mod question;
mod search;
mod sources;

use crate::frame::clock::Redraw;
use crate::state::NovaState;
use nova_shell_ui::{cmd, Action, CommandBarView, CommandLive, CommandRow};
use smithay::reexports::calloop::channel;
use sources::{Item, Target};
use std::collections::VecDeque;

/// Rows chosen lately, remembered at most.
const RECENT: usize = 32;

/// The bar while it is open.
pub struct Open {
    field: nova_edit::Field,
    /// Everything the search can find, in its order, and their number:
    /// an answer about other entries is stale.
    items: Vec<Item>,
    version: u64,
    /// The last query sent to the worker.
    gen: u64,
    /// The rows shown: indices into `items`, and the rows themselves.
    shown: Vec<usize>,
    rows: Vec<CommandRow>,
    selected: usize,
    /// The last row asks Nova about the query (something is typed).
    nova_row: bool,
    /// Nova was asked: her answer takes the rows' place.
    asked: Option<ask::Asked>,
    /// Gone with the bar, and the worker with it.
    worker: Option<search::Worker>,
    /// Its motion on the frame clock ([`CommandLive`], the same a Remote
    /// Navision client runs; [`motion`]).
    live: CommandLive,
}

impl Open {
    fn show(&mut self, shown: Vec<usize>) {
        self.shown = shown;
        self.selected = 0;
        self.refresh_rows();
    }

    /// The rows: what was found, and «Спросить Nova» after it once
    /// something is typed (in the place of the seventh).
    fn refresh_rows(&mut self) {
        let query = self.field.text().trim();
        self.nova_row = !query.is_empty();
        self.shown.truncate(if self.nova_row { cmd::ROWS - 1 } else { cmd::ROWS });
        let old = std::mem::take(&mut self.rows);
        self.rows = self.shown.iter().filter_map(|&i| self.items.get(i)).map(|item| item.row.clone()).collect();
        if self.nova_row {
            self.rows.push(ask::nova_row(query));
        }
        self.selected = self.selected.min(self.rows.len().saturating_sub(1));
        // The rows that stay slide, new ones come in, the rest fade.
        self.live.rows(&self.keys(), &old);
    }

    /// A key per row shown, the same for a row that stays: its item, and
    /// one of its own for Nova's.
    fn keys(&self) -> Vec<u64> {
        let mut keys: Vec<u64> = self.shown.iter().map(|&i| i as u64).collect();
        if self.nova_row {
            keys.push(u64::MAX);
        }
        keys
    }

    /// The query changed: the worker searches again; Nova's row says it at once.
    fn ask(&mut self) {
        self.gen += 1;
        if let Some(worker) = &self.worker {
            worker.query(self.gen, self.field.text());
        }
        self.refresh_rows();
    }

    /// Tab: to Nova's row, and back to the first.
    fn tab(&mut self) {
        if self.nova_row {
            let nova = self.rows.len() - 1;
            self.selected = if self.selected == nova { 0 } else { nova };
        }
    }
}

/// The command bar, open or not, and what outlives an opening.
#[derive(Default)]
pub struct CommandBar {
    open: Option<Open>,
    /// Keys of the rows chosen lately, newest first.
    recent: VecDeque<String>,
    /// Where the worker's answers come in; made with the first opening.
    answers: Option<channel::Sender<search::Found>>,
    /// The bar on its way out (back into the pill, or fading after a launch).
    closing: Option<Open>,
    /// Where Nova's link reports; made with the first question.
    heard: Option<channel::Sender<nova::Heard>>,
    /// Questions asked so far: each one's number.
    asks: u64,
    /// The last bar ended with a row run, not back into the pill.
    launched: bool,
}

impl CommandBar {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// The last bar ended with a row run (it grew and faded), not back into the pill.
    pub fn launched(&self) -> bool {
        self.launched
    }

    /// The key of each row of the open bar, the same for a row that stays.
    pub fn keys(&self) -> Vec<u64> {
        self.open.as_ref().map(Open::keys).unwrap_or_default()
    }

    fn remember(&mut self, key: String) {
        self.recent.retain(|k| *k != key);
        self.recent.push_front(key);
        self.recent.truncate(RECENT);
    }
}

/// The suggested entries in their order: what shows before anything is typed.
fn suggested(entries: &[nova_search::Entry]) -> Vec<usize> {
    let mut at: Vec<(u16, usize)> = entries.iter().enumerate().filter_map(|(i, e)| Some((e.suggest?, i))).collect();
    at.sort();
    at.into_iter().take(cmd::ROWS).map(|(_, i)| i).collect()
}

impl NovaState {
    pub fn command_bar_open(&self) -> bool {
        self.shell.command().is_open()
    }

    /// It opens with the suggestions shown at once; the other panels of
    /// the top bar make way, and the window in front loses the keyboard.
    pub fn open_command_bar(&mut self) {
        if self.command_bar_open() {
            return;
        }
        self.close_control();
        self.close_power();
        self.close_window_menu();
        self.close_pop();
        self.tray_close_open_menu();
        self.ui_sound(nova_sound::Sound::Bar, 0);
        // The programs installed now come in from a worker of their own.
        self.scan_apps();
        // One on its way out turns back from where it is.
        let from = self.shell.command_mut().closing.take().map(|c| c.live.way());
        let live = self.command_live(from);
        let worker = self.command_answers().and_then(|answers| search::Worker::start(answers, cmd::ROWS));
        let recent: Vec<String> = self.shell.command().recent.iter().cloned().collect();
        let (entries, items): (Vec<_>, Vec<_>) = self.command_sources(&recent).into_iter().unzip();
        let mut open = Open { field: nova_edit::Field::default(), items, version: 1, gen: 1, shown: Vec::new(), rows: Vec::new(), selected: 0, nova_row: false, asked: None, worker, live };
        open.show(suggested(&entries));
        if let Some(worker) = &open.worker {
            worker.entries(open.version, entries);
            worker.query(open.gen, "");
        }
        self.shell.command_mut().open = Some(open);
        self.refresh_keyboard_focus();
        self.dock_follow(std::time::Instant::now());
        self.frame.redraw(Redraw::CommandBar);
        self.command_tick(std::time::Instant::now());
    }

    /// It goes back into the pill, its worker with it; the window in front
    /// has the keyboard again.
    pub fn close_command_bar(&mut self) {
        self.end_command_bar(false);
    }

    /// A row ran: the bar grows and fades where it is, as a window comes.
    fn launch_command_bar(&mut self) {
        self.end_command_bar(true);
    }

    fn end_command_bar(&mut self, launched: bool) {
        let Some(mut open) = self.shell.command_mut().open.take() else { return };
        open.worker = None;
        open.live.end(launched);
        let bar = self.shell.command_mut();
        bar.launched = launched;
        bar.closing = Some(open);
        self.refresh_keyboard_focus();
        self.dock_follow(std::time::Instant::now());
        self.frame.redraw(Redraw::CommandBar);
        self.command_tick(std::time::Instant::now());
    }

    pub fn toggle_command_bar(&mut self) {
        if self.command_bar_open() { self.close_command_bar() } else { self.open_command_bar() }
    }

    /// What the bar shows now.
    pub fn command_bar_view(&self) -> Option<CommandBarView<'_>> {
        let open = self.shell.command().open.as_ref().or(self.shell.command().closing.as_ref())?;
        Some(CommandBarView {
            text: open.field.text(),
            caret: open.field.caret(),
            selection: open.field.selection().map(|r| (r.start, r.end)),
            rows: &open.rows,
            selected: open.selected,
            answer: open.asked.as_ref().map(ask::Asked::view),
            pose: Some(open.live.pose()),
        })
    }

    /// The installed programs were read again: the bar finds the new list.
    pub fn command_sources_changed(&mut self) {
        let Some(open) = self.shell.command().open.as_ref() else { return };
        let recent: Vec<String> = self.shell.command().recent.iter().cloned().collect();
        let empty = open.field.is_empty();
        let (entries, items): (Vec<_>, Vec<_>) = self.command_sources(&recent).into_iter().unzip();
        let suggestions = suggested(&entries);
        let Some(open) = self.shell.command_mut().open.as_mut() else { return };
        open.items = items;
        open.version += 1;
        if empty {
            open.show(suggestions);
            self.frame.redraw(Redraw::CommandBar);
        }
        if let Some(worker) = &open.worker {
            worker.entries(open.version, entries);
        }
    }

    /// The worker found rows: shown, if they answer the query and entries of now.
    fn command_found(&mut self, found: search::Found) {
        let Some(open) = self.shell.command_mut().open.as_mut() else { return };
        if found.version != open.version || found.gen != open.gen {
            return;
        }
        let room = if open.nova_row { cmd::ROWS - 1 } else { cmd::ROWS };
        if found.hits[..found.hits.len().min(room)] != open.shown[..] {
            open.show(found.hits);
            self.frame.redraw(Redraw::CommandBar);
        }
    }

    /// The channel the worker answers through, made once.
    fn command_answers(&mut self) -> Option<channel::Sender<search::Found>> {
        if let Some(sender) = &self.shell.command().answers {
            return Some(sender.clone());
        }
        let (sender, answers) = channel::channel();
        let inserted = self.loop_handle.insert_source(answers, |event, _, state| {
            if let channel::Event::Msg(found) = event {
                state.command_found(found);
            }
        });
        if let Err(err) = inserted {
            tracing::warn!(error = %err.error, "the command bar cannot hear its search");
            return None;
        }
        self.shell.command_mut().answers = Some(sender.clone());
        Some(sender)
    }

    /// Row `i` is chosen: the bar closes and it is done.
    pub fn run_command_row(&mut self, i: usize) {
        let Some(open) = self.shell.command().open.as_ref() else { return };
        if open.nova_row && i + 1 == open.rows.len() {
            return self.ask_nova();
        }
        let Some(item) = open.shown.get(i).and_then(|&k| open.items.get(k)) else { return };
        let (target, key) = (item.target.clone(), item.key.clone());
        self.shell.command_mut().remember(key);
        self.launch_command_bar();
        match target {
            Target::Window(id) => self.activate_window(id),
            Target::Program { name, exec } => self.launch_exec(&name, exec),
            Target::Dock(Action::OpenFiles) => self.open_files(None),
            Target::Dock(Action::Launch(cmd)) => self.open_or_launch(cmd),
            Target::Dock(Action::OpenEditor) => self.open_editor(),
            Target::Dock(Action::OpenMonitor) => self.open_monitor(),
            Target::Dock(Action::OpenApps) => self.open_apps(),
            Target::Dock(Action::Settings(a)) => self.settings_action(a),
            Target::Dock(_) => self.open_brain(&[]),
            Target::Settings(i) => self.open_settings_at(i),
            Target::Shortcut(s) => self.run_shortcut(s),
        }
    }

    /// The pointer rests on a row: the selection goes there, as in the kit.
    pub fn command_hover(&mut self, action: Option<&Action>) {
        let (Some(Action::CommandRow(i)), Some(open)) = (action, self.shell.command_mut().open.as_mut()) else { return };
        if open.selected != *i && *i < open.rows.len() {
            open.selected = *i;
            self.frame.redraw(Redraw::CommandBar);
        }
    }

    /// The command bar's clicks ([`crate::chrome::clicks`] hands them over).
    pub fn command_click(&mut self, action: Action) {
        match action {
            Action::ToggleCommandBar => self.toggle_command_bar(),
            Action::CloseCommandBar => self.close_command_bar(),
            Action::CommandRow(i) => self.run_command_row(i),
            Action::Nova(a) => self.nova_action(a),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_search::Entry;

    #[test]
    fn suggestions_go_in_their_order_and_no_more_than_fit() {
        let e = |s: Option<u16>| Entry { suggest: s, ..Default::default() };
        let mut entries = vec![e(Some(2)), e(None), e(Some(0)), e(Some(1))];
        assert_eq!(suggested(&entries), [2, 3, 0]);
        entries.extend((10..30).map(|s| e(Some(s))));
        assert_eq!(suggested(&entries).len(), cmd::ROWS);
    }

    #[test]
    fn recent_rows_come_first_and_are_bounded() {
        let mut bar = CommandBar::default();
        for i in 0..40 {
            bar.remember(format!("k{i}"));
        }
        bar.remember("k35".into());
        assert_eq!(bar.recent.len(), RECENT);
        assert_eq!(bar.recent.front().map(String::as_str), Some("k35"), "chosen again: the newest");
        assert_eq!(bar.recent.iter().filter(|k| *k == "k35").count(), 1);
    }
}
