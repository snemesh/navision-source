// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Who a commit is by, when git does not know: the «Изменения» pane asks
//! for a name and an e-mail right where «Коммит» failed, filled in from what
//! is known — git's own config (a half that is set), the forge's account
//! (`gh api user`: its name and its public or no-reply e-mail), the agent
//! CLI's account — and writes them where the person chose: this repository
//! (`git config user.*`) or every one (`git config --global`, the user's
//! `~/.gitconfig`, only when chosen). Nothing is written before «Сохранить».
//!
//! GitHub's no-reply address (`ID+login@users.noreply.github.com`) is the
//! one GitHub itself offers when a profile hides its e-mail:
//! <https://docs.github.com/en/account-and-profile/setting-up-and-managing-your-personal-account-on-github/managing-email-preferences/setting-your-commit-email-address>.

use super::{view::Job, Fault, Vcs};
use crate::words::forge as w;
use crate::{BrainApp, Draft, Effect, Key, Mods};
use nova_edit::{Clip, Lines};
use serde_json::Value;
use std::path::Path;

/// A commit's author.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Author {
    pub name: String,
    pub email: String,
}

impl Author {
    /// Whether git takes it: why not, in words.
    pub fn check(&self) -> Result<(), &'static str> {
        let (name, email) = (self.name.trim(), self.email.trim());
        if name.is_empty() {
            return Err(w::name_needed());
        }
        // git refuses an ident with these: they would break its header line.
        if [name, email].iter().any(|s| s.contains(['<', '>', '\n', '\0'])) {
            return Err(w::no_marks());
        }
        let at = email.find('@');
        if email.contains(char::is_whitespace) || at.is_none_or(|i| i == 0 || i == email.len() - 1) {
            return Err(w::email_form());
        }
        Ok(())
    }

    /// Fill what is empty here from `other`.
    pub fn or(self, other: Author) -> Author {
        let pick = |a: String, b: String| if a.trim().is_empty() { b } else { a };
        Author { name: pick(self.name, other.name), email: pick(self.email, other.email) }
    }
}

/// Where an author is written.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Scope {
    /// This repository's config (`.git/config`).
    #[default]
    Repo,
    /// The user's (`~/.gitconfig`): every repository without its own.
    Global,
}

/// The author `gh api user` names: its name (else its login) and its
/// public e-mail, else its no-reply address.
pub fn from_github(json: &[u8]) -> Option<Author> {
    let v: Value = serde_json::from_slice(json).ok()?;
    let login = v.get("login")?.as_str()?;
    let name = v.get("name").and_then(Value::as_str).filter(|n| !n.trim().is_empty()).unwrap_or(login);
    let email = match v.get("email").and_then(Value::as_str).filter(|e| e.contains('@')) {
        Some(e) => e.to_string(),
        None => match v.get("id").and_then(Value::as_u64) {
            Some(id) => format!("{id}+{login}@users.noreply.github.com"),
            None => format!("{login}@users.noreply.github.com"),
        },
    };
    Some(Author { name: name.to_string(), email })
}

/// The e-mail in an account as an agent CLI says it («max · me@example.com»).
pub fn email_in(account: &str) -> Option<String> {
    account.split(|c: char| c.is_whitespace() || c == '·' || c == '(' || c == ')').find(|w| Author { name: "-".into(), email: w.to_string() }.check().is_ok()).map(String::from)
}

/// A field of the form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthorField {
    Name,
    Email,
}

/// The pane's form: two fields, where to write, what is wrong.
#[derive(Debug, Clone)]
pub struct AuthorForm {
    pub name: Draft,
    pub email: Draft,
    pub scope: Scope,
    pub focus: AuthorField,
    /// Why «Сохранить» did not go: shown under the fields.
    pub error: Option<&'static str>,
    /// Where the suggestion came from («из GitHub»), while there is one.
    pub source: Option<String>,
    /// It has the window's keys: a click elsewhere gives them back.
    pub typing: bool,
}

