// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether NovaOS is as a case wants it: each [`Check`] reads one source
//! of truth — `settings.json`, `nova-ctl system`, the windows, a window's
//! accessibility tree, the case's page — and says in a line what is off.
//! Values match a part of what is read: a text starting with `~` is a
//! substring in any case, `null` a key left out, an object its keys, a list
//! each of its items somewhere in the list read, anything else equal.

use super::state::Desk;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Check {
    /// A part of the sandbox's `settings.json`: `{"night": true}`.
    Settings(Value),
    /// A part of `nova-ctl system --json`: `{"sound": {"value": {"muted": true}}}`.
    System(Value),
    /// Some window fits: `{"app_id": "nova-files", "focused": true}`.
    Window(Value),
    /// No window fits.
    NoWindow(Value),
    /// The case's page reported this word (a button pressed in the browser).
    Page(String),
    /// An element of a window's accessibility tree, in a state.
    Ui(Ui),
    /// A pattern (regex) the model's answer matches.
    Answer(String),
}

/// An element in a window: `text` as `ui_find` takes it, in `state`
/// («selected», «checked», «focused»), in a window whose app id fits
/// `app_id` (any window when left out).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ui {
    #[serde(default)]
    pub app_id: Option<String>,
    pub text: String,
    pub state: String,
}

/// What a check looks at besides the desk.
pub struct Seen<'a> {
    pub desk: &'a dyn Desk,
    /// The words the case's page reported.
    pub page: &'a [String],
    /// The model's answer.
    pub answer: &'a str,
}

impl Check {
    /// Whether the check can ever be graded.
    pub fn valid(&self) -> Result<(), String> {
        match self {
            Check::Ui(u) if u.text.trim().is_empty() || u.state.trim().is_empty() => Err("a ui check needs text and state".into()),
            Check::Answer(p) => Regex::new(p).map(|_| ()).map_err(|e| format!("/{p}/: {e}")),
            Check::Page(w) if w.trim().is_empty() || w.contains('/') => Err(format!("a page word is one word, not «{w}»")),
            _ => Ok(()),
        }
    }

    /// `Ok` when NovaOS is as the check wants; else what it found.
    pub fn holds(&self, seen: &Seen) -> Result<(), String> {
        match self {
            Check::Settings(want) => {
                let got = seen.desk.settings()?;
                part(want, &got, "settings")
            }
            Check::System(want) => part(want, &seen.desk.system()?, "system"),
            Check::Window(want) => {
                let windows = seen.desk.windows()?;
                match list(&windows).iter().any(|w| fits(want, Some(w))) {
                    true => Ok(()),
                    false => Err(format!("no window {want}; there are {}", brief(&windows))),
                }
            }
            Check::NoWindow(want) => {
                let windows = seen.desk.windows()?;
                match list(&windows).iter().find(|w| fits(want, Some(w))) {
                    Some(w) => Err(format!("a window {want} is there: {}", one(w))),
                    None => Ok(()),
                }
            }
            Check::Page(word) => match seen.page.iter().any(|w| w == word) {
                true => Ok(()),
                false => Err(format!("the page never reported «{word}» (it reported: {:?})", seen.page)),
            },
            Check::Ui(u) => ui(u, seen.desk),
            Check::Answer(p) => match Regex::new(p).map_err(|e| e.to_string())?.is_match(seen.answer) {
                true => Ok(()),
                false => Err(format!("the answer lacks /{p}/")),
            },
        }
    }
}

/// What of `checks` does not hold: a line each.
pub fn failures(checks: &[Check], seen: &Seen) -> Vec<String> {
    checks.iter().filter_map(|c| c.holds(seen).err()).collect()
}

fn ui(u: &Ui, desk: &dyn Desk) -> Result<(), String> {
    let windows = desk.windows()?;
    let want = u.app_id.as_ref().map(|a| Value::String(a.clone()));
    let mine: Vec<&Value> = list(&windows).iter().filter(|w| want.as_ref().is_none_or(|a| fits(a, w.get("app_id")))).collect();
    if mine.is_empty() {
        return Err(format!("no window of {} for «{}»; there are {}", u.app_id.as_deref().unwrap_or("any app"), u.text, brief(&windows)));
    }
    let mut seen = Vec::new();
    for w in mine {
        let Some(id) = w["id"].as_u64() else { continue };
        let found = desk.ui_find(id, &u.text)?;
        let lines = elements(&found, &u.text);
        if lines.iter().any(|l| has_state(l, &u.state)) {
            return Ok(());
        }
        seen.extend(lines);
    }
    match seen.is_empty() {
        true => Err(format!("no element «{}» in the window", u.text)),
        false => Err(format!("«{}» is not {}: {}", u.text, u.state, seen.join(" | "))),
    }
}

