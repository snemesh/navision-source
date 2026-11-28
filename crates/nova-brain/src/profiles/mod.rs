// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The «Серверы моделей» page of the Помощник window, as a model: the
//! user's LLM profiles (their own model servers, `nova_agent::profiles`),
//! how each is doing ([`check`]), the form that adds or edits one, and the
//! work that goes with it.
//!
//! Nothing here touches the disk or the keyring: the page hands out
//! [`Job`]s, the app runs them on a thread ([`run`]; `secret-tool` may wait
//! for the keyring to be unlocked) and gives the [`Done`] back. The key is
//! typed into the form and goes straight to the job; the page never shows
//! it again (the field draws dots and does not copy).

mod check;

pub use check::{Health, Look};
use crate::words::forms as w;
use crate::{Draft, Effect, Key, Mods};
use std::collections::HashMap;
use nova_agent::profiles::{Profiles, Runner};
pub use nova_agent::{profiles::Profile, ApiKind};
use nova_edit::{Clip, Command, Lines};

/// The fields of the form, in Tab order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormField {
    Name,
    Url,
    Model,
    Key,
    /// The context window its model holds, in tokens; empty: as the server says.
    Window,
    /// How many of the dispatcher's tasks the server takes at once.
    Slots,
    /// What the dispatcher is told the server is good for.
    About,
}

impl FormField {
    pub const ALL: [FormField; 7] = [FormField::Name, FormField::Url, FormField::Model, FormField::Key, FormField::Window, FormField::Slots, FormField::About];

    pub fn label(self) -> &'static str {
        match self {
            FormField::Name => w::name(),
            FormField::Url => w::address(),
            FormField::Model => w::model(),
            FormField::Key => w::key(),
            FormField::Window => w::window(),
            FormField::Slots => w::slots(),
            FormField::About => w::about(),
        }
    }

    fn next(self) -> FormField {
        let i = FormField::ALL.iter().position(|&f| f == self).unwrap_or(0);
        FormField::ALL[(i + 1) % FormField::ALL.len()]
    }
}

/// A profile being added or edited.
#[derive(Debug)]
pub struct Form {
    /// The profile's name before editing; `None`: a new one.
    pub editing: Option<String>,
    pub kind: ApiKind,
    pub name: Draft,
    pub url: Draft,
    pub model: Draft,
    /// Empty when editing keeps the key there is.
    pub key: Draft,
    /// The model's window in tokens; empty: as the server says.
    pub window: Draft,
    /// How many of the dispatcher's tasks at once; empty: no limit.
    pub slots: Draft,
    pub about: Draft,
    pub focus: FormField,
    /// The kind and fields as the form opened, to tell what was typed.
    start: (ApiKind, Vec<String>),
}

impl Form {
    fn new(editing: Option<&Profile>) -> Form {
        let mut form = Form::blank(editing);
        form.start = (form.kind, form.values());
        form
    }

    fn blank(editing: Option<&Profile>) -> Form {
        let p = editing;
        Form {
            editing: p.map(|p| p.name.clone()),
            kind: p.map_or(ApiKind::Anthropic, |p| p.kind),
            name: Draft::new(p.map_or("", |p| &p.name)),
            url: Draft::new(p.map_or("", |p| &p.base_url)),
            model: Draft::new(p.and_then(|p| p.model.as_deref()).unwrap_or("")),
            key: Draft::default(),
            window: Draft::new(&p.and_then(|p| p.window).map_or(String::new(), |n| n.to_string())),
            slots: Draft::new(&p.and_then(|p| p.runner.slots).map_or(String::new(), |n| n.to_string())),
            about: Draft::new(p.map_or("", |p| &p.runner.about)),
            focus: FormField::Name,
            start: (ApiKind::Anthropic, Vec::new()),
        }
    }

    fn values(&self) -> Vec<String> {
        FormField::ALL.iter().map(|&f| self.field(f).text().to_string()).collect()
    }

    /// Whether it holds what the user typed and did not save.
    pub fn edited(&self) -> bool {
        (self.kind, self.values()) != self.start
    }

    pub fn field(&self, f: FormField) -> &Draft {
        match f {
            FormField::Name => &self.name,
            FormField::Url => &self.url,
            FormField::Model => &self.model,
            FormField::Key => &self.key,
            FormField::Window => &self.window,
            FormField::Slots => &self.slots,
            FormField::About => &self.about,
        }
    }