impl AuthorForm {
    /// The form with what git has already.
    pub fn new(known: Author) -> AuthorForm {
        let focus = if known.name.is_empty() { AuthorField::Name } else { AuthorField::Email };
        AuthorForm { name: Draft::new(&known.name), email: Draft::new(&known.email), scope: Scope::Repo, focus, error: None, source: None, typing: true }
    }

    /// A guess came: it fills only what the person left empty.
    pub fn suggest(&mut self, guess: Author, source: &str) {
        let mut took = false;
        for (field, value) in [(&mut self.name, guess.name), (&mut self.email, guess.email)] {
            if field.text().trim().is_empty() && !value.is_empty() {
                *field = Draft::new(&value);
                took = true;
            }
        }
        if took {
            self.source = Some(source.to_string());
        }
    }

    pub fn author(&self) -> Author {
        Author { name: self.name.text().trim().to_string(), email: self.email.text().trim().to_string() }
    }

    /// What «Сохранить» writes, or why not (said under the fields).
    pub fn submit(&mut self) -> Option<(Author, Scope)> {
        let author = self.author();
        match author.check() {
            Ok(()) => Some((author, self.scope)),
            Err(why) => {
                self.error = Some(why);
                None
            }
        }
    }

    pub fn field_mut(&mut self, field: AuthorField) -> &mut Draft {
        match field {
            AuthorField::Name => &mut self.name,
            AuthorField::Email => &mut self.email,
        }
    }

    pub fn field(&self, field: AuthorField) -> &Draft {
        match field {
            AuthorField::Name => &self.name,
            AuthorField::Email => &self.email,
        }
    }

    /// Tab: the other field.
    pub fn tab(&mut self) {
        self.focus = match self.focus {
            AuthorField::Name => AuthorField::Email,
            AuthorField::Email => AuthorField::Name,
        };
    }

    /// A key in the focused field; Enter and Esc are the caller's.
    pub fn key(&mut self, key: Key, mods: Mods) -> Option<Effect> {
        self.error = None;
        let field = self.field_mut(self.focus);
        match key {
            Key::Char(c) if !mods.cmd => {
                field.type_text(c.encode_utf8(&mut [0; 4]));
                None
            }
            _ => {
                let command = nova_edit::command(key, mods)?;
                let lines = Lines::plain(field.text());
                field.apply(&command, &lines).map(|clip| match clip {
                    Clip::Copy(text) => Effect::Copy(text),
                    Clip::Paste => Effect::Paste,
                })
            }
        }
    }

    /// Pasted text, on one line.
    pub fn paste(&mut self, text: &str) {
        self.error = None;
        let line: String = text.lines().map(str::trim).collect::<Vec<_>>().join(" ");
        self.field_mut(self.focus).paste(&line);
    }
}

/// Write `author` where chosen, then commit with `message` if one waits:
/// what the pane says when it went.
pub(super) fn set_and_commit(vcs: &dyn Vcs, root: &Path, author: &Author, scope: Scope, message: Option<&str>) -> Result<Option<String>, Fault> {
    vcs.set_author(root, author, scope)?;
    let whose = match scope {
        Scope::Repo => w::for_repo(),
        Scope::Global => w::for_all(),
    };
    match message {
        Some(message) => vcs.commit(root, message).map(|id| Some(w::author_set_committed(whose, &id))),
        None => Ok(Some(w::author_set(whose))),
    }
}

impl BrainApp {
    /// «Задать автора»: the form, with what git knows; the forge's sign-in
    /// is asked for on the worker.
    pub fn forge_author(&mut self) {
        if self.forge.author.is_none() {
            self.forge.author = Some(AuthorForm::new(Author::default()));
        }
        self.forge_job(Job::Who);
    }

    /// What git and the forge said: filled into what the person left empty,
    /// and the agent CLI's e-mail when nothing else gave one.
    pub(super) fn author_known(&mut self, known: Author, signed_in: Option<Author>) {
        let forge = self.forge.name();
        let cli = self.limits.iter().find(|l| l.current).and_then(|l| email_in(&l.account));
        let Some(form) = &mut self.forge.author else { return };
        form.suggest(known, w::from_git());
        if let Some(who) = signed_in {
            form.suggest(who, &w::from_forge(forge));
        }
        if let Some(email) = cli {
            form.suggest(Author { name: String::new(), email }, w::from_agent());
        }
    }