/// The element lines of `ui_find`'s answer named `text`.
pub fn elements(found: &str, text: &str) -> Vec<String> {
    let quoted = format!("\"{}\"", text.to_lowercase());
    found.lines().map(str::trim).filter(|l| l.starts_with('#') && l.to_lowercase().contains(&quoted)).map(String::from).collect()
}

/// Whether an element line of `ui_tree`/`ui_find` (`#id role "name" [states] · …`)
/// says `state`.
pub fn has_state(line: &str, state: &str) -> bool {
    let after_name = line.rfind('"').map_or(line, |at| &line[at..]);
    let Some(open) = after_name.find('[') else { return false };
    let Some(close) = after_name[open..].find(']') else { return false };
    after_name[open + 1..open + close].split(',').any(|s| s.trim().eq_ignore_ascii_case(state.trim()))
}

fn part(want: &Value, got: &Value, what: &str) -> Result<(), String> {
    match fits(want, Some(got)) {
        true => Ok(()),
        false => Err(format!("{what} are not {want}: {}", around(want, got))),
    }
}

/// What `got` holds under `want`'s keys: enough to see what is off.
fn around(want: &Value, got: &Value) -> String {
    match want {
        Value::Object(keys) => {
            let shown: serde_json::Map<String, Value> = keys.keys().map(|k| (k.clone(), got.get(k).cloned().unwrap_or(Value::Null))).collect();
            nova_agent::cut(&Value::Object(shown).to_string(), 300)
        }
        _ => nova_agent::cut(&got.to_string(), 300),
    }
}