    pub fn field_mut(&mut self, f: FormField) -> &mut Draft {
        match f {
            FormField::Name => &mut self.name,
            FormField::Url => &mut self.url,
            FormField::Model => &mut self.model,
            FormField::Key => &mut self.key,
            FormField::Window => &mut self.window,
            FormField::Slots => &mut self.slots,
            FormField::About => &mut self.about,
        }
    }

    /// What the field shows: the key as dots.
    pub fn shown(&self, f: FormField) -> String {
        match f {
            // A dot a letter, as a reader counts them (👍🏽 is one).
            FormField::Key => "•".repeat(nova_edit::grapheme::boundaries(self.key.text()).count() - 1),
            _ => self.field(f).text().to_string(),
        }
    }

    /// A hint for an empty field.
    pub fn hint(&self, f: FormField) -> &'static str {
        match (f, self.kind) {
            (FormField::Name, _) => w::name_hint(),
            (FormField::Url, ApiKind::Anthropic) => "http://localhost:4000",
            (FormField::Url, ApiKind::OpenAi) => "http://localhost:8000/v1",
            (FormField::Model, _) => w::model_hint(),
            (FormField::Key, _) if self.editing.is_some() => w::key_kept(),
            (FormField::Key, _) => w::key_hint(),
            (FormField::Window, _) => w::window_hint(),
            (FormField::Slots, _) => w::slots_hint(),
            (FormField::About, _) => w::about_hint(),
        }
    }

    /// A line under field `f`: what goes in it.
    pub fn note(&self, f: FormField) -> &'static str {
        match (f, self.kind) {
            (FormField::Url, ApiKind::Anthropic) => w::url_anthropic(),
            (FormField::Url, ApiKind::OpenAi) => w::url_openai(),
            (FormField::Key, _) => w::key_note(),
            (FormField::Model, _) => w::model_note(),
            (FormField::Window, _) => w::window_note(),
            _ => "",
        }
    }

    /// The profile on the form, or why a number on it is not one.
    fn profile(&self) -> Result<Profile, String> {
        let model = Some(self.model.text().to_string());
        let slots = match self.slots.text().trim() {
            "" => None,
            n => Some(n.parse::<u32>().map_err(|_| w::slots_number().to_string())?),
        };
        let runner = Runner { slots, about: self.about.text().into() };
        let window = window(self.window.text())?;
        Ok(Profile { aliases: Vec::new(), window, name: self.name.text().into(), kind: self.kind, base_url: self.url.text().into(), model, runner }.tidy())
    }
}

/// The model's window as typed: digits (spaces between thousands are
/// fine), at least [`MIN_WINDOW`]; empty: as the server says.
fn window(typed: &str) -> Result<Option<u64>, String> {
    let digits: String = typed.chars().filter(|c| !c.is_whitespace() && *c != '_').collect();
    if digits.is_empty() {
        return Ok(None);
    }
    match digits.parse::<u64>() {
        Ok(n) if (MIN_WINDOW..=MAX_WINDOW).contains(&n) => Ok(Some(n)),
        _ => Err(w::window_number().to_string()),
    }
}

/// Less than this no agent's CLI works in: its instructions and tools
/// alone take thousands of tokens.
const MIN_WINDOW: u64 = 4_096;
/// More than any model holds: a typo, not a window.
const MAX_WINDOW: u64 = 100_000_000;

/// Work for a thread: the profiles file and the keyring. Its `Debug`
/// hides the key.
#[derive(Clone, PartialEq)]
pub enum Job {
    List,
    Save { profile: Profile, key: Option<String>, replacing: Option<String> },
    Delete(String),
    /// How these saved servers are doing ([`check::look`]).
    Look(Vec<String>),
    /// «Проверить подключение» on the form: the key typed, else the one
    /// saved for `stored`.
    /// `ask` names the check, for its answer ([`Done::Checked`]).
    Check { profile: Profile, key: Option<String>, stored: Option<String>, ask: u64 },
}

impl std::fmt::Debug for Job {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Job::List => f.write_str("List"),
            Job::Save { profile, key, replacing } => {
                f.debug_struct("Save").field("profile", profile).field("key", &key.as_ref().map(|_| "•••")).field("replacing", replacing).finish()
            }
            Job::Delete(name) => f.debug_tuple("Delete").field(name).finish(),
            Job::Look(names) => f.debug_tuple("Look").field(names).finish(),
            Job::Check { profile, key, stored, .. } => {
                f.debug_struct("Check").field("profile", profile).field("key", &key.as_ref().map(|_| "•••")).field("stored", stored).finish()
            }
        }
    }
}