    /// «Сохранить»: write the author and do the commit git refused.
    pub fn forge_author_save(&mut self) {
        let Some((author, scope)) = self.forge.author.as_mut().and_then(AuthorForm::submit) else { return };
        let message = match self.forge.retry.take() {
            Some(Job::Commit(message)) => Some(message),
            other => {
                self.forge.retry = other;
                None
            }
        };
        self.forge.author = None;
        self.forge.error = None;
        self.forge_job(Job::SetAuthor(author, scope, message));
    }

    /// The form's «Отмена»: nothing is written.
    pub fn forge_author_cancel(&mut self) {
        self.forge.author = None;
    }

    /// The form's choice of where to write.
    pub fn forge_author_scope(&mut self, scope: Scope) {
        if let Some(form) = &mut self.forge.author {
            form.scope = scope;
        }
    }

    /// The last commit failed for want of an author.
    pub fn forge_wants_author(&self) -> bool {
        matches!(&self.forge.error, Some((super::Op::Commit | super::Op::Author, why)) if *why == Fault::NoAuthor.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn author(name: &str, email: &str) -> Author {
        Author { name: name.into(), email: email.into() }
    }

    #[test]
    fn git_takes_a_name_and_a_mail() {
        assert_eq!(author("владелец", "s@example.com").check(), Ok(()));
        assert_eq!(author(" ", "s@example.com").check(), Err(w::name_needed()));
        for bad in ["", "s", "@example.com", "s@", "s @example.com"] {
            assert_eq!(author("S", bad).check(), Err(w::email_form()), "{bad:?}");
        }
        assert!(author("S <x>", "s@e").check().is_err() && author("S", "s\n@e").check().is_err());
        assert_eq!(author("", "a@b").or(author("Имя", "c@d")), author("Имя", "a@b"), "only the empty half is filled");
    }

    #[test]
    fn github_names_its_user_or_its_noreply_address() {
        let full = br#"{"login":"demo","id":123,"name":"developer N","email":"s@example.com"}"#;
        assert_eq!(from_github(full), Some(author("developer N", "s@example.com")));
        let hidden = br#"{"login":"demo","id":123,"name":null,"email":null}"#;
        assert_eq!(from_github(hidden), Some(author("demo", "123+demo@users.noreply.github.com")));
        assert_eq!(from_github(b"not json"), None);
        assert_eq!(from_github(br#"{"message":"Bad credentials"}"#), None);
    }

    #[test]
    fn the_cli_account_gives_its_mail() {
        assert_eq!(email_in("max · me@example.com").as_deref(), Some("me@example.com"));
        assert_eq!(email_in("pro (me@example.com)").as_deref(), Some("me@example.com"));
        assert_eq!(email_in("ChatGPT Plus"), None);
    }

    #[test]
    fn the_form_keeps_what_the_person_typed_and_says_what_is_wrong() {
        let mut f = AuthorForm::new(author("", ""));
        assert_eq!(f.focus, AuthorField::Name);
        for c in "владелец".chars() {
            f.key(Key::Char(c), Mods::default());
        }
        f.suggest(author("developer N", "123+demo@users.noreply.github.com"), "из GitHub");
        assert_eq!(f.author(), author("владелец", "123+demo@users.noreply.github.com"), "the typed name stays");
        assert_eq!(f.source.as_deref(), Some("из GitHub"));
        f.tab();
        f.key(Key::Char('a'), Mods { cmd: true, ..Default::default() });
        f.key(Key::Backspace, Mods::default());
        assert_eq!(f.submit(), None);
        assert_eq!(f.error, Some("Почта вида имя@домен"));
        f.paste("  s@example.com\n");
        assert_eq!(f.error, None, "typing clears the complaint");
        f.scope = Scope::Global;
        assert_eq!(f.submit(), Some((author("владелец", "s@example.com"), Scope::Global)));
        let known = AuthorForm::new(author("владелец", ""));
        assert_eq!(known.focus, AuthorField::Email, "the half git lacks has the keys");
    }

    /// A git that knows nobody until told, and a forge signed in.
    struct Nobody(std::sync::Mutex<Option<(Author, Scope)>>);
    impl Vcs for Nobody {
        fn repo(&self, _: &Path) -> Result<super::super::Repo, Fault> {
            Ok(super::super::Repo { root: "/p".into(), branch: "sn/x".into(), dirty: 1, ..Default::default() })
        }
        fn commit(&self, _: &Path, message: &str) -> Result<String, Fault> {
            assert_eq!(message, "Fix it");
            self.0.lock().unwrap().as_ref().map(|_| "1a2b3c".to_string()).ok_or(Fault::NoAuthor)
        }
        fn branch(&self, _: &Path, _: &str) -> Result<(), Fault> {
            Ok(())
        }
        fn push(&self, _: &Path, _: &str) -> Result<(), Fault> {
            Ok(())
        }
        fn author(&self, _: &Path) -> Author {
            author("владелец", "")
        }
        fn set_author(&self, _: &Path, a: &Author, scope: Scope) -> Result<(), Fault> {
            *self.0.lock().unwrap() = Some((a.clone(), scope));
            Ok(())
        }
    }
    impl super::super::ForgeProvider for Nobody {
        fn name(&self) -> &'static str {
            "GitHub"
        }
        fn find(&self, _: &Path, _: &str) -> Result<Option<super::super::PullRequest>, Fault> {
            Ok(None)
        }
        fn create(&self, _: &Path, _: &super::super::PrDraft) -> Result<(), Fault> {
            Ok(())
        }
        fn failed_log(&self, _: &Path, _: &super::super::Check) -> Result<String, Fault> {
            Ok(String::new())
        }
        fn log_command(&self, _: &super::super::Check) -> Option<String> {
            None
        }
        fn watch(&self, _: &Path, _: u64) -> Option<std::process::Command> {
            None
        }
        fn who(&self, _: &Path) -> Option<Author> {
            Some(author("developer N", "123+dev@users.noreply.github.com"))
        }
    }

    /// Pump `app` until its forge job ends; a loaded machine may take a while to start the thread.
    fn settle(app: &mut BrainApp) {
        app.rest();
        assert!(app.forge.busy.is_none(), "the job ended");
    }

    #[test]
    fn a_commit_without_an_author_asks_for_one_then_goes() {
        use crate::{Autonomy, NewChat, Provider, Role, SessionInfo, State};
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut app = BrainApp::new("/nonexistent/nova-brain-author.sock".into(), chat, std::sync::Arc::new(|| {}));
        let git = std::sync::Arc::new(Nobody(Default::default()));
        app.forge = super::super::Forge::over(super::super::Tools { vcs: git.clone(), forge: git.clone() });
        app.sessions.push(SessionInfo { goal: None, talk: false, remote: None, account: None, id: 1, provider: Provider::CLAUDE, cwd: "/p".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: String::new(), state: State::Idle, agent_session: None, created: 0, updated: 0, plan: None, role: Role::Chat, parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false });
        app.current = Some(1);
        app.forge_job(Job::Commit("Fix it".into()));
        settle(&mut app);
        assert!(app.forge_wants_author(), "{:?}", app.forge.error);
        assert!(app.forge.author.is_none(), "nothing opens by itself");

        app.forge_author();
        settle(&mut app);
        let form = app.forge.author.as_ref().expect("the form");
        assert_eq!(form.author(), author("владелец", "123+dev@users.noreply.github.com"), "git's name, the forge's mail");
        assert_eq!(form.source.as_deref(), Some("из GitHub"));
        assert!(git.0.lock().unwrap().is_none(), "nothing written before «Сохранить»");

        app.forge_author_save();
        settle(&mut app);
        assert_eq!(*git.0.lock().unwrap(), Some((author("владелец", "123+dev@users.noreply.github.com"), Scope::Repo)), "this repository unless chosen");
        assert_eq!(app.forge.note.as_deref(), Some("Автор задан для этого репозитория. Закоммичено: 1a2b3c"));
        assert!(app.forge.error.is_none() && !app.forge_wants_author());
    }
}
