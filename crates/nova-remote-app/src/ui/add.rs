// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The sheet that adds a server: its address as for `ssh`, a name for the
//! list and SSH's port (the mockup's «Добавить сервер»). The fields are
//! `nova_edit::Field`s; the app gives the focused one the keys.

use super::{text, Act, Look, Page};
use nova_anim::RectF;
use nova_edit::Field;
use nova_paint::Measure;
use nova_remote_client::Server;

/// The sheet's fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    Address,
    Name,
    Port,
}

#[derive(Debug)]
pub struct Form {
    pub address: Field,
    pub name: Field,
    pub port: Field,
    pub focus: Input,
    /// Why the last «Добавить» did not take.
    pub error: Option<String>,
    /// The name of the server the sheet changes; none when it adds one.
    pub editing: Option<String>,
}

impl Default for Form {
    fn default() -> Self {
        Self { address: Field::new(""), name: Field::new(""), port: Field::new("22"), focus: Input::Address, error: None, editing: None }
    }
}

impl Form {
    /// The sheet that changes `server`: its fields filled in.
    pub fn edit(server: &Server) -> Self {
        Self {
            address: Field::new(&server.ssh),
            name: Field::new(&server.name),
            port: Field::new(&server.port.to_string()),
            editing: Some(server.name.clone()),
            ..Self::default()
        }
    }

    pub fn get(&self, input: Input) -> &Field {
        match input {
            Input::Address => &self.address,
            Input::Name => &self.name,
            Input::Port => &self.port,
        }
    }

    /// Text pasted into the address: a whole `ssh` command copied from a
    /// terminal or a note (`ssh -p 2222 user@host`) fills the address and
    /// the port; anything else goes in as it is.
    pub fn paste(&mut self, text: &str) {
        let text = text.trim();
        if self.focus == Input::Address {
            if let Some((address, port)) = ssh_command(text) {
                self.address = Field::new(&address);
                if let Some(port) = port {
                    self.port = Field::new(&port.to_string());
                }
                return;
            }
        }
        // One line only: a field has no room for a newline.
        let line = text.lines().next().unwrap_or("");
        self.focused().paste(line);
    }

    pub fn field(&mut self, input: Input) -> &mut Field {
        match input {
            Input::Address => &mut self.address,
            Input::Name => &mut self.name,
            Input::Port => &mut self.port,
        }
    }

    /// The focused field, which takes the keys.
    pub fn focused(&mut self) -> &mut Field {
        self.field(self.focus)
    }

    /// Tab: the next field.
    pub fn next(&mut self) {
        self.focus = match self.focus {
            Input::Address => Input::Name,
            Input::Name => Input::Port,
            Input::Port => Input::Address,
        };
    }

    /// The server the fields describe, or what is wrong with them.
    pub fn server(&self) -> Result<Server, String> {
        let port = match self.port.text().trim() {
            "" => 22,
            p => p.parse::<u16>().ok().filter(|&p| p > 0).ok_or_else(|| "Порт — число от 1 до 65535".to_owned())?,
        };
        Server::new(self.name.text(), self.address.text(), port).map_err(|e| e.to_string())
    }
}

/// `ssh [-p N] [-l user] user@host`: the address and the port, if `text` is
/// such a command.
fn ssh_command(text: &str) -> Option<(String, Option<u16>)> {
    let mut words = text.split_whitespace();
    if words.next()? != "ssh" {
        return None;
    }
    let (mut address, mut port, mut user) = (None, None, None);
    while let Some(w) = words.next() {
        match w {
            "-p" => port = words.next().and_then(|p| p.parse().ok()),
            "-l" => user = words.next().map(str::to_owned),
            // Other options with a value: skipped with it.
            "-i" | "-o" | "-J" | "-F" | "-L" | "-R" | "-D" => {
                words.next();
            }
            w if w.starts_with('-') => {}
            w => {
                address = Some(w.to_owned());
                break;
            }
        }
    }
    let address = address?;
    let address = match user {
        Some(u) if !address.contains('@') => format!("{u}@{address}"),
        _ => address,
    };
    Some((address, port))
}

const W: f32 = 480.0;
const PAD: f32 = 28.0;
const FIELD_H: f32 = 36.0;