/// What a [`Job`] came to.
#[derive(Debug, Clone, PartialEq)]
pub enum Done {
    Listed(Result<Vec<Profile>, String>),
    Saved(Result<String, String>),
    Deleted(Result<String, String>),
    Looked(Vec<(String, Look)>),
    /// The check's `ask` and what it found.
    Checked(u64, Health),
}

/// Do `job` (waits for the disk, `secret-tool` and the server: not on
/// the window's thread).
pub fn run(profiles: &Profiles, job: Job) -> Done {
    run_with(profiles, job, &nova_agent::probe::Curl)
}

/// [`run`], asking servers through `fetch`.
pub fn run_with(profiles: &Profiles, job: Job, fetch: &dyn nova_agent::probe::Fetch) -> Done {
    match job {
        Job::Look(names) => Done::Looked(check::look(profiles, &names, fetch)),
        Job::Check { profile, key, stored, ask } => Done::Checked(ask, check::check(profiles, &profile, key.as_deref(), stored.as_deref(), fetch)),
        Job::List => Done::Listed(profiles.list()),
        Job::Save { profile, key, replacing } => {
            let name = profile.clone().tidy().name;
            Done::Saved(profiles.save(profile, key.as_deref(), replacing.as_deref()).map(|()| name))
        }
        Job::Delete(name) => Done::Deleted(profiles.delete(&name).map(|()| name)),
    }
}

#[derive(Debug, Default)]
pub struct ProfilesPage {
    /// The page is shown instead of the chat.
    pub open: bool,
    pub list: Vec<Profile>,
    /// The list was read at least once.
    pub loaded: bool,
    pub form: Option<Form>,
    /// What happened last, or what is wrong, for the user.
    pub status: Option<String>,
    /// A job is under way.
    pub busy: bool,
    /// How each saved server is doing, by name.
    pub looks: HashMap<String, Look>,
    /// What «Проверить подключение» found for the form.
    pub checked: Health,
    /// The last check asked for: only its answer is the form's.
    asked: u64,
    /// A form to open once the list is read: server `Some(name)`'s, or a
    /// new one's (Settings asked for it).
    wanted: Option<Option<String>>,
    /// How far the page is scrolled down, px: a form or a list taller than
    /// the window scrolls (#1696). Back to the top with each list or form.
    pub scroll: f32,
}

impl ProfilesPage {
    /// Show the page; the list is read anew.
    pub fn show(&mut self) -> Job {
        self.open = true;
        self.scroll = 0.0;
        self.status = None;
        self.busy = true;
        Job::List
    }

    pub fn hide(&mut self) {
        self.open = false;
        self.form = None;
        self.scroll = 0.0;
        self.status = None;
    }

    pub fn add(&mut self) {
        self.form = Some(Form::new(None));
        self.scroll = 0.0;
        self.status = None;
        self.checked = Health::Unknown;
    }

    pub fn edit(&mut self, name: &str) {
        if let Some(p) = self.list.iter().find(|p| p.named(name)) {
            self.form = Some(Form::new(Some(p)));
            self.scroll = 0.0;
            self.status = None;
            self.checked = self.looks.get(name).map(|l| l.health.clone()).unwrap_or_default();
        }
    }

    pub fn cancel(&mut self) {
        self.form = None;
        self.scroll = 0.0;
        self.status = None;
        self.checked = Health::Unknown;
    }

    /// Open server `name`'s form (`None`: a new server's) as soon as the
    /// list is read.
    pub fn want_form(&mut self, name: Option<String>) {
        if self.loaded && !self.busy {
            match name {
                Some(name) => self.edit(&name),
                None => self.add(),
            }
        } else {
            self.wanted = Some(name);
        }
    }

    /// «Проверить подключение» for the form, with what is typed in it.
    pub fn check(&mut self) -> Option<Job> {
        let form = self.form.as_ref()?;
        if self.checked == Health::Checking {
            return None;
        }
        let profile = match form.profile() {
            Ok(p) => p,
            Err(err) => {
                self.status = Some(err);
                return None;
            }
        };
        if profile.base_url.is_empty() {
            self.status = Some(w::enter_address().into());
            self.focus(FormField::Url);
            return None;
        }
        let key = Some(form.key.text().to_string()).filter(|k| !k.trim().is_empty());
        self.checked = Health::Checking;
        self.asked += 1;
        Some(Job::Check { profile, key, stored: form.editing.clone(), ask: self.asked })
    }

