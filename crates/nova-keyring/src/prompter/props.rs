// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A prompt's properties as gcr's `GcrPrompt` has them
//! (`gcr/gcr-prompt.c`). `PerformPrompt` sends only those that changed
//! since the last one (`GcrSystemPrompt` tracks them), each a variant in
//! a variant; the prompter keeps the rest. Unknown ones are ignored, as gcr
//! does.

use std::collections::HashMap;
use zbus::zvariant::{OwnedValue, Value};

/// What gnome-keyring wants the dialog to say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Props {
    pub title: String,
    pub message: String,
    pub description: String,
    /// Why the last password did not do («The unlock password was incorrect»).
    pub warning: String,
    /// A new password: asked twice.
    pub password_new: bool,
    pub continue_label: String,
}

/// The properties one `PerformPrompt` changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    title: Option<String>,
    message: Option<String>,
    description: Option<String>,
    warning: Option<String>,
    password_new: Option<bool>,
    continue_label: Option<String>,
}

impl Changes {
    /// From the `a{sv}` of `PerformPrompt`.
    pub(crate) fn from_bus(map: &HashMap<String, OwnedValue>) -> Self {
        let mut c = Self::default();
        for (k, v) in map {
            match (k.as_str(), inner(v)) {
                ("title", Value::Str(s)) => c.title = Some(s.to_string()),
                ("message", Value::Str(s)) => c.message = Some(s.to_string()),
                ("description", Value::Str(s)) => c.description = Some(s.to_string()),
                ("warning", Value::Str(s)) => c.warning = Some(s.to_string()),
                ("continue-label", Value::Str(s)) => c.continue_label = Some(s.to_string()),
                ("password-new", Value::Bool(b)) => c.password_new = Some(*b),
                _ => {}
            }
        }
        c
    }

    /// The whole set, as tests and the bus-less callers give it.
    pub fn all(p: Props) -> Self {
        Self {
            title: Some(p.title),
            message: Some(p.message),
            description: Some(p.description),
            warning: Some(p.warning),
            password_new: Some(p.password_new),
            continue_label: Some(p.continue_label),
        }
    }
}

impl Props {
    pub fn apply(&mut self, c: Changes) {
        let Changes { title, message, description, warning, password_new, continue_label } = c;
        if let Some(v) = title {
            self.title = v;
        }
        if let Some(v) = message {
            self.message = v;
        }
        if let Some(v) = description {
            self.description = v;
        }
        if let Some(v) = warning {
            self.warning = v;
        }
        if let Some(v) = password_new {
            self.password_new = v;
        }
        if let Some(v) = continue_label {
            self.continue_label = v;
        }
    }
}

/// gcr wraps each value in one more variant.
fn inner<'a>(v: &'a Value<'a>) -> &'a Value<'a> {
    match v {
        Value::Value(b) => inner(b),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrapped(v: Value<'static>) -> OwnedValue {
        OwnedValue::try_from(Value::Value(Box::new(v))).unwrap()
    }

    #[test]
    fn wrapped_values_are_read_and_strangers_ignored() {
        let map = HashMap::from([
            ("title".to_string(), wrapped(Value::from("Unlock Keyring"))),
            ("warning".to_string(), OwnedValue::from(zbus::zvariant::Str::from("The unlock password was incorrect"))),
            ("password-new".to_string(), wrapped(Value::Bool(true))),
            ("password-strength".to_string(), wrapped(Value::I32(3))),
            ("message".to_string(), wrapped(Value::Bool(true))),
        ]);
        let mut p = Props { message: "kept".into(), ..Props::default() };
        p.apply(Changes::from_bus(&map));
        assert_eq!(p.title, "Unlock Keyring");
        assert_eq!(p.warning, "The unlock password was incorrect");
        assert!(p.password_new);
        assert_eq!(p.message, "kept", "a message of the wrong type changes nothing");
    }

    #[test]
    fn what_was_not_sent_stays() {
        let mut p = Props { title: "Unlock Keyring".into(), description: "d".into(), ..Props::default() };
        p.apply(Changes::from_bus(&HashMap::from([("warning".to_string(), wrapped(Value::from("wrong")))])));
        assert_eq!((p.title.as_str(), p.description.as_str(), p.warning.as_str()), ("Unlock Keyring", "d", "wrong"));
    }
}