/// Whether `got` is what `want` asks for (see the module's words).
pub fn fits(want: &Value, got: Option<&Value>) -> bool {
    match (want, got) {
        (Value::Null, got) => got.is_none_or(Value::is_null),
        (Value::String(w), Some(got)) if w.starts_with('~') => {
            let got = got.as_str().map_or_else(|| got.to_string(), String::from);
            got.to_lowercase().contains(&w[1..].to_lowercase())
        }
        (Value::Object(keys), Some(Value::Object(_))) => keys.iter().all(|(k, w)| fits(w, got.and_then(|g| g.get(k)))),
        (Value::Array(items), Some(Value::Array(got))) => items.iter().all(|w| got.iter().any(|g| fits(w, Some(g)))),
        (Value::Number(w), Some(Value::Number(g))) => w.as_f64() == g.as_f64(),
        (want, Some(got)) => want == got,
        (_, None) => false,
    }
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

fn one(w: &Value) -> String {
    format!("{} «{}»{}", w["app_id"].as_str().unwrap_or("?"), w["title"].as_str().unwrap_or(""), if w["focused"] == true { " (focused)" } else { "" })
}

fn brief(windows: &Value) -> String {
    match list(windows) {
        [] => "none".into(),
        all => all.iter().map(one).collect::<Vec<_>>().join(", "),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;
    use std::{cell::RefCell, path::Path};

    /// A desk that says what it is given.
    pub struct Fake {
        pub settings: Value,
        pub system: Value,
        /// The windows open; `close ID` closes one.
        pub windows: RefCell<Value>,
        pub home: Option<std::path::PathBuf>,
        /// What ui_find answers, by window.
        pub trees: Vec<(u64, String)>,
        pub ran: RefCell<Vec<Vec<String>>>,
    }

    impl Default for Fake {
        fn default() -> Self {
            let empty = || Value::Object(Default::default());
            Fake { settings: empty(), system: empty(), windows: RefCell::new(json!([])), home: None, trees: Vec::new(), ran: RefCell::default() }
        }
    }

    impl Desk for Fake {
        fn ctl(&self, args: &[String]) -> Result<String, String> {
            self.ran.borrow_mut().push(args.to_vec());
            match args.first().map(String::as_str) {
                Some("windows") => Ok(self.windows.borrow().to_string()),
                Some("close") => {
                    let id: u64 = args[1].parse().unwrap();
                    self.windows.borrow_mut().as_array_mut().unwrap().retain(|w| w["id"].as_u64() != Some(id));
                    Ok(String::new())
                }
                Some("system") if args.len() == 2 => Ok(self.system.to_string()),
                _ => Ok(String::new()),
            }
        }
        fn settings(&self) -> Result<Value, String> {
            Ok(self.settings.clone())
        }
        fn ui_find(&self, window: u64, _text: &str) -> Result<String, String> {
            self.trees.iter().find(|(w, _)| *w == window).map(|(_, t)| t.clone()).ok_or_else(|| format!("no window {window}"))
        }
        fn home(&self) -> &Path {
            self.home.as_deref().unwrap_or(Path::new("/home/user"))
        }
    }

    fn check(v: Value) -> Check {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn values_fit_by_a_part() {
        let got = json!({ "night": true, "theme": "Dark", "layouts": ["us", "ru"], "pointer": { "speed": 0.0, "scroll": 1 } });
        assert!(fits(&json!({ "night": true }), Some(&got)));
        assert!(fits(&json!({ "theme": "~dark", "layouts": ["ru"], "pointer": { "scroll": 1.0 } }), Some(&got)));
        assert!(fits(&json!({ "missing": null }), Some(&got)), "null: left out");
        assert!(!fits(&json!({ "night": false }), Some(&got)));
        assert!(!fits(&json!({ "layouts": ["de"] }), Some(&got)));
        assert!(!fits(&json!({ "pointer": { "speed": 1 } }), Some(&got)));
    }

    #[test]
    fn element_lines_say_their_states() {
        let found = "Window 1 «Документы» (nova-files)\n1 match, best first:\n#zfoo list item \"отчёт.txt\" [selected] · 631,268 69×87 · centre 666,312\n";
        let lines = elements(found, "Отчёт.txt");
        assert_eq!(lines.len(), 1);
        assert!(has_state(&lines[0], "selected") && !has_state(&lines[0], "focused"));
        assert!(!has_state("#a list item \"[selected] x\" · 1,1 2×2", "selected"), "words of the name are not states");
        assert!(has_state("#b check box \"Тёмная\" [focused, checked] · 1,1 2×2", "checked"));
        assert!(elements(found, "план.md").is_empty());
    }

    #[test]
    fn checks_read_settings_windows_the_tree_the_page_and_the_answer() {
        let desk = Fake {
            settings: json!({ "night": true }),
            system: json!({ "sound": { "status": "ready", "value": { "muted": false } } }),
            windows: RefCell::new(json!([{ "id": 4, "app_id": "nova-files", "title": "Документы", "focused": true }])),
            trees: vec![(4, "#z list item \"отчёт.txt\" [selected] · 1,1 2×2".into()), (5, String::new())],
            ..Fake::default()
        };
        let page = ["hello".to_string()];
        let seen = Seen { desk: &desk, page: &page, answer: "Готово, ночной режим включён." };
        let ok = [
            json!({ "settings": { "night": true } }),
            json!({ "system": { "sound": { "value": { "muted": false } } } }),
            json!({ "window": { "app_id": "~files", "focused": true } }),
            json!({ "no_window": { "app_id": "google-chrome" } }),
            json!({ "page": "hello" }),
            json!({ "ui": { "app_id": "nova-files", "text": "отчёт.txt", "state": "selected" } }),
            json!({ "answer": "(?i)ночн" }),
        ];
        for c in ok {
            assert_eq!(check(c.clone()).holds(&seen), Ok(()), "{c}");
        }
        let f = failures(&[check(json!({ "settings": { "night": false } })), check(json!({ "page": "bye" }))], &seen);
        assert!(f[0].contains("\"night\":true") && f[1].contains("never reported «bye»"), "{f:?}");
        let f = check(json!({ "ui": { "app_id": "nova-files", "text": "отчёт.txt", "state": "checked" } })).holds(&seen).unwrap_err();
        assert!(f.contains("is not checked"), "{f}");
        let f = check(json!({ "ui": { "app_id": "nova-editor", "text": "x", "state": "selected" } })).holds(&seen).unwrap_err();
        assert!(f.contains("no window of nova-editor") && f.contains("nova-files «Документы» (focused)"), "{f}");
        assert!(check(json!({ "window": { "app_id": "google-chrome" } })).holds(&seen).unwrap_err().starts_with("no window"));
        assert!(check(json!({ "answer": "(" })).valid().is_err() && check(json!({ "page": "a/b" })).valid().is_err());
    }
}