    /// Look at saved server `name` again (its row's «Проверить»).
    pub fn look(&mut self, name: &str) -> Option<Job> {
        let look = self.looks.entry(name.to_string()).or_default();
        if look.health == Health::Checking {
            return None;
        }
        look.health = Health::Checking;
        Some(Job::Look(vec![name.to_string()]))
    }

    /// The models the last check found, for picking one.
    pub fn found_models(&self) -> &[String] {
        match &self.checked {
            Health::Checked(p) => &p.models,
            _ => &[],
        }
    }

    /// Put model `name` (one the server listed) into the form.
    pub fn pick_model(&mut self, name: &str) {
        if let Some(f) = &mut self.form {
            f.model = Draft::new(name);
        }
    }

    pub fn set_kind(&mut self, kind: ApiKind) {
        if let Some(f) = &mut self.form {
            f.kind = kind;
        }
    }

    pub fn focus(&mut self, field: FormField) {
        if let Some(f) = &mut self.form {
            f.focus = field;
        }
    }

    /// The form's profile to save, or why it cannot be.
    pub fn save(&mut self) -> Option<Job> {
        let form = self.form.as_ref()?;
        if self.busy {
            return None;
        }
        let profile = match form.profile() {
            Ok(p) => p,
            Err(err) => {
                self.status = Some(err);
                return None;
            }
        };
        if let Err(err) = profile.check() {
            self.status = Some(err);
            return None;
        }
        if form.editing.is_none() && form.key.is_blank() {
            self.status = Some(w::enter_key().into());
            self.focus(FormField::Key);
            return None;
        }
        let key = Some(form.key.text().trim().to_string()).filter(|k| !k.is_empty());
        self.busy = true;
        self.status = Some(w::saving().into());
        Some(Job::Save { profile, key, replacing: form.editing.clone() })
    }

    pub fn delete(&mut self, name: &str) -> Option<Job> {
        if self.busy {
            return None;
        }
        self.busy = true;
        Some(Job::Delete(name.to_string()))
    }

    /// A job finished; a change is followed by reading the list again.
    pub fn done(&mut self, done: Done) -> Option<Job> {
        match done {
            Done::Looked(looks) => {
                self.looks.extend(looks);
                return None;
            }
            Done::Checked(ask, health) => {
                // An answer for a form closed or replaced since is nobody's (#2273).
                if ask != self.asked || self.checked != Health::Checking {
                    return None;
                }
                // The one model the server has goes into an empty field.
                if let (Health::Checked(p), Some(form)) = (&health, &mut self.form) {
                    if let ([only], true) = (&p.models[..], form.model.is_blank()) {
                        form.model = Draft::new(only);
                    }
                }
                self.checked = health;
                return None;
            }
            _ => {}
        }
        self.busy = false;
        match done {
            Done::Looked(_) | Done::Checked(..) => None,
            Done::Listed(Ok(list)) => {
                self.list = list;
                self.loaded = true;
                match self.wanted.take() {
                    Some(Some(name)) => self.edit(&name),
                    Some(None) => self.add(),
                    None => {}
                }
                self.looks.retain(|name, _| self.list.iter().any(|p| &p.name == name));
                let names: Vec<String> = self.list.iter().map(|p| p.name.clone()).collect();
                for name in &names {
                    self.looks.entry(name.clone()).or_default().health = Health::Checking;
                }
                (!names.is_empty()).then_some(Job::Look(names))
            }
            Done::Listed(Err(err)) | Done::Saved(Err(err)) | Done::Deleted(Err(err)) => {
                self.status = Some(err);
                None
            }
            Done::Saved(Ok(name)) => {
                self.form = None;
                self.scroll = 0.0;
                self.status = Some(w::profile_saved(&name));
                self.busy = true;
                Some(Job::List)
            }
            Done::Deleted(Ok(name)) => {
                self.form = None;
                self.scroll = 0.0;
                self.status = Some(w::profile_deleted(&name));
                self.busy = true;
                Some(Job::List)
            }
        }
    }

