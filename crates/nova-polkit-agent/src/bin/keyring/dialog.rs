// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The prompter's dialog is the polkit agent's: the same window (or the
//! terminal, for tests) behind `nova_polkit::prompt::Prompt`, shown with the
//! keyring's words. Its answers arrive as the polkit driver's inputs and
//! go on to the prompter ([`bridge`]).

use nova_keyring::prompter::{
    bus::{Dialog, Service},
    words, Props,
};
use nova_polkit::{
    actions::Text,
    driver::Input,
    prompt::{Answers, Prompt, View, Words},
};
use std::sync::mpsc::{Receiver, Sender};
use zeroize::Zeroizing;

/// What the dialog shows small under the field: where the request came from.
const SOURCE: &str = "org.gnome.keyring";

pub struct PromptDialog {
    prompt: Box<dyn Prompt>,
    answers: Sender<Input>,
    user: String,
}

impl PromptDialog {
    pub fn new(prompt: Box<dyn Prompt>, answers: Sender<Input>, user: String) -> Self {
        Self { prompt, answers, user }
    }
}

/// The view of prompt `id`.
fn view(id: u64, props: &Props, user: &str) -> View {
    let said = words::say(props);
    let words = Words {
        window: "Связка ключей".into(),
        heading: said.heading,
        field: if props.password_new { "Новый пароль".into() } else { "Пароль связки — обычно пароль входа".into() },
        allow: said.allow,
        hint: "Пароль проверяет связка ключей, программа его не видит.".into(),
    };
    View { id, text: Text { subtitle: said.subtitle, detail: None, command: None }, user: user.into(), action_id: SOURCE.into(), words }
}

impl Dialog for PromptDialog {
    fn show(&mut self, id: u64, props: &Props) {
        self.prompt.open(view(id, props, &self.user), Answers::new(id, self.answers.clone()));
        // A first prompt may already carry the reason (a login keyring whose
        // password no longer matches): said at once, in red.
        if let Some(w) = words::say(props).warning {
            self.prompt.retry(id, &w);
        }
    }

    fn retry(&mut self, id: u64, message: &str) {
        let message = words::say(&Props { warning: message.into(), ..Props::default() }).warning.unwrap_or_else(|| message.into());
        self.prompt.retry(id, &message);
    }

    fn close(&mut self, id: u64) {
        self.prompt.close(id);
    }
}

/// Carries the dialog's answers to the prompter until the dialog side ends.
pub fn bridge(inputs: Receiver<Input>, service: Service) {
    for input in inputs {
        match input {
            Input::Answer { request, secret } => service.answer(request, Zeroizing::new(secret.as_str().to_owned())),
            Input::Dismiss { request } => service.dismiss(request),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keyring_speaks_in_its_own_words() {
        let props = Props { description: "An application wants access to the keyring “Login”, but it is locked".into(), ..Props::default() };
        let v = view(3, &props, "me");
        assert_eq!(v.words.heading, "Отоприте связку ключей");
        assert_eq!(v.words.allow, "Отпереть");
        assert_eq!(v.text.subtitle, "Программа просит связку ключей «Login», а она заперта.");
        assert_eq!(v.action_id, SOURCE);
    }
}
