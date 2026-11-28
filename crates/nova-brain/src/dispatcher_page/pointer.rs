// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The pointer and the drawn lines in the form's fields: a press, Shift,
//! double and triple press and a drag ([`nova_edit::Gesture`]), ↑ ↓ and the
//! ends of a line by the lines as wrapped on screen, and the field's own
//! menu (cut, copy, paste, select all, undo). The window hit-tests; the
//! form only moves its caret and selection.
use super::*;
use nova_edit::{Clip, Command, Gesture, Lines, Motion};

impl Page {
    /// `gesture` at byte `at` of `input`: the field takes the keyboard.
    pub fn pointer(&mut self, input: Input, at: usize, gesture: Gesture) {
        let d = self.draft_mut();
        d.focus = Some(input);
        d.fields[input.index()].gesture(at, gesture);
    }

    /// The field that has the keyboard.
    pub fn focused(&self) -> Option<Input> { self.draft().focus }

    /// A key, with the focused field's lines as drawn (`lines`, when the
    /// window laid it out): ↑ ↓ Home End go by what is seen, wrapped lines
    /// included; anything else as [`Page::key_press`] takes it.
    pub fn key_laid(&mut self, key: nova_edit::Key, mods: nova_edit::Mods, text: Option<&str>, lines: Option<&Lines>) -> Option<Clip> {
        let (Some(input), Some(lines), Some(command)) = (self.draft().focus, lines, nova_edit::command(key, mods)) else {
            return self.key_press(key, mods, text);
        };
        let by_lines = |m: Motion| matches!(m, Motion::Up | Motion::Down | Motion::LineStart | Motion::LineEnd);
        match command {
            Command::Move(m) | Command::Select(m) if by_lines(m) => {
                self.draft_mut().fields[input.index()].apply(&command, lines);
                None
            }
            _ => self.key_press(key, mods, text),
        }
    }

    /// A line of the field's own menu on the focused field.
    pub fn edit(&mut self, command: Command) -> Option<Clip> {
        let input = self.draft().focus?;
        let writable = self.writable(input);
        let field = &mut self.draft_mut().fields[input.index()];
        let (before, text) = (field.revision(), field.text().to_string());
        let clip = field.apply(&command, &Lines::plain(field.text()));
        // A read-only field (the saved rules have not come) selects and copies; cut, paste and undo change nothing.
        if !writable && field.text() != text { *field = nova_edit::Field::new(&text); return clip.filter(|c| matches!(c, Clip::Copy(_))); }
        if self.draft().fields[input.index()].revision() != before { self.changed(); }
        clip
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(text: &str) -> Page { Page::with_saved(text) }

    #[test]
    fn a_drag_selects_and_double_and_triple_presses_pick_words_and_lines() {
        let mut page = page("первое правило\nвторое");
        page.pointer(Input::Rules, 0, Gesture::Place);
        page.pointer(Input::Rules, "первое".len(), Gesture::Drag);
        assert_eq!(page.draft().fields[Input::Rules.index()].selected(), Some("первое"));
        page.pointer(Input::Rules, "первое правило\nвт".len(), Gesture::Extend);
        assert_eq!(page.draft().fields[Input::Rules.index()].selected(), Some("первое правило\nвт"), "Shift+press: from the anchor");
        page.pointer(Input::Rules, "первое пр".len(), Gesture::Word);
        assert_eq!(page.draft().fields[Input::Rules.index()].selected(), Some("правило"));
        page.pointer(Input::Rules, 2, Gesture::Line);
        assert_eq!(page.draft().fields[Input::Rules.index()].selected(), Some("первое правило"));
        assert_eq!(page.focused(), Some(Input::Rules));
    }

    #[test]
    fn down_goes_to_the_wrapped_line_drawn_under_the_caret() {
        // One logical line, drawn as two: «abc def» wrapped after «abc ».
        let mut page = page("abc def");
        page.pointer(Input::Rules, 1, Gesture::Place);
        let lines = Lines::new(vec![0..4, 4..7], vec![vec![(0, 0.0), (1, 10.0), (2, 20.0), (3, 30.0), (4, 40.0)],
            vec![(4, 0.0), (5, 10.0), (6, 20.0), (7, 30.0)]]);
        page.key_laid(nova_edit::Key::Down, nova_edit::Mods::default(), None, Some(&lines));
        assert_eq!(page.draft().fields[Input::Rules.index()].caret(), 5, "the letter under it on the next drawn line");
        // Without a layout the text's own lines: nowhere further down to go.
        let mut plain = page_at("abc def", 1);
        plain.key_laid(nova_edit::Key::Down, nova_edit::Mods::default(), None, None);
        assert_eq!(plain.draft().fields[Input::Rules.index()].caret(), 7);
    }

    fn page_at(text: &str, at: usize) -> Page {
        let mut page = page(text);
        page.pointer(Input::Rules, at, Gesture::Place);
        page
    }

    #[test]
    fn the_menu_cuts_copies_selects_all_and_undoes() {
        let mut page = page_at("одно правило", 0);
        assert_eq!(page.edit(Command::SelectAll), None);
        assert_eq!(page.edit(Command::Copy), Some(Clip::Copy("одно правило".into())));
        assert_eq!(page.edit(Command::Cut), Some(Clip::Copy("одно правило".into())));
        assert_eq!(page.draft().text(Input::Rules), "");
        page.edit(Command::Undo);
        assert_eq!(page.draft().text(Input::Rules), "одно правило");
        assert_eq!(page.edit(Command::Paste), Some(Clip::Paste), "the window reads the clipboard");
    }
}