    /// A key while the page is shown: Enter saves, Esc closes the form (then the page); the rest edits the field
    /// in focus. The key field takes pastes but never gives its text out.
    /// `Some(job)` to run; the effect for the window.
    pub fn key(&mut self, key: Key, mods: Mods) -> (Option<Job>, Option<Effect>) {
        let Some(form) = &mut self.form else {
            if key == Key::Escape {
                self.hide();
            }
            return (None, None);
        };
        match key {
            Key::Escape => self.cancel(),
            Key::Enter => return (self.save(), None),
            Key::Char(c) if !mods.cmd => form.field_mut(form.focus).type_text(c.encode_utf8(&mut [0; 4])),
            _ => {
                let Some(command) = nova_edit::command(key, mods) else { return (None, None) };
                let secret = form.focus == FormField::Key;
                if secret && matches!(command, Command::Copy | Command::Cut) {
                    return (None, None);
                }
                let field = form.field_mut(form.focus);
                let lines = Lines::plain(field.text());
                let effect = field.apply(&command, &lines).map(|clip| match clip {
                    Clip::Copy(text) => Effect::Copy(text),
                    Clip::Paste => Effect::Paste,
                });
                return (None, effect);
            }
        }
        (None, None)
    }

    /// Tab: the next field.
    pub fn tab(&mut self) {
        if let Some(f) = &mut self.form {
            f.focus = f.focus.next();
        }
    }

