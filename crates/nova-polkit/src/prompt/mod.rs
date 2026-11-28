// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How the agent asks the user, behind a trait so the dialog can be a
//! NovaOS window (`nova-polkit-agent`) or a terminal ([`tty`], for tests
//! and machines without a desktop). Nothing here blocks: the agent tells
//! the prompt what to show, and the prompt answers later through
//! [`Answers`], from whatever thread its UI runs on.

pub mod tty;

use crate::{actions::Text, driver::Input, Secret};
use std::sync::mpsc::Sender;

/// What the dialog shows for one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    /// The request; later calls name it.
    pub id: u64,
    /// «Диски» хотят отформатировать /dev/nvme1n1, and the drive.
    pub text: Text,
    /// Whose password is asked for.
    pub user: String,
    /// polkit's action id, shown small for those who want to know.
    pub action_id: String,
    /// The dialog's own words: the administrator's password for polkit,
    /// the keyring's for `nova-keyring-prompter`.
    pub words: Words,
}

/// What the dialog calls itself, its field and its button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Words {
    /// The window's title, as the window list shows it.
    pub window: String,
    /// The heading beside the lock.
    pub heading: String,
    /// Above the field: whose password it is. Empty: no password is asked,
    /// only a yes or no ([`Words::ask`]).
    pub field: String,
    /// The button that sends the password.
    pub allow: String,
    /// Under the field, until the system says something.
    pub hint: String,
}

impl Words {
    /// polkit's: the password of administrator `user`.
    pub fn admin(user: &str) -> Self {
        Self {
            window: "Пароль администратора".into(),
            heading: "Нужен пароль администратора".into(),
            field: format!("Пароль пользователя {user}"),
            allow: "Разрешить".into(),
            hint: "Пароль проверяет система, приложение его не видит.".into(),
        }
    }

    /// An agent asks for something only the user decides: no password,
    /// the user's own yes or no in a window the agent's hands cannot reach.
    pub fn ask() -> Self {
        Self {
            window: "Разрешение для агента".into(),
            heading: "Агент просит разрешение".into(),
            field: String::new(),
            allow: "Разрешить".into(),
            hint: "Решаете вы: агент не может нажать эти кнопки за вас.".into(),
        }
    }

    /// Whether the window asks for a password.
    pub fn password(&self) -> bool {
        !self.field.is_empty()
    }
}

/// The dialog, as the agent drives it. Every call returns at once.
pub trait Prompt: Send {
    /// Show the dialog for a new request; the user's answer goes to `answers`.
    fn open(&mut self, view: View, answers: Answers);
    /// Say `message` and take another answer: the password was wrong, or
    /// PAM asks one more thing after it.
    fn retry(&mut self, id: u64, message: &str);
    /// PAM said something for the user to read.
    fn say(&mut self, id: u64, message: &str);
    /// The request is over (allowed, cancelled, failed): the dialog goes.
    fn close(&mut self, id: u64);
}

/// Where a dialog sends what the user did.
#[derive(Debug, Clone)]
pub struct Answers {
    id: u64,
    to: Sender<Input>,
}

impl Answers {
    /// Answers for request `id` going to the agent's thread `to` (the
    /// agent makes them; adapters' tests too).
    pub fn new(id: u64, to: Sender<Input>) -> Self {
        Self { id, to }
    }

    /// The request these answers are for.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The user typed the password and pressed «Разрешить».
    pub fn submit(&self, secret: Secret) {
        let _ = self.to.send(Input::Answer { request: self.id, secret });
    }

    /// The user pressed «Отмена» or closed the dialog.
    pub fn cancel(&self) {
        let _ = self.to.send(Input::Dismiss { request: self.id });
    }
}