/// The sheet over `under` (the list it was opened from).
pub fn build(look: &Look, size: (f32, f32), form: &Form, under: Page, m: &mut dyn Measure) -> Page {
    let p = look.p();
    // Only the sheet answers presses while it is open.
    let mut page = Page { prims: under.prims, hits: Vec::new() };
    look.fill(&mut page.prims, "scrim", RectF::new(0.0, 0.0, size.0, size.1), 0.0, p.scrim);
    let x = ((size.0 - W) / 2.0).max(16.0);
    let mut y = 56.0;
    let sheet = RectF::new(x, y, W, 430.0);
    look.tile(&mut page.prims, "sheet", sheet, 16.0);
    let (x, w) = (x + PAD, W - 2.0 * PAD);
    y += PAD;
    let title = if form.editing.is_some() { "Сервер" } else { "Новый сервер" };
    text(&mut page.prims, x, y, title, look.text(20.0, 600, p.text));
    y += 32.0;
    let note = "Вставьте адрес или целую команду ssh — порт подставится сам.";
    text(&mut page.prims, x, y, &m.ellipsize(note, w, &look.text(13.0, 400, p.text_secondary)), look.text(13.0, 400, p.text_secondary));
    y += 34.0;
    y = field(look, &mut page, form, Input::Address, "Адрес", "пользователь@машина", RectF::new(x, y, w, FIELD_H), m);
    let half = (w - 12.0) / 2.0;
    field(look, &mut page, form, Input::Name, "Имя в списке", "как у машины", RectF::new(x, y, half, FIELD_H), m);
    y = field(look, &mut page, form, Input::Port, "Порт SSH", "22", RectF::new(x + half + 12.0, y, half, FIELD_H), m);
    if let Some(error) = &form.error {
        text(&mut page.prims, x, y, error, look.text(12.0, 500, look.theme.accent.danger));
    }
    let save = if form.editing.is_some() { "Сохранить" } else { "Добавить и подключиться" };
    let save_x = x + w - look.button_w(save, m);
    let by = sheet.y + sheet.h - PAD - 32.0;
    look.button(&mut page, "save", save, true, (save_x, by), Act::Save, m);
    look.button(&mut page, "cancel", "Отмена", false, (save_x - 8.0 - look.button_w("Отмена", m), by), Act::Cancel, m);
    page
}

/// A labelled field at `r` (the well; its label goes above); returns the y
/// under it.
#[allow(clippy::too_many_arguments)] // the field, its words and its place, each needed
fn field(look: &Look, page: &mut Page, form: &Form, input: Input, label: &str, hint: &str, r: RectF, m: &mut dyn Measure) -> f32 {
    let r = RectF::new(r.x, r.y + 20.0, r.w, r.h);
    text(&mut page.prims, r.x, r.y - 20.0, label, look.text(12.0, 600, look.p().text_secondary));
    let how = super::field::How { hint, mono: input != Input::Name, secret: false };
    let id = format!("field-{input:?}");
    super::field::draw(look, page, &id, form.get(input), form.focus == input, &how, r, Act::Focus(input), m);
    r.y + r.h + 16.0
}

/// How `input` is drawn: for placing the caret where a press lands.
pub fn how(input: Input) -> super::field::How<'static> {
    super::field::How { hint: "", mono: input != Input::Name, secret: false }
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;
    use nova_theme::Mode;

    #[test]
    fn the_form_makes_a_server_or_says_what_is_wrong() {
        let mut form = Form::default();
        assert_eq!(form.server(), Err("Адрес пустой".into()));
        form.address.type_text("user@build-node");
        assert_eq!(form.server().unwrap().name, "build-node");
        form.port = Field::new("70000");
        assert_eq!(form.server(), Err("Порт — число от 1 до 65535".into()));
        form.port = Field::new("2222");
        form.name.type_text("Сборка");
        let s = form.server().unwrap();
        assert_eq!((s.name.as_str(), s.port), ("Сборка", 2222));
    }

    #[test]
    fn a_pasted_ssh_command_fills_the_address_and_the_port() {
        let mut form = Form::default();
        form.paste("ssh -p 2222 -i ~/.ssh/k user@203.0.113.56\n");
        assert_eq!((form.address.text(), form.port.text()), ("user@203.0.113.56", "2222"));
        let mut form = Form::default();
        form.paste("ssh -l root host");
        assert_eq!(form.address.text(), "root@host");
        let mut form = Form::default();
        form.paste("user@host\nsecond line");
        assert_eq!(form.address.text(), "user@host", "one line");
    }

    #[test]
    fn a_server_opens_for_editing_with_its_fields() {
        let server = Server::new("Сборка", "user@build", 2222).unwrap();
        let form = Form::edit(&server);
        assert_eq!((form.address.text(), form.name.text(), form.port.text()), ("user@build", "Сборка", "2222"));
        assert_eq!(form.editing.as_deref(), Some("Сборка"));
        let theme = theme();
        let page = build(&Look { theme: &theme, mode: Mode::Light }, (920.0, 600.0), &form, Page::default(), &mut Mono);
        assert!(texts(&page).contains(&"Сохранить"));
    }

    #[test]
    fn tab_walks_the_fields_and_a_press_focuses_one() {
        let mut form = Form::default();
        form.next();
        assert_eq!(form.focus, Input::Name);
        form.next();
        form.next();
        assert_eq!(form.focus, Input::Address);
        let theme = theme();
        let page = build(&Look { theme: &theme, mode: Mode::Light }, (920.0, 600.0), &form, Page::default(), &mut Mono);
        assert_eq!(page.hit(press(&page, &Act::Focus(Input::Port))), Some(&Act::Focus(Input::Port)));
        assert_eq!(page.hit(press(&page, &Act::Save)), Some(&Act::Save));
        assert!(texts(&page).contains(&"пользователь@машина"), "the hint of an empty field");
    }

    #[test]
    fn the_list_under_the_sheet_takes_no_presses() {
        let theme = theme();
        let look = Look { theme: &theme, mode: Mode::Light };
        let under = super::super::list::build(&look, (920.0, 600.0), &[], &mut Mono);
        let add = press(&under, &Act::Add);
        let page = build(&look, (920.0, 600.0), &Form::default(), under, &mut Mono);
        assert_ne!(page.hit(add), Some(&Act::Add));
    }
}