    /// Pasted text goes into the field in focus, on one line.
    pub fn paste(&mut self, text: &str) {
        if let Some(form) = &mut self.form {
            let line: String = text.lines().map(str::trim).collect::<Vec<_>>().join("");
            form.field_mut(form.focus).paste(&line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::profiles::MemoryKeyring;
    use std::sync::Arc;

    fn typed(page: &mut ProfilesPage, text: &str) {
        for c in text.chars() {
            page.key(Key::Char(c), Mods::default());
        }
    }

    #[test]
    fn a_new_profile_is_typed_field_by_field_and_saved_with_its_key() {
        let mut page = ProfilesPage::default();
        assert_eq!(page.show(), Job::List);
        page.done(Done::Listed(Ok(vec![])));
        page.add();
        typed(&mut page, "Шлюз");
        page.tab();
        typed(&mut page, "http://gw:4000/");
        page.tab();
        page.tab();
        assert_eq!(page.form.as_ref().unwrap().focus, FormField::Key);
        page.paste("sk-secret\n");
        let form = page.form.as_ref().unwrap();
        assert_eq!(form.shown(FormField::Key), "•••••••••", "the key shows as dots");
        let cmd = Mods { cmd: true, ..Mods::default() };
        page.key(Key::Char('a'), cmd);
        assert_eq!(page.key(Key::Char('c'), cmd), (None, None), "and is never copied");
        assert_eq!(page.form.as_ref().unwrap().key.text(), "sk-secret", "nor cut");
        page.set_kind(ApiKind::OpenAi);
        let (job, _) = page.key(Key::Enter, Mods::default());
        let profile = Profile { aliases: Vec::new(), window: None, name: "Шлюз".into(), kind: ApiKind::OpenAi, base_url: "http://gw:4000".into(), model: None, runner: Runner::default() };
        assert_eq!(job, Some(Job::Save { profile, key: Some("sk-secret".into()), replacing: None }));
        let shown = format!("{job:?}");
        assert!(!shown.contains("sk-secret") && shown.contains("•••") && shown.contains("Шлюз"), "{shown}");
        assert_eq!(page.key(Key::Enter, Mods::default()).0, None, "one save at a time");
        assert_eq!(page.done(Done::Saved(Ok("Шлюз".into()))), Some(Job::List));
        assert!(page.form.is_none() && page.status.as_deref().is_some_and(|s| s.contains("сохранён")));
    }

    #[test]
    fn the_form_says_how_many_tasks_the_server_takes_and_what_it_is_good_for() {
        let mut page = ProfilesPage::default();
        let p = Profile { aliases: Vec::new(), window: None, name: "Local agent".into(), kind: ApiKind::Anthropic, base_url: "http://lan:8080".into(), model: None, runner: Runner::default() };
        page.done(Done::Listed(Ok(vec![p.clone()])));
        page.edit("Local agent");
        page.focus(FormField::Slots);
        typed(&mut page, "один");
        assert_eq!(page.save(), None);
        assert!(page.status.as_deref().unwrap().contains("число"));
        page.form.as_mut().unwrap().slots = Draft::new("1");
        page.focus(FormField::About);
        typed(&mut page, "для фона");
        let runner = Runner { slots: Some(1), about: "для фона".into() };
        assert_eq!(page.save(), Some(Job::Save { profile: Profile { runner: runner.clone(), ..p.clone() }, key: None, replacing: Some("Local agent".into()) }));
        page.done(Done::Listed(Ok(vec![Profile { runner, ..p }])));
        page.edit("Local agent");
        assert_eq!((page.form.as_ref().unwrap().slots.text(), page.form.as_ref().unwrap().about.text()), ("1", "для фона"), "an edit shows them");
    }

    /// 2026-11-15: a Codex chat on a 64 000-token server overflowed it,
    /// and the form had nowhere to say the window.
    #[test]
    fn the_form_takes_the_models_window_keeps_it_on_edit_and_refuses_what_is_not_one() {
        let mut page = ProfilesPage::default();
        let p = Profile { aliases: Vec::new(), window: None, name: "qwen".into(), kind: ApiKind::OpenAi, base_url: "http://lan:8080/v1".into(), model: None, runner: Runner::default() };
        page.done(Done::Listed(Ok(vec![p.clone()])));
        page.edit("qwen");
        assert_eq!(page.form.as_ref().unwrap().window.text(), "", "an older profile: as the server says");
        page.focus(FormField::Window);
        for bad in ["64к", "1000", "999999999999"] {
            page.form.as_mut().unwrap().window = Draft::new(bad);
            assert_eq!(page.save(), None, "{bad}");
            assert!(page.status.as_deref().unwrap().contains("4096"), "{bad}: {:?}", page.status);
        }
        page.form.as_mut().unwrap().window = Draft::new("");
        typed(&mut page, "65 536");
        let set = Profile { window: Some(65_536), ..p.clone() };
        assert_eq!(page.save(), Some(Job::Save { profile: set.clone(), key: None, replacing: Some("qwen".into()) }));
        page.done(Done::Listed(Ok(vec![set])));
        page.edit("qwen");
        assert_eq!(page.form.as_ref().unwrap().window.text(), "65536", "an edit shows it");
        page.form.as_mut().unwrap().window = Draft::new("");
        assert_eq!(page.save(), Some(Job::Save { profile: p, key: None, replacing: Some("qwen".into()) }), "emptied: as the server says again");
    }

    #[test]
    fn a_form_says_what_is_missing() {
        let mut page = ProfilesPage::default();
        page.add();
        assert_eq!(page.save(), None);
        assert!(page.status.as_deref().unwrap().contains("имя"));
        typed(&mut page, "x");
        page.tab();
        typed(&mut page, "https://api.example.com");
        assert_eq!(page.save(), None, "a new profile needs a key");
        assert_eq!(page.form.as_ref().unwrap().focus, FormField::Key);
        page.key(Key::Escape, Mods::default());
        assert!(page.form.is_none() && !page.open);
    }

    #[test]
    fn editing_keeps_the_key_unless_a_new_one_is_typed_and_deleting_reads_the_list_again() {
        let mut page = ProfilesPage::default();
        page.show();
        let p = Profile { aliases: Vec::new(), window: None, name: "a".into(), kind: ApiKind::Anthropic, base_url: "http://a".into(), model: Some("m".into()), runner: Runner::default() };
        page.done(Done::Listed(Ok(vec![p.clone()])));
        page.edit("a");
        let form = page.form.as_ref().unwrap();
        assert_eq!((form.url.text(), form.model.text(), form.key.text()), ("http://a", "m", ""));
        assert_eq!(page.save(), Some(Job::Save { profile: p, key: None, replacing: Some("a".into()) }));
        page.done(Done::Saved(Err("Не удалось сохранить ключ".into())));
        assert!(page.form.is_some(), "a failed save keeps the form");
        assert_eq!(page.delete("a"), Some(Job::Delete("a".into())));
        assert_eq!(page.done(Done::Deleted(Ok("a".into()))), Some(Job::List));
    }

    #[test]
    fn the_page_looks_at_each_server_and_checks_the_form_before_it_is_saved() {
        use nova_agent::probe::{Fault, Probe, Step};
        let mut page = ProfilesPage::default();
        page.show();
        let p = Profile { aliases: Vec::new(), window: None, name: "Local agent".into(), kind: ApiKind::Anthropic, base_url: "http://lan:8080".into(), model: None, runner: Runner::default() };
        assert_eq!(page.done(Done::Listed(Ok(vec![p.clone()]))), Some(Job::Look(vec!["Local agent".into()])), "each server is looked at");
        assert_eq!(page.looks["Local agent"].health.word().1, "Проверяю…");
        let refused = Probe { steps: vec![Step::done("Адрес отвечает"), Step::failed(Fault::Key, "Сервер не принял ключ (401)")], models: vec![], said: Some("HTTP 401".into()) };
        page.done(Done::Looked(vec![("Local agent".into(), Look { key_len: Some(Ok(Some(4))), health: Health::Checked(refused.clone()) })]));
        assert_eq!(page.looks["Local agent"].health.word(), (Some(false), "Ключ не принят".into()));
        page.edit("Local agent");
        assert_eq!(page.checked, Health::Checked(refused), "the form opens with what is known");
        page.focus(FormField::Key);
        page.paste("Bearer sk-new");
        let Some(Job::Check { key, stored, ask, .. }) = page.check() else { panic!() };
        assert_eq!((key.as_deref(), stored.as_deref()), (Some("Bearer sk-new"), Some("Local agent")));
        assert_eq!(page.check(), None, "one check at a time");
        let works = Probe { steps: vec![Step::done("Ключ принят")], models: vec!["deepseek-v4.1-flash".into()], said: None };
        page.done(Done::Checked(ask, Health::Checked(works)));
        assert_eq!(page.form.as_ref().unwrap().model.text(), "deepseek-v4.1-flash", "the one model the server has fills the empty field");
        assert!(!page.busy, "checks do not hold the save back");
    }

    #[test]
    fn a_check_answers_only_the_form_that_asked() {
        let found = |model: &str| Health::Checked(nova_agent::probe::Probe { steps: vec![], models: vec![model.into()], said: None });
        let mut page = ProfilesPage::default();
        page.done(Done::Listed(Ok(vec![])));
        page.add();
        page.form.as_mut().unwrap().url = Draft::new("http://a:4000");
        let Some(Job::Check { ask: a, .. }) = page.check() else { panic!() };
        page.cancel();
        page.add();
        page.done(Done::Checked(a, found("a-model")));
        assert!(page.form.as_ref().unwrap().model.is_blank(), "server A's model stays out of B's form");
        assert_eq!(page.checked, Health::Unknown);
        // B checks too: A's late answer is still not B's, B's own is.
        page.form.as_mut().unwrap().url = Draft::new("http://b:4000");
        let Some(Job::Check { ask: b, .. }) = page.check() else { panic!() };
        page.done(Done::Checked(a, found("a-model")));
        assert_eq!(page.checked, Health::Checking, "B still waits for its own answer");
        page.done(Done::Checked(b, found("b-model")));
        assert_eq!(page.form.as_ref().unwrap().model.text(), "b-model");
    }

    #[test]
    fn settings_can_ask_for_a_servers_form_before_the_list_is_read() {
        let mut page = ProfilesPage::default();
        page.show();
        page.want_form(Some("b".into()));
        assert!(page.form.is_none(), "not before the list");
        let p = |n: &str| Profile { aliases: Vec::new(), window: None, name: n.into(), kind: ApiKind::Anthropic, base_url: "http://a".into(), model: None, runner: Runner::default() };
        page.done(Done::Listed(Ok(vec![p("a"), p("b")])));
        assert_eq!(page.form.as_ref().and_then(|f| f.editing.as_deref()), Some("b"));
        page.cancel();
        page.want_form(None);
        assert!(page.form.as_ref().is_some_and(|f| f.editing.is_none()), "a new one at once when the list is there");
    }

    #[test]
    fn jobs_run_against_the_store() {
        let dir = std::env::temp_dir().join(format!("nova-brain-profiles-{}", std::process::id()));
        let store = Profiles::new(dir.join("p.json"), Arc::new(MemoryKeyring::default()));
        let p = Profile { aliases: Vec::new(), window: None, name: "a".into(), kind: ApiKind::OpenAi, base_url: "http://a/v1".into(), model: None, runner: Runner::default() };
        assert_eq!(run(&store, Job::Save { profile: p.clone(), key: Some("k".into()), replacing: None }), Done::Saved(Ok("a".into())));
        assert_eq!(run(&store, Job::List), Done::Listed(Ok(vec![p])));
        assert_eq!(run(&store, Job::Delete("a".into())), Done::Deleted(Ok("a".into())));
        let _ = std::fs::remove_dir_all(dir);
    }
}
